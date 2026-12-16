//! The loopback MCP server: rmcp's Streamable HTTP service, STATELESS with
//! JSON responses (a `GET` stream is refused, which the transport allows),
//! on `127.0.0.1:<free port>/mcp`. One listener per [`Server`]; each run
//! reaches it with its own bearer token ([`Server::grant`]), which is what
//! names the run: an unknown token is a 401 before rmcp sees the request,
//! and a revoked one reads why on its next `tools/call` (#EXP-1918). The
//! tools are a [`ToolProvider`]'s, called on the blocking
//! pool with the run as [`Caller`].
//!
//! [`RawRoute`]s share the listener for what is not an MCP server of ours
//! (codemode's gateway, a transparent proxy): they own their auth.
//!
//! #EXP-1517: the token, the session id and the refusal are eCore's
//! ([`Token`], [`SessionId`], [`Failure`]).

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use ecore::{ErrorCode, Failure, SessionId, Token};
use http_body_util::{combinators::BoxBody, BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, InitializeRequestParams, InitializeResult, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ResultType, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{json, Value};

use crate::runtime::runtime;

/// A raw route's request body cap; an MCP POST's is rmcp's (4 MiB).
const RAW_BODY_MAX_BYTES: usize = 4 * 1024 * 1024;
/// How long a failed accept waits before the next one.
const ACCEPT_RETRY: std::time::Duration = std::time::Duration::from_millis(100);
/// How many revoked tokens are remembered, the newest kept.
const ENDED_KEPT: usize = 256;

/// Who `initialize` says this server is.
#[derive(Clone, Debug)]
pub struct ServerInfo {
    /// The server name (`serverInfo.name`): also the config key agents know
    /// it by (`mcp__<name>__<tool>`).
    pub name: String,
    pub version: String,
    /// What the agent reads at `initialize`.
    pub instructions: Option<String>,
}

/// The run a call belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub session_id: SessionId,
    /// The run's name, for logs and banners.
    pub label: String,
}

/// What the server asks of its host.
pub trait ToolProvider: Send + Sync + 'static {
    /// The `tools/list` tools, as MCP tool objects (`name`, `description`,
    /// `inputSchema`, …). An `Err` answers `tools/list` with an internal
    /// error carrying the text.
    fn tools(&self) -> Result<Vec<Value>, String>;
    /// One `tools/call`, answered as an MCP call result (`content`,
    /// `structuredContent`, `isError`, `_meta`); a refusal is content the
    /// agent must read, never a protocol error.
    fn call(&self, caller: &Caller, name: &str, arguments: Value) -> Value;
    /// EXP-1507: the `tools/list` of ONE run (a provider whose list depends
    /// on the caller's grant, the [`crate::hub`]); the default is
    /// [`Self::tools`].
    fn tools_for(&self, _caller: &Caller) -> Result<Vec<Value>, String> {
        self.tools()
    }
    /// EXP-1507: [`Self::call`], or a protocol-level refusal (MCP's
    /// unknown-tool error for a name the run may not see); the default
    /// always calls.
    fn try_call(&self, caller: &Caller, name: &str, arguments: Value) -> Result<Value, Refusal> {
        Ok(self.call(caller, name, arguments))
    }
    /// #EDE-126: what ONE run reads at `initialize`; `None` (the default)
    /// = the server's own text ([`ServerInfo::instructions`]).
    fn instructions_for(&self, _caller: &Caller) -> Option<String> {
        None
    }
    /// The run's grant ended ([`Server::revoke`]).
    fn ended(&self, _session_id: &SessionId) {}
}

/// A call a provider refuses as a JSON-RPC error rather than as content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not a tool of this run: `-32602`, the text never hinting it exists.
    UnknownTool,
}

/// MCP's unknown-tool error code (JSON-RPC invalid params).
pub const UNKNOWN_TOOL_CODE: i32 = -32602;

/// A request to a [`RawRoute`].
#[derive(Clone, Debug)]
pub struct RawRequest {
    pub method: String,
    /// The path and query (`/gateway/api/mcp`).
    pub path: String,
    pub headers: Vec<(String, String)>,
    /// `None` when the body could not be read whole (over the cap).
    pub body: Option<Vec<u8>>,
}

impl RawRequest {
    /// A header's value, its name matched case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    /// The `Authorization: Bearer` token, verbatim: a raw route's tokens
    /// are its own (codemode's gateway mints `gw…`), not eCore [`Token`]s.
    pub fn bearer(&self) -> Option<&str> {
        self.header("authorization").and_then(|value| value.strip_prefix("Bearer "))
    }
}

/// A [`RawRoute`]'s answer.
#[derive(Clone, Debug)]
pub struct RawResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl RawResponse {
    pub fn empty(status: u16) -> Self {
        RawResponse { status, headers: Vec::new(), body: Vec::new() }
    }
}

/// Something on the listener that is not this server's MCP endpoint,
/// called on the blocking pool for every request under its prefix.
pub trait RawRoute: Send + Sync + 'static {
    fn handle(&self, request: RawRequest) -> RawResponse;
}

/// One run's grant.
#[derive(Clone)]
struct Run {
    caller: Caller,
    /// #EXP-2805: reached only on the local endpoint ([`Server::grant_local`]).
    local: bool,
    /// #EXP-2805 (Linux): a local run's own path segment on loopback
    /// ([`crate::local::run_path`]).
    run_path: Option<String>,
}

/// Token → run.
#[derive(Default)]
struct Grants {
    runs: Mutex<HashMap<Token, Run>>,
    /// The tokens [`Server::revoke`] ended, oldest first: their run's next
    /// call is told so instead of a bare 401.
    ended: Mutex<VecDeque<Token>>,
    /// #EXP-2805: the same for the local endpoint, which knows a run by its
    /// session, not a token.
    ended_sessions: Mutex<VecDeque<SessionId>>,
    /// #EXP-2805: a local grant was ever made here (only then is a
    /// connection's holder looked up).
    any_local: std::sync::atomic::AtomicBool,
}

impl Grants {
    /// The run a token admits over loopback HTTP: never a local grant.
    fn get(&self, token: &Token) -> Option<Caller> {
        self.runs.lock().unwrap().get(token).filter(|run| !run.local).map(|run| run.caller.clone())
    }

    /// The run a token admits from the host process itself, local or not.
    fn get_any(&self, token: &Token) -> Option<Caller> {
        self.runs.lock().unwrap().get(token).map(|run| run.caller.clone())
    }

    /// #EXP-2805: the LOCAL grant `session_id` holds, for a peer the host
    /// named by who it is.
    fn of_session(&self, session_id: &SessionId) -> Option<Caller> {
        self.runs
            .lock()
            .unwrap()
            .values()
            .find(|run| run.local && run.caller.session_id == *session_id)
            .map(|run| run.caller.clone())
    }

    /// #EXP-2805 (Linux): [`Self::of_session`] when the request came to that
    /// grant's own path segment.
    #[cfg(target_os = "linux")]
    fn of_session_at(&self, session_id: &SessionId, run_path: &str) -> Option<Caller> {
        self.runs
            .lock()
            .unwrap()
            .values()
            .find(|run| run.local && run.caller.session_id == *session_id && run.run_path.as_deref() == Some(run_path))
            .map(|run| run.caller.clone())
    }

    /// Whether `session_id` holds a grant.
    fn admits(&self, session_id: &SessionId) -> bool {
        self.runs.lock().unwrap().values().any(|run| run.caller.session_id == *session_id)
    }

    fn insert(&self, session_id: &SessionId, label: &str, local: bool) -> Token {
        let token = new_token();
        if local {
            self.any_local.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let mut runs = self.runs.lock().unwrap();
        runs.retain(|_, run| run.caller.session_id != *session_id);
        let run_path = local.then(|| crate::local::run_path(token.as_str()));
        runs.insert(token.clone(), Run { caller: Caller { session_id: session_id.clone(), label: label.to_string() }, local, run_path });
        self.ended_sessions.lock().unwrap().retain(|ended| ended != session_id);
        token
    }

    /// Take the runs `ends` names out; their tokens are remembered as ended.
    fn end(&self, ends: impl Fn(&Caller) -> bool) -> Vec<Caller> {
        let mut gone = Vec::new();
        self.runs.lock().unwrap().retain(|token, run| {
            let ended = ends(&run.caller);
            if ended {
                gone.push((token.clone(), run.caller.clone()));
            }
            !ended
        });
        let mut ended = self.ended.lock().unwrap();
        let mut ended_sessions = self.ended_sessions.lock().unwrap();
        let mut runs = Vec::new();
        for (token, run) in gone {
            ended.push_back(token);
            ended_sessions.push_back(run.session_id.clone());
            runs.push(run);
        }
        while ended.len() > ENDED_KEPT {
            ended.pop_front();
        }
        while ended_sessions.len() > ENDED_KEPT {
            ended_sessions.pop_front();
        }
        runs
    }

    /// Whether `session_id` held a grant until it was revoked.
    fn session_ended(&self, session_id: &SessionId) -> bool {
        self.ended_sessions.lock().unwrap().contains(session_id)
    }

    /// Whether `token` was a run's until it was revoked.
    fn ended(&self, token: &Token) -> bool {
        self.ended.lock().unwrap().contains(token)
    }
}

/// A fresh bearer token: 64 hex characters of two v4 UUIDs (eCore does no
/// randomness, so the minting stays here).
pub fn new_token() -> Token {
    Token::new(format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()))
        .expect("two simple v4 UUIDs are 64 lowercase hex")
}

/// A running loopback server. It lives for the process (hosts keep it in a
/// `OnceLock`); dropping it stops nothing.
pub struct Server {
    url: String,
    base: String,
    grants: Arc<Grants>,
    provider: Arc<dyn ToolProvider>,
    /// #EXP-2805: what the local endpoint serves, and that endpoint's
    /// `unix:` URL once [`Self::local_url`] started it.
    state: Arc<Listener>,
    local: std::sync::OnceLock<Result<String, String>>,
}

impl Server {
    /// Bind `127.0.0.1:0` and serve `provider`.
    pub fn serve(info: ServerInfo, provider: Arc<dyn ToolProvider>) -> Result<Server, String> {
        Self::serve_with(info, provider, Vec::new())
    }

    /// [`Self::serve`] plus raw routes, each owning every path under its
    /// prefix (`/gateway`).
    pub fn serve_with(
        info: ServerInfo,
        provider: Arc<dyn ToolProvider>,
        routes: Vec<(String, Arc<dyn RawRoute>)>,
    ) -> Result<Server, String> {
        Self::serve_at(info, provider, routes, "/mcp")
    }

    /// [`Self::serve_with`] with the MCP endpoint at `path` (`/api/mcp`
    /// for a stand-in of the instance's own endpoint).
    pub fn serve_at(
        info: ServerInfo,
        provider: Arc<dyn ToolProvider>,
        routes: Vec<(String, Arc<dyn RawRoute>)>,
        path: &str,
    ) -> Result<Server, String> {
        let name = info.name.clone();
        let listener = runtime()
            .block_on(async { tokio::net::TcpListener::bind("127.0.0.1:0").await })
            .map_err(|err| format!("Could not start the {name} server: {err}"))?;
        let port = listener.local_addr().map_err(|err| format!("The {name} server has no address: {err}"))?.port();
        let listener = Arc::new(listener);
        let grants = Arc::new(Grants::default());
        let handler = Handler { info: Arc::new(info), provider: provider.clone(), grants: grants.clone() };
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None);
        let service = Arc::new(StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(NeverSessionManager::default()),
            config,
        ));
        let state = Arc::new(Listener { grants: grants.clone(), service, routes, path: path.to_string(), name: name.clone(), port });
        let served = state.clone();
        runtime().spawn(accept_loop(
            name,
            move || {
                let listener = listener.clone();
                async move { listener.accept().await }
            },
            move |(stream, peer): (tokio::net::TcpStream, std::net::SocketAddr)| {
                let state = served.clone();
                tokio::spawn(async move {
                    // #EXP-2805: who holds the client end, asked when a
                    // request needs it (a local grant's run).
                    #[cfg(target_os = "linux")]
                    let connection = Arc::new(crate::local::owner::Connection::new(
                        peer,
                        stream.local_addr().unwrap_or(peer),
                    ));
                    #[cfg(not(target_os = "linux"))]
                    let _ = peer;
                    let io = hyper_util::rt::TokioIo::new(stream);
                    let service = hyper::service::service_fn(move |request| {
                        let state = state.clone();
                        #[cfg(target_os = "linux")]
                        let connection = connection.clone();
                        async move {
                            #[cfg(target_os = "linux")]
                            let response = state.route(request, &connection).await;
                            #[cfg(not(target_os = "linux"))]
                            let response = state.route(request).await;
                            Ok::<_, Infallible>(response)
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(io, service).await;
                });
            },
        ));
        Ok(Server {
            url: format!("http://127.0.0.1:{port}{path}"),
            base: format!("http://127.0.0.1:{port}"),
            grants,
            provider,
            state,
            local: std::sync::OnceLock::new(),
        })
    }

    /// `http://127.0.0.1:<port>/mcp`.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// `http://127.0.0.1:<port>`, for a raw route's URL.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// A fresh token for `session_id`; an earlier one of the same run dies.
    pub fn grant(&self, session_id: &SessionId, label: &str) -> Token {
        self.grants.insert(session_id, label, false)
    }

    /// #EXP-2805: [`Self::grant`] for the LOCAL endpoint only
    /// ([`crate::local`]): the run's own process tree reaches it by who it
    /// is, the host process with this token; the loopback listener refuses
    /// the token. Hand the run [`Self::local_url`], never the token.
    pub fn grant_local(&self, session_id: &SessionId, label: &str) -> Token {
        self.grants.insert(session_id, label, true)
    }

    /// #EXP-2805: `unix:<socket>`, the local endpoint, started on the first
    /// call (an `Err` is remembered: no private socket directory, or a
    /// platform without one, [`crate::local::supported`]).
    pub fn local_url(&self) -> Result<String, String> {
        self.local.get_or_init(|| self.serve_local()).clone()
    }

    #[cfg(unix)]
    fn serve_local(&self) -> Result<String, String> {
        let name = self.state.name.clone();
        let (listener, path) = crate::local::bind(&name).map_err(|err| format!("Could not start the {name} server's local endpoint: {err}"))?;
        let listener = Arc::new(listener);
        let state = self.state.clone();
        runtime().spawn(accept_loop(
            format!("{name} (local)"),
            move || {
                let listener = listener.clone();
                async move { listener.accept().await.map(|(stream, _)| stream) }
            },
            move |stream: tokio::net::UnixStream| {
                let state = state.clone();
                tokio::spawn(async move {
                    // Who connected, taken now; a peer of another user, or
                    // one the kernel cannot name, is served nothing.
                    let Some(peer) = crate::local::Peer::of(&stream).map(Arc::new) else { return };
                    let io = hyper_util::rt::TokioIo::new(stream);
                    let service = hyper::service::service_fn(move |request| {
                        let state = state.clone();
                        let peer = peer.clone();
                        async move { Ok::<_, Infallible>(state.route_local(request, &peer).await) }
                    });
                    // ONE request per connection: a peer is who it was at
                    // accept, so a kept connection (its connector gone, the
                    // pid perhaps another process's) is not served again.
                    let _ = hyper::server::conn::http1::Builder::new()
                        .keep_alive(false)
                        .serve_connection(io, service)
                        .await;
                });
            },
        ));
        crate::local::remember_loopback(&path, &self.url);
        log::info!("[emcp] {name}: local endpoint at {}", path.display());
        Ok(format!("{}{}", crate::local::URL_PREFIX, path.display()))
    }

    #[cfg(not(unix))]
    fn serve_local(&self) -> Result<String, String> {
        Err("No local endpoints on this platform.".to_string())
    }

    /// The run's token dies and the provider hears it ended.
    pub fn revoke(&self, session_id: &SessionId) {
        self.grants.end(|run| run.session_id == *session_id);
        self.provider.ended(session_id);
    }

    /// Every run ends (the host is shutting down).
    pub fn revoke_all(&self) {
        for run in self.grants.end(|_| true) {
            self.provider.ended(&run.session_id);
        }
    }

    /// The run a token admits.
    pub fn admitted(&self, token: &Token) -> Option<Caller> {
        self.grants.get_any(token)
    }
}

/// The listener's loop: every accepted connection goes to `serve`. A failed
/// accept (the process is out of file descriptors: the connection stays
/// pending, so the next accept fails at once) waits [`ACCEPT_RETRY`] and is
/// logged once per run of failures.
async fn accept_loop<S, F>(name: String, mut accept: impl FnMut() -> F, mut serve: impl FnMut(S))
where
    F: std::future::Future<Output = std::io::Result<S>>,
{
    let mut failing = false;
    loop {
        match accept().await {
            Ok(stream) => {
                failing = false;
                serve(stream);
            }
            Err(err) => {
                if !std::mem::replace(&mut failing, true) {
                    log::warn!("[emcp] {name}: accept failed, trying again every {ACCEPT_RETRY:?}: {err}");
                }
                tokio::time::sleep(ACCEPT_RETRY).await;
            }
        }
    }
}

type Body = BoxBody<Bytes, Infallible>;

fn status(code: u16) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::new()).boxed());
    *response.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    response
}

struct Listener {
    grants: Arc<Grants>,
    service: Arc<StreamableHttpService<Handler, NeverSessionManager>>,
    routes: Vec<(String, Arc<dyn RawRoute>)>,
    path: String,
    /// The server's name, for what a revoked run reads.
    name: String,
    /// The loopback port, the only `Host` a local grant's request may name.
    port: u16,
}

impl Listener {
    async fn route(
        &self,
        request: Request<Incoming>,
        #[cfg(target_os = "linux")] connection: &crate::local::owner::Connection,
    ) -> Response<Body> {
        let path = request.uri().path().to_string();
        if let Some((_, route)) = self.routes.iter().find(|(prefix, _)| path.starts_with(prefix.as_str())) {
            return raw(route.clone(), request).await;
        }
        // #EXP-2805 (Linux): a local grant's run calls its own path segment.
        #[cfg(target_os = "linux")]
        if let Some(run_path) = path.strip_prefix(self.path.as_str()).and_then(|rest| rest.strip_prefix('/')) {
            let run_path = run_path.to_string();
            return self.route_holder(request, &run_path, connection).await;
        }
        if path != self.path {
            return status(404);
        }
        let token = request
            .headers()
            .get(http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(Token::from_header);
        let Some(caller) = token.as_ref().and_then(|token| self.grants.get(token)) else {
            return match token.is_some_and(|token| self.grants.ended(&token)) {
                true => ended(&self.name, request).await,
                false => status(401),
            };
        };
        self.serve_as(caller, request).await
    }

    /// #EXP-2805 (Linux): a request to a local grant's own path on loopback.
    /// It is the session whose run's process HOLDS this connection, and
    /// only a request no web page can make: a browser the run started holds
    /// its connections too (W1), so the `Host` must be this server's own
    /// address, no `Origin` (nor a cross-site `Sec-Fetch-Site`) may come
    /// with it, a POST must say `application/json` exactly, and no CORS
    /// preflight is answered. No header grants anything.
    #[cfg(target_os = "linux")]
    async fn route_holder(
        &self,
        request: Request<Incoming>,
        run_path: &str,
        connection: &crate::local::owner::Connection,
    ) -> Response<Body> {
        if !self.grants.any_local.load(std::sync::atomic::Ordering::Relaxed) {
            return status(404);
        }
        if !not_from_a_page(&request, self.port) {
            return status(403);
        }
        let Some(session) = connection.session().await else {
            return status(401);
        };
        match self.grants.of_session_at(&session, run_path) {
            Some(caller) => without_cors(self.serve_as(caller, request).await),
            None if self.grants.session_ended(&session) => ended(&self.name, request).await,
            None => status(401),
        }
    }

    async fn serve_as(&self, caller: Caller, request: Request<Incoming>) -> Response<Body> {
        let (mut parts, body) = request.into_parts();
        // rmcp hands the request's parts to the handler: the caller rides in
        // their extensions.
        parts.extensions.insert(caller);
        self.service.handle(Request::from_parts(parts, body)).await
    }

    /// #EXP-2805: a request on the local endpoint. The host process itself
    /// is the grant its bearer names; any other peer is the session the
    /// host's resolver says it belongs to (an `Authorization` header is
    /// not read), and that session's grant. Raw routes are not served here.
    #[cfg(unix)]
    async fn route_local(&self, request: Request<Incoming>, peer: &crate::local::Peer) -> Response<Body> {
        if peer.is_self() {
            let token = request
                .headers()
                .get(http::header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .and_then(Token::from_header);
            return match token.as_ref().and_then(|token| self.grants.get_any(token)) {
                Some(caller) => self.serve_as(caller, request).await,
                None if token.is_some_and(|token| self.grants.ended(&token)) => ended(&self.name, request).await,
                None => status(401),
            };
        }
        if !crate::local::PEERS_ON_SOCKET {
            return status(401);
        }
        let Some(session) = peer.session().await else {
            return status(401);
        };
        match self.grants.of_session(&session) {
            Some(caller) => self.serve_as(caller, request).await,
            None if self.grants.session_ended(&session) => ended(&self.name, request).await,
            None => status(401),
        }
    }
}

/// #EXP-2805 (W1): a request a web page cannot have made. Only MCP's own
/// methods (OPTIONS, a CORS preflight, is refused), `Host` exactly this
/// server's `127.0.0.1:<port>` or `localhost:<port>` (DNS rebinding names
/// another host), no `Origin`, `Sec-Fetch-Site` absent or `none`, and a
/// POST's `Content-Type` exactly `application/json` (a page's simple POST
/// cannot send it without a preflight).
#[cfg(target_os = "linux")]
fn not_from_a_page<B>(request: &Request<B>, port: u16) -> bool {
    let headers = request.headers();
    let text = |name: http::header::HeaderName| -> Option<Option<&str>> {
        headers.get(&name).map(|value| value.to_str().ok().map(str::trim))
    };
    let method = request.method();
    if method != http::Method::POST && method != http::Method::GET && method != http::Method::DELETE {
        return false;
    }
    let own = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let host_ok = headers.get_all(http::header::HOST).iter().count() == 1
        && matches!(text(http::header::HOST), Some(Some(host)) if own.iter().any(|own| own.eq_ignore_ascii_case(host)));
    let no_origin = headers.get(http::header::ORIGIN).is_none();
    let fetch_site_ok = match text(http::header::HeaderName::from_static("sec-fetch-site")) {
        None => true,
        Some(site) => site == Some("none"),
    };
    let content_ok = method != http::Method::POST
        || (headers.get_all(http::header::CONTENT_TYPE).iter().count() == 1
            && matches!(text(http::header::CONTENT_TYPE), Some(Some(kind)) if kind.eq_ignore_ascii_case("application/json")));
    host_ok && no_origin && fetch_site_ok && content_ok
}

/// No `Access-Control-*` header ever leaves a local grant's answer.
#[cfg(target_os = "linux")]
fn without_cors(mut response: Response<Body>) -> Response<Body> {
    let cors: Vec<http::header::HeaderName> =
        response.headers().keys().filter(|name| name.as_str().starts_with("access-control-")).cloned().collect();
    for name in cors {
        response.headers_mut().remove(name);
    }
    response
}

/// #EXP-1918: the answer to a run whose grant was revoked (its switch went
/// off, or the session ended). An MCP client reads a bare 401 as "sign in"
/// and the model never learns why its tools stopped: a `tools/call` gets a
/// result the agent reads; anything else stays a 401, the reason its body.
async fn ended(name: &str, request: Request<Incoming>) -> Response<Body> {
    let text = format!(
        "The {name} server ended this session's access: it was switched off on this device, or the session ended. Its tools stay unavailable; do not retry."
    );
    let body = Limited::new(request.into_body(), RAW_BODY_MAX_BYTES).collect().await.ok().map(|collected| collected.to_bytes());
    let message: Option<Value> = body.and_then(|body| serde_json::from_slice(&body).ok());
    let Some((id, message)) = message
        .filter(|message| message.get("method").and_then(Value::as_str) == Some("tools/call"))
        .and_then(|message| Some((message.get("id").cloned()?, message)))
    else {
        let mut response = Response::new(Full::new(Bytes::from(text)).boxed());
        *response.status_mut() = StatusCode::UNAUTHORIZED;
        return response;
    };
    let mut result = serde_json::to_value(error_result(text)).unwrap_or_default();
    // rmcp's handler does this for every other answer: the field exists
    // from 2026-07-28 on, an older peer reads the old shape.
    let version = message.pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion").and_then(Value::as_str);
    if version.is_some_and(|version| version >= ProtocolVersion::V_2026_07_28.as_str()) {
        result["resultType"] = json!(ResultType::COMPLETE);
    }
    let answer = json!({ "jsonrpc": "2.0", "id": id, "result": result });
    let mut response = Response::new(Full::new(Bytes::from(answer.to_string())).boxed());
    response.headers_mut().insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("application/json"));
    response
}

async fn raw(route: Arc<dyn RawRoute>, request: Request<Incoming>) -> Response<Body> {
    let (parts, body) = request.into_parts();
    let body = Limited::new(body, RAW_BODY_MAX_BYTES).collect().await.ok().map(|collected| collected.to_bytes().to_vec());
    let request = RawRequest {
        method: parts.method.as_str().to_string(),
        path: parts.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default(),
        headers: parts
            .headers
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().to_string(), value.to_str().ok()?.to_string())))
            .collect(),
        body,
    };
    let Ok(answer) = tokio::task::spawn_blocking(move || route.handle(request)).await else {
        return status(500);
    };
    let mut response = Response::new(Full::new(Bytes::from(answer.body)).boxed());
    *response.status_mut() = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in answer.headers {
        if let (Ok(name), Ok(value)) =
            (http::HeaderName::from_bytes(name.as_bytes()), http::HeaderValue::from_str(&value))
        {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

/// The rmcp handler: a thin adapter onto the provider.
#[derive(Clone)]
struct Handler {
    info: Arc<ServerInfo>,
    provider: Arc<dyn ToolProvider>,
    grants: Arc<Grants>,
}

/// A tool object as rmcp's type; a missing `inputSchema` is an empty object
/// schema (MCP requires one).
pub(crate) fn tool_from_value(mut tool: Value) -> Option<Tool> {
    if let Some(object) = tool.as_object_mut() {
        object.entry("inputSchema").or_insert_with(|| json!({ "type": "object" }));
    }
    serde_json::from_value(tool).ok()
}

/// A refusal at the JSON-RPC level (the caller is not admitted, so no tool
/// result reaches it): the server error code, the failure's message.
fn refusal(failure: Failure) -> ErrorData {
    debug_assert!(failure.is_refusal());
    ErrorData::new(rmcp::model::ErrorCode(-32000), failure.message, None)
}

pub(crate) fn error_result(text: String) -> CallToolResult {
    serde_json::from_value(json!({ "content": [{ "type": "text", "text": text }], "isError": true }))
        .expect("a text error result")
}

/// The run a request belongs to (the listener put it in the parts).
fn caller_of(context: &RequestContext<RoleServer>) -> Result<Caller, ErrorData> {
    context
        .extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<Caller>())
        .cloned()
        .ok_or_else(|| refusal(Failure::new(ErrorCode::Unauthorized, "This session's grant ended.")))
}

impl ServerHandler for Handler {
    fn get_info(&self) -> ServerConfig {
        let mut info = json!({
            "protocolVersion": rmcp::model::ProtocolVersion::LATEST,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": self.info.name, "version": self.info.version },
        });
        if let Some(instructions) = &self.info.instructions {
            info["instructions"] = json!(instructions);
        }
        serde_json::from_value(info).expect("a server info")
    }

    /// rmcp's own `initialize`, with the run's text in place of the
    /// server's when its provider has one ([`ToolProvider::instructions_for`]).
    async fn initialize(&self, request: InitializeRequestParams, context: RequestContext<RoleServer>) -> Result<InitializeResult, ErrorData> {
        context.peer.set_peer_info(request.clone());
        let mut result = self.negotiate_initialize(&request)?;
        if let Some(own) = caller_of(&context).ok().and_then(|caller| self.provider.instructions_for(&caller)) {
            result.instructions = Some(own);
        }
        Ok(result)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let provider = self.provider.clone();
        let caller = caller_of(&context)?;
        let tools = tokio::task::spawn_blocking(move || provider.tools_for(&caller))
            .await
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))?
            .map_err(|text| ErrorData::internal_error(text, None))?;
        // `resultType: "complete"`, which a peer on MCP 2026-07-28 must read
        // (Claude Code drops a server whose list lacks it); rmcp's handler
        // strips it for an older peer.
        Ok(ListToolsResult::with_all_items(tools.into_iter().filter_map(tool_from_value).collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let caller = caller_of(&context)?;
        let provider = self.provider.clone();
        let name = request.name.to_string();
        let arguments = request.arguments.map(Value::Object).unwrap_or_else(|| json!({}));
        let called = name.clone();
        let session_id = caller.session_id.clone();
        let result = tokio::task::spawn_blocking(move || provider.try_call(&caller, &called, arguments))
            .await
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))?
            .map_err(|Refusal::UnknownTool| {
                ErrorData::new(rmcp::model::ErrorCode(UNKNOWN_TOOL_CODE), format!("Unknown tool: {name}"), None)
            })?;
        // #EXP-1894: the run ended while its call ran: what the call saw
        // or did is not its to read any more.
        if !self.grants.admits(&session_id) {
            return Err(refusal(Failure::new(ErrorCode::Unauthorized, "This session's grant ended.")));
        }
        let mut result = serde_json::from_value::<CallToolResult>(result)
            .unwrap_or_else(|err| error_result(format!("The tool answered a malformed result: {err}")));
        // As `list_tools`: a provider's result says no `resultType`.
        result.result_type.get_or_insert(ResultType::COMPLETE);
        Ok(CallToolResponse::Complete(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A failing accept (the process is out of file descriptors) is tried
    /// again after a pause, never in a busy loop.
    #[test]
    fn a_failing_accept_waits_before_the_next_one() {
        let tries = Arc::new(Mutex::new(Vec::<Instant>::new()));
        let seen = tries.clone();
        let accept = move || {
            let seen = seen.clone();
            async move {
                let nth = {
                    let mut seen = seen.lock().unwrap();
                    seen.push(Instant::now());
                    seen.len()
                };
                if nth > 3 {
                    std::future::pending::<()>().await;
                }
                Err::<(), _>(std::io::Error::from_raw_os_error(24))
            }
        };
        let task = runtime().spawn(accept_loop("test".to_string(), accept, |_| {}));
        let deadline = Instant::now() + Duration::from_secs(10);
        while tries.lock().unwrap().len() < 4 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        task.abort();
        let tries = tries.lock().unwrap().clone();
        assert_eq!(tries.len(), 4);
        for pair in tries.windows(2) {
            assert!(pair[1] - pair[0] >= Duration::from_millis(50), "accept was tried again after {:?}", pair[1] - pair[0]);
        }
    }
}
