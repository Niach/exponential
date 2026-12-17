//! A blocking MCP client over Streamable HTTP, on rmcp's transport (plain
//! JSON or SSE answers, `Mcp-Session-Id` echoed, `nextCursor` followed).
//! Header VALUES are the caller's secrets: never logged, never in an error
//! text ([`Upstream`]'s `Debug` prints names only).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rmcp::model::{NotificationMetaObject, 
    CallToolRequestParams, CallToolResponse, CancelTaskParams, ClientConfig, ClientRequest, CustomNotification, CustomRequest,
    GetSkillRequestParams, GetTaskParams, ReadResourceRequestParams, ReadResourceResponse, ServerNotification, SubscriptionFilter,
    UpdateTaskParams,
};
use rmcp::service::{
    ClientLifecycleMode, ClientServiceExt, NotificationContext, PeerRequestOptions, RoleClient, RunningService, ServiceError,
};
use rmcp::ClientHandler;
use rmcp::transport::streamable_http_client::{StreamableHttpClientTransportConfig, StreamableHttpError};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{Peer, ServiceExt};
use serde_json::{json, Map, Value};

use crate::contract::events::{self, StreamEnd, StreamInput, StreamState};
use crate::runtime::block_on;

/// One HTTP MCP server with its headers RESOLVED.
#[derive(Clone, PartialEq, Eq)]
pub struct Upstream {
    /// The name the caller knows the server by (`exponential`, `computer`,
    /// a team server's key).
    pub name: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl std::fmt::Debug for Upstream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        write!(f, "Upstream({} @ {}, headers {names:?})", self.name, self.url)
    }
}

/// #EXP-2843: the person's screen addresses and remote-control sockets a
/// stdio MCP server must NOT inherit from the device's environment — the
/// server is a run's code (the run drives its tools), so it gets no more of
/// the person's screen than the run's own shell does. A server that truly
/// needs a display configures it: its own [`StdioUpstream::env`] is applied
/// AFTER these are removed and so survives. Kept in step with
/// `coding::session_env::SCREEN_VARS` by a checklist line on #EXP-2843 (the
/// two lists live in crates that cannot share a constant: `coding` depends
/// on `emcp`, not the reverse).
pub const SCREEN_VARS: &[&str] = &[
    "DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "XAUTHORITY", "EDE_TOKEN",
    "SWAYSOCK", "I3SOCK", "NIRI_SOCKET", "HYPRLAND_INSTANCE_SIGNATURE", "WAYFIRE_SOCKET",
    "TMUX", "TMUX_PANE", "STY", "ZELLIJ", "ZELLIJ_SESSION_NAME", "KITTY_LISTEN_ON", "WEZTERM_UNIX_SOCKET",
    "XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID",
];

/// #EXP-2843: remove the person's screen from `command`'s inherited
/// environment, then apply the server's own `env` on top (a display it sets
/// itself survives). Shared by the spawn and its test.
fn scrub_screen_then_set(command: &mut std::process::Command, env: &[(String, String)]) {
    for key in SCREEN_VARS {
        command.env_remove(key);
    }
    for (name, value) in env {
        command.env(name, value);
    }
}

/// VAPP-239: one stdio MCP server, a command the device spawns with its env
/// RESOLVED (the member's secret among it). Env VALUES are secrets: `Debug`
/// prints names only.
#[derive(Clone, PartialEq, Eq)]
pub struct StdioUpstream {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl std::fmt::Debug for StdioUpstream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(name, _)| name.as_str()).collect();
        write!(f, "StdioUpstream({}: {} {:?}, env {names:?})", self.name, self.command, self.args)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientError {
    /// A non-2xx status other than 401.
    Http(u16),
    /// #NEW-148: HTTP 401, the credential was refused (the hub asks its
    /// host for fresh credentials and retries once). Displays `HTTP 401`.
    Unauthorized,
    /// Could not connect, read or parse.
    Transport(String),
    /// The server answered a JSON-RPC error.
    Rpc { code: i64, message: String },
    Timeout,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Http(status) => write!(f, "HTTP {status}"),
            ClientError::Unauthorized => write!(f, "HTTP 401"),
            ClientError::Transport(text) => write!(f, "{text}"),
            ClientError::Rpc { code, message } => write!(f, "{message} (code {code})"),
            ClientError::Timeout => write!(f, "timed out"),
        }
    }
}

impl std::error::Error for ClientError {}

impl ClientError {
    /// A non-2xx status as its error: 401 = [`ClientError::Unauthorized`].
    pub fn from_status(status: u16) -> ClientError {
        match status {
            401 => ClientError::Unauthorized,
            status => ClientError::Http(status),
        }
    }

    /// How a failed `tools/call` ended (#EXP-1517, eCore's verdict): a
    /// non-2xx status or a JSON-RPC error = the tool never ran; `None` =
    /// unknown (a timeout or a broken connection may have run it), so a
    /// blind retry could double its effect.
    pub fn delivery(&self) -> Option<ecore::DeliveryVerdict> {
        match self {
            ClientError::Http(_) | ClientError::Unauthorized | ClientError::Rpc { .. } => Some(ecore::DeliveryVerdict::NotDelivered),
            ClientError::Transport(_) | ClientError::Timeout => None,
        }
    }
}

/// The HTTP status buried in a transport error, if there is one.
fn http_status(error: &(dyn std::error::Error + 'static)) -> Option<u16> {
    let mut at: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = at {
        if let Some(http) = error.downcast_ref::<StreamableHttpError<reqwest::Error>>() {
            match http {
                StreamableHttpError::HttpStatus(status) => return Some(status.status),
                StreamableHttpError::AuthRequired(_) => return Some(401),
                StreamableHttpError::InsufficientScope(_) => return Some(403),
                StreamableHttpError::SessionExpired => return Some(404),
                // Every other non-2xx (401 without a challenge, 426, …)
                // arrives as `HTTP <status>: <body>`.
                StreamableHttpError::UnexpectedServerResponse(text) => {
                    if let Some(status) = text.strip_prefix("HTTP ").and_then(|rest| rest.get(..3)).and_then(|code| code.parse().ok()) {
                        return Some(status);
                    }
                }
                StreamableHttpError::Client(err) => {
                    if let Some(status) = err.status() {
                        return Some(status.as_u16());
                    }
                }
                _ => {}
            }
        }
        if let Some(status) = error.downcast_ref::<reqwest::Error>().and_then(reqwest::Error::status) {
            return Some(status.as_u16());
        }
        at = error.source();
    }
    None
}

fn transport_error(name: &str, error: &(dyn std::error::Error + 'static)) -> ClientError {
    match http_status(error) {
        Some(status) => ClientError::from_status(status),
        // The URL carries no secret; headers never reach a Display.
        None => ClientError::Transport(format!("{name}: {error}")),
    }
}

fn service_error(name: &str, error: ServiceError) -> ClientError {
    match error {
        ServiceError::McpError(error) => ClientError::Rpc { code: error.code.0 as i64, message: error.message.to_string() },
        ServiceError::Timeout { .. } => ClientError::Timeout,
        ServiceError::TransportSend(error) => transport_error(name, &error),
        other => transport_error(name, &other),
    }
}

async fn timed<T>(timeout: Duration, future: impl std::future::Future<Output = Result<T, ClientError>>) -> Result<T, ClientError> {
    tokio::time::timeout(timeout, future).await.unwrap_or(Err(ClientError::Timeout))
}

/// The client's config. `capabilities` is what EVERY request declares:
/// rmcp stamps it into each request's `_meta`
/// `io.modelcontextprotocol/clientCapabilities` on 2026-07-28 (and into
/// `initialize` for an older server).
fn client_config(client_name: &str, capabilities: &Value) -> ClientConfig {
    serde_json::from_value(json!({
        "protocolVersion": rmcp::model::ProtocolVersion::LATEST,
        "capabilities": capabilities,
        "clientInfo": { "name": client_name, "version": env!("CARGO_PKG_VERSION") },
    }))
    .expect("a client config")
}

/// A list-changed listener ([`Client::listen_list_changed`]): called with
/// the notification's method.
pub type ListChangedFn = Arc<dyn Fn(&str) + Send + Sync>;

/// How many `notifications/events/*` that name no open stream are kept for
/// a stream about to register (its request id is known only once sent).
const ORPHANS_MAX: usize = 64;

/// #EXP-2680: where the client's notifications go. rmcp hands every
/// notification no `subscriptions/listen` stream claimed to the handler;
/// this routes list_changed to the listeners and `notifications/events/*`
/// to the [`Client::stream_events`] whose request id they name.
#[derive(Default)]
struct Taps {
    list_changed: Mutex<Vec<ListChangedFn>>,
    streams: Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<Value>>>,
    orphans: Mutex<VecDeque<(String, Value)>>,
}

impl Taps {
    fn list_changed(&self, method: &str) {
        let listeners = self.list_changed.lock().unwrap().clone();
        for listener in listeners {
            listener(method);
        }
    }

    fn event(&self, key: String, notification: Value) {
        let streams = self.streams.lock().unwrap();
        match streams.get(&key) {
            Some(tx) => {
                let _ = tx.send(notification);
            }
            None => {
                let mut orphans = self.orphans.lock().unwrap();
                if orphans.len() >= ORPHANS_MAX {
                    orphans.pop_front();
                }
                orphans.push_back((key, notification));
            }
        }
    }

    fn register(&self, key: &str, tx: tokio::sync::mpsc::UnboundedSender<Value>) {
        let mut streams = self.streams.lock().unwrap();
        let mut orphans = self.orphans.lock().unwrap();
        orphans.retain(|(orphan, notification)| {
            if orphan == key {
                let _ = tx.send(notification.clone());
                false
            } else {
                true
            }
        });
        streams.insert(key.to_string(), tx);
    }

    fn unregister(&self, key: &str) {
        self.streams.lock().unwrap().remove(key);
    }
}

/// The client's rmcp handler: the config's `get_info`, notifications into
/// [`Taps`].
#[derive(Clone)]
struct Handler {
    config: ClientConfig,
    taps: Arc<Taps>,
}

impl ClientHandler for Handler {
    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.taps.list_changed("notifications/tools/list_changed");
    }

    async fn on_custom_notification(&self, notification: CustomNotification, context: NotificationContext<RoleClient>) {
        let method = notification.method.clone();
        if events::list_changed_action(&method).is_some() {
            self.taps.list_changed(&method);
            return;
        }
        if !method.starts_with("notifications/events/") {
            return;
        }
        // rmcp lifts `_meta` out of the params: put it back, the reducer
        // reads the wire's shape.
        let mut params = match notification.params {
            Some(Value::Object(params)) => params,
            _ => Map::new(),
        };
        // rmcp 3.11 swaps the notification's extensions out before its
        // meta, so the `_meta` arrives inside `context.extensions`: either.
        let id = context
            .meta
            .subscription_id()
            .or_else(|| context.extensions.get::<NotificationMetaObject>().and_then(NotificationMetaObject::subscription_id));
        let Some(id) = id.and_then(|id| serde_json::to_value(id).ok()) else { return };
        params.insert("_meta".to_string(), json!({ events::SUBSCRIPTION_ID_META: id.clone() }));
        self.taps.event(id.to_string(), json!({ "method": method, "params": params }));
    }

    fn get_info(&self) -> ClientConfig {
        self.config.clone()
    }
}

/// Aborts the client's background tasks (the listen stream) with the last
/// clone.
#[derive(Default)]
struct Tasks(Mutex<Vec<tokio::task::JoinHandle<()>>>);

impl Drop for Tasks {
    fn drop(&mut self) {
        for task in self.0.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

/// #EXP-2680: how [`Client::stream_events`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamOutcome {
    /// `notifications/events/terminated`: never reopen.
    Terminated,
    /// The server answered the request: reopen from the cursor.
    Graceful,
    /// Silent for `deadAfterHeartbeats` heartbeats: reopen.
    Dead,
    /// The caller's stop flag.
    Stopped,
    /// The server does not advertise the events extension: nothing sent.
    NotAdvertised,
    /// The request failed (a JSON-RPC error, a closed transport).
    Failed(ClientError),
}

impl StreamOutcome {
    /// Reopen after it (with the reconnect delay)?
    pub fn reopens(&self) -> bool {
        matches!(self, StreamOutcome::Graceful | StreamOutcome::Dead | StreamOutcome::Failed(_))
    }
}

/// #EXP-2680: one finished [`Client::stream_events`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventStream {
    pub outcome: StreamOutcome,
    /// The last cursor the stream took (the open's when none came).
    pub cursor: Option<String>,
    /// An `active` arrived (the host resets its reconnect attempts).
    pub active: bool,
    /// The last `notifications/events/error` message.
    pub last_error: Option<String>,
}

enum StreamMessage {
    Forward(Vec<Value>, Option<String>),
    Ended(EventStream),
}

/// How long a stream that got its answer waits for late notifications.
const STREAM_DRAIN: Duration = Duration::from_millis(50);

/// How often a stream reads its clock (the dead check and the stop flag).
const STREAM_TICK: Duration = Duration::from_secs(1);

/// #EXP-2680: `capabilities` with the events extension declared
/// (`extensions["io.modelcontextprotocol/events"] = {}`): the event-stream
/// connections' (the hub's own `client_capabilities` stay as they are).
pub fn with_events_extension(capabilities: &Value) -> Value {
    let mut capabilities = match capabilities {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    let extensions = capabilities.entry("extensions").or_insert_with(|| json!({}));
    if !extensions.is_object() {
        *extensions = json!({});
    }
    extensions.as_object_mut().unwrap().insert(events::EXTENSION.to_string(), json!({}));
    Value::Object(capabilities)
}

/// A connected client (the handshake done). Cheap to share; dropping the
/// last clone closes the connection.
#[derive(Clone)]
pub struct Client {
    name: Arc<str>,
    peer: Peer<RoleClient>,
    taps: Arc<Taps>,
    tasks: Arc<Tasks>,
    // Keeps the service task alive while any clone lives.
    _service: Arc<RunningService<RoleClient, Handler>>,
    // VAPP-239: a stdio server's process, killed when the last clone drops.
    _child: Option<Arc<std::sync::Mutex<tokio::process::Child>>>,
}

impl Client {
    /// `initialize` + `notifications/initialized` against `upstream`, its
    /// headers sent verbatim on every request. `client_name` is the
    /// `clientInfo.name` (`exponential-codemode`).
    pub fn connect(upstream: &Upstream, client_name: &str, timeout: Duration) -> Result<Client, ClientError> {
        Self::connect_as(upstream, client_name, None, timeout)
    }

    /// #NEW-148: [`Self::connect`] as an MCP 2026-07-28 client declaring
    /// `capabilities` (the hub's `hub_client::client_capabilities()`) on
    /// every request: `server/discover` first, an older server falls back
    /// to `initialize` (which declares them once).
    pub fn connect_with(upstream: &Upstream, client_name: &str, capabilities: &Value, timeout: Duration) -> Result<Client, ClientError> {
        Self::connect_as(upstream, client_name, Some(capabilities), timeout)
    }

    fn connect_as(upstream: &Upstream, client_name: &str, capabilities: Option<&Value>, timeout: Duration) -> Result<Client, ClientError> {
        let mut headers = HashMap::new();
        let mut auth = None;
        for (name, value) in &upstream.headers {
            if name.eq_ignore_ascii_case("authorization") {
                auth = Some(value.clone());
                continue;
            }
            let name = http::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ClientError::Transport(format!("{}: a header name is malformed", upstream.name)))?;
            let value = http::HeaderValue::from_str(value)
                .map_err(|_| ClientError::Transport(format!("{}: the {name} header is malformed", upstream.name)))?;
            headers.insert(name, value);
        }
        // #EXP-2805: a `unix:<socket>` upstream is a local endpoint of this
        // process's own (code mode's `tools.computer.*`): HTTP over the socket.
        let socket = crate::local::socket_of(&upstream.url).map(std::path::Path::to_path_buf);
        let uri = match &socket {
            Some(_) => "http://localhost/mcp".to_string(),
            None => upstream.url.clone(),
        };
        let mut config = StreamableHttpClientTransportConfig::with_uri(uri).custom_headers(headers);
        // rmcp sends `Authorization: Bearer <auth_header>`. The value is
        // the host's credential (an `expu_` key, an OAuth token), not always
        // an eCore token, so it is split verbatim, never `parse_bearer`ed.
        if let Some(value) = auth {
            match value.strip_prefix("Bearer ") {
                Some(token) => config = config.auth_header(token.to_string()),
                None => {
                    let mut custom = config.custom_headers.clone();
                    custom.insert(
                        http::header::AUTHORIZATION,
                        http::HeaderValue::from_str(&value)
                            .map_err(|_| ClientError::Transport(format!("{}: the authorization header is malformed", upstream.name)))?,
                    );
                    config = config.custom_headers(custom);
                }
            }
        }
        let mut http = crate::runtime::http_client().connect_timeout(Duration::from_secs(10));
        #[cfg(unix)]
        if let Some(socket) = socket {
            http = http.unix_socket(socket);
        }
        #[cfg(not(unix))]
        if socket.is_some() {
            return Err(ClientError::Transport(format!("{}: no local endpoints on this platform", upstream.name)));
        }
        let http = http
            .build()
            .map_err(|err| ClientError::Transport(format!("{}: {err}", upstream.name)))?;
        Self::start(&upstream.name, client_name, capabilities, move || StreamableHttpClientTransport::with_client(http, config), timeout)
    }

    /// VAPP-239: spawn a stdio server (`command args`, its env added to the
    /// device's own, stderr discarded) and do the handshake over its
    /// stdin/stdout. The process dies with the last clone.
    pub fn spawn(upstream: &StdioUpstream, client_name: &str, timeout: Duration) -> Result<Client, ClientError> {
        Self::spawn_as(upstream, client_name, None, timeout)
    }

    /// #NEW-148: [`Self::spawn`] as a 2026-07-28 client declaring
    /// `capabilities` ([`Self::connect_with`]).
    pub fn spawn_with(upstream: &StdioUpstream, client_name: &str, capabilities: &Value, timeout: Duration) -> Result<Client, ClientError> {
        Self::spawn_as(upstream, client_name, Some(capabilities), timeout)
    }

    fn spawn_as(upstream: &StdioUpstream, client_name: &str, capabilities: Option<&Value>, timeout: Duration) -> Result<Client, ClientError> {
        let spec = upstream.clone();
        let spawned = block_on(async move {
            let mut command = tokio::process::Command::new(&spec.command);
            command.args(&spec.args);
            // #EXP-2843: the person's screen out of the inherited environment,
            // before the server's own env (which may re-add a display on
            // purpose) is applied.
            scrub_screen_then_set(command.as_std_mut(), &spec.env);
            command
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true);
            // #EXP-2820: the server is the run's code, not the app's.
            crate::spawn_policy::apply(command.as_std_mut()).map_err(|err| ClientError::Transport(format!("{}: could not start {} ({err})", spec.name, spec.command)))?;
            let mut child = command.spawn().map_err(|err| ClientError::Transport(format!("{}: could not start {} ({err})", spec.name, spec.command)))?;
            let stdin = child.stdin.take().ok_or_else(|| ClientError::Transport(format!("{}: no stdin", spec.name)))?;
            let stdout = child.stdout.take().ok_or_else(|| ClientError::Transport(format!("{}: no stdout", spec.name)))?;
            Ok::<_, ClientError>((child, stdout, stdin))
        })?;
        let (child, stdout, stdin) = spawned;
        let mut client = Self::start(&upstream.name, client_name, capabilities, move || (stdout, stdin), timeout)?;
        client._child = Some(Arc::new(std::sync::Mutex::new(child)));
        Ok(client)
    }

    /// The handshake over any rmcp client transport (the OAuth one). The
    /// transport is made on emcp's runtime: rmcp spawns its worker there.
    /// `capabilities` = `None`: the legacy `initialize` declaring none (as
    /// every host but the hub); `Some`: #NEW-148's 2026-07-28 lifecycle
    /// (`server/discover`, falling back to `initialize`), rmcp stamping the
    /// capabilities into every request's `_meta`.
    pub(crate) fn start<T, E, A>(
        name: &str,
        client_name: &str,
        capabilities: Option<&Value>,
        transport: impl FnOnce() -> T + Send + 'static,
        timeout: Duration,
    ) -> Result<Client, ClientError>
    where
        T: rmcp::transport::IntoTransport<RoleClient, E, A> + Send + 'static,
        E: std::error::Error + Send + Sync + 'static,
        A: Send + 'static,
    {
        let name: Arc<str> = name.into();
        let taps = Arc::new(Taps::default());
        let handler = Handler { config: client_config(client_name, capabilities.unwrap_or(&json!({}))), taps: taps.clone() };
        let lifecycle = capabilities.map(|_| ClientLifecycleMode::Auto {
            preferred_versions: vec![rmcp::model::ProtocolVersion::LATEST],
            legacy_version: Some(rmcp::model::ProtocolVersion::LATEST_WITH_INITIALIZE),
        });
        let label = name.clone();
        let service = block_on(async move {
            timed(timeout, async {
                let started = match lifecycle {
                    Some(lifecycle) => handler.serve_with_lifecycle(transport(), lifecycle).await,
                    None => handler.serve(transport()).await,
                };
                started.map_err(|err| match err {
                    rmcp::service::ClientInitializeError::JsonRpcError(error) => {
                        ClientError::Rpc { code: error.code.0 as i64, message: error.message.to_string() }
                    }
                    // Not a `source` of the init error: walked by hand.
                    rmcp::service::ClientInitializeError::TransportError { error, .. } => transport_error(&label, &error),
                    other => transport_error(&label, &other),
                })
            })
            .await
        })?;
        Ok(Client { name, peer: service.peer().clone(), taps, tasks: Arc::default(), _service: Arc::new(service), _child: None })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Every tool as its JSON object, following `nextCursor`.
    pub fn list_tools(&self, timeout: Duration) -> Result<Vec<Value>, ClientError> {
        let (peer, name) = (self.peer.clone(), self.name.clone());
        block_on(async move {
            timed(timeout, async {
                let tools = peer.list_all_tools().await.map_err(|err| service_error(&name, err))?;
                Ok(tools.into_iter().filter_map(|tool| serde_json::to_value(tool).ok()).collect())
            })
            .await
        })
    }

    /// One `tools/call`; the MCP call result as JSON (`content`,
    /// `structuredContent`, `isError`, `_meta`).
    pub fn call(&self, tool: &str, arguments: Value, timeout: Duration) -> Result<Value, ClientError> {
        let (peer, name) = (self.peer.clone(), self.name.clone());
        let params: CallToolRequestParams = serde_json::from_value(json!({ "name": tool, "arguments": arguments }))
            .map_err(|err| ClientError::Transport(format!("{tool}: the arguments are not an object ({err})")))?;
        block_on(async move {
            timed(timeout, async {
                let result = peer.call_tool(params).await.map_err(|err| service_error(&name, err))?;
                serde_json::to_value(result).map_err(|err| ClientError::Transport(format!("{name}: {err}")))
            })
            .await
        })
    }

    /// #NEW-148: ONE `tools/call` round (MRTR): `input_responses` and the
    /// echoed `request_state` on a retry. The answer as it came: complete,
    /// `input_required` (its requests by key, as JSON) or a task.
    pub fn call_once(
        &self,
        tool: &str,
        arguments: Value,
        input_responses: Option<Map<String, Value>>,
        request_state: Option<String>,
        timeout: Duration,
    ) -> Result<CallOutcome, ClientError> {
        let (peer, name) = (self.peer.clone(), self.name.clone());
        let mut params: CallToolRequestParams = serde_json::from_value(json!({ "name": tool, "arguments": arguments }))
            .map_err(|err| ClientError::Transport(format!("{tool}: the arguments are not an object ({err})")))?;
        params.input_responses = input_responses.map(|responses| responses.into_iter().collect());
        params.request_state = request_state;
        block_on(async move {
            timed(timeout, async {
                let json = |value: Result<Value, serde_json::Error>| value.map_err(|err| ClientError::Transport(format!("{name}: {err}")));
                match peer.call_tool_once(params).await.map_err(|err| service_error(&name, err))? {
                    CallToolResponse::Complete(result) => Ok(CallOutcome::Complete(json(serde_json::to_value(result))?)),
                    CallToolResponse::InputRequired(result) => {
                        let state = result.request_state.clone();
                        let value = json(serde_json::to_value(&result))?;
                        let requests = value
                            .get("inputRequests")
                            .and_then(Value::as_object)
                            .map(|requests| requests.iter().map(|(key, request)| (key.clone(), request.clone())).collect())
                            .unwrap_or_default();
                        Ok(CallOutcome::InputRequired { requests, state })
                    }
                    CallToolResponse::Task(task) => Ok(CallOutcome::Task(json(serde_json::to_value(task))?)),
                    _ => Err(ClientError::Transport(format!("{name}: an unknown tools/call answer"))),
                }
            })
            .await
        })
    }

    /// #NEW-148: `tasks/get`: the task with its payload (`status`,
    /// `statusMessage`, `pollIntervalMs`, `inputRequests`, `result`,
    /// `error`) as JSON.
    pub fn get_task(&self, task_id: &str, timeout: Duration) -> Result<Value, ClientError> {
        let (peer, name, params) = (self.peer.clone(), self.name.clone(), GetTaskParams::new(task_id));
        block_on(async move {
            timed(timeout, async {
                let task = peer.get_task(params).await.map_err(|err| service_error(&name, err))?;
                serde_json::to_value(task).map_err(|err| ClientError::Transport(format!("{name}: {err}")))
            })
            .await
        })
    }

    /// #NEW-148: `tasks/update {taskId, inputResponses}`.
    pub fn update_task(&self, task_id: &str, input_responses: Map<String, Value>, timeout: Duration) -> Result<(), ClientError> {
        let params = UpdateTaskParams::new(task_id, input_responses.into_iter().collect::<BTreeMap<_, _>>());
        let (peer, name) = (self.peer.clone(), self.name.clone());
        block_on(async move { timed(timeout, async { peer.update_task(params).await.map_err(|err| service_error(&name, err)) }).await })
    }

    /// #NEW-148: `tasks/cancel` (cooperative).
    pub fn cancel_task(&self, task_id: &str, timeout: Duration) -> Result<(), ClientError> {
        let (peer, name, params) = (self.peer.clone(), self.name.clone(), CancelTaskParams::new(task_id));
        block_on(async move { timed(timeout, async { peer.cancel_task(params).await.map_err(|err| service_error(&name, err)) }).await })
    }

    /// The server's capabilities (discover's or initialize's) as JSON.
    fn capabilities(&self) -> Value {
        self.peer.peer_info().and_then(|info| serde_json::to_value(&info.capabilities).ok()).unwrap_or(Value::Null)
    }

    /// #EXP-2680: upstream.json `eventsAdvertised`: (the server declares the
    /// events extension, its `listChanged`). Not advertised = no `events/*`
    /// request is ever sent.
    pub fn events_advertised(&self) -> (bool, bool) {
        events::events_advertised(&self.capabilities())
    }

    /// #EXP-2680 (hub.json `events`): `on_change(method)` for every
    /// `notifications/tools/list_changed` (and `notifications/events/
    /// list_changed`). An older server sends them on its session anyway; a
    /// 2026-07-28 server that advertises `tools.listChanged` gets ONE
    /// `subscriptions/listen` (`listenFilter`, as far as rmcp's filter
    /// carries it: the tools), held until the last clone drops. True when
    /// a listen stream was opened.
    pub fn listen_list_changed(&self, on_change: impl Fn(&str) + Send + Sync + 'static) -> bool {
        self.taps.list_changed.lock().unwrap().push(Arc::new(on_change));
        let Some(info) = self.peer.peer_info() else { return false };
        let modern = serde_json::to_value(&info.protocol_version).ok() == serde_json::to_value(rmcp::model::ProtocolVersion::NO_INITIALIZE).ok();
        let advertised = info.capabilities.tools.as_ref().is_some_and(|tools| tools.list_changed == Some(true));
        if !modern || !advertised {
            return false;
        }
        let (peer, taps, name) = (self.peer.clone(), self.taps.clone(), self.name.clone());
        // `eventsListChanged` is not one of rmcp's filter fields (a
        // notification outside rmcp's own kinds would end its stream): the
        // tools only on the listen stream.
        let filter = SubscriptionFilter::builder().tools_list_changed().build();
        let task = crate::runtime::runtime().spawn(async move {
            let mut subscription = match peer.listen(filter).await {
                Ok(subscription) => subscription,
                Err(err) => {
                    log::info!("[emcp] {name}: subscriptions/listen refused ({err})");
                    return;
                }
            };
            loop {
                match subscription.next().await {
                    Ok(Some(ServerNotification::ToolListChangedNotification(_))) => taps.list_changed("notifications/tools/list_changed"),
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(err) => {
                        log::info!("[emcp] {name}: the listen stream failed ({err})");
                        break;
                    }
                }
            }
        });
        self.tasks.0.lock().unwrap().push(task);
        true
    }

    /// #EXP-2680 (hub.json `events`, SEP-3415 §Push-Based Delivery): ONE
    /// `events/stream {name, arguments, cursor, heartbeatMs}`, blocking
    /// until it ends. Every notification naming its request id (the
    /// subscription id), the final result and a clock tick go through
    /// [`events::event_stream_step`]; each non-empty forward reaches
    /// `sink(items, cursor)` on THIS thread. `stop` set = the request is
    /// cancelled ([`StreamOutcome::Stopped`]). A server that does not
    /// advertise the extension gets nothing ([`StreamOutcome::NotAdvertised`]).
    pub fn stream_events(
        &self,
        name: &str,
        arguments: Value,
        cursor: Option<&str>,
        heartbeat_ms: u64,
        stop: Arc<AtomicBool>,
        mut sink: impl FnMut(Vec<Value>, Option<&str>),
    ) -> EventStream {
        let opened = cursor.map(str::to_string);
        if !self.events_advertised().0 {
            return EventStream { outcome: StreamOutcome::NotAdvertised, cursor: opened, active: false, last_error: None };
        }
        let params = json!({ "name": name, "arguments": arguments, "cursor": cursor, "heartbeatMs": heartbeat_ms });
        let (peer, taps, label) = (self.peer.clone(), self.taps.clone(), self.name.clone());
        let (tx, rx) = std::sync::mpsc::channel::<StreamMessage>();
        crate::runtime::runtime().spawn(async move {
            let ended = run_stream(peer, taps, label, params, opened, stop, &tx).await;
            let _ = tx.send(StreamMessage::Ended(ended));
        });
        loop {
            match rx.recv() {
                Ok(StreamMessage::Forward(items, cursor)) => sink(items, cursor.as_deref()),
                Ok(StreamMessage::Ended(ended)) => return ended,
                Err(_) => {
                    return EventStream {
                        outcome: StreamOutcome::Failed(ClientError::Transport(format!("{}: the stream task died", self.name))),
                        cursor: cursor.map(str::to_string),
                        active: false,
                        last_error: None,
                    }
                }
            }
        }
    }

    /// #NEW-148: whether the server declared the skills extension.
    pub fn supports_skills(&self) -> bool {
        self.peer.peer_info().is_some_and(|info| info.capabilities.supports_skills())
    }

    /// #NEW-148: `skills/list`, every page; each skill as JSON (`uri`,
    /// `frontmatter`, `resources`).
    pub fn list_skills(&self, timeout: Duration) -> Result<Vec<Value>, ClientError> {
        let (peer, name) = (self.peer.clone(), self.name.clone());
        block_on(async move {
            timed(timeout, async {
                let skills = peer.list_all_skills().await.map_err(|err| service_error(&name, err))?;
                Ok(skills.into_iter().filter_map(|skill| serde_json::to_value(skill).ok()).collect())
            })
            .await
        })
    }

    /// #NEW-148: `skills/get {uri}`: the skill entry as JSON.
    pub fn get_skill(&self, uri: &str, timeout: Duration) -> Result<Value, ClientError> {
        let (peer, name) = (self.peer.clone(), self.name.clone());
        let params: GetSkillRequestParams =
            serde_json::from_value(json!({ "uri": uri })).map_err(|err| ClientError::Transport(format!("{name}: {err}")))?;
        block_on(async move {
            timed(timeout, async {
                let result = peer.get_skill(params).await.map_err(|err| service_error(&name, err))?;
                serde_json::to_value(result.skill).map_err(|err| ClientError::Transport(format!("{name}: {err}")))
            })
            .await
        })
    }

    /// #NEW-148: `resources/read {uri}`: the bytes of its first content
    /// (a text's UTF-8, a blob's base64 decoded).
    pub fn read_resource(&self, uri: &str, timeout: Duration) -> Result<Vec<u8>, ClientError> {
        let (peer, name) = (self.peer.clone(), self.name.clone());
        let params: ReadResourceRequestParams =
            serde_json::from_value(json!({ "uri": uri })).map_err(|err| ClientError::Transport(format!("{name}: {err}")))?;
        let uri = uri.to_string();
        block_on(async move {
            timed(timeout, async {
                let result = match peer.read_resource_once(params).await.map_err(|err| service_error(&name, err))? {
                    ReadResourceResponse::Complete(result) => result,
                    _ => return Err(ClientError::Transport(format!("{name}: {uri} asked for input"))),
                };
                let value = serde_json::to_value(result).map_err(|err| ClientError::Transport(format!("{name}: {err}")))?;
                let content = value.pointer("/contents/0").ok_or_else(|| ClientError::Transport(format!("{name}: {uri} is empty")))?;
                if let Some(text) = content.get("text").and_then(Value::as_str) {
                    return Ok(text.as_bytes().to_vec());
                }
                use base64::Engine;
                let blob = content.get("blob").and_then(Value::as_str).unwrap_or_default();
                base64::engine::general_purpose::STANDARD
                    .decode(blob)
                    .map_err(|err| ClientError::Transport(format!("{name}: {uri} is not base64 ({err})")))
            })
            .await
        })
    }
}

/// The body of [`Client::stream_events`], on emcp's runtime.
async fn run_stream(
    peer: Peer<RoleClient>,
    taps: Arc<Taps>,
    name: Arc<str>,
    params: Value,
    cursor: Option<String>,
    stop: Arc<AtomicBool>,
    out: &std::sync::mpsc::Sender<StreamMessage>,
) -> EventStream {
    let ended = |state: &StreamState, outcome: StreamOutcome| EventStream {
        outcome,
        cursor: state.cursor.clone(),
        active: state.active,
        last_error: state.last_error.clone(),
    };
    let request = ClientRequest::CustomRequest(CustomRequest::new(events::STREAM_METHOD, Some(params)));
    let mut handle = match peer.send_cancellable_request(request, PeerRequestOptions::no_options()).await {
        Ok(handle) => handle,
        Err(err) => return ended(&StreamState::new(Value::Null, cursor, 0), StreamOutcome::Failed(service_error(&name, err))),
    };
    let id = serde_json::to_value(&handle.id).unwrap_or(Value::Null);
    let key = id.to_string();
    let (tx, mut notes) = tokio::sync::mpsc::unbounded_channel::<Value>();
    taps.register(&key, tx);
    let started = Instant::now();
    let at = move || started.elapsed().as_millis() as u64;
    let mut state = StreamState::new(id, cursor, 0);
    let mut tick = tokio::time::interval(STREAM_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let step = |state: &mut StreamState, input: StreamInput| {
        let forwards = events::event_stream_step(state, at(), &input);
        if !forwards.is_empty() {
            let _ = out.send(StreamMessage::Forward(forwards, state.cursor.clone()));
        }
    };
    let mut failed = None;
    let mut stopped = false;
    let mut answered = false;
    while state.ended.is_none() {
        tokio::select! {
            biased;
            Some(note) = notes.recv() => step(&mut state, StreamInput::Notification(note)),
            response = &mut handle.rx => {
                answered = true;
                // The notifications sent before the answer come first. rmcp
                // runs each notification's handler as its own task while
                // the answer goes straight to this request, so the last
                // ones may still be on their way: drained until quiet.
                while let Ok(Some(note)) = tokio::time::timeout(STREAM_DRAIN, notes.recv()).await {
                    step(&mut state, StreamInput::Notification(note));
                }
                if state.ended.is_some() {
                    break;
                }
                match response {
                    Ok(Ok(result)) => step(&mut state, StreamInput::Result(serde_json::to_value(result).unwrap_or(Value::Null))),
                    Ok(Err(err)) => failed = Some(service_error(&name, err)),
                    Err(_) => failed = Some(ClientError::Transport(format!("{name}: the connection closed"))),
                }
                break;
            }
            _ = tick.tick() => {
                if stop.load(Ordering::SeqCst) {
                    stopped = true;
                    break;
                }
                step(&mut state, StreamInput::Tick);
            }
        }
    }
    taps.unregister(&key);
    if !answered {
        // Dead, terminated or stopped: the request goes.
        let _ = handle.cancel(Some("the stream ended".to_string())).await;
    }
    let outcome = match (state.ended, failed, stopped) {
        (Some(StreamEnd::Terminated), _, _) => StreamOutcome::Terminated,
        (Some(StreamEnd::Graceful), _, _) => StreamOutcome::Graceful,
        (Some(StreamEnd::Dead), _, _) => StreamOutcome::Dead,
        (None, Some(err), _) => StreamOutcome::Failed(err),
        (None, None, true) => StreamOutcome::Stopped,
        (None, None, false) => StreamOutcome::Graceful,
    };
    ended(&state, outcome)
}

/// #NEW-148: one `tools/call` round's answer ([`Client::call_once`]).
#[derive(Clone, Debug, PartialEq)]
pub enum CallOutcome {
    /// The call result (`content`, `isError`, …).
    Complete(Value),
    /// MRTR: the requests to fulfil by key (`{method, params}`), and the
    /// `requestState` to echo.
    InputRequired { requests: BTreeMap<String, Value>, state: Option<String> },
    /// The task the server made (`taskId`, `status`, `pollIntervalMs`, …).
    Task(Value),
}

/// One-shot: connect, call `tool`, drop the connection. For callers that
/// make a single call per process (the CLI) or per user action.
pub fn call_once(upstream: &Upstream, client_name: &str, tool: &str, arguments: Value, timeout: Duration) -> Result<Value, ClientError> {
    Client::connect(upstream, client_name, timeout)?.call(tool, arguments, timeout)
}

#[cfg(test)]
mod tests {
    //! #EXP-2680: a fake upstream over an in-memory pipe: `events/stream`
    //! delivers a gap and an event through [`Client::stream_events`], and
    //! an unscoped `notifications/tools/list_changed` reaches the listener.

    use super::*;
    use rmcp::model::{CustomResult, GetMeta, RequestId, ServerConfig, ToolListChangedNotification};
    use rmcp::service::RequestContext;
    use rmcp::{ErrorData, RoleServer, ServerHandler};

    #[test]
    fn a_stdio_server_spawn_drops_the_persons_screen_but_keeps_a_configured_one() {
        use std::ffi::OsStr;
        let env = |command: &std::process::Command, key: &str| {
            command.get_envs().find(|(k, _)| *k == OsStr::new(key)).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        // No server env: every screen variable is marked removed; a plain
        // variable is left to inherit (absent from the overrides).
        let mut plain = std::process::Command::new("srv");
        scrub_screen_then_set(&mut plain, &[]);
        for key in SCREEN_VARS {
            assert_eq!(env(&plain, key), Some(None), "{key} not removed");
        }
        assert_eq!(env(&plain, "PATH"), None, "an unrelated variable is left to inherit");
        // A server that configures its own DISPLAY keeps it (applied after).
        let mut configured = std::process::Command::new("srv");
        scrub_screen_then_set(&mut configured, &[("DISPLAY".into(), ":99".into()), ("MCP_KEY".into(), "k".into())]);
        assert_eq!(env(&configured, "DISPLAY"), Some(Some(":99".into())), "a configured display survives");
        assert_eq!(env(&configured, "WAYLAND_DISPLAY"), Some(None), "an unconfigured one stays removed");
        assert_eq!(env(&configured, "MCP_KEY"), Some(Some("k".into())));
    }

    struct FakeEvents;

    async fn notify(context: &RequestContext<RoleServer>, method: &str, params: Value, id: RequestId) {
        let mut notification = CustomNotification::new(method, Some(params));
        notification.get_meta_mut().set_subscription_id(id);
        context.peer.send_notification(ServerNotification::CustomNotification(notification)).await.unwrap();
    }

    impl ServerHandler for FakeEvents {
        fn get_info(&self) -> ServerConfig {
            serde_json::from_value(json!({
                "protocolVersion": rmcp::model::ProtocolVersion::LATEST,
                "capabilities": { "tools": {}, "extensions": { events::EXTENSION: {} } },
                "serverInfo": { "name": "fake-events", "version": "0" },
            }))
            .unwrap()
        }

        async fn on_custom_request(&self, request: CustomRequest, context: RequestContext<RoleServer>) -> Result<CustomResult, ErrorData> {
            assert_eq!(request.method, events::STREAM_METHOD);
            let params = request.params.clone().unwrap_or_default();
            assert_eq!(params["name"], "issue.created");
            assert_eq!(params["cursor"], "c-1");
            let id = context.id.clone();
            notify(&context, "notifications/events/active", json!({ "cursor": "c-9", "truncated": true, "heartbeatMs": 30000 }), id.clone()).await;
            // Another stream's event: ignored.
            notify(
                &context,
                "notifications/events/event",
                json!({ "eventId": "evt-0", "name": "issue.created", "timestamp": "2026-12-09T09:59:00Z", "data": {}, "cursor": "x" }),
                RequestId::String("other".into()),
            )
            .await;
            notify(
                &context,
                "notifications/events/event",
                json!({ "eventId": "evt-1", "name": "issue.created", "timestamp": "2026-12-09T10:00:00Z", "data": { "id": "LIN-1" }, "cursor": "c-10" }),
                id,
            )
            .await;
            let _ = context
                .peer
                .send_notification(ServerNotification::ToolListChangedNotification(ToolListChangedNotification {
                    method: Default::default(),
                    extensions: Default::default(),
                }))
                .await;
            Ok(CustomResult(json!({ "resultType": "complete" })))
        }
    }

    #[test]
    #[ignore = "Flake: EXP-2769"]
    fn a_stream_delivers_a_gap_and_an_event() {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        crate::runtime::runtime().spawn(async move {
            let (read, write) = tokio::io::split(server_io);
            if let Ok(running) = FakeEvents.serve((read, write)).await {
                let _ = running.waiting().await;
            }
        });
        let capabilities = with_events_extension(&json!({}));
        let client = Client::start(
            "fake",
            "emcp-test",
            Some(&capabilities),
            move || tokio::io::split(client_io),
            Duration::from_secs(10),
        )
        .expect("connects");
        assert_eq!(client.events_advertised(), (true, false));
        let changed = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = changed.clone();
        assert!(!client.listen_list_changed(move |method| seen.lock().unwrap().push(method.to_string())), "no tools.listChanged: no listen");

        let mut forwarded = Vec::new();
        let ended = client.stream_events("issue.created", json!({}), Some("c-1"), 30_000, Arc::new(AtomicBool::new(false)), |items, cursor| {
            forwarded.push((items, cursor.map(str::to_string)));
        });
        assert_eq!(ended.outcome, StreamOutcome::Graceful, "{forwarded:?}");
        assert_eq!(ended.cursor.as_deref(), Some("c-10"), "{ended:?} {forwarded:?}");
        assert!(ended.active);
        let items: Vec<Value> = forwarded.iter().flat_map(|(items, _)| items.clone()).collect();
        assert_eq!(
            items,
            vec![
                json!({ "kind": "gap", "cursor": "c-9" }),
                json!({ "kind": "event", "eventId": "evt-1", "name": "issue.created", "timestamp": "2026-12-09T10:00:00Z", "data": { "id": "LIN-1" }, "cursor": "c-10" }),
            ]
        );
        assert_eq!(forwarded.last().unwrap().1.as_deref(), Some("c-10"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while changed.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(changed.lock().unwrap().as_slice(), ["notifications/tools/list_changed"]);
    }

    #[test]
    fn events_extension_is_added_to_the_capabilities() {
        let declared = with_events_extension(&crate::contract::hub_client::client_capabilities());
        assert_eq!(declared["extensions"][events::EXTENSION], json!({}));
        assert_eq!(declared["extensions"]["io.modelcontextprotocol/tasks"], json!({}));
        assert_eq!(declared["elicitation"], json!({ "form": {}, "url": {} }));
    }
}
