//! The generic first-party ports every host can register (ports.json
//! `builtins` lists their specs; `filesPathCases`, `netOriginCases` lock
//! their scope checks). Anything domain-specific (invoice codecs, PDF,
//! archive, mail, transport) is NOT here: its app registers it through the
//! host port SDK ([`crate::ports::port::Port`]).
//!
//! - [`FilesPort`] `files`: read, list and write inside ONE folder the
//!   person picked for that install (`{"scope": "picked-folder"}`).
//! - [`NetPort`] `net`: https only, to the declared origins
//!   (`{"origins": ["https://api.example.com", "https://{shop}.myshopify.com"]}`;
//!   a `{name}` stands for one DNS label; an optional `auth` names the
//!   app's Vault secret sent as a bearer token), over the host's [`HttpTransport`].
//! - [`WebhookPort`] `webhook`: an inbound path (`{"path": "shopify/orders-paid", "hmac": "<secret name>"}`)
//!   that only fires a trigger (`on hook`); it has no ops.
//! - [`KvPort`] `kv`: small app state in the Vault; `set`/`delete` are
//!   `reserve` ops, staged until the action commits.
//! - [`VaultPort`] `vault`: reads the declared secrets the person stored for the app.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::contract::PORTS;
use crate::ports::port::{Port, PortContext, PortError, PortErrorCode, PortSpec};
use crate::providers::Vault;

/// A builtin's spec from ports.json `builtins`.
fn builtin_spec(kind: &str) -> PortSpec {
    let spec = PORTS["builtins"].as_array().and_then(|b| b.iter().find(|s| s["kind"] == kind)).unwrap_or_else(|| panic!("ports.json builtins.{kind}"));
    serde_json::from_value(spec.clone()).expect("a builtin spec parses")
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, PortError> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| PortError::invalid(format!("{key} is required")))
}

/// Is `path` a relative path that stays inside its folder? (No root, no
/// `..`, no `.`, no empty or hidden-control parts, `/` separators only.)
pub fn relative_path_ok(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.contains('\0')
        && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        && Path::new(path).components().all(|c| matches!(c, Component::Normal(_)))
}

/// `files`: one picked folder per (app, binding).
#[derive(Default)]
pub struct FilesPort {
    folders: Mutex<BTreeMap<(String, String), PathBuf>>,
}

impl FilesPort {
    pub fn new() -> Self {
        Self::default()
    }

    /// The person picked `folder` for the app's binding (the host's folder picker, a gesture).
    pub fn set_folder(&self, app: &str, binding: &str, folder: PathBuf) {
        self.folders.lock().unwrap().insert((app.into(), binding.into()), folder);
    }

    fn folder(&self, cx: &PortContext) -> Result<PathBuf, PortError> {
        // No folder yet = the effect waits until the person picks one.
        self.folders.lock().unwrap().get(&(cx.app.to_string(), cx.binding.to_string())).cloned().ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "noFolder"))
    }
}

impl Port for FilesPort {
    fn spec(&self) -> PortSpec {
        builtin_spec("files")
    }
    fn check_scope(&self, scope: &Value) -> Result<(), PortError> {
        // The folder is the person's pick at install, never the package's.
        match scope.get("scope") {
            None => Ok(()),
            Some(v) if v == "picked-folder" => Ok(()),
            Some(_) => Err(PortError::invalid("files needs scope picked-folder")),
        }
    }
    fn admits(&self, _scope: &Value, op: &str, args: &Value) -> Result<(), PortError> {
        let path = args.get("path").and_then(Value::as_str).unwrap_or("");
        if op == "list" && path.is_empty() {
            return Ok(());
        }
        if relative_path_ok(path) {
            Ok(())
        } else {
            Err(PortError::denied("pathOutsideFolder"))
        }
    }
    fn describe(&self, _scope: &Value) -> String {
        PORTS["copy"]["pickedFolder"].as_str().unwrap_or_default().to_string()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        self.admits(cx.scope, op, args)?;
        let folder = self.folder(cx)?;
        let io = |e: std::io::Error| PortError::new(if e.kind() == std::io::ErrorKind::NotFound { PortErrorCode::Failed } else { PortErrorCode::Transient }, e.to_string());
        match op {
            "list" => {
                let dir = match args.get("path").and_then(Value::as_str) {
                    Some(p) if !p.is_empty() => folder.join(p),
                    _ => folder,
                };
                let mut items = Vec::new();
                for entry in std::fs::read_dir(&dir).map_err(io)? {
                    let entry = entry.map_err(io)?;
                    let meta = entry.metadata().map_err(io)?;
                    items.push(json!({"name": entry.file_name().to_string_lossy(), "size": meta.len(), "dir": meta.is_dir()}));
                }
                items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
                Ok(Value::Array(items))
            }
            "read" => {
                let path = arg(args, "path")?;
                let bytes = std::fs::read(folder.join(path)).map_err(io)?;
                let name = path.rsplit('/').next().unwrap_or(path);
                match cx.blobs {
                    Some(blobs) => {
                        let mime = "application/octet-stream";
                        // A File value (express-actions.json): `hash` = BLAKE3 of the bytes, the content-addressed store's id.
                        let id = blobs.put_content(cx.app, name, mime, &bytes).map_err(|f| PortError::new(PortErrorCode::Unavailable, f.message))?;
                        Ok(json!({"hash": id, "name": name, "mime": mime, "size": bytes.len()}))
                    }
                    None => Err(PortError::new(PortErrorCode::Unavailable, "no blob store")),
                }
            }
            "write" => {
                let path = arg(args, "path")?;
                // `file` = a File value; its `hash` (BLAKE3, optionally `blake3:`-prefixed) is the content-addressed store's id.
                let hash = args.get("file").and_then(|f| f.get("hash")).and_then(Value::as_str).ok_or_else(|| PortError::invalid("file is required"))?;
                let id = hash.strip_prefix("blake3:").unwrap_or(hash);
                let blobs = cx.blobs.ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "no blob store"))?;
                let bytes = blobs.get(cx.app, id).map_err(|f| PortError::transient(f.message))?.ok_or_else(|| PortError::failed("file not found"))?;
                let target = folder.join(path);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(io)?;
                }
                // Atomic: the same key run twice leaves the same file.
                let tmp = target.with_extension("exp-partial");
                std::fs::write(&tmp, &bytes).map_err(io)?;
                std::fs::rename(&tmp, &target).map_err(io)?;
                Ok(Value::Null)
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}

/// One https response.
#[derive(Clone, Debug, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// The host's https client (the Engine has none of its own).
pub trait HttpTransport: Send + Sync {
    fn request(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<HttpResponse, PortError>;
}

fn label_ok(label: &str) -> bool {
    !label.is_empty() && label.len() <= 63 && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') && !label.starts_with('-') && !label.ends_with('-')
}

/// Does `origin` (`https://host[:port]`) match a declared pattern? A
/// `{name}` part matches exactly one DNS label.
pub fn origin_matches(pattern: &str, origin: &str) -> bool {
    let (Some(p), Some(o)) = (pattern.strip_prefix("https://"), origin.strip_prefix("https://")) else { return false };
    let (pp, op): (Vec<&str>, Vec<&str>) = (p.split('.').collect(), o.split('.').collect());
    pp.len() == op.len() && pp.iter().zip(&op).all(|(a, b)| if a.starts_with('{') && a.ends_with('}') { label_ok(b) } else { a.eq_ignore_ascii_case(b) })
}

/// Is a declared pattern well-formed? (`https://` + host labels, an
/// optional port; placeholders only as whole labels, never the last two.)
pub fn origin_pattern_ok(pattern: &str) -> bool {
    let Some(rest) = pattern.strip_prefix("https://") else { return false };
    let labels: Vec<&str> = rest.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let n = labels.len();
    labels.iter().enumerate().all(|(i, l)| {
        let l = if i == n - 1 { l.split_once(':').map_or(*l, |(h, port)| if port.parse::<u16>().is_ok() { h } else { "" }) } else { l };
        let placeholder = l.len() > 2 && l.starts_with('{') && l.ends_with('}') && l[1..l.len() - 1].bytes().all(|c| c.is_ascii_lowercase());
        (placeholder && i + 2 < n) || label_ok(l)
    })
}

/// `net`: https to the declared origins.
pub struct NetPort {
    transport: Arc<dyn HttpTransport>,
    /// Where `auth` secrets live (the person stores them, [`secret_key`]).
    vault: Option<Arc<dyn Vault>>,
}

impl NetPort {
    pub fn new(transport: Arc<dyn HttpTransport>) -> Self {
        NetPort { transport, vault: None }
    }

    /// With the Vault the scope's `auth` secret (a bearer token) is read from.
    pub fn with_vault(transport: Arc<dyn HttpTransport>, vault: Arc<dyn Vault>) -> Self {
        NetPort { transport, vault: Some(vault) }
    }
}

fn origins(scope: &Value) -> Vec<String> {
    scope.get("origins").and_then(Value::as_array).map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

impl Port for NetPort {
    fn spec(&self) -> PortSpec {
        builtin_spec("net")
    }
    fn check_scope(&self, scope: &Value) -> Result<(), PortError> {
        let list = origins(scope);
        let all_strings = scope.get("origins").and_then(Value::as_array).is_some_and(|a| a.len() == list.len());
        let auth_ok = scope.get("auth").is_none_or(|a| a.as_str().is_some_and(crate::ports::port::name_valid));
        if !list.is_empty() && all_strings && list.iter().all(|o| origin_pattern_ok(o)) && auth_ok {
            Ok(())
        } else {
            Err(PortError::invalid("net needs https origins"))
        }
    }
    fn admits(&self, scope: &Value, _op: &str, args: &Value) -> Result<(), PortError> {
        let url = args.get("url").and_then(Value::as_str);
        let origin = url_origin(url).filter(|o| o.starts_with("https://"));
        match origin {
            Some(o) if origins(scope).iter().any(|p| origin_matches(p, &o)) => Ok(()),
            _ => Err(PortError::denied("originNotDeclared")),
        }
    }
    fn describe(&self, scope: &Value) -> String {
        origins(scope).join(", ")
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        self.admits(cx.scope, op, args)?;
        let url = arg(args, "url")?;
        let method = match op {
            "https.get" => "GET",
            "https.post" => "POST",
            _ => return Err(PortError::invalid(format!("unknown op {op}"))),
        };
        let mut headers: Vec<(String, String)> = Vec::new();
        if let Some(name) = cx.scope.get("auth").and_then(Value::as_str) {
            let token = self.vault.as_ref().and_then(|v| v.read(&secret_key(cx.app, name))).ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "noSecret"))?;
            headers.push(("authorization".into(), format!("Bearer {token}")));
        }
        if let Some(key) = cx.idempotency_key {
            headers.push(("idempotency-key".into(), key.into()));
        }
        let body = match op {
            "https.post" => {
                let kind = args.get("contentType").and_then(Value::as_str).unwrap_or("application/json");
                headers.push(("content-type".into(), kind.into()));
                Some(args.get("body").and_then(Value::as_str).unwrap_or("").as_bytes().to_vec())
            }
            _ => None,
        };
        let response = self.transport.request(method, url, &headers, body.as_deref())?;
        http_result(&response)
    }
}

/// The `https://host[:port]` origin of a URL (WHATWG), or `None`.
fn url_origin(url: Option<&str>) -> Option<String> {
    let parsed = url::Url::parse(url?).ok()?;
    match parsed.origin() {
        origin @ url::Origin::Tuple(..) => Some(origin.ascii_serialization()),
        url::Origin::Opaque(_) => None,
    }
}

/// A response → the op's result (`2xx`), or its error: `429` and `5xx`
/// transient (retried), any other status failed.
pub fn http_result(response: &HttpResponse) -> Result<Value, PortError> {
    let text = String::from_utf8_lossy(&response.body).to_string();
    match response.status {
        200..=299 => Ok(json!({"status": response.status, "body": text})),
        429 | 500..=599 => Err(PortError::transient(format!("HTTP {}", response.status))),
        s => Err(PortError::failed(format!("HTTP {s}"))),
    }
}

/// `webhook`: an inbound path. Requests reach the app as a trigger, never as a call.
#[derive(Default)]
pub struct WebhookPort;

impl Port for WebhookPort {
    fn spec(&self) -> PortSpec {
        builtin_spec("webhook")
    }
    fn check_scope(&self, scope: &Value) -> Result<(), PortError> {
        let path = scope.get("path").and_then(Value::as_str).unwrap_or("");
        let ok = !path.is_empty() && path.split('/').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'));
        if ok && scope.get("hmac").is_none_or(Value::is_string) {
            Ok(())
        } else {
            Err(PortError::invalid("webhook needs a path"))
        }
    }
    fn describe(&self, scope: &Value) -> String {
        let path = format!("/{}", scope.get("path").and_then(Value::as_str).unwrap_or(""));
        match scope.get("hmac").and_then(Value::as_str) {
            Some(_) => format!("{path}, {}", PORTS["copy"]["signed"].as_str().unwrap_or_default()),
            None => path,
        }
    }
    fn call(&self, _cx: &PortContext, _op: &str, _args: &Value) -> Result<Value, PortError> {
        Err(PortError::invalid("a webhook only triggers"))
    }
}

/// The public path a host routes to an app's webhook binding: `<app>/<path>`.
pub fn webhook_route(app: &str, scope: &Value) -> Option<String> {
    scope.get("path").and_then(Value::as_str).map(|p| format!("{app}/{p}"))
}

/// `kv`: small app state in the Vault, written on commit.
pub struct KvPort {
    vault: Arc<dyn Vault>,
    /// Staged writes per (app, txn): key → value (`None` = delete).
    staged: Mutex<BTreeMap<(String, String), BTreeMap<String, Option<String>>>>,
}

impl KvPort {
    pub fn new(vault: Arc<dyn Vault>) -> Self {
        KvPort { vault, staged: Mutex::new(BTreeMap::new()) }
    }
}

fn kv_key(app: &str, binding: &str, key: &str) -> String {
    format!("kv/{app}/{binding}/{key}")
}

impl Port for KvPort {
    fn spec(&self) -> PortSpec {
        builtin_spec("kv")
    }
    fn admits(&self, _scope: &Value, _op: &str, args: &Value) -> Result<(), PortError> {
        let key = args.get("key").and_then(Value::as_str).unwrap_or("");
        if !key.is_empty() && key.len() <= 128 && !key.contains('/') {
            Ok(())
        } else {
            Err(PortError::invalid("a key is 1–128 characters without /"))
        }
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        self.admits(cx.scope, op, args)?;
        let key = kv_key(cx.app, cx.binding, arg(args, "key")?);
        let txn = || cx.txn.map(|t| (cx.app.to_string(), t.to_string())).ok_or_else(|| PortError::invalid("kv writes need a transaction"));
        match op {
            "get" => {
                if let Some(t) = cx.txn {
                    if let Some(staged) = self.staged.lock().unwrap().get(&(cx.app.to_string(), t.to_string())).and_then(|s| s.get(&key)) {
                        return Ok(staged.clone().map_or(Value::Null, Value::String));
                    }
                }
                Ok(self.vault.read(&key).map_or(Value::Null, Value::String))
            }
            "set" => {
                let value = arg(args, "value")?.to_string();
                self.staged.lock().unwrap().entry(txn()?).or_default().insert(key, Some(value));
                Ok(Value::Null)
            }
            "delete" => {
                self.staged.lock().unwrap().entry(txn()?).or_default().insert(key, None);
                Ok(Value::Null)
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
    fn commit(&self, app: &str, txn: &str) {
        let writes = self.staged.lock().unwrap().remove(&(app.to_string(), txn.to_string())).unwrap_or_default();
        for (key, value) in writes {
            // A failed Vault write loses the value as a crash would; the host's Vault is local.
            let _ = match value {
                Some(v) => self.vault.write(&key, &v),
                None => self.vault.delete(&key),
            };
        }
    }
    fn abort(&self, app: &str, txn: &str) {
        self.staged.lock().unwrap().remove(&(app.to_string(), txn.to_string()));
    }
}

/// `vault`: the declared secrets the person stored for the app (an API
/// token, an IMAP password). The app reads them; only the person writes them.
pub struct VaultPort {
    vault: Arc<dyn Vault>,
}

impl VaultPort {
    pub fn new(vault: Arc<dyn Vault>) -> Self {
        VaultPort { vault }
    }
}

/// The Vault key of an app's secret `name` (the host's settings write it).
pub fn secret_key(app: &str, name: &str) -> String {
    format!("secret/{app}/{name}")
}

fn keys(scope: &Value) -> Vec<String> {
    scope.get("keys").and_then(Value::as_array).map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

impl Port for VaultPort {
    fn spec(&self) -> PortSpec {
        builtin_spec("vault")
    }
    fn check_scope(&self, scope: &Value) -> Result<(), PortError> {
        let list = keys(scope);
        if !list.is_empty() && list.iter().all(|k| crate::ports::port::name_valid(k)) {
            Ok(())
        } else {
            Err(PortError::invalid("vault needs the secret names it reads"))
        }
    }
    fn admits(&self, scope: &Value, _op: &str, args: &Value) -> Result<(), PortError> {
        let name = args.get("name").and_then(Value::as_str).unwrap_or("");
        if keys(scope).iter().any(|k| k == name) {
            Ok(())
        } else {
            Err(PortError::denied("secretNotDeclared"))
        }
    }
    fn describe(&self, scope: &Value) -> String {
        keys(scope).join(", ")
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        self.admits(cx.scope, op, args)?;
        match op {
            "read" => Ok(self.vault.read(&secret_key(cx.app, arg(args, "name")?)).map_or(Value::Null, Value::String)),
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}
