//! The host ports v1 behind traits, so hosts bind real ones and tests
//! inject fakes: [`Files`] (read-only path slots), [`Net`] (the transport),
//! [`SecretSource`] (the secret broker of #EDE-316 once it is wired),
//! [`Opener`] (the OS's URL handler), [`LogSink`], and [`Ui`] (a GUI
//! wrapper's reads of its one app, implemented by epilot-wrap).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use crate::error::{ErrorKind, HostError};

/// A directory entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// Read-only path slots a person binds to directories. `path` is already
/// checked relative (no `..`, `.`, root, `\` or drive).
pub trait Files: Send + Sync {
    /// Whether the slot is bound.
    fn bound(&self, slot: &str) -> bool;
    fn list(&self, slot: &str, dir: &str) -> Result<Vec<Entry>, HostError>;
    /// At most `max` bytes, else `too_large`.
    fn read(&self, slot: &str, path: &str, max: usize) -> Result<Vec<u8>, HostError>;
}

/// No slot bound.
pub struct NoFiles;

impl Files for NoFiles {
    fn bound(&self, _: &str) -> bool {
        false
    }
    fn list(&self, slot: &str, _: &str) -> Result<Vec<Entry>, HostError> {
        Err(not_bound(slot))
    }
    fn read(&self, slot: &str, _: &str, _: usize) -> Result<Vec<u8>, HostError> {
        Err(not_bound(slot))
    }
}

fn not_bound(slot: &str) -> HostError {
    HostError::new(ErrorKind::NotBound, format!("the slot {slot} is not bound"))
}

fn not_found(path: &str) -> HostError {
    HostError::new(ErrorKind::NotFound, format!("no {path}"))
}

/// Slots bound to directories on disk. A path that resolves (through a
/// link) outside its directory is refused.
#[derive(Default)]
pub struct DirFiles {
    roots: BTreeMap<String, PathBuf>,
}

impl DirFiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind `slot` to `dir`.
    pub fn bind(mut self, slot: &str, dir: impl Into<PathBuf>) -> Self {
        self.roots.insert(slot.into(), dir.into());
        self
    }

    fn resolve(&self, slot: &str, rel: &str) -> Result<PathBuf, HostError> {
        let root = self.roots.get(slot).ok_or_else(|| not_bound(slot))?;
        let root = root.canonicalize().map_err(|_| not_bound(slot))?;
        let joined = if rel.is_empty() { root.clone() } else { root.join(rel) };
        let real = joined.canonicalize().map_err(|_| not_found(rel))?;
        if !real.starts_with(&root) {
            return Err(HostError::denied(format!("{rel} leaves the slot {slot}")));
        }
        Ok(real)
    }
}

impl Files for DirFiles {
    fn bound(&self, slot: &str) -> bool {
        self.roots.contains_key(slot)
    }

    fn list(&self, slot: &str, dir: &str) -> Result<Vec<Entry>, HostError> {
        let path = self.resolve(slot, dir)?;
        let read = std::fs::read_dir(&path).map_err(|_| not_found(dir))?;
        let mut out = Vec::new();
        for e in read.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            out.push(Entry { name: e.file_name().to_string_lossy().into_owned(), dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() } });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn read(&self, slot: &str, path: &str, max: usize) -> Result<Vec<u8>, HostError> {
        let real = self.resolve(slot, path)?;
        let meta = std::fs::metadata(&real).map_err(|_| not_found(path))?;
        if !meta.is_file() {
            return Err(not_found(path));
        }
        if meta.len() > max as u64 {
            return Err(HostError::new(ErrorKind::TooLarge, format!("{path} has {} bytes", meta.len())));
        }
        // The size can change between the look and the read: read at most
        // one byte more than allowed, whatever the metadata said.
        use std::io::Read as _;
        let file = std::fs::File::open(&real).map_err(|_| not_found(path))?;
        let mut bytes = Vec::new();
        file.take(max as u64 + 1).read_to_end(&mut bytes).map_err(|_| not_found(path))?;
        if bytes.len() > max {
            return Err(HostError::new(ErrorKind::TooLarge, format!("{path} has more than {max} bytes")));
        }
        Ok(bytes)
    }
}

/// Slots of in-memory files: `{slot: {relative path: bytes}}` (tests and
/// the conformance runner).
#[derive(Default)]
pub struct MemFiles {
    slots: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
}

impl MemFiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind `slot` (possibly empty).
    pub fn slot(mut self, slot: &str) -> Self {
        self.slots.entry(slot.into()).or_default();
        self
    }

    pub fn file(mut self, slot: &str, path: &str, bytes: impl Into<Vec<u8>>) -> Self {
        self.slots.entry(slot.into()).or_default().insert(path.into(), bytes.into());
        self
    }
}

impl Files for MemFiles {
    fn bound(&self, slot: &str) -> bool {
        self.slots.contains_key(slot)
    }

    fn list(&self, slot: &str, dir: &str) -> Result<Vec<Entry>, HostError> {
        let files = self.slots.get(slot).ok_or_else(|| not_bound(slot))?;
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut out: BTreeMap<String, Entry> = BTreeMap::new();
        for (path, bytes) in files {
            let Some(rest) = path.strip_prefix(&prefix) else { continue };
            match rest.split_once('/') {
                Some((d, _)) => {
                    out.entry(d.into()).or_insert(Entry { name: d.into(), dir: true, size: 0 });
                }
                None => {
                    out.insert(rest.into(), Entry { name: rest.into(), dir: false, size: bytes.len() as u64 });
                }
            }
        }
        if out.is_empty() && !dir.is_empty() {
            return Err(not_found(dir));
        }
        Ok(out.into_values().collect())
    }

    fn read(&self, slot: &str, path: &str, max: usize) -> Result<Vec<u8>, HostError> {
        let bytes = self.slots.get(slot).ok_or_else(|| not_bound(slot))?.get(path).ok_or_else(|| not_found(path))?;
        if bytes.len() > max {
            return Err(HostError::new(ErrorKind::TooLarge, format!("{path} has {} bytes", bytes.len())));
        }
        Ok(bytes.clone())
    }
}

/// Whether `path` is a plain relative path inside its slot.
pub fn relative_path_ok(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    !path.contains('\\')
        && !path.contains(':')
        && !path.contains('\0')
        && !path.starts_with('/')
        && path.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
        && Path::new(path).components().all(|c| matches!(c, Component::Normal(_)))
}

/// An HTTP request, after the host's checks.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The whole URL, secrets included: only a transport sees it.
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request").field("method", &self.method).field("url", &"[may hold a secret]").finish()
    }
}

/// An HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// The HTTP transport. Its contract, which the host relies on:
/// - it NEVER follows a redirect: a 3xx comes back as the response (the
///   origin check and the secret's scope hold only for the URL asked);
/// - it gives up after `timeout` and reads at most `max_body` bytes;
/// - it refuses to connect to a private, loopback or link-local address
///   unless the request's origin is itself one (a declared `local` origin),
///   so a public name that resolves inward does not reach the device's LAN.
///
/// An `Err` is `net` or `too_large`; the host never passes its text on.
pub trait Net: Send + Sync {
    fn fetch(&self, request: &Request, max_body: usize, timeout: std::time::Duration) -> Result<Response, HostError>;
}

/// No network.
pub struct NoNet;

impl Net for NoNet {
    fn fetch(&self, _: &Request, _: usize, _: std::time::Duration) -> Result<Response, HostError> {
        Err(HostError::new(ErrorKind::Net, "no network in this host"))
    }
}

/// Recorded exchanges: a request is answered by an unused exchange whose
/// URL has the same origin, path and SET of query pairs.
pub struct RecordedNet {
    exchanges: Mutex<Vec<(String, Response, bool)>>,
}

impl RecordedNet {
    pub fn new(exchanges: Vec<(String, Response)>) -> Self {
        Self { exchanges: Mutex::new(exchanges.into_iter().map(|(u, r)| (u, r, false)).collect()) }
    }

    /// The recorded URLs nobody asked for.
    pub fn unused(&self) -> Vec<String> {
        self.exchanges.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, _, used)| !used).map(|(u, _, _)| redact_query(u)).collect()
    }
}

/// `scheme://host[:port]/path` and the sorted query pairs.
fn url_key(url: &str) -> Option<(String, Vec<(String, String)>)> {
    let u = url::Url::parse(url).ok()?;
    let mut pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    pairs.sort();
    Some((format!("{}{}", u.origin().ascii_serialization(), u.path()), pairs))
}

/// A URL with every query value replaced (for traces and reports).
pub fn redact_query(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => {
            let keys: Vec<String> = u.query_pairs().map(|(k, _)| k.into_owned()).collect();
            let base = format!("{}{}", u.origin().ascii_serialization(), u.path());
            if keys.is_empty() {
                base
            } else {
                format!("{base}?{}", keys.iter().map(|k| format!("{k}=…")).collect::<Vec<_>>().join("&"))
            }
        }
        Err(_) => "[not a URL]".into(),
    }
}

impl Net for RecordedNet {
    fn fetch(&self, request: &Request, max_body: usize, _: std::time::Duration) -> Result<Response, HostError> {
        let want = url_key(&request.url);
        let mut ex = self.exchanges.lock().unwrap_or_else(|e| e.into_inner());
        let hit = ex.iter_mut().find(|(u, _, used)| !used && url_key(u) == want);
        match hit {
            Some((_, response, used)) => {
                *used = true;
                if response.body.len() > max_body {
                    return Err(HostError::new(ErrorKind::TooLarge, format!("the body has {} bytes", response.body.len())));
                }
                Ok(response.clone())
            }
            None => Err(HostError::new(ErrorKind::Net, format!("no recorded exchange for {}", redact_query(&request.url)))),
        }
    }
}

/// A secret's value. Its `Debug` and `Display` never show it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    /// The value: only for building the request a transport sends.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

/// Where secret slots resolve (#EDE-316's broker once it is wired).
pub trait SecretSource: Send + Sync {
    /// The value bound to `slot`, or None when the person bound none.
    fn resolve(&self, slot: &str) -> Option<Secret>;
}

/// No secret bound.
pub struct NoSecrets;

impl SecretSource for NoSecrets {
    fn resolve(&self, _: &str) -> Option<Secret> {
        None
    }
}

/// Secrets from a map (tests and the conformance runner).
#[derive(Default)]
pub struct MapSecrets(pub BTreeMap<String, Secret>);

impl MapSecrets {
    pub fn with(mut self, slot: &str, value: &str) -> Self {
        self.0.insert(slot.into(), Secret::new(value));
        self
    }
}

impl SecretSource for MapSecrets {
    fn resolve(&self, slot: &str) -> Option<Secret> {
        self.0.get(slot).cloned()
    }
}

/// Hands a URL to the operating system.
pub trait Opener: Send + Sync {
    fn open(&self, url: &str) -> Result<(), HostError>;
}

/// Opens nothing.
pub struct NoOpen;

impl Opener for NoOpen {
    fn open(&self, _: &str) -> Result<(), HostError> {
        Err(HostError::new(ErrorKind::Host, "this host opens no URLs"))
    }
}

/// Records what it was asked to open (tests).
#[derive(Default)]
pub struct RecordingOpener(pub Mutex<Vec<String>>);

impl RecordingOpener {
    pub fn opened(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Opener for RecordingOpener {
    fn open(&self, url: &str) -> Result<(), HostError> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(url.into());
        Ok(())
    }
}

/// The OS's handler: `open` (macOS), `xdg-open` (Linux and the BSDs),
/// `rundll32 url.dll,FileProtocolHandler` (Windows). The URL is one argv
/// item, never a shell string, and has matched a package template. The
/// handler is started, not waited for (`xdg-open` can block for as long as
/// the opened app runs): `Ok` = it started.
pub struct SystemOpener;

impl Opener for SystemOpener {
    fn open(&self, url: &str) -> Result<(), HostError> {
        let mut cmd = if cfg!(target_os = "macos") {
            std::process::Command::new("/usr/bin/open")
        } else if cfg!(windows) {
            let mut c = std::process::Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        } else {
            std::process::Command::new("xdg-open")
        };
        cmd.arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let child = crate::spawn_policy::apply(&mut cmd, false).and_then(|()| cmd.spawn());
        match child {
            Ok(mut c) => {
                std::thread::spawn(move || c.wait());
                Ok(())
            }
            Err(e) => Err(HostError::new(ErrorKind::Host, format!("no URL handler: {e}"))),
        }
    }
}

/// Where `log` lines go beside the trace.
pub trait LogSink: Send + Sync {
    fn log(&self, provider: &str, level: &str, message: &str);
}

/// Drops them (the trace keeps them).
pub struct NoLog;

impl LogSink for NoLog {
    fn log(&self, _: &str, _: &str, _: &str) {}
}

/// The read functions of the `ui` port (host-api.json, port `ui`). READ
/// ONLY in this round: no action exists until the action ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiFunction {
    Find,
    Names,
    Read,
    Table,
    Exists,
    WaitFor,
    Expect,
}

impl UiFunction {
    pub const ALL: &[UiFunction] = &[UiFunction::Find, UiFunction::Names, UiFunction::Read, UiFunction::Table, UiFunction::Exists, UiFunction::WaitFor, UiFunction::Expect];

    /// The host function's name (`ui_read`).
    pub fn name(self) -> &'static str {
        match self {
            UiFunction::Find => "ui_find",
            UiFunction::Names => "ui_names",
            UiFunction::Read => "ui_read",
            UiFunction::Table => "ui_table",
            UiFunction::Exists => "ui_exists",
            UiFunction::WaitFor => "ui_wait_for",
            UiFunction::Expect => "ui_expect",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|f| f.name() == name)
    }
}

/// One ui call, checked by the host: the locator is one the package
/// declares, with exactly the parameters its name (and its `within`
/// chain) takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiCall {
    pub function: UiFunction,
    /// A declared locator's name.
    pub locator: String,
    /// Its `{param}` values.
    pub params: BTreeMap<String, String>,
    /// `ui_wait_for`'s timeout.
    pub timeout_ms: Option<u64>,
    /// `ui_expect`'s text.
    pub text: Option<String>,
    /// The op call this ui call belongs to: a number no other op call of
    /// any instance has (#EXP-2840). The port may reuse one read of the
    /// app's window for the ui calls of one op call, never across them;
    /// `None` = reuse nothing.
    pub op: Option<u64>,
}

/// Why a ui call did not answer a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiError {
    /// A host error thrown into the script (the script's mistake: a
    /// password field read, one element's read on a `many` locator).
    Host(HostError),
    /// The typed failure: it ends the call (not catchable).
    Failure(crate::error::UiFailure),
}

impl From<crate::error::UiFailure> for UiError {
    fn from(f: crate::error::UiFailure) -> Self {
        UiError::Failure(f)
    }
}

/// The `ui` port: a GUI wrapper's reads of its one app (epilot-wrap's
/// `UiPort`). `deadline` = the call's: the port answers before it (a port
/// that does not is cut there and counted as hung).
pub trait Ui: Send + Sync {
    fn call(&self, call: &UiCall, deadline: std::time::Instant) -> Result<serde_json::Value, UiError>;
    /// The op call `op` ([`UiCall::op`]) has ended: what the port kept
    /// for it goes. Never blocks on the app.
    fn end_op(&self, _op: u64) {}
    /// The op call `op` did something outside the ui port (a file read, a
    /// request, an opened URL) that may have changed the app or taken
    /// time: what the port kept for it goes, the op call goes on. Never
    /// blocks on the app.
    fn outside(&self, _op: u64) {}
}

/// No ui port bound.
pub struct NoUi;

impl Ui for NoUi {
    fn call(&self, _: &UiCall, _: std::time::Instant) -> Result<serde_json::Value, UiError> {
        Err(UiError::Host(HostError::new(ErrorKind::NotBound, "no app is bound to the ui port")))
    }
}
