//! The host's side of one call: every host function the worker asks for is
//! checked against the package's ports, the person's grants and the op's
//! class, then served by the injected ports, each port call under the
//! call's deadline. Secrets are resolved here and only here; every form of
//! their value the host produced (raw, URL-encoded, JSON-escaped) is cut
//! out of every text that goes back to the worker or into the trace, and a
//! transport's own error text never passes.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::body::{OpClass, PortScope, Spec};
use crate::convert::{capability, LOCATOR, SECRET, SLOT};
use crate::error::{ErrorKind, Failure, FailureKind, HostError, UiCode, UiFailure};
use crate::ports::{redact_query, relative_path_ok, Files, LogSink, Net, Opener, Request, SecretSource, Ui, UiCall, UiError, UiFunction};
use crate::Limits;

/// The ports a host binds. Every field has a "nothing" default.
#[derive(Clone)]
pub struct Ports {
    pub files: Arc<dyn Files>,
    pub net: Arc<dyn Net>,
    pub secrets: Arc<dyn SecretSource>,
    pub open: Arc<dyn Opener>,
    pub log: Arc<dyn LogSink>,
    /// A GUI wrapper's app (epilot-wrap's `UiPort`).
    pub ui: Arc<dyn Ui>,
}

impl Default for Ports {
    fn default() -> Self {
        use crate::ports::{NoFiles, NoLog, NoNet, NoOpen, NoSecrets, NoUi};
        Self { files: Arc::new(NoFiles), net: Arc::new(NoNet), secrets: Arc::new(NoSecrets), open: Arc::new(NoOpen), log: Arc::new(NoLog), ui: Arc::new(NoUi) }
    }
}

/// One step of a call's trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub n: u32,
    /// The host function (`net_get`, `files_read`, `open_url`, `log`).
    pub call: String,
    /// What it touched, redacted: a slot and path, an origin and path with
    /// the query names only, a URL, a log line.
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorKind>,
    pub ms: u64,
}

/// A host function's answer.
pub enum Reply {
    Value(Value),
    Error(HostError),
    /// The call ends here (a limit): the worker is stopped.
    Stop(Failure),
}

/// What the effects of an effect op came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Effects {
    /// Handed to a port that has not answered (cut off by the deadline).
    pub pending: bool,
    pub done: u32,
    pub failed: u32,
}

/// The host side of one call.
pub struct HostSide<'a> {
    pub(crate) provider: &'a str,
    pub(crate) spec: &'a Spec,
    pub(crate) class: OpClass,
    pub(crate) ports: &'a Ports,
    pub(crate) granted: &'a BTreeSet<String>,
    pub(crate) limits: Limits,
    pub(crate) deadline: Instant,
    /// The instance's port calls still running (hung ones included).
    in_flight: Arc<AtomicUsize>,
    trace: Vec<Step>,
    dropped: u32,
    calls: u64,
    pub(crate) effects: Effects,
    /// Every form of every secret value this call put on the wire.
    revealed: Vec<String>,
    /// This op call's number ([`UiCall::op`]), unique in the process.
    op: u64,
}

/// The next op call's number ([`HostSide::op`]).
static NEXT_OP: AtomicU64 = AtomicU64::new(1);

impl Drop for HostSide<'_> {
    /// The op call ends: the ui port lets go of what it kept for it.
    fn drop(&mut self) {
        self.ports.ui.end_op(self.op);
    }
}

/// The forms of a secret's value the host can have produced: as is, form-
/// and percent-encoded (either hex case), JSON-escaped.
fn secret_forms(value: &str) -> Vec<String> {
    let mut forms = vec![value.to_string()];
    forms.push(url::form_urlencoded::byte_serialize(value.as_bytes()).collect());
    let pct: String = value.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    forms.push(pct.to_lowercase());
    forms.push(pct);
    let json = serde_json::to_string(value).unwrap_or_default();
    let json = json.trim_matches('"').to_string();
    forms.push(json.replace('/', "\\/"));
    forms.push(json);
    forms.retain(|f| !f.is_empty());
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms.dedup();
    forms
}

/// Why a port call gave no answer ([`bounded`]).
enum Missed {
    /// Not before the deadline (its thread may still run).
    Late,
    /// It panicked: a bug in the port, never the script's. Its thread is
    /// gone, so it is not a hung call.
    Panicked,
}

/// Runs `f` on its own thread and waits until `deadline`: a port that
/// blocks does not hold the call, nor the instance's queue, past its time.
/// A port call that never returns keeps its thread (a thread cannot be
/// killed): `in_flight` counts them per instance, and past
/// `max_hung_port_calls` the instance refuses calls (`hung_ports`). A port
/// that panics fails the call at once ([`Missed::Panicked`]) and counts as
/// nothing: the panic never reaches the host's thread.
fn bounded<T: Send + 'static>(deadline: Instant, in_flight: &Arc<AtomicUsize>, f: impl FnOnce() -> T + Send + 'static) -> Result<T, Missed> {
    let (tx, rx) = mpsc::sync_channel(1);
    in_flight.fetch_add(1, Ordering::SeqCst);
    // Counted down however the thread ends (a panic too).
    struct Done(Arc<AtomicUsize>);
    impl Drop for Done {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let done = Done(in_flight.clone());
    std::thread::spawn(move || {
        let _done = done;
        let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| Missed::Panicked));
    });
    match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(r) => r,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(Missed::Late),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Missed::Panicked),
    }
}

/// A port that panicked: the host's fault, said so.
fn port_failed(port: &str) -> HostError {
    HostError::new(ErrorKind::Host, format!("the {port} port failed (a bug in the host)"))
}

/// The longest value of a locator's `{param}`, in characters.
pub const MAX_LOCATOR_PARAM: usize = 256;

impl<'a> HostSide<'a> {
    pub(crate) fn new(provider: &'a str, spec: &'a Spec, class: OpClass, ports: &'a Ports, granted: &'a BTreeSet<String>, limits: Limits, in_flight: Arc<AtomicUsize>) -> Self {
        let deadline = Instant::now() + Duration::from_millis(limits.timeout_ms);
        let mut host = Self { provider, spec, class, ports, granted, limits, deadline, in_flight, trace: Vec::new(), dropped: 0, calls: 0, effects: Effects::default(), revealed: Vec::new(), op: NEXT_OP.fetch_add(1, Ordering::Relaxed) };
        // Every granted, bound secret is redacted from the start: a server
        // may show in this call what it stored in an earlier one.
        let slots: Vec<String> = host.granted_ports("secret").filter_map(|s| if let PortScope::Secret { slot, .. } = s { Some(slot.clone()) } else { None }).collect();
        for slot in slots {
            if let Some(secret) = ports.secrets.resolve(&slot) {
                host.reveal(secret.expose());
            }
        }
        host
    }

    fn reveal(&mut self, value: &str) {
        for form in secret_forms(value) {
            if !self.revealed.contains(&form) {
                self.revealed.push(form);
            }
        }
        self.revealed.sort_by_key(|f| std::cmp::Reverse(f.len()));
    }

    pub(crate) fn limits(&self) -> &Limits {
        &self.limits
    }

    /// The trace, with a last step saying how many steps it dropped.
    pub(crate) fn finish(mut self) -> (Vec<Step>, Effects) {
        if self.dropped > 0 {
            let n = self.trace.len() as u32 + 1;
            self.trace.push(Step { n, call: "trace".into(), target: format!("{} more steps dropped", self.dropped), error: None, ms: 0 });
        }
        (std::mem::take(&mut self.trace), self.effects)
    }

    /// `text` with every form of every secret value of this call replaced.
    pub(crate) fn redact(&self, text: &str) -> String {
        let mut out = text.to_string();
        for form in &self.revealed {
            out = out.replace(form.as_str(), "[secret]");
        }
        out
    }

    fn step(&mut self, call: &str, target: String, error: Option<ErrorKind>, start: Instant) {
        if self.trace.len() >= self.limits.max_trace_steps {
            self.dropped += 1;
            return;
        }
        let n = self.trace.len() as u32 + 1;
        let target: String = self.redact(&target).chars().take(500).collect();
        self.trace.push(Step { n, call: call.into(), target, error, ms: start.elapsed().as_millis() as u64 });
    }

    /// Counts a host call (a log line too); past the budget the call ends.
    fn spend(&mut self) -> Option<Failure> {
        self.calls += 1;
        (self.calls > self.limits.max_host_calls).then(|| Failure::limit("host_calls", "too many host calls"))
    }

    /// Serves one host function.
    pub fn dispatch(&mut self, method: &str, params: &Value) -> Reply {
        if let Some(f) = self.spend() {
            return Reply::Stop(f);
        }
        let start = Instant::now();
        let (target, r) = match method {
            "files_list" => self.files(params, "list"),
            "files_read" => self.files(params, "read"),
            "files_read_many" => self.files(params, "many"),
            "net_get" => self.net_get(params),
            "open_url" => self.open_url(params),
            m if UiFunction::from_name(m).is_some() => self.ui(m, params),
            other => (other.to_string(), Err(Cut::Error(HostError::new(ErrorKind::Host, format!("no host function {other}"))))),
        };
        // Anything but a ui call may change the app or take time (an opened
        // URL, a slow request): the ui port reads afresh after it.
        if UiFunction::from_name(method).is_none() {
            self.ports.ui.outside(self.op);
        }
        match r {
            Ok(v) => {
                self.step(method, target, None, start);
                Reply::Value(v)
            }
            Err(Cut::Error(mut e)) => {
                e.message = self.redact(&e.message);
                self.step(method, target, Some(e.kind), start);
                Reply::Error(e)
            }
            Err(Cut::Timeout) => {
                self.step(method, target, Some(ErrorKind::Host), start);
                Reply::Stop(Failure::limit("timeout", format!("{method} did not answer in time")))
            }
            Err(Cut::Broken(port)) => {
                let e = port_failed(port);
                self.step(method, target, Some(e.kind), start);
                Reply::Stop(Failure { kind: FailureKind::Script, limit: None, error: Some(e.kind), message: e.message, ui: None })
            }
            Err(Cut::Ui(mut f)) => {
                // App text in a failure (what it read, saw, the dialog) is
                // redacted like any other message: a window may show a secret.
                f.detail = f.detail.map(|d| self.redact(&d));
                f.dialog = f.dialog.map(|d| self.redact(&d));
                for seen in &mut f.seen {
                    seen.name = self.redact(&seen.name);
                    seen.id = seen.id.as_ref().map(|id| self.redact(id));
                }
                self.step(method, format!("{target}: {}", f.code.name()), None, start);
                Reply::Stop(Failure::ui(f))
            }
        }
    }

    /// A `log` notification; `Some` = the budget is spent, the call ends.
    pub fn log(&mut self, params: &Value) -> Option<Failure> {
        if let Some(f) = self.spend() {
            return Some(f);
        }
        let level = params["level"].as_str().unwrap_or("info");
        let message: String = params["message"].as_str().unwrap_or_default().chars().take(2000).collect();
        let message = self.redact(&message);
        self.ports.log.log(self.provider, level, &message);
        self.step("log", format!("{level}: {message}"), None, Instant::now());
        None
    }

    fn granted_ports(&self, kind: &'static str) -> impl Iterator<Item = &PortScope> + '_ {
        self.spec.ports_of(kind).filter(|p| self.granted.contains(&p.name)).map(|p| &p.scope)
    }

    fn files(&mut self, params: &Value, what: &str) -> (String, Result<Value, Cut>) {
        let slot = capability(&params["slot"], SLOT).unwrap_or_default().to_string();
        let paths: Vec<String> = match what {
            "many" => params["paths"].as_array().into_iter().flatten().map(|p| p.as_str().unwrap_or("\0").to_string()).collect(),
            "list" => vec![params["dir"].as_str().unwrap_or_default().to_string()],
            _ => vec![params["path"].as_str().unwrap_or_default().to_string()],
        };
        let target = format!("{slot}:{}", if what == "many" { format!("{} files", paths.len()) } else { paths[0].clone() });
        let r = (|| {
            if !self.granted_ports("files").any(|s| matches!(s, PortScope::Files { slot: s } if *s == slot)) {
                return Err(HostError::denied(format!("no granted files port declares the slot {slot}")).into());
            }
            if let Some(bad) = paths.iter().find(|p| !relative_path_ok(p)) {
                return Err(HostError::invalid(format!("{bad} leaves the slot")).into());
            }
            if what == "many" && paths.len() > 1000 {
                return Err(HostError::invalid("at most 1000 paths at once").into());
            }
            if !self.ports.files.bound(&slot) {
                return Err(HostError::new(ErrorKind::NotBound, format!("the slot {slot} is not bound")).into());
            }
            let (files, max) = (self.ports.files.clone(), self.limits.max_file_bytes);
            let what = what.to_string();
            let answer = bounded(self.deadline, &self.in_flight, move || -> Result<Value, HostError> {
                match what.as_str() {
                    "list" => Ok(Value::Array(files.list(&slot, &paths[0])?.into_iter().map(|e| json!({ "name": e.name, "dir": e.dir, "size": e.size })).collect())),
                    "read" => Ok(Value::String(String::from_utf8_lossy(&files.read(&slot, &paths[0], max)?).into_owned())),
                    _ => {
                        // One call, many files: missing ones are null, the
                        // texts together at most max_file_bytes.
                        let mut out = Map::new();
                        let mut total = 0usize;
                        for p in &paths {
                            match files.read(&slot, p, max.saturating_sub(total)) {
                                Ok(bytes) => {
                                    total += bytes.len();
                                    out.insert(p.clone(), Value::String(String::from_utf8_lossy(&bytes).into_owned()));
                                }
                                Err(e) if e.kind == ErrorKind::NotFound => {
                                    out.insert(p.clone(), Value::Null);
                                }
                                Err(e) if e.kind == ErrorKind::TooLarge => return Err(HostError::new(ErrorKind::TooLarge, format!("the files together are larger than {max} bytes"))),
                                Err(e) => return Err(e),
                            }
                        }
                        Ok(Value::Object(out))
                    }
                }
            });
            match answer {
                Ok(r) => r.map_err(Cut::Error),
                Err(Missed::Late) => Err(Cut::Timeout),
                Err(Missed::Panicked) => Err(Cut::Broken("files")),
            }
        })();
        (target, r)
    }

    /// A query or header value: a string, an integer, or a secret handle
    /// placed where its port allows (a query name as written, a header name
    /// in any case).
    fn value(&mut self, v: &Value, url: &url::Url, position: &str) -> Result<String, HostError> {
        match v {
            Value::String(s) => Ok(s.clone()),
            Value::Number(n) if n.is_i64() || n.is_u64() => Ok(n.to_string()),
            _ => {
                let Some(slot) = capability(v, SECRET) else {
                    return Err(HostError::invalid(format!("{position} is neither text nor a secret handle")));
                };
                let origin = url.origin().ascii_serialization();
                let header = position.starts_with("header:");
                let allowed = self.granted_ports("secret").any(|s| {
                    matches!(s, PortScope::Secret { slot: s, origins, positions, paths }
                        if s == slot
                        && origins.iter().any(|o| *o == origin)
                        && positions.iter().any(|p| if header { p.eq_ignore_ascii_case(position) } else { p == position })
                        && (paths.is_empty() || paths.iter().any(|p| url.path().starts_with(p.as_str()))))
                });
                if !allowed {
                    return Err(HostError::denied(format!("the secret {slot} may not go to {position} of {origin}{}", url.path())));
                }
                let secret = self.ports.secrets.resolve(slot).ok_or_else(|| HostError::new(ErrorKind::NotBound, format!("the secret {slot} is not bound")))?;
                let value = secret.expose().to_string();
                self.reveal(&value);
                Ok(value)
            }
        }
    }

    fn net_get(&mut self, params: &Value) -> (String, Result<Value, Cut>) {
        let raw = params["url"].as_str().unwrap_or_default().to_string();
        let mut target = redact_query(&raw);
        let r = (|| {
            if let Some(extra) = params.as_object().and_then(|o| o.keys().find(|k| !["url", "query", "headers"].contains(&k.as_str()))) {
                return Err(HostError::invalid(format!("net_get takes url, query and headers, not {extra}")).into());
            }
            let mut url = url::Url::parse(&raw).map_err(|_| HostError::invalid("not a URL"))?;
            if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
                return Err(HostError::invalid("an https URL without user info or fragment").into());
            }
            let origin = url.origin().ascii_serialization();
            if !self.granted_ports("net").any(|s| matches!(s, PortScope::Net { origins, .. } if origins.iter().any(|o| *o == origin))) {
                return Err(HostError::denied(format!("the origin {origin} is not declared")).into());
            }
            let empty = Map::new();
            let mut pairs = Vec::new();
            for (k, v) in params["query"].as_object().unwrap_or(&empty).clone() {
                pairs.push((k.clone(), self.value(&v, &url, &format!("query:{k}"))?));
            }
            let mut headers = Vec::new();
            for (k, v) in params["headers"].as_object().unwrap_or(&empty).clone() {
                // A plain token name, none the transport owns, no line breaks.
                let token = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c));
                if !token || ["host", "content-length", "transfer-encoding", "connection"].contains(&k.to_ascii_lowercase().as_str()) {
                    return Err(HostError::invalid(format!("the header {k} is not the script's to set")).into());
                }
                let value = self.value(&v, &url, &format!("header:{k}"))?;
                if value.chars().any(|c| c.is_control()) {
                    return Err(HostError::invalid(format!("the header {k} holds a control character")).into());
                }
                headers.push((k.clone(), value));
            }
            if !pairs.is_empty() {
                url.query_pairs_mut().extend_pairs(pairs.iter());
            }
            let request = Request { method: "GET".into(), url: url.to_string(), headers };
            target = redact_query(&request.url);
            let (net, max) = (self.ports.net.clone(), self.limits.max_http_body_bytes);
            let timeout = self.deadline.saturating_duration_since(Instant::now());
            let response = match bounded(self.deadline, &self.in_flight, move || net.fetch(&request, max, timeout)) {
                Err(Missed::Late) => return Err(Cut::Timeout),
                Err(Missed::Panicked) => return Err(Cut::Broken("net")),
                // The transport's own text may name the URL in any encoding:
                // it never passes, only its kind.
                Ok(Err(e)) => {
                    let kind = if e.kind == ErrorKind::TooLarge { ErrorKind::TooLarge } else { ErrorKind::Net };
                    return Err(HostError::new(kind, format!("the request to {origin}{} failed ({})", url.path(), kind.name())).into());
                }
                Ok(Ok(r)) => r,
            };
            if response.body.len() > max {
                return Err(HostError::new(ErrorKind::TooLarge, format!("the body has {} bytes", response.body.len())).into());
            }
            let body = self.redact(&String::from_utf8_lossy(&response.body));
            Ok(json!({ "status": response.status, "body": body }))
        })();
        (target, r)
    }

    /// A ui read (TYPED LOCATORS, the host's half): the locator is a
    /// `{"$locator"}` value the worker made from a declared name, checked
    /// here again against the package (never the worker's word), with
    /// exactly the params its name and `within` chain take; then the port
    /// answers under the call's deadline.
    fn ui(&mut self, method: &str, params: &Value) -> (String, Result<Value, Cut>) {
        let function = UiFunction::from_name(method).expect("a ui function");
        let marker = params["locator"].as_object().filter(|o| o.len() == 1).and_then(|o| o.get(LOCATOR));
        let name = marker.and_then(|m| m["name"].as_str()).unwrap_or_default().to_string();
        let r = (|| {
            if self.granted_ports("ui").next().is_none() {
                return Err(HostError::denied("no granted ui port").into());
            }
            let Some(ui) = self.spec.ui.as_ref().filter(|u| u.locators.contains_key(&name)) else {
                return Err(HostError::denied(format!("the package declares no locator {name}")).into());
            };
            let mut values = std::collections::BTreeMap::new();
            for (k, v) in marker.and_then(|m| m["params"].as_object()).into_iter().flatten() {
                let Some(v) = v.as_str() else { return Err(HostError::invalid(format!("the locator param {k} is not text")).into()) };
                // An empty value would match every unnamed node of the role.
                if v.trim().is_empty() || v.chars().count() > MAX_LOCATOR_PARAM {
                    return Err(HostError::invalid(format!("the locator param {k} is empty or longer than {MAX_LOCATOR_PARAM} characters")).into());
                }
                values.insert(k.clone(), v.to_string());
            }
            if values.keys().cloned().collect::<Vec<_>>() != ui.params(&name) {
                return Err(HostError::invalid(format!("the locator {name} takes the params {:?}", ui.params(&name))).into());
            }
            let timeout_ms = match function {
                UiFunction::WaitFor => Some(params["timeout_ms"].as_u64().ok_or_else(|| HostError::invalid("ui_wait_for takes a timeout in ms"))?),
                _ => None,
            };
            let text = match function {
                UiFunction::Expect => Some(params["text"].as_str().ok_or_else(|| HostError::invalid("ui_expect takes a text"))?.to_string()),
                _ => None,
            };
            let call = UiCall { function, locator: name.clone(), params: values, timeout_ms, text, op: Some(self.op) };
            let (port, deadline) = (self.ports.ui.clone(), self.deadline);
            match bounded(self.deadline, &self.in_flight, move || port.call(&call, deadline)) {
                Err(Missed::Late) => Err(Cut::Timeout),
                // Typed like any ui failure: the call ends, the script
                // cannot catch it, the caller sees the port is broken.
                Err(Missed::Panicked) => Err(Cut::Ui(UiFailure { code: UiCode::Unavailable, locator: Some(name.clone()), seen: Vec::new(), dialog: None, detail: Some("the ui port failed (a bug in the host)".into()) })),
                Ok(Ok(v)) => Ok(v),
                Ok(Err(UiError::Host(e))) => Err(Cut::Error(e)),
                Ok(Err(UiError::Failure(f))) => Err(Cut::Ui(f)),
            }
        })();
        (name, r)
    }

    fn open_url(&mut self, params: &Value) -> (String, Result<Value, Cut>) {
        let url = params["url"].as_str().unwrap_or_default().to_string();
        let r = (|| {
            if self.class != OpClass::Effect {
                return Err(HostError::denied("a read op cannot cause effects").into());
            }
            if url.is_empty() || url.len() > 2048 || !url.chars().all(|c| c.is_ascii_graphic() && !"\"'<>\\^`{|}".contains(c)) {
                return Err(HostError::invalid("a URL in printable ASCII without spaces, quotes or braces").into());
            }
            // The URL must be one of the package's templates, filled in.
            if !self.granted_ports("open").any(|s| matches!(s, PortScope::Open { templates } if templates.iter().any(|t| t.matches(&url)))) {
                return Err(HostError::denied(format!("{url} matches no declared URL template")).into());
            }
            self.effects.pending = true;
            let (open, u) = (self.ports.open.clone(), url.clone());
            match bounded(self.deadline, &self.in_flight, move || open.open(&u)) {
                Err(Missed::Late) => Err(Cut::Timeout),
                // Whether it opened is unknown: `pending` stays set, and
                // the call ends (the script cannot catch it and try again).
                Err(Missed::Panicked) => Err(Cut::Broken("open")),
                Ok(r) => {
                    self.effects.pending = false;
                    match r {
                        Ok(()) => {
                            self.effects.done += 1;
                            Ok(Value::Null)
                        }
                        Err(e) => {
                            self.effects.failed += 1;
                            Err(e.into())
                        }
                    }
                }
            }
        })();
        (url, r)
    }
}

/// Why a host function did not answer a value.
enum Cut {
    Error(HostError),
    /// A port did not answer before the deadline.
    Timeout,
    /// The ui port's typed failure: the call ends.
    Ui(UiFailure),
    /// A port panicked (a bug in the host): the call ends, the script
    /// cannot catch it.
    Broken(&'static str),
}

impl From<HostError> for Cut {
    fn from(e: HostError) -> Self {
        Cut::Error(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A worker that ignores its own budget still meets the host's.
    #[test]
    fn the_host_counts_host_calls_too() {
        let fx: Value = serde_json::from_str(crate::PROVIDER_FIXTURE).unwrap();
        let assets: std::collections::BTreeSet<String> = ["main.rhai".to_string(), "tests/list.json".to_string()].into();
        let script = fx["base"]["assets"]["main.rhai"].as_str().unwrap().to_string();
        let spec = crate::body::check("demo", &fx["base"]["body"], &assets, &|_| Some(script.clone())).unwrap();
        let ports = Ports::default();
        let granted: BTreeSet<String> = spec.ports.keys().cloned().collect();
        let limits = Limits { max_host_calls: 5, max_trace_steps: 3, ..Limits::default() };
        let mut host = HostSide::new("demo", &spec, OpClass::Read, &ports, &granted, limits, Arc::default());
        for _ in 0..5 {
            assert!(matches!(host.dispatch("files_list", &json!({ "slot": { "$slot": "root" }, "dir": "" })), Reply::Error(_)));
        }
        assert!(matches!(host.dispatch("files_list", &json!({})), Reply::Stop(f) if f.limit.as_deref() == Some("host_calls")));
        assert!(host.log(&json!({ "level": "info", "message": "x" })).is_some());
        let (trace, _) = host.finish();
        assert_eq!(trace.len(), 4);
        assert_eq!(trace[3].target, "2 more steps dropped");
    }

    #[test]
    fn every_encoding_of_a_secret_is_redacted() {
        let forms = secret_forms("a+b/c=d e");
        for f in ["a+b/c=d e", "a%2Bb%2Fc%3Dd+e", "a%2Bb%2Fc%3Dd%20e", "a%2bb%2fc%3dd%20e", "a+b\\/c=d e"] {
            assert!(forms.iter().any(|x| x == f), "{f} in {forms:?}");
        }
    }
}
