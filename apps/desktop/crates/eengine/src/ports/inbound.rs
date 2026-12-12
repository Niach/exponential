//! #VAPP-325: INBOUND WEBHOOKS on a device. A package's granted `webhook`
//! ports become routes under the install's own unguessable token:
//! `POST /hooks/<token>/<port path>` (ports.json `inboundCases`). The host
//! keeps one token per install, hands [`route`] its installs and the
//! secrets the person stored, and fires the trigger
//! ([`crate::ports::trigger::TriggerRunner::webhook`]) with the delivery.
//!
//! In order: not `POST` = 405 `method`; no `/hooks/<token>/<path>` = 404
//! `unknown`; an unknown token, or a path no GRANTED webhook port of that
//! install declares = 404 `unknown` (a port without a grant has no route);
//! a body over [`MAX_BODY`] = 413 `tooLarge`; a port that declares `hmac`:
//! no secret stored under that name = 401 `noSecret`, no signature header
//! ([`SIGNATURE_HEADERS`], the first present) = 401 `unsigned`, a signature
//! [`verify_hmac`] refuses = 401 `badSignature`; the body is parsed only
//! after it verifies, and anything but a JSON object = 400 `notJson`.
//!
//! [`listener`] (feature `listener`): the loopback HTTP server a desktop
//! host runs; it binds 127.0.0.1 only.

use serde_json::{Map, Value};

use crate::ports::broker::{effective_scope, PortGrants};
use crate::ports::decl::PortDecl;
use crate::ports::trigger::verify_hmac;

/// The largest body a hook accepts (docs/spec/apps.md: webhooks 256 KB).
pub const MAX_BODY: usize = 256 * 1024;

/// Where the signature rides, lowercase, first present wins: Shopify
/// (base64), GitHub (`sha256=<hex>`), then a generic one.
pub const SIGNATURE_HEADERS: &[&str] = &["x-shopify-hmac-sha256", "x-hub-signature-256", "x-signature"];

/// One granted webhook port of an install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub binding: String,
    /// The effective scope's `path` (`shopify/orders-paid`).
    pub path: String,
    /// The secret's name when the port is signed.
    pub hmac: Option<String>,
}

/// The webhook ports `grants` grants, in name order (effective scope).
pub fn hooks_of(decls: &[PortDecl], grants: &PortGrants) -> Vec<Hook> {
    decls
        .iter()
        .filter(|d| d.kind == "webhook")
        .filter_map(|d| {
            let scope = effective_scope(d, grants.get(&d.name)?);
            Some(Hook { binding: d.name.clone(), path: scope.get("path")?.as_str()?.to_string(), hmac: scope.get("hmac").and_then(Value::as_str).map(str::to_string) })
        })
        .collect()
}

/// An install's routes: its token and its granted hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    pub app: String,
    pub token: String,
    pub hooks: Vec<Hook>,
}

/// A request as the listener (or a relay) received it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboundRequest {
    pub method: String,
    /// The request path (a query is ignored).
    pub path: String,
    /// Header names any case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl InboundRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A verified delivery: fire `binding`'s webhook trigger of `app` with `payload`.
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub app: String,
    pub binding: String,
    pub payload: Value,
}

/// Why a request was refused: the HTTP status and a code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub code: &'static str,
}

fn refuse(status: u16, code: &'static str) -> Refusal {
    Refusal { status, code }
}

/// Equal in time independent of where they differ (tokens are capabilities).
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Route one request. `secret(app, name)` = the secret the person stored.
pub fn route(installs: &[Install], req: &InboundRequest, secret: &dyn Fn(&str, &str) -> Option<String>) -> Result<Delivery, Refusal> {
    if !req.method.eq_ignore_ascii_case("POST") {
        return Err(refuse(405, "method"));
    }
    let path = req.path.split(['?', '#']).next().unwrap_or_default();
    let rest = path.strip_prefix("/hooks/").ok_or(refuse(404, "unknown"))?;
    let (token, hook_path) = rest.split_once('/').ok_or(refuse(404, "unknown"))?;
    let hook_path = hook_path.trim_end_matches('/');
    let mut found = None;
    for install in installs {
        if same(&install.token, token) {
            found = Some(install);
        }
    }
    let install = found.filter(|_| !token.is_empty()).ok_or(refuse(404, "unknown"))?;
    let hook = install.hooks.iter().find(|h| h.path == hook_path).ok_or(refuse(404, "unknown"))?;
    if req.body.len() > MAX_BODY {
        return Err(refuse(413, "tooLarge"));
    }
    if let Some(name) = &hook.hmac {
        let secret = secret(&install.app, name).filter(|s| !s.is_empty()).ok_or(refuse(401, "noSecret"))?;
        let signature = SIGNATURE_HEADERS.iter().find_map(|h| req.header(h)).ok_or(refuse(401, "unsigned"))?;
        if !verify_hmac(secret.as_bytes(), &req.body, signature) {
            return Err(refuse(401, "badSignature"));
        }
    }
    let payload = serde_json::from_slice::<Value>(&req.body).ok().filter(Value::is_object).ok_or(refuse(400, "notJson"))?;
    Ok(Delivery { app: install.app.clone(), binding: hook.binding.clone(), payload })
}

/// The response body a host answers: `{"ok": true, "fired": n}` or `{"error": code}`.
pub fn answer(result: &Result<usize, Refusal>) -> (u16, String) {
    let mut o = Map::new();
    match result {
        Ok(fired) => {
            o.insert("ok".into(), Value::Bool(true));
            o.insert("fired".into(), Value::from(*fired));
            (202, Value::Object(o).to_string())
        }
        Err(r) => {
            o.insert("error".into(), Value::String(r.code.into()));
            (r.status, Value::Object(o).to_string())
        }
    }
}

/// The loopback HTTP listener (tiny_http on its own thread).
#[cfg(feature = "listener")]
pub mod listener {
    use std::io::Read;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    use super::{InboundRequest, MAX_BODY};

    /// Answers a request with a status and a JSON body.
    pub type Handler = Arc<dyn Fn(InboundRequest) -> (u16, String) + Send + Sync>;

    /// Serves `POST`s on 127.0.0.1 until dropped.
    pub struct WebhookListener {
        server: Arc<tiny_http::Server>,
        addr: SocketAddr,
        thread: Option<JoinHandle<()>>,
    }

    impl WebhookListener {
        /// Bind 127.0.0.1:`port` (0 = any free port) and serve with `handler`.
        pub fn start(port: u16, handler: Handler) -> std::io::Result<WebhookListener> {
            let server = tiny_http::Server::http((Ipv4Addr::LOCALHOST, port)).map_err(std::io::Error::other)?;
            let addr = server.server_addr().to_ip().ok_or_else(|| std::io::Error::other("not an ip listener"))?;
            let server = Arc::new(server);
            let serving = server.clone();
            let thread = std::thread::Builder::new().name("webhook-listener".into()).spawn(move || {
                for mut request in serving.incoming_requests() {
                    let mut body = Vec::new();
                    let read = request.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut body);
                    let (status, text) = match read {
                        Err(_) => (400, r#"{"error":"badRequest"}"#.to_string()),
                        Ok(_) => handler(InboundRequest {
                            method: request.method().as_str().to_string(),
                            path: request.url().to_string(),
                            headers: request.headers().iter().map(|h| (h.field.as_str().as_str().to_string(), h.value.as_str().to_string())).collect(),
                            body,
                        }),
                    };
                    let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).expect("a static header");
                    let _ = request.respond(tiny_http::Response::from_string(text).with_status_code(status).with_header(header));
                }
            })?;
            Ok(WebhookListener { server, addr, thread: Some(thread) })
        }

        /// The bound address (127.0.0.1 and the port it got).
        pub fn addr(&self) -> SocketAddr {
            self.addr
        }
    }

    impl Drop for WebhookListener {
        fn drop(&mut self) {
            self.server.unblock();
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}
