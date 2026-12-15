//! The `ui` port of one wrapper instance: eengine-provider's
//! [`Ui`] trait over a [`SpaceHost`] and epilot-tree.
//!
//! Every host function call (one `ui_*` call of the script):
//! 1. the app: launched on first use (outside the lock; a failed launch
//!    backs off from [`LAUNCH_BACKOFF`] to [`LAUNCH_BACKOFF_MAX`]),
//!    recognised on its space's bus by its process (a host that does not
//!    say = `unavailable`; only a recorded test space may opt into the
//!    main window's name), protected = refused;
//! 2. the dialog guard ([`crate::dialogs`]);
//! 3. the locator resolved afresh ([`crate::locate`]);
//! 4. the read, every string sanitised ([`crate::locate::app_text`]).
//!
//! **Auto-wait**: steps 1 to 3 repeat every [`POLL`] while the answer is
//! `not_found`, `ambiguous`, a `ui_expect` mismatch or an app not there
//! yet, for [`AUTO_WAIT`] (`ui_wait_for`: its timeout), and always end
//! [`MARGIN`] before the call's deadline so the failure is a typed one.
//! A tree call that hangs is cut at the deadline by eengine-provider
//! (`bounded`), counted as a hung port call.
//!
//! **Health** ([`Health`]): `starting` until the app is recognised, then
//! `ready`; a declared `needs_login` or `update_available` dialog sets that
//! state until a call goes through again; the same locator failing twice
//! running (`not_found`, `ambiguous`) = `drifted` until it resolves again;
//! [`UiPort::stop`] = `stopped`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eengine_provider::body::UiSpec;
use eengine_provider::host::Ports;
use eengine_provider::ports::{Ui, UiCall, UiError, UiFunction};
use eengine_provider::{HostError, Provider, UiCode, UiFailure};
use epilot_tree::{text, AppInfo, Node, NodeRef, Role, TreeBackend};
use serde_json::{Map, Value};

use crate::locate::{app_text, resolve, role_name, seen_node, tree_failure, walk, AppView, SEEN_TEXT};
use crate::{dialogs, launch_env, Health, Launched, SpaceHost};

/// How long a read waits for its element to appear (or to become one).
pub const AUTO_WAIT: Duration = Duration::from_millis(2000);
/// How often a waiting read looks again.
pub const POLL: Duration = Duration::from_millis(100);
/// A waiting read gives up this long before the call's deadline.
pub const MARGIN: Duration = Duration::from_millis(250);
/// The longest text a read hands over, in characters.
pub const MAX_TEXT: usize = 8000;
/// The most rows `ui_table` hands over.
pub const MAX_ROWS: usize = 10_000;
/// The most columns `ui_table` hands over.
pub const MAX_COLUMNS: usize = 64;
/// The most characters of cell text one `ui_table` hands over.
pub const MAX_TABLE_TEXT: usize = 1_000_000;
/// After a failed launch, how long until the next try (doubling up to
/// [`LAUNCH_BACKOFF_MAX`]).
pub const LAUNCH_BACKOFF: Duration = Duration::from_secs(1);
pub const LAUNCH_BACKOFF_MAX: Duration = Duration::from_secs(60);

/// How the app is told apart on its space's bus.
#[derive(Clone, Copy)]
enum Recognise {
    Pid(u32),
    /// A recorded test space only (`Launched::by_window_name`).
    WindowName,
}

struct Running {
    backend: Arc<dyn TreeBackend>,
    recognise: Recognise,
    stop: Option<Box<dyn FnOnce() + Send>>,
}

/// The last launch failed: no new one before `until`.
struct LaunchFailed {
    until: Instant,
    backoff: Duration,
    why: String,
}

struct State {
    running: Option<Running>,
    /// A launch runs now (outside the lock).
    launching: bool,
    failed: Option<LaunchFailed>,
    health: Health,
    /// Failures in a row per locator (`not_found`, `ambiguous`).
    streaks: BTreeMap<String, u32>,
}

/// The ui port of one instance: one app in one space.
pub struct UiPort {
    ui: UiSpec,
    host: Arc<dyn SpaceHost>,
    state: Mutex<State>,
}

fn fail(code: UiCode, locator: Option<&str>, detail: impl Into<String>) -> UiFailure {
    UiFailure { code, locator: locator.map(String::from), seen: Vec::new(), dialog: None, detail: Some(detail.into()) }
}

impl UiPort {
    /// The port of a provider that declares one (`spec.ui`).
    pub fn new(provider: &Provider, host: Arc<dyn SpaceHost>) -> Result<Arc<Self>, String> {
        let ui = provider.spec.ui.clone().ok_or_else(|| format!("{} declares no ui port", provider.id))?;
        Ok(Arc::new(Self { ui, host, state: Mutex::new(State { running: None, launching: false, failed: None, health: Health::Starting, streaks: BTreeMap::new() }) }))
    }

    /// `base` with this port bound as `ui`.
    pub fn ports(self: &Arc<Self>, base: Ports) -> Ports {
        Ports { ui: self.clone(), ..base }
    }

    pub fn health(&self) -> Health {
        self.state().health.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Launches the app (unless it runs) and waits up to `within` until it
    /// is recognised: `Ok` = ready (or a declared dialog's health).
    pub fn start(&self, within: Duration) -> Result<Health, UiFailure> {
        let until = Instant::now() + within;
        let (backend, how) = self.app(until)?;
        loop {
            let seen = backend.apps().map_err(|e| tree_failure(None, &e)).and_then(|apps| self.recognise(&apps, how).cloned());
            match seen.and_then(|app| dialogs::check(&self.ui, &app.windows)) {
                Ok(()) => {
                    self.state().health = Health::Ready;
                    return Ok(Health::Ready);
                }
                Err(f) if matches!(f.code, UiCode::NeedsLogin | UiCode::UpdateAvailable) => {
                    let mut s = self.state();
                    s.health = if f.code == UiCode::NeedsLogin { Health::NeedsLogin } else { Health::UpdateAvailable };
                    return Ok(s.health.clone());
                }
                Err(f) if f.code == UiCode::Unavailable && Instant::now() + POLL < until => std::thread::sleep(POLL),
                Err(f) => return Err(f),
            }
        }
    }

    /// Ends the app; every later call fails `unavailable`.
    pub fn stop(&self) {
        let mut s = self.state();
        if let Some(stop) = s.running.take().and_then(|r| r.stop) {
            stop();
        }
        s.health = Health::Stopped;
    }

    /// The running app's tree, launching it first when nothing runs. The
    /// launch runs outside the lock and on its own thread, cut at `until`
    /// (a hung or panicking host holds neither `health` nor other calls,
    /// and `launching` is cleared on every way out); a failed one (also a
    /// host that names no process) is not tried again before its backoff.
    fn app(&self, until: Instant) -> Result<(Arc<dyn TreeBackend>, Recognise), UiFailure> {
        {
            let mut s = self.state();
            if s.health == Health::Stopped {
                return Err(fail(UiCode::Unavailable, None, "the instance is stopped"));
            }
            if let Some(r) = s.running.as_ref() {
                return Ok((r.backend.clone(), r.recognise));
            }
            if s.launching {
                return Err(fail(UiCode::Unavailable, None, "the app is starting"));
            }
            if let Some(f) = s.failed.as_ref().filter(|f| Instant::now() < f.until) {
                return Err(fail(UiCode::Unavailable, None, format!("the app did not start: {} (next try in {} s)", f.why, f.until.saturating_duration_since(Instant::now()).as_secs() + 1)));
            }
            s.launching = true;
            s.health = Health::Starting;
        }
        // Clears `launching` however this returns (a panic too).
        struct Launching<'a>(&'a UiPort);
        impl Drop for Launching<'_> {
            fn drop(&mut self) {
                self.0.state().launching = false;
            }
        }
        let _launching = Launching(self);
        let (tx, rx) = std::sync::mpsc::channel::<Result<Launched, String>>();
        let (host, app) = (self.host.clone(), self.ui.app.clone());
        std::thread::spawn(move || {
            let launched = host.launch(&app, &launch_env(&app));
            // Nobody waits any more (the call's time ran out): end it.
            if let Err(std::sync::mpsc::SendError(Ok(late))) = tx.send(launched) {
                (late.stop)();
            }
        });
        let launched = match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(r) => r,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err("it did not start in time".into()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err("its host failed".into()),
        };
        let launched = launched.and_then(|l| match (l.pid, l.by_window_name) {
            (Some(pid), _) => Ok((l, Recognise::Pid(pid))),
            (None, true) => Ok((l, Recognise::WindowName)),
            (None, false) => {
                (l.stop)();
                Err("the host did not say which process is the app".into())
            }
        });
        let mut s = self.state();
        let (launched, recognise) = match launched {
            Ok(l) => l,
            Err(e) => {
                let why = text::clean(&e, 200);
                let backoff = s.failed.as_ref().map_or(LAUNCH_BACKOFF, |f| (f.backoff * 2).min(LAUNCH_BACKOFF_MAX));
                s.failed = Some(LaunchFailed { until: Instant::now() + backoff, backoff, why: why.clone() });
                return Err(fail(UiCode::Unavailable, None, format!("the app did not start: {why}")));
            }
        };
        // Stopped while it started: end what was started.
        if s.health == Health::Stopped {
            drop(s);
            (launched.stop)();
            return Err(fail(UiCode::Unavailable, None, "the instance is stopped"));
        }
        s.failed = None;
        s.running = Some(Running { backend: launched.backend.clone(), recognise, stop: Some(launched.stop) });
        Ok((launched.backend, recognise))
    }

    /// The wrapped app among the apps on its space's bus.
    fn recognise<'a>(&self, apps: &'a [AppInfo], how: Recognise) -> Result<&'a AppInfo, UiFailure> {
        let main = |a: &AppInfo| a.windows.iter().any(|w| dialogs::is_main(&self.ui, w));
        let mine: Vec<&AppInfo> = match how {
            Recognise::Pid(pid) => apps.iter().filter(|a| a.pid == Some(pid)).collect(),
            Recognise::WindowName => apps.iter().filter(|a| main(a)).collect(),
        };
        match mine.as_slice() {
            [app] if app.protected => Err(fail(UiCode::Protected, None, "the app is protected: it is never read")),
            [app] => Ok(app),
            [] => Err(fail(UiCode::Unavailable, None, "the app is not on its space's accessibility bus")),
            _ => Err(fail(UiCode::Unavailable, None, "more than one app matches the app block")),
        }
    }

    /// One look: the app, the guard, the locator, the read.
    fn attempt(&self, backend: &dyn TreeBackend, how: Recognise, call: &UiCall, until: Instant) -> Result<Value, UiError> {
        let apps = backend.apps().map_err(|e| tree_failure(None, &e))?;
        let app = self.recognise(&apps, how)?;
        dialogs::check(&self.ui, &app.windows)?;
        let windows = app.windows.iter().filter(|w| dialogs::is_main(&self.ui, w)).map(|w| w.node.clone()).collect::<Vec<_>>();
        if windows.is_empty() {
            return Err(fail(UiCode::Unavailable, None, "the app shows no main window").into());
        }
        let view = AppView { bus: app.node.app.clone(), windows };
        let locator = call.locator.as_str();
        let found = resolve(backend, &self.ui, &view, locator, &call.params, until);
        let one = |nodes: Vec<Node>| -> Result<Node, UiError> { nodes.into_iter().next().ok_or_else(|| UiError::Failure(fail(UiCode::NotFound, Some(locator), "no element"))) };
        match call.function {
            UiFunction::Exists => match found {
                Ok(nodes) => Ok(Value::Bool(!nodes.is_empty())),
                Err(f) if f.code == UiCode::NotFound && f.locator.as_deref() == Some(locator) => Ok(Value::Bool(false)),
                Err(f) => Err(f.into()),
            },
            UiFunction::Find => {
                let nodes = found?;
                if self.ui.locators[locator].many {
                    Ok(Value::Array(nodes.iter().map(node_json).collect()))
                } else {
                    Ok(node_json(&one(nodes)?))
                }
            }
            UiFunction::Names => Ok(Value::Array(found?.iter().map(|n| Value::String(app_text(&n.name))).collect())),
            UiFunction::Read => Ok(Value::String(read_text(&one(found?)?)?)),
            UiFunction::Table => table(backend, &view, locator, &one(found?)?, until),
            UiFunction::WaitFor => found.map(|_| Value::Null).map_err(Into::into),
            UiFunction::Expect => {
                let node = one(found?)?;
                let got = read_text(&node)?;
                if Some(got.as_str()) == call.text.as_deref() {
                    Ok(Value::Null)
                } else {
                    Err(UiFailure { code: UiCode::Mismatch, locator: Some(locator.into()), seen: vec![seen_node(&node)], dialog: None, detail: Some(format!("it reads {}", text::quoted(&got, SEEN_TEXT))) }.into())
                }
            }
        }
    }

    /// The health after a call's answer.
    fn record(&self, call: &UiCall, out: &Result<Value, UiError>) {
        let mut s = self.state();
        match out {
            Ok(_) => {
                s.streaks.remove(&call.locator);
                let back = match &s.health {
                    Health::Starting | Health::NeedsLogin | Health::UpdateAvailable => true,
                    Health::Drifted { locator } => *locator == call.locator,
                    _ => false,
                };
                if back {
                    s.health = Health::Ready;
                }
            }
            Err(UiError::Failure(f)) => {
                if s.health == Health::Starting && !matches!(f.code, UiCode::Unavailable | UiCode::Protected) {
                    s.health = Health::Ready;
                }
                match f.code {
                    UiCode::NeedsLogin => s.health = Health::NeedsLogin,
                    UiCode::UpdateAvailable => s.health = Health::UpdateAvailable,
                    UiCode::NotFound | UiCode::Ambiguous => {
                        let locator = f.locator.clone().unwrap_or_else(|| call.locator.clone());
                        let n = s.streaks.entry(locator.clone()).or_insert(0);
                        *n += 1;
                        if *n >= 2 && s.health != Health::Stopped {
                            s.health = Health::Drifted { locator };
                        }
                    }
                    _ => {}
                }
            }
            Err(UiError::Host(_)) => {}
        }
    }
}

/// "Not yet": retried while the call waits for its element.
fn not_yet(code: UiCode) -> bool {
    matches!(code, UiCode::NotFound | UiCode::Ambiguous | UiCode::Mismatch | UiCode::Unavailable)
}

/// Transient whatever the call: an undeclared top-level (a tooltip, a
/// popup, a splash) or a read that was partial for a passing reason (a
/// child that went). Retried for at least [`AUTO_WAIT`]; still there at
/// the end = the failure.
fn transient(f: &UiFailure) -> bool {
    f.code == UiCode::UnexpectedDialog || (f.code == UiCode::Truncated && f.detail.as_deref().is_some_and(|d| d.starts_with(crate::locate::PARTIAL)))
}

impl Ui for UiPort {
    fn call(&self, call: &UiCall, deadline: Instant) -> Result<Value, UiError> {
        let start = Instant::now();
        let end = deadline.checked_sub(MARGIN).unwrap_or(start).max(start);
        let Some(def) = self.ui.locators.get(&call.locator) else {
            return Err(UiError::Host(HostError::denied(format!("the package declares no locator {}", call.locator))));
        };
        if def.many && matches!(call.function, UiFunction::Read | UiFunction::Table | UiFunction::Expect) {
            return Err(UiError::Host(HostError::invalid(format!("{} reads one element; {} is many", call.function.name(), call.locator))));
        }
        let (backend, how) = match self.app(end) {
            Ok(app) => app,
            Err(f) => return Err(f.into()),
        };
        let wait_until = match call.function {
            UiFunction::Exists => start,
            UiFunction::WaitFor => start + Duration::from_millis(call.timeout_ms.unwrap_or(0)),
            _ => start + AUTO_WAIT,
        }
        .min(end);
        let transient_until = wait_until.max(start + AUTO_WAIT).min(end);
        let out = loop {
            match self.attempt(&*backend, how, call, end) {
                Err(UiError::Failure(f)) if not_yet(f.code) && Instant::now() + POLL < wait_until => std::thread::sleep(POLL),
                Err(UiError::Failure(f)) if transient(&f) && Instant::now() + POLL < transient_until => std::thread::sleep(POLL),
                other => break other,
            }
        };
        // ui_wait_for's "not yet" is a timeout, naming what it saw.
        let out = match out {
            Err(UiError::Failure(mut f)) if call.function == UiFunction::WaitFor && matches!(f.code, UiCode::NotFound | UiCode::Ambiguous) && f.locator.as_deref() == Some(call.locator.as_str()) => {
                f.detail = Some(format!("{} after {} ms", f.code.name(), call.timeout_ms.unwrap_or(0)));
                f.code = UiCode::Timeout;
                Err(UiError::Failure(f))
            }
            other => other,
        };
        self.record(call, &out);
        out
    }
}

/// A node as `ui_find` hands it over: no reference, sanitised text.
fn node_json(n: &Node) -> Value {
    let mut m = Map::new();
    m.insert("role".into(), Value::String(role_name(n.role)));
    m.insert("name".into(), Value::String(app_text(&n.name)));
    if let Some(id) = &n.id {
        m.insert("id".into(), Value::String(app_text(id)));
    }
    if n.role != Role::PasswordInput {
        if let Some(t) = &n.text {
            m.insert("text".into(), Value::String(text::clean(t, MAX_TEXT)));
        }
    }
    // A password field's text and value never leave, whatever the
    // backend handed over.
    if let Some(v) = value_text(n).filter(|_| n.role != Role::PasswordInput) {
        m.insert("value".into(), Value::String(v));
    }
    let states: Vec<Value> = n.states.iter().filter_map(|s| serde_json::to_value(s).ok()).collect();
    m.insert("states".into(), Value::Array(states));
    Value::Object(m)
}

fn value_text(n: &Node) -> Option<String> {
    let v = n.value.as_ref()?;
    Some(match &v.text {
        Some(t) if !t.is_empty() => app_text(t),
        // No floats cross to a script: a number is its text.
        _ if v.current.is_finite() && v.current.fract() == 0.0 && v.current.abs() < 1e15 => format!("{}", v.current as i64),
        _ => format!("{}", v.current),
    })
}

/// What `ui_read` reads: the text, else the value, else the name. A
/// password field's text is never read.
fn read_text(n: &Node) -> Result<String, UiError> {
    if n.role == Role::PasswordInput {
        return Err(UiError::Host(HostError::denied("a password field is never read")));
    }
    if let Some(t) = &n.text {
        return Ok(text::clean(t, MAX_TEXT));
    }
    Ok(value_text(n).unwrap_or_else(|| app_text(&n.name)))
}

/// The rows of the table at `node`, each a map by column header.
fn table(backend: &dyn TreeBackend, view: &AppView, locator: &str, node: &Node, until: Instant) -> Result<Value, UiError> {
    let t = backend.table(&node.node).map_err(|e| tree_failure(Some(locator), &e))?;
    if t.truncated || t.rows.len() > MAX_ROWS {
        return Err(fail(UiCode::Truncated, Some(locator), format!("the table has more rows than this reads ({})", t.row_count.min(MAX_ROWS + 1))).into());
    }
    let width = t.rows.iter().map(Vec::len).max().unwrap_or(0).max(t.columns.len());
    if width > MAX_COLUMNS {
        return Err(fail(UiCode::Truncated, Some(locator), format!("the table has more than {MAX_COLUMNS} columns")).into());
    }
    let size: usize = t.rows.iter().flatten().map(|c| c.text.len()).sum();
    if size > MAX_TABLE_TEXT {
        return Err(fail(UiCode::Truncated, Some(locator), format!("the table holds more than {MAX_TABLE_TEXT} characters")).into());
    }
    // Its password fields, by the port's own reading of the table's
    // subtree (whatever the backend's table says), read whole like any
    // scope ([`walk`]): a cell that is one or holds one stays empty.
    let all = walk(backend, &node.node, &view.bus, until, locator)?;
    let mut passwords: std::collections::BTreeSet<&NodeRef> = std::collections::BTreeSet::new();
    for w in all.iter().filter(|w| w.node.role == Role::PasswordInput) {
        let mut at = Some(w);
        // The field and every node above it up to the table.
        while let Some(n) = at.filter(|n| n.parent.is_some()) {
            passwords.insert(&n.node.node);
            at = n.parent.map(|p| &all[p]);
        }
    }
    let mut headers: Vec<String> = Vec::new();
    let header = |i: usize, raw: Option<&String>, taken: &[String]| -> String {
        let base = raw.map(|h| text::clean(h, SEEN_TEXT)).filter(|h| !h.is_empty()).unwrap_or_else(|| format!("column{}", i + 1));
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base} {n}");
            n += 1;
        }
        name
    };
    for i in 0..width {
        let h = header(i, t.columns.get(i), &headers);
        headers.push(h);
    }
    let rows = t
        .rows
        .iter()
        .map(|row| {
            let mut m = Map::new();
            for (i, h) in headers.iter().enumerate() {
                // A cell of another app is not this table's.
                let cell = row.get(i).filter(|c| c.node.app == view.bus && !passwords.contains(&c.node)).map(|c| app_text(&c.text)).unwrap_or_default();
                m.insert(h.clone(), Value::String(cell));
            }
            Value::Object(m)
        })
        .collect();
    Ok(Value::Array(rows))
}

