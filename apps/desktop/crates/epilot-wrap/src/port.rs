//! The `ui` port of one wrapper instance: eengine-provider's
//! [`Ui`] trait over a [`SpaceHost`] and epilot-tree.
//!
//! Every host function call (one `ui_*` call of the script):
//! 1. the app: launched on first use (outside the lock; a failed launch
//!    backs off from [`LAUNCH_BACKOFF`] to [`LAUNCH_BACKOFF_MAX`]),
//!    recognised on its space's bus by its process (a host that does not
//!    say = `unavailable`; only a recorded test space may opt into the
//!    main window's name), protected = refused;
//! 2. the dialog guard ([`crate::dialogs`]) over the app's top-level
//!    windows in its tree AND, where the host knows them, the space's
//!    windows as the compositor sees them ([`crate::Launched::windows`]):
//!    a toolkit dialog outside the tree (Electron's native message boxes)
//!    stops the call too;
//! 3. the locator resolved afresh ([`crate::locate`]);
//! 4. the read, every string sanitised ([`crate::locate::app_text`]).
//!
//! **One read per op call** (#EXP-2840): a read of the app's main windows
//! costs ~3,500 D-Bus calls on Element, and an op asks several locators.
//! The whole reads one ui call made ([`crate::locate::Reads`]) serve the
//! next ui calls of the SAME op call ([`UiCall::op`]), and only while
//! nothing says they may be stale:
//! - steps 1 and 2 still run on every ui call and every attempt; the reads
//!   are used only when the guard sees exactly the top-levels (the app's
//!   in its tree, their names, roles and states, and the space's windows)
//!   it saw when they were taken; any other set drops them;
//! - every wait drops them: `ui_wait_for` neither uses nor keeps one, and
//!   every auto-wait retry (a "not yet", a partial read, a passing dialog)
//!   reads again;
//! - a "no" (`not_found`, `ambiguous`, a mismatch, `ui_exists` = false, an
//!   empty list) is never answered from a reused read: that attempt is
//!   made again on a fresh read first;
//! - a look that fails before the guard (the app not running, not on its
//!   bus, not recognised) drops them too;
//! - any host function of the op call that is not a ui call (a file, a
//!   request, an opened URL) drops them ([`Ui::outside`]);
//! - they go at the call's deadline, [`REUSE_FOR`] after they were taken,
//!   when the op call ends ([`Ui::end_op`]; a ui call of an ended op call
//!   still running keeps nothing) and when the instance stops;
//! - they are this port's (one instance) and keyed by the op call's
//!   number, unique in the process: never another op call's or instance's;
//! - what this allows, on purpose: within ONE op call, a positive answer
//!   (found, read, listed) may come from a read up to [`REUSE_FOR`] old,
//!   taken earlier in that op call with exactly the same top-levels. A
//!   script that needs to see the app change (after typing, a click
//!   elsewhere, time passing) uses `ui_wait_for`, which always reads
//!   afresh;
//! - `ui_table`'s own read of the table for its password fields is always
//!   fresh (its cells are read live).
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
use epilot_tree::{text, AppInfo, Node, NodeRef, Role, TreeBackend, WindowNode};
use serde_json::{Map, Value};

use crate::locate::{app_text, part_text, resolve, resolve_with_parts, role_name, seen_node, tree_failure, walk, AppView, Part, Reads, SEEN_TEXT};
use crate::{dialogs, launch_env, Health, Launched, SpaceHost, SpaceWindows};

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
/// The longest an op call's read of the window serves its next ui calls,
/// from when it was taken (#EXP-2840): a script that asks again and again
/// without waiting still sees what changed within this time.
pub const REUSE_FOR: Duration = Duration::from_millis(1000);
/// The most op calls' reads one port keeps at once (op calls of one
/// instance may run side by side).
const MAX_KEPT: usize = 4;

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
    /// The app's process as it was when recognised (its start time): a
    /// stop signals only that process, never one that took its pid.
    process: Option<Process>,
    windows: Option<SpaceWindows>,
    stop: Option<Box<dyn FnOnce() + Send>>,
    /// The host holds the app ([`crate::ManagedApp`]): its stop and its memory.
    managed: Option<Arc<dyn crate::ManagedApp>>,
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
    /// The reads kept for op calls that run ([`Kept`]).
    kept: Vec<Kept>,
    /// The last [`ENDED`] op calls that ended: a ui call of one of them
    /// still running (cut off by its deadline, a late thread) keeps
    /// nothing.
    ended: std::collections::VecDeque<u64>,
}

/// How many ended op calls a port remembers ([`State::ended`]).
const ENDED: usize = 256;

/// What the dialog guard saw: the app's bus name and every top-level it
/// judged (the tree's and the space's).
type Tops = (String, Vec<WindowNode>);

/// One op call's reads of the main windows (#EXP-2840, the module's rule).
struct Kept {
    op: u64,
    /// The top-levels when they were taken: used only under the same.
    tops: Tops,
    reads: Reads,
    /// When the first of them began.
    taken: Instant,
    /// The deadline of the call that took them (its end).
    until: Instant,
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
        Ok(Arc::new(Self { ui, host, state: Mutex::new(State { running: None, launching: false, failed: None, health: Health::Starting, streaks: BTreeMap::new(), kept: Vec::new(), ended: Default::default() }) }))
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
        let (backend, how, space) = self.app(until)?;
        loop {
            let seen = backend.apps().map_err(|e| tree_failure(None, &e)).and_then(|apps| self.recognise(&apps, how).cloned());
            match seen.and_then(|app| self.guard(&app, space.as_ref()).map(|_| ())) {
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

    /// Ends the app; every later call fails `unavailable`. The app is
    /// asked first (SIGTERM to its process) and given its `stop_grace` to
    /// end, so it can save what it holds (Element loses its login when it
    /// is killed before Chromium writes its storage, measured); then the
    /// host's own stop ends what is left and cleans up. Says how it went.
    pub fn stop(&self) -> Stopped {
        self.end_app(Health::Stopped)
    }

    /// App-wrappers.md 17.3: the runtime's idle stop. Ends the app as
    /// [`UiPort::stop`] does, but the instance is not stopped: the next
    /// call launches it again (health `starting` until then).
    pub fn idle_stop(&self) -> Stopped {
        self.end_app(Health::Starting)
    }

    /// The health to report, with what the app's space holds (read now,
    /// app-wrappers.md 17.3; `None` = the host does not say). Past the
    /// package's `memory_max_mb` the app is stopped as the idle stop does
    /// (gracefully, then by force) and that is reported with it.
    pub fn report(&self) -> Report {
        let managed = self.state().running.as_ref().and_then(|r| r.managed.clone());
        let memory_current = managed.and_then(|m| m.memory_current());
        let memory_stop = memory_current.filter(|held| *held > self.ui.app.memory_max).map(|_| self.idle_stop());
        Report { health: self.health(), memory_current, memory_max: self.ui.app.memory_max, memory_stop }
    }

    /// Ends the running app (asked first: the host's own stop when it holds
    /// the app, else SIGTERM to its process; its `stop_grace` to end), then
    /// the host's stop; the instance's health becomes `health`.
    fn end_app(&self, health: Health) -> Stopped {
        let running = {
            let mut s = self.state();
            s.health = health;
            s.kept.clear();
            s.running.take()
        };
        let Some(running) = running else { return Stopped::NotRunning };
        let how = match (&running.managed, running.process) {
            (Some(managed), _) => managed.terminate(self.ui.app.stop_grace),
            (None, Some(p)) => p.terminate(self.ui.app.stop_grace),
            (None, None) => Stopped::NotAsked,
        };
        if let Some(stop) = running.stop {
            stop();
        }
        how
    }

    /// The running app's tree, launching it first when nothing runs. The
    /// launch runs outside the lock and on its own thread, cut at `until`
    /// (a hung or panicking host holds neither `health` nor other calls,
    /// and `launching` is cleared on every way out); a failed one (also a
    /// host that names no process) is not tried again before its backoff.
    fn app(&self, until: Instant) -> Result<(Arc<dyn TreeBackend>, Recognise, Option<SpaceWindows>), UiFailure> {
        {
            let mut s = self.state();
            if s.health == Health::Stopped {
                return Err(fail(UiCode::Unavailable, None, "the instance is stopped"));
            }
            if let Some(r) = s.running.as_ref() {
                return Ok((r.backend.clone(), r.recognise, r.windows.clone()));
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
                end(late, app.stop_grace);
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
        // Stopped while it started: end what was started, asked first.
        if s.health == Health::Stopped {
            drop(s);
            end(launched, self.ui.app.stop_grace);
            return Err(fail(UiCode::Unavailable, None, "the instance is stopped"));
        }
        s.failed = None;
        let process = Process::of(&launched);
        s.running = Some(Running { backend: launched.backend.clone(), recognise, process, windows: launched.windows.clone(), stop: Some(launched.stop), managed: launched.managed.clone() });
        Ok((launched.backend, recognise, launched.windows))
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

    /// The dialog guard over the app's top-levels and the space's windows
    /// ([`top_levels`]): what it judged, when the call may go on.
    fn guard(&self, app: &AppInfo, space: Option<&SpaceWindows>) -> Result<Vec<WindowNode>, UiFailure> {
        let (windows, waiting) = top_levels(&self.ui, &app.windows, space)?;
        dialogs::check(&self.ui, &windows)?;
        if waiting {
            return Err(fail(UiCode::Unavailable, None, "the app's window is not in its tree yet"));
        }
        Ok(windows)
    }

    /// The reads kept for the op call `op`, taken out, when they were taken
    /// under exactly `tops`, within [`REUSE_FOR`] and before their deadline;
    /// else none (and what was kept for it goes). Old ones go too.
    fn take_reads(&self, op: u64, tops: &Tops) -> (Reads, Option<Instant>) {
        let now = Instant::now();
        let mut s = self.state();
        s.kept.retain(|k| now < k.until && now < k.taken + REUSE_FOR);
        match s.kept.iter().position(|k| k.op == op) {
            Some(at) => {
                let k = s.kept.swap_remove(at);
                if k.tops == *tops {
                    (k.reads.unused(), Some(k.taken))
                } else {
                    (Reads::default(), None)
                }
            }
            None => (Reads::default(), None),
        }
    }

    /// Keeps `reads` for the op call `op` until `until` (a call's end).
    fn keep_reads(&self, op: u64, tops: Tops, reads: Reads, taken: Instant, until: Instant) {
        let now = Instant::now();
        let mut s = self.state();
        if reads.is_empty() || now >= until || s.health == Health::Stopped || s.ended.contains(&op) {
            return;
        }
        s.kept.retain(|k| k.op != op);
        if s.kept.len() >= MAX_KEPT {
            s.kept.remove(0);
        }
        s.kept.push(Kept { op, tops, reads, taken, until });
    }

    /// The reads kept for the op call `op` go (a wait, a fresh look).
    fn drop_reads(&self, op: Option<u64>) {
        if let Some(op) = op {
            self.state().kept.retain(|k| k.op != op);
        }
    }

    /// One look: the app, the guard, the locator, the read. With `keep`
    /// (an op call's number), the reads that op call kept are used when
    /// the guard sees the same top-levels, and what this look read is kept
    /// for it. Says whether it used a kept read.
    fn attempt(&self, backend: &dyn TreeBackend, how: Recognise, space: Option<&SpaceWindows>, call: &UiCall, keep: Option<u64>, until: Instant) -> (Result<Value, UiError>, bool) {
        // The app's process not found or not readable: what this op call
        // kept goes (as for every look that does not get to the guard).
        let apps = match backend.apps() {
            Ok(apps) => apps,
            Err(e) => {
                self.drop_reads(keep);
                return (Err(tree_failure(None, &e).into()), false);
            }
        };
        let app = match self.recognise(&apps, how) {
            Ok(app) => app,
            Err(f) => {
                self.drop_reads(keep);
                return (Err(f.into()), false);
            }
        };
        let tops = match self.guard(app, space) {
            Ok(tops) => (app.node.app.clone(), tops),
            Err(f) => {
                // Not this op call's window any more: what it kept goes.
                self.drop_reads(keep);
                return (Err(f.into()), false);
            }
        };
        let started = Instant::now();
        let (mut reads, taken) = match keep {
            Some(op) => self.take_reads(op, &tops),
            None => (Reads::default(), None),
        };
        let out = self.look(backend, app, call, until, &mut reads);
        let reused = reads.reused();
        if let Some(op) = keep {
            self.keep_reads(op, tops, reads, taken.unwrap_or(started), until);
        }
        (out, reused)
    }

    /// The locator resolved over `reads` (reading what is not in it), and
    /// the call's answer.
    fn look(&self, backend: &dyn TreeBackend, app: &AppInfo, call: &UiCall, until: Instant, reads: &mut Reads) -> Result<Value, UiError> {
        let windows = app.windows.iter().filter(|w| dialogs::is_main(&self.ui, w)).map(|w| w.node.clone()).collect::<Vec<_>>();
        if windows.is_empty() {
            return Err(fail(UiCode::Unavailable, None, "the app shows no main window").into());
        }
        let view = AppView { bus: app.node.app.clone(), windows };
        let locator = call.locator.as_str();
        // `ui_find` hands each node over with its parts (the same walk).
        if call.function == UiFunction::Find {
            let nodes = resolve_with_parts(backend, &self.ui, &view, locator, &call.params, until, reads)?;
            let mut total = MAX_FOUND_TEXT;
            let mut out = Vec::with_capacity(nodes.len());
            for (n, parts) in &nodes {
                out.push(found_json(n, parts, &mut total).map_err(|detail| fail(UiCode::Truncated, Some(locator), detail))?);
            }
            return if self.ui.locators[locator].many {
                Ok(Value::Array(out))
            } else {
                out.into_iter().next().ok_or_else(|| UiError::Failure(fail(UiCode::NotFound, Some(locator), "no element")))
            };
        }
        let found = resolve(backend, &self.ui, &view, locator, &call.params, until, reads);
        let one = |nodes: Vec<Node>| -> Result<Node, UiError> { nodes.into_iter().next().ok_or_else(|| UiError::Failure(fail(UiCode::NotFound, Some(locator), "no element"))) };
        match call.function {
            UiFunction::Exists => match found {
                Ok(nodes) => Ok(Value::Bool(!nodes.is_empty())),
                Err(f) if f.code == UiCode::NotFound && f.locator.as_deref() == Some(locator) => Ok(Value::Bool(false)),
                Err(f) => Err(f.into()),
            },
            UiFunction::Find => unreachable!("answered above"),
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

/// What the dialog guard judges: the app's top-level windows in its tree
/// plus, where the host knows them, every window of the space as the
/// compositor sees them (only the wrapped app runs there; a portal's dialog
/// for it counts too). A space window has no node and is judged by its
/// title: an untitled (protected) one is a dialog, and of the ones titled
/// like a main window each one pairs with a main window the tree SHOWS
/// (its `Showing` state) of exactly its title; the others are dialogs (a
/// native message box titled like the app, which the tree does not show,
/// or a window the compositor lists before the tree's main window has
/// its title). While the tree shows no main window
/// at all, those are left out and `true` says so: the app is not there
/// yet (`unavailable`, retried), never a pass. A host that knows the
/// windows and cannot say them now fails `unavailable` too: the guard
/// never passes blind.
fn top_levels(ui: &UiSpec, tree: &[WindowNode], space: Option<&SpaceWindows>) -> Result<(Vec<WindowNode>, bool), UiFailure> {
    let mut all = tree.to_vec();
    let mut waiting = false;
    if let Some(space) = space {
        let windows = space().map_err(|e| fail(UiCode::Unavailable, None, format!("the space's windows: {}", text::clean(&e, 200))))?;
        // The tree's main windows that are shown, by title: each pairs
        // with one space window of exactly that title.
        let mut shown: Vec<String> = tree.iter().filter(|w| dialogs::is_main(ui, w) && w.states.contains(&epilot_tree::State::Showing)).map(|w| app_text(&w.name)).collect();
        let none_shown = shown.is_empty();
        for (i, w) in windows.into_iter().enumerate() {
            let name = w.title.unwrap_or_else(|| "a protected window".into());
            let mut window = WindowNode { node: NodeRef::new("space", &format!("/window/{i}")), role: Role::Window, name, states: Vec::new() };
            if dialogs::is_main(ui, &window) {
                if none_shown {
                    waiting = true;
                    continue;
                }
                match shown.iter().position(|t| *t == app_text(&window.name)) {
                    Some(at) => {
                        shown.swap_remove(at);
                    }
                    // No shown main window of the tree has its title: a
                    // native box titled like the app.
                    None => window.role = Role::Dialog,
                }
            }
            all.push(window);
        }
    }
    Ok((all, waiting))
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
        let (backend, how, space) = match self.app(end) {
            Ok(app) => app,
            Err(f) => {
                self.drop_reads(call.op);
                return Err(f.into());
            }
        };
        let wait_until = match call.function {
            UiFunction::Exists => start,
            UiFunction::WaitFor => start + Duration::from_millis(call.timeout_ms.unwrap_or(0)),
            _ => start + AUTO_WAIT,
        }
        .min(end);
        let transient_until = wait_until.max(start + AUTO_WAIT).min(end);
        // ui_wait_for exists to see change: it neither uses nor keeps a
        // read, and what its op call kept goes.
        let keep = if call.function == UiFunction::WaitFor {
            self.drop_reads(call.op);
            None
        } else {
            call.op
        };
        let out = loop {
            let (out, reused) = self.attempt(&*backend, how, space.as_ref(), call, keep, end);
            // A "no" from a reused read is looked at again on a fresh one.
            if reused && negative(call.function, &out) {
                self.drop_reads(keep);
                continue;
            }
            match out {
                Err(UiError::Failure(f)) if not_yet(f.code) && Instant::now() + POLL < wait_until => {
                    self.drop_reads(keep);
                    std::thread::sleep(POLL)
                }
                Err(UiError::Failure(f)) if transient(&f) && Instant::now() + POLL < transient_until => {
                    self.drop_reads(keep);
                    std::thread::sleep(POLL)
                }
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

    fn end_op(&self, op: u64) {
        let mut s = self.state();
        s.kept.retain(|k| k.op != op);
        if s.ended.len() >= ENDED {
            s.ended.pop_front();
        }
        s.ended.push_back(op);
    }

    fn outside(&self, op: u64) {
        self.drop_reads(Some(op));
    }
}

/// An answer that says "no" or "not yet": never given from a reused read.
fn negative(function: UiFunction, out: &Result<Value, UiError>) -> bool {
    match out {
        Err(UiError::Failure(f)) => not_yet(f.code) || transient(f),
        Ok(Value::Bool(false)) => function == UiFunction::Exists,
        Ok(Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

/// The most characters of one found node's parts together (names, texts
/// and classes).
pub const MAX_PARTS_TEXT: usize = 32_000;
/// The most characters one `ui_find` hands over, every found node and its
/// parts together.
pub const MAX_FOUND_TEXT: usize = 256_000;
/// The most classes of one node handed over (all of them, or the call
/// fails `truncated`: the script sees every class the locators match on).
pub const MAX_CLASSES: usize = 64;
/// The longest class handed over (a longer one fails `truncated`).
pub const MAX_CLASS: usize = 80;

/// A found node as `ui_find` hands it over ([`node_json`]) plus, where it
/// has any, `parts` ([`crate::locate::resolve_with_parts`]): each
/// `{depth, role, name, text?, tag?, classes?, posinset?, setsize?}`
/// (depth 1 = a child). A password field's text never leaves (nothing
/// below one is a part). More than [`MAX_PARTS_TEXT`] characters of parts,
/// or more than `total` left of the call's [`MAX_FOUND_TEXT`], is an `Err`
/// (the call fails `truncated`): never a part left out in silence.
fn found_json(n: &Node, parts: &[Part], total: &mut usize) -> Result<Value, String> {
    let mut out = node_json(n)?;
    // Its own name, id, text, value and classes count too.
    let own = chars(&out);
    let mut list = Vec::new();
    let mut budget = MAX_PARTS_TEXT;
    for p in parts {
        let name = app_text(&p.node.name);
        let text = part_text(&p.node, MAX_TEXT);
        let mut m = Map::new();
        markup(&p.node, &mut m)?;
        let classes = m.get("classes").and_then(Value::as_array).map_or(0, |c| c.iter().filter_map(Value::as_str).map(|c| c.chars().count()).sum());
        let cost = name.chars().count() + text.as_deref().map_or(0, |t| t.chars().count()) + classes;
        if cost > budget {
            return Err(format!("a found node's parts hold more than {MAX_PARTS_TEXT} characters"));
        }
        budget -= cost;
        m.insert("depth".into(), Value::from(p.depth));
        m.insert("role".into(), Value::String(role_name(p.node.role)));
        m.insert("name".into(), Value::String(name));
        if let Some(t) = text {
            m.insert("text".into(), Value::String(t));
        }
        list.push(Value::Object(m));
    }
    let cost = own + (MAX_PARTS_TEXT - budget);
    if cost > *total {
        return Err(format!("the found nodes and their parts hold more than {MAX_FOUND_TEXT} characters"));
    }
    *total -= cost;
    if !list.is_empty() {
        if let Value::Object(m) = &mut out {
            m.insert("parts".into(), Value::Array(list));
        }
    }
    Ok(out)
}

/// What a web toolkit says of a node beside its role (Chromium: the DOM
/// `tag`, its `class` list, ARIA's `posinset` and `setsize`), sanitised.
/// `setsize` is how a script tells that a virtualised list shows fewer
/// rows than it has (Element's room list: every row says `setsize`).
fn markup(n: &Node, m: &mut Map<String, Value>) -> Result<(), String> {
    if let Some(tag) = n.attributes.get("tag").map(|t| text::clean(t, 40)).filter(|t| !t.is_empty()) {
        m.insert("tag".into(), Value::String(tag));
    }
    if let Some(class) = n.attributes.get("class") {
        let classes: Vec<&str> = class.split_whitespace().collect();
        if classes.len() > MAX_CLASSES || classes.iter().any(|c| c.chars().count() > MAX_CLASS) {
            return Err(format!("a node has more than {MAX_CLASSES} classes or a class longer than {MAX_CLASS} characters"));
        }
        let classes: Vec<Value> = classes.into_iter().map(|c| Value::String(text::clean(c, MAX_CLASS))).collect();
        if !classes.is_empty() {
            m.insert("classes".into(), Value::Array(classes));
        }
    }
    for key in ["posinset", "setsize"] {
        if let Some(v) = n.attributes.get(key).and_then(|v| v.trim().parse::<u32>().ok()) {
            m.insert(key.into(), Value::from(v));
        }
    }
    Ok(())
}

/// The characters of every string in `v` (what a found node costs).
fn chars(v: &Value) -> usize {
    match v {
        Value::String(s) => s.chars().count(),
        Value::Array(a) => a.iter().map(chars).sum(),
        Value::Object(m) => m.values().map(chars).sum(),
        _ => 0,
    }
}

/// A node as `ui_find` hands it over: no reference, sanitised text.
fn node_json(n: &Node) -> Result<Value, String> {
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
    markup(n, &mut m)?;
    Ok(Value::Object(m))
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


/// [`UiPort::report`]: the health and the memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub health: Health,
    /// What the app's space holds now, in bytes (the compositor's
    /// `memory_current`); `None` = not known.
    pub memory_current: Option<u64>,
    /// The package's `memory_max_mb`, in bytes.
    pub memory_max: u64,
    /// It was past `memory_max`: the app was stopped, like this. A forced
    /// stop is a health event worth showing (it may have lost data).
    pub memory_stop: Option<Stopped>,
}

/// How [`UiPort::stop`] ended the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// It ended within its `stop_grace` after SIGTERM, this long after.
    Graceful { after: Duration },
    /// It was still there after its `stop_grace`: the host's stop ended it
    /// by force (what it had not saved is lost).
    Forced { grace: Duration },
    /// It had ended before it was asked.
    AlreadyEnded,
    /// No process to ask (a recorded space, or not Linux): only the
    /// host's stop ran.
    NotAsked,
    /// Nothing was running.
    NotRunning,
}

/// Ends a launched app nobody holds (a stop or a deadline came while it
/// started) as [`UiPort::stop`] does: asked first, then the host's stop.
fn end(launched: Launched, grace: Duration) -> Stopped {
    let how = match &launched.managed {
        Some(managed) => managed.terminate(grace),
        None => Process::of(&launched).map_or(Stopped::NotAsked, |p| p.terminate(grace)),
    };
    (launched.stop)();
    how
}

/// A process's start time (Linux `/proc/<pid>/stat`), for a host to read
/// right after it spawned the process ([`Launched::started`]).
#[cfg(target_os = "linux")]
pub fn process_start(pid: u32) -> Option<u64> {
    proc_stat(pid).map(|(_, started)| started)
}

#[cfg(not(target_os = "linux"))]
pub fn process_start(_pid: u32) -> Option<u64> {
    None
}

/// The app's process, pinned by its start time (Linux `/proc`).
#[derive(Clone, Copy)]
struct Process {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pid: u32,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    started: u64,
}

impl Process {
    /// The process the host started, by the start time the host read
    /// when it spawned it: none to signal without it (a start time read
    /// now could be a later process's that took the pid).
    #[cfg(target_os = "linux")]
    fn of(launched: &Launched) -> Option<Self> {
        match (launched.signal, launched.pid, launched.started) {
            (true, Some(pid), Some(started)) => Some(Self { pid, started }),
            _ => None,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn of(_launched: &Launched) -> Option<Self> {
        None
    }

    /// Still this process, and not a zombie (ended, not yet reaped).
    #[cfg(target_os = "linux")]
    fn alive(&self) -> bool {
        proc_stat(self.pid).is_some_and(|(state, started)| started == self.started && state != 'Z' && state != 'X')
    }

    /// SIGTERM, then wait up to `grace` for it to end.
    #[cfg(target_os = "linux")]
    fn terminate(&self, grace: Duration) -> Stopped {
        if !self.alive() {
            return Stopped::AlreadyEnded;
        }
        let Ok(pid) = i32::try_from(self.pid) else { return Stopped::NotAsked };
        // SAFETY: kill(2) with a pid checked to be the app's own process
        // just above (its start time unchanged), and a constant signal.
        if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
            return if self.alive() { Stopped::NotAsked } else { Stopped::AlreadyEnded };
        }
        let asked = Instant::now();
        while asked.elapsed() < grace {
            if !self.alive() {
                return Stopped::Graceful { after: asked.elapsed() };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.alive() {
            Stopped::Forced { grace }
        } else {
            Stopped::Graceful { after: asked.elapsed() }
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn terminate(&self, _grace: Duration) -> Stopped {
        Stopped::NotAsked
    }
}

/// A process's state letter and start time (`/proc/<pid>/stat` fields 3
/// and 22), read after the command name's last `)`.
#[cfg(target_os = "linux")]
fn proc_stat(pid: u32) -> Option<(char, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some((fields.first()?.chars().next()?, fields.get(19)?.parse().ok()?))
}
