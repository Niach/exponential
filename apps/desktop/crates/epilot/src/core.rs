//! Computer use's core: every rule of the foreground in one place, the same
//! code on every platform (the backends only drive and capture).
//!
//! - **The switch.** The device's Computer use switch: on, runs get grants
//!   ([`crate::grant`]); off ([`crate::shutdown`]), every grant ends, a call
//!   in flight stops and the person's input is theirs again.
//! - **Agent space only.** The device's Work screen pick `space`
//!   ([`crate::work_screen::SPACE_PICK`]): no run works on the person's
//!   screen; a space run's `use_screen` is refused and nothing is asked.
//! - **Stop.** [`Hosts::stop`]: the person stopped a chat: its call in
//!   flight stops and its use of the person's screen ends until its next turn.
//! - **The states.** [`State`]: Off (the switch), Idle, Acting (the banner is
//!   up: an agent looks at or drives the person's screen).
//! - **The banner and Esc.** No call reaches the person's screen unless the
//!   banner is on it ([`Host::present`], #EXP-2842); a driving call holds the
//!   person's keyboard and pointer, and Esc takes them back (the run's calls
//!   answer [`tools::ABORTED`] until its next turn).
//!
//! The lock (the person's keyboard and pointer taken, see `backend`) engages
//! on a run's first DRIVING call (`work_screen::drives`; a look or a wait
//! never takes or renews it, #EXP-1898) and stays while runs keep driving: a
//! model thinks for seconds between a screenshot and the click it decides
//! on. It releases when every run that used it has ended, after [`IDLE`]
//! without a call, or on Esc.
//!
//! Exponential Desktop's agent spaces are the background: a space run has a
//! host of its own ([`Target::Space`]), no lock, no banner. Until the
//! compositor's own gate lands (#EXP-2898 PR 2), eDE also wants its
//! `confirm_screen_run` answered before a run touches the person's screen:
//! [`Hosts`] asks it once per run, and only there ([`backend::confirms_screen_runs`]).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::backend::{self, LockGuard, Target};
use crate::server::ToolHost;
use crate::tools;

/// A lock nobody has used for this long releases itself.
pub(crate) const IDLE: Duration = Duration::from_secs(30);
const JANITOR_TICK: Duration = Duration::from_millis(500);
/// How long a run's end waits for its call in flight to return (the tools
/// poll the stop between steps): a call stuck in the OS must not keep the
/// person's input locked.
const END_WAIT: Duration = Duration::from_secs(5);

/// What a call answers when its run ended, or the switch went off, under it.
pub(crate) const ENDED: &str = "Computer use ended for this session (the session ended or the switch was turned off): the call was stopped and nothing more was done.";

/// #EDE-69: what a call answers when the person stopped its turn.
pub(crate) const CANCELLED: &str = "The person stopped this turn: the call was stopped and nothing more was done.";

pub(crate) type Presence = Arc<dyn Fn(Option<Banner>) + Send + Sync>;

/// #EXP-2842: how long a screen call waits for the banner to be on screen
/// before it is refused (the IDE reads its window every 400 ms).
pub(crate) const BANNER_WAIT: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };

/// #EXP-2842: what the banner shows (`computer-use-banner.json`), and the
/// way its observer says whether it is on the person's screen. A screen call
/// waits for that word ([`Host::present`]); a banner never confirmed means
/// no call reaches the screen.
#[derive(Clone)]
pub struct Banner {
    /// The session's label (may be empty: the title stands alone).
    pub label: String,
    /// The person's keyboard and pointer are held: Esc aborts. Without the
    /// hold the run only looks, and the bar shows no Esc.
    pub holds: bool,
    host: Weak<Host>,
    shown: u64,
}

impl Banner {
    /// The observer's word: this banner is (`true`) or is not on the
    /// person's screen now. Say it again whenever it changes; a word for a
    /// banner that was taken down since is dropped.
    pub fn visible(&self, on_screen: bool) {
        if let Some(host) = self.host.upgrade() {
            host.banner_visible(self.shown, on_screen);
        }
    }
}

impl std::fmt::Debug for Banner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Banner").field("label", &self.label).field("holds", &self.holds).field("shown", &self.shown).finish()
    }
}

/// #EXP-2842: the banner, apart from the hold: every screen call raises it,
/// looking included; it goes [`IDLE`] after the last one (or with the
/// hold, the runs' end, Esc, the switch).
#[derive(Default)]
struct BannerState {
    /// A screen call raised it.
    up: bool,
    /// The label of the run that raised it.
    label: String,
    /// Screen calls inside [`Host::present`] or after it, not returned yet.
    calls: usize,
    last_call: Option<Instant>,
    /// Runs that called while it was up.
    users: HashSet<String>,
    /// The number of the banner told now (`None` = none is shown).
    shown: Option<u64>,
    /// The number the observer confirmed on screen.
    visible: Option<u64>,
}

/// What [`Host::tell`] told last.
#[derive(Default)]
struct Told {
    shown: bool,
    /// Counts each banner (each time one goes up after none).
    number: u64,
}
pub(crate) type AbortHook = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct LockState {
    held: Option<Box<dyn LockGuard>>,
    /// What the banner says: the label of the run that engaged it.
    label: String,
    last_used: Option<Instant>,
    /// A call that leased it is still running: the janitor leaves it alone
    /// however long the call takes (#EXP-1893).
    in_call: bool,
    /// Runs that called while this lock was held (all aborted by one Esc).
    users: HashSet<String>,
    /// Counts every engage and release (#EXP-1920: a copy mark is good
    /// only under the hold it was armed under).
    seq: u64,
}

/// A hold taken out of [`LockState`].
struct Taken {
    guard: Box<dyn LockGuard>,
    users: HashSet<String>,
}

/// What stops a run's calls in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
enum Stop {
    #[default]
    No,
    /// #EDE-69: the person stopped the turn: these calls only.
    Cancelled,
    /// The run ended, or the switch went off.
    Ended,
}

impl Stop {
    fn text(self) -> &'static str {
        if self == Stop::Cancelled { CANCELLED } else { ENDED }
    }
}

/// The calls inside [`Host::call_on`] (#EXP-1894).
#[derive(Default)]
struct Calls {
    /// Per run: its calls, queued ones included, and what told them to stop.
    pending: HashMap<String, (usize, Stop)>,
    /// The run whose call drives right now.
    running: Option<String>,
    /// The runs with a live grant ([`Host::admit`]); a call of any other
    /// answers [`ENDED`] (#EXP-1898).
    granted: HashSet<String>,
}

/// One call from its arrival to its return.
struct Arrived<'a>(&'a Host, &'a str);

impl Drop for Arrived<'_> {
    fn drop(&mut self) {
        let mut calls = self.0.in_flight.lock().unwrap();
        if let Some(pending) = calls.pending.get_mut(self.1) {
            pending.0 -= 1;
            if pending.0 == 0 {
                calls.pending.remove(self.1);
            }
        }
    }
}

/// #EXP-2842: a screen call under the banner, until it returns.
struct Presented<'a>(&'a Host);

impl Drop for Presented<'_> {
    fn drop(&mut self) {
        let mut banner = self.0.banner.lock().unwrap();
        banner.calls -= 1;
        banner.last_call = Some(Instant::now());
    }
}

/// #EXP-2842: the refusal kind of a screen call whose banner never showed
/// (`computer-use-banner.json` `refusal`).
pub(crate) const BANNER_NOT_SHOWN: &str = "bannerNotShown";

/// The call that drives, until it returns.
struct Running<'a>(&'a Host);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.in_flight.lock().unwrap().running = None;
        self.0.returned.notify_all();
    }
}

/// The lead of a refused lock's answer.
const LOCK_REFUSED: &str = "Could not lock the person's input";

#[derive(Default)]
struct Run {
    aborted: bool,
    hook: Option<AbortHook>,
    /// The display the run works on (`tools::CallContext`).
    display: Option<usize>,
    /// #EDE-69: the display its last screenshot showed (its stable id).
    seen: Option<String>,
    /// `tools::CallContext::copy_mark` and the hold it was armed under
    /// ([`LockState::seq`]). #EXP-1920: good only while that hold lasts;
    /// once it went the person had their input back, and a changed
    /// clipboard is theirs.
    copy_mark: Option<(u64, u64)>,
}

/// Why a call did not get the lock.
#[derive(Debug)]
enum Refused {
    /// The person's Esc aborted the run before the lease.
    Aborted,
    /// The run ended, or its turn was stopped, before the lease.
    Stopped(Stop),
    /// The OS refused the lock.
    Os(String),
}

#[derive(Default)]
pub(crate) struct Host {
    /// Held for a whole DRIVING call: they queue, so two runs (or one run's
    /// parallel calls) never drive the one pointer, keyboard and clipboard
    /// at the same time (#EXP-1893). A look or a wait is not in the queue
    /// (#EXP-1898).
    calls: Mutex<()>,
    lock: Mutex<LockState>,
    runs: Mutex<HashMap<String, Run>>,
    presence: Mutex<Option<Presence>>,
    /// What the banner heard last; held while it hears.
    announced: Mutex<Told>,
    /// #EXP-2842: the banner, apart from the hold.
    banner: Mutex<BannerState>,
    /// The observer confirmed (or withdrew) a banner on screen.
    banner_seen: Condvar,
    in_flight: Mutex<Calls>,
    /// The running call returned.
    returned: Condvar,
    janitor: Mutex<bool>,
    /// For the lock's Esc callback.
    weak: Mutex<Weak<Host>>,
    /// Whose input this host's lock takes (#EXP-1924): everything above is
    /// this target's alone.
    target: Target,
    /// Told each run the person's Esc aborted ([`Hosts`] drops its yes
    /// for their screen).
    on_abort: Mutex<Option<Arc<dyn Fn(&str) + Send + Sync>>>,
}

impl Host {
    /// The person's seat's host.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn new() -> Arc<Host> {
        Host::on(Target::Person)
    }

    /// `target`'s host.
    pub(crate) fn on(target: Target) -> Arc<Host> {
        let host = Arc::new(Host { target, ..Host::default() });
        *host.weak.lock().unwrap() = Arc::downgrade(&host);
        // A test's banner is on screen the moment it is told (the tests of
        // #EXP-2842 set one that is not).
        #[cfg(test)]
        host.set_presence(Arc::new(|banner: Option<Banner>| {
            if let Some(banner) = banner {
                banner.visible(true);
            }
        }));
        host
    }

    pub(crate) fn set_presence(&self, presence: Presence) {
        *self.presence.lock().unwrap() = Some(presence);
        self.tell();
    }

    /// Tell the banner what it is now: shown while a screen call raised it
    /// or the hold lasts (with the hold's label), else gone. The changes
    /// happen under their own mutexes and are told outside them, so this
    /// reads the state afresh under [`Host::announced`]: whoever tells last
    /// tells what is, never an older change (#EXP-1894).
    fn tell(&self) {
        let mut told = self.announced.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let held = {
            let lock = self.lock.lock().unwrap();
            lock.held.as_ref().map(|_| lock.label.clone())
        };
        let banner = {
            let mut banner = self.banner.lock().unwrap();
            let label = held.clone().or_else(|| banner.up.then(|| banner.label.clone()));
            match label {
                Some(label) => {
                    if !told.shown {
                        told.shown = true;
                        told.number += 1;
                    }
                    banner.shown = Some(told.number);
                    Some(Banner { label, holds: held.is_some(), host: self.weak.lock().unwrap().clone(), shown: told.number })
                }
                None => {
                    told.shown = false;
                    banner.shown = None;
                    banner.visible = None;
                    None
                }
            }
        };
        self.banner_seen.notify_all();
        if banner.is_none() {
            crate::work_screen::set_banner(self.target, None);
        }
        let presence = self.presence.lock().unwrap().clone();
        if let Some(presence) = presence {
            presence(banner);
        }
    }

    /// #EXP-2842: the observer's word on banner number `shown`.
    fn banner_visible(&self, shown: u64, on_screen: bool) {
        let mut banner = self.banner.lock().unwrap();
        if banner.shown != Some(shown) {
            return;
        }
        let now = on_screen.then_some(shown);
        if banner.visible != now {
            log::info!("[computer] the banner is {}", if on_screen { "on screen" } else { "not on screen" });
        }
        banner.visible = now;
        drop(banner);
        self.banner_seen.notify_all();
    }

    /// #EXP-2842: whether the banner is on the person's screen now.
    pub(crate) fn banner_on_screen(&self) -> bool {
        let banner = self.banner.lock().unwrap();
        banner.shown.is_some() && banner.visible == banner.shown
    }

    /// #EXP-2842: raise the banner for `session_id`'s screen call and wait
    /// until it is on the person's screen ([`BANNER_WAIT`] at most): the
    /// call reaches the screen only then. The returned guard counts the
    /// call until it returns (the banner's idle clock starts there).
    fn present(&self, session_id: &str, label: &str) -> Result<Presented<'_>, Value> {
        let raised = {
            let mut banner = self.banner.lock().unwrap();
            banner.calls += 1;
            banner.last_call = Some(Instant::now());
            banner.users.insert(session_id.to_string());
            let raised = !banner.up;
            if raised {
                banner.up = true;
                banner.label = label.to_string();
            }
            raised
        };
        let presented = Presented(self);
        if raised {
            self.tell();
            self.start_janitor();
        }
        let deadline = Instant::now() + BANNER_WAIT;
        let mut banner = self.banner.lock().unwrap();
        loop {
            if banner.shown.is_some() && banner.visible == banner.shown {
                return Ok(presented);
            }
            if let Some(stop) = self.stop(session_id) {
                return Err(tools::error(stop.text()));
            }
            if self.aborted(session_id) {
                return Err(tools::error(tools::ABORTED));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            banner = self.banner_seen.wait_timeout(banner, left.min(Duration::from_millis(100))).unwrap().0;
        }
        drop(banner);
        log::warn!("[computer] the banner is not on screen: a screen call of session {session_id} was refused");
        let mut answer = tools::error(crate::notice::refusal());
        answer["structuredContent"] = json!({ "refusal": "banner", "kind": BANNER_NOT_SHOWN });
        Err(answer)
    }

    /// #EXP-2842: the banner goes (the hold, if any, decides on its own).
    fn take_banner(&self, only_idle_at: Option<Instant>) {
        let gone = {
            let mut banner = self.banner.lock().unwrap();
            let idle = match only_idle_at {
                None => true,
                Some(now) => banner.calls == 0 && banner.last_call.is_none_or(|at| now.saturating_duration_since(at) > IDLE),
            };
            if banner.up && idle {
                banner.up = false;
                banner.users.clear();
                true
            } else {
                false
            }
        };
        if gone {
            self.tell();
        }
    }

    /// Whether the person's input is taken right now.
    pub(crate) fn engaged(&self) -> bool {
        self.lock.lock().unwrap().held.is_some()
    }

    /// The run got its grant (`crate::grant`): its calls run until its end
    /// or the switch going off ([`Host::stop_calls`]).
    pub(crate) fn admit(&self, session_id: &str) {
        self.in_flight.lock().unwrap().granted.insert(session_id.to_string());
    }

    pub(crate) fn set_hook(&self, session_id: &str, hook: AbortHook) {
        self.runs.lock().unwrap().entry(session_id.to_string()).or_default().hook = Some(hook);
    }

    /// The run's abort hook, when it has one.
    fn hook_of(&self, session_id: &str) -> Option<AbortHook> {
        self.runs.lock().unwrap().get(session_id).and_then(|run| run.hook.clone())
    }

    /// Whether the run holds a live grant here.
    fn admitted(&self, session_id: &str) -> bool {
        self.in_flight.lock().unwrap().granted.contains(session_id)
    }

    /// A new turn of the run: the person spoke again, an earlier Esc is
    /// answered.
    pub(crate) fn turn_started(&self, session_id: &str) {
        if let Some(run) = self.runs.lock().unwrap().get_mut(session_id) {
            run.aborted = false;
        }
    }

    fn aborted(&self, session_id: &str) -> bool {
        self.runs.lock().unwrap().get(session_id).is_some_and(|run| run.aborted)
    }

    /// Hold the lock for `session_id`'s call, until the call's end
    /// ([`Host::call_on`]): engage it if nobody does. Answers the hold's
    /// [`LockState::seq`].
    fn lease(&self, session_id: &str, label: &str, backend: &dyn backend::Backend) -> Result<u64, Refused> {
        let mut lock = self.lock.lock().unwrap();
        // Read under the lock's mutex, where `abort` writes it: an Esc that
        // landed since the call's first check never gets the lock re-taken.
        if self.aborted(session_id) {
            return Err(Refused::Aborted);
        }
        if let Some(stop) = self.stop(session_id) {
            return Err(Refused::Stopped(stop));
        }
        let engaged = if lock.held.is_none() {
            let weak = self.weak.lock().unwrap().clone();
            let guard = backend.lock(Box::new(move || {
                if let Some(host) = weak.upgrade() {
                    host.abort();
                }
            }));
            lock.held = Some(guard.map_err(Refused::Os)?);
            lock.label = label.to_string();
            lock.users.clear();
            lock.seq += 1;
            true
        } else {
            false
        };
        lock.last_used = Some(Instant::now());
        lock.in_call = true;
        lock.users.insert(session_id.to_string());
        let seq = lock.seq;
        drop(lock);
        if engaged {
            // #ERR-33: the session's id, never its label (a title: the
            // breadcrumbs of a report carry this line).
            log::info!("[computer] input locked for session {session_id}");
            self.tell();
            self.start_janitor();
        }
        Ok(seq)
    }

    /// Take the lock out of `lock`, under its mutex (whoever decides the
    /// release does it there: a run leasing meanwhile engages anew);
    /// `None` when nothing was held. [`Host::released`] follows.
    fn take(lock: &mut LockState) -> Option<Taken> {
        let guard = lock.held.take()?;
        let users = std::mem::take(&mut lock.users);
        lock.last_used = None;
        lock.in_call = false;
        lock.seq += 1;
        Some(Taken { guard, users })
    }

    /// The lock went ([`Host::take`]): say so.
    fn released(&self, _taken: &Taken) {
        log::info!("[computer] input unlocked");
        self.tell();
    }

    /// Whether `session_id`'s end told its calls to stop.
    /// What told the run's calls in flight to stop.
    fn stop(&self, session_id: &str) -> Option<Stop> {
        self.in_flight.lock().unwrap().pending.get(session_id).map(|pending| pending.1).filter(|stop| *stop != Stop::No)
    }

    /// The run ended under its call.
    fn ended(&self, session_id: &str) -> bool {
        self.stop(session_id) == Some(Stop::Ended)
    }

    /// #EDE-69: the person stopped the run's turn: its calls in flight stop
    /// like on Esc. No wait: the hold stays, so nothing goes from under them.
    pub(crate) fn turn_cancelled(&self, session_id: &str) {
        if let Some(pending) = self.in_flight.lock().unwrap().pending.get_mut(session_id) {
            pending.1 = pending.1.max(Stop::Cancelled);
        }
    }

    /// #EXP-1894: tell `session_id`'s calls (every run's with `None`) to
    /// stop: the one driving reads it between its steps
    /// (`tools::CallContext::interrupted`), a queued one answers
    /// [`ENDED`] and does nothing. Returns once the driving one returned,
    /// so the hold never goes from under an action; [`END_WAIT`] at most.
    fn stop_calls(&self, session_id: Option<&str>) {
        let ours = |id: &String| session_id.is_none_or(|session_id| session_id == id);
        let mut calls = self.in_flight.lock().unwrap();
        // The grant goes with the stop, under one mutex: a call arriving
        // from here on answers the end and does nothing (#EXP-1898).
        calls.granted.retain(|id| !ours(id));
        for (id, pending) in calls.pending.iter_mut() {
            if ours(id) {
                pending.1 = Stop::Ended;
            }
        }
        let (_calls, wait) =
            self.returned.wait_timeout_while(calls, END_WAIT, |calls| calls.running.as_ref().is_some_and(ours)).unwrap();
        if wait.timed_out() {
            log::warn!("[computer] a call did not stop within {END_WAIT:?} of its run's end");
        }
    }

    /// The person pressed Esc (on the lock's thread; a hold that died
    /// reads the same): unlock, abort every run that used it, interrupt
    /// their turns.
    pub(crate) fn abort(&self) {
        let (taken, hooks) = {
            let mut lock = self.lock.lock().unwrap();
            let Some(taken) = Self::take(&mut lock) else { return };
            // Marked before the lock's mutex goes: `lease` reads it there.
            let mut runs = self.runs.lock().unwrap();
            let hooks: Vec<AbortHook> = taken
                .users
                .iter()
                .filter_map(|session_id| {
                    let run = runs.entry(session_id.clone()).or_default();
                    run.aborted = true;
                    run.hook.clone()
                })
                .collect();
            (taken, hooks)
        };
        self.released(&taken);
        // #EXP-2842: Esc stops what looks too: the banner goes with the hold.
        self.take_banner(None);
        let Taken { guard, users, .. } = taken;
        // Releasing on the lock's own thread: the guard must not join it.
        drop(guard);
        log::warn!("[computer] Esc: computer use aborted for {} run(s)", users.len());
        let on_abort = self.on_abort.lock().unwrap().clone();
        if let Some(on_abort) = on_abort {
            for user in &users {
                on_abort(user);
            }
        }
        for hook in hooks {
            hook();
        }
    }

    /// The run ended: its call in flight stops first ([`Host::stop_calls`]),
    /// then its abort state goes, and the lock with it when it was the last
    /// user.
    pub(crate) fn end(&self, session_id: &str) {
        self.stop_calls(Some(session_id));
        // #EXP-1925: the run's own desktop grant goes with it.
        backend::end_run(self.target, session_id);
        self.runs.lock().unwrap().remove(session_id);
        let taken = {
            let mut lock = self.lock.lock().unwrap();
            lock.users.remove(session_id);
            if lock.users.is_empty() {
                Self::take(&mut lock)
            } else {
                None
            }
        };
        if let Some(taken) = taken {
            self.released(&taken);
        }
        // #EXP-2842: the banner goes with its last run.
        let last = {
            let mut banner = self.banner.lock().unwrap();
            banner.users.remove(session_id);
            banner.users.is_empty()
        };
        if last && !self.engaged() {
            self.take_banner(None);
        }
    }

    /// #EXP-1514 (row 11): the Work screen became Agent space only: the
    /// person's hold goes now, not after [`IDLE`], once the driving call in
    /// flight returned (its next step would be undone by a release under
    /// it); the runs are not aborted, their next seat call is refused
    /// `spaceOnly` by the gate.
    pub(crate) fn release_hold(&self) {
        let _driving = self.calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let taken = Self::take(&mut self.lock.lock().unwrap());
        if let Some(taken) = taken {
            self.released(&taken);
        }
        self.take_banner(None);
    }

    /// The switch turned off: every call stops, then everything goes.
    pub(crate) fn shutdown(&self) {
        self.stop_calls(None);
        self.runs.lock().unwrap().clear();
        let taken = Self::take(&mut self.lock.lock().unwrap());
        if let Some(taken) = taken {
            self.released(&taken);
        }
        self.take_banner(None);
    }

    /// One thread for the host's lifetime: releases a lock idle past [`IDLE`].
    fn start_janitor(&self) {
        let mut started = self.janitor.lock().unwrap();
        if *started {
            return;
        }
        *started = true;
        let weak = self.weak.lock().unwrap().clone();
        let _ = std::thread::Builder::new().name("computer-use-idle".into()).spawn(move || loop {
            std::thread::sleep(JANITOR_TICK);
            let Some(host) = weak.upgrade() else { return };
            host.sweep(Instant::now());
        });
    }

    /// The janitor's tick at `now`: never during a call, however long.
    fn sweep(&self, now: Instant) {
        let taken = {
            let mut lock = self.lock.lock().unwrap();
            if !lock.in_call && lock.last_used.is_some_and(|at| now.saturating_duration_since(at) > IDLE) {
                Self::take(&mut lock)
            } else {
                None
            }
        };
        if let Some(taken) = taken {
            self.released(&taken);
        }
        // #EXP-2842: the banner, after the hold: never while a call runs.
        if !self.engaged() {
            self.take_banner(Some(now));
        }
    }

    /// One call on `backend` (the OS's, a fake in tests).
    fn call_on(&self, backend: &dyn backend::Backend, session_id: &str, label: &str, name: &str, arguments: Value) -> Value {
        {
            let mut calls = self.in_flight.lock().unwrap();
            // #EXP-1898: admitted by the HTTP layer just before the run's
            // grant went, here after its end.
            if !calls.granted.contains(session_id) {
                return tools::error(ENDED);
            }
            // Counted from here, so the run's end reaches it while it queues.
            calls.pending.entry(session_id.to_string()).or_default().0 += 1;
        }
        let _arrived = Arrived(self, session_id);
        // #EXP-1898: a look or a wait reads, it does not drive: no queue,
        // no hold, and the run's end does not wait for it.
        let drives = crate::work_screen::drives(name);
        // One driving call at a time; a panic in an earlier call must not
        // end computer use for good.
        let _queued = drives.then(|| self.calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        // The run ended while this call queued; else it drives from here,
        // and the run's end waits for it (dropped before `_queued`).
        let _running = {
            let mut calls = self.in_flight.lock().unwrap();
            if let Some((_, stop)) = calls.pending.get(session_id).filter(|pending| pending.1 != Stop::No) {
                return tools::error(stop.text());
            }
            drives.then(|| {
                calls.running = Some(session_id.to_string());
                Running(self)
            })
        };
        // Esc while this call queued.
        if self.aborted(session_id) {
            return tools::error(tools::ABORTED);
        }
        // NEW-59: the lock engages only once the work-screen gate let the
        // call through: a refusal leaves the person's input alone.
        // #EXP-1920: the hold as it is now; the run's copy mark is good
        // only when it was armed under this very hold.
        let hold = {
            let lock = self.lock.lock().unwrap();
            lock.held.as_ref().map(|_| lock.seq)
        };
        let (mut display, armed) =
            self.runs.lock().unwrap().get(session_id).map(|run| (run.display, run.copy_mark)).unwrap_or_default();
        let mut seen = self.runs.lock().unwrap().get(session_id).and_then(|run| run.seen.clone());
        let mut copy_mark = armed.filter(|(_, under)| hold == Some(*under)).map(|(mark, _)| mark);
        let leased = std::cell::Cell::new(None);
        let engage = || {
            // #EDE-126: a space has no person to hold out: no lock, no
            // hold thread, no Esc. Only the run's end stops it.
            if self.target != Target::Person {
                return self.stop(session_id).map_or(Ok(()), |stop| Err(stop.text().to_string()));
            }
            let seq = self.lease(session_id, label, backend).map_err(|refused| match refused {
                Refused::Aborted => tools::ABORTED.to_string(),
                Refused::Stopped(stop) => stop.text().to_string(),
                Refused::Os(reason) => {
                    format!("{LOCK_REFUSED} ({reason}); nothing was done. Tell them and try again.")
                }
            })?;
            leased.set(Some(seq));
            // The hold went and came back since the mark was read above.
            if name == "read_clipboard" && hold.is_some_and(|hold| hold != seq) {
                return Err(tools::READ_REFUSED.to_string());
            }
            Ok(())
        };
        // #EXP-2842: the banner on the person's screen before the call
        // reaches it; it counts the call until the call returns.
        let presented = std::cell::RefCell::new(Vec::new());
        let present = || {
            if self.target != Target::Person {
                return Ok(());
            }
            presented.borrow_mut().push(self.present(session_id, label)?);
            Ok(())
        };
        // The person's Esc, or the run's end (#EXP-1894).
        let interrupted = || self.aborted(session_id) || self.stop(session_id).is_some();
        let mut ctx = tools::CallContext {
            interrupted: &interrupted,
            display: &mut display,
            seen: &mut seen,
            copy_mark: &mut copy_mark,
            picked: crate::work_screen::picked(self.target),
            engage: &engage,
            present: &present,
        };
        let result = tools::call(backend, name, &arguments, &mut ctx);
        // An ended run keeps no state.
        if !self.ended(session_id) {
            let mut runs = self.runs.lock().unwrap();
            let run = runs.entry(session_id.to_string()).or_default();
            run.display = display;
            // A driving call beside a look never takes back what it showed.
            if !drives {
                run.seen = seen;
            }
            // A look runs beside the run's driving call: the mark is not its.
            if drives {
                let under = leased.get().or(hold).unwrap_or_default();
                run.copy_mark = copy_mark.map(|mark| (mark, under));
            }
        }
        // #EXP-1920: a paste or a copy changes the clipboard and leaves the
        // person's on it: no other run's mark may read that as its own copy.
        if matches!(name, "paste_text" | "copy_selection") {
            for (other, run) in self.runs.lock().unwrap().iter_mut() {
                if other != session_id {
                    run.copy_mark = None;
                }
            }
        }
        // The driving call is over: the idle clock starts now.
        if drives {
            let mut lock = self.lock.lock().unwrap();
            lock.in_call = false;
            if !interrupted() {
                lock.last_used = Some(Instant::now());
            }
        }
        if let Some(stop) = self.stop(session_id).filter(|stop| *stop == Stop::Ended || !self.aborted(session_id)) {
            return tools::error(stop.text());
        }
        // Esc during the action: what it did is moot, the answer is the abort.
        if interrupted() {
            return tools::error(tools::ABORTED);
        }
        result
    }
}

impl ToolHost for Host {
    fn tools(&self) -> Result<Value, String> {
        Ok(tools::list())
    }

    fn call(&self, session_id: &str, label: &str, name: &str, arguments: Value) -> Value {
        if self.aborted(session_id) {
            return tools::error(tools::ABORTED);
        }
        if !self.in_flight.lock().unwrap().granted.contains(session_id) {
            return tools::error(ENDED);
        }
        let backend = match backend::open(self.target, Some(session_id)) {
            Ok(backend) => backend,
            Err(reason) => {
                let mut answer = tools::error(reason);
                answer["structuredContent"] = json!({ "refusal": "unavailable" });
                return answer;
            }
        };
        self.call_on(&*backend, session_id, label, name, arguments)
    }

    fn end(&self, session_id: &str) {
        Host::end(self, session_id);
    }
}

/// Computer use as the endpoint sees it: off, idle, or acting on the
/// person's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The switch is off.
    Off,
    /// On, and nothing is on the person's screen.
    Idle,
    /// An agent looks at or drives the person's screen (the banner is up).
    Acting,
}

/// Every target's host, made on its first run, and each run's target
/// (#EXP-1924): the endpoint's [`ToolHost`]; a call or an end goes to the
/// run's target's host only. A space run that switched to the person's
/// screen (`use_screen`) has the person's host too, and its calls go there
/// until it switches back.
#[derive(Default)]
pub(crate) struct Hosts {
    hosts: Mutex<HashMap<Target, Arc<Host>>>,
    runs: Mutex<HashMap<String, Target>>,
    /// The banner: the person's seat's ([`Host::set_presence`]).
    presence: Mutex<Option<Presence>>,
    /// The last [`Target::Space`] number handed out.
    spaces: std::sync::atomic::AtomicU32,
    /// Each run's use of the person's screen.
    screens: Arc<Mutex<HashMap<String, Screen>>>,
    /// Who answers eDE's question; `None` = this machine's desktop.
    gate: Mutex<Option<Arc<dyn Gate>>>,
    /// A test's Work screen pick (`Some(None)` = Auto), instead of the
    /// process's.
    #[cfg(test)]
    pick: Mutex<Option<Option<String>>>,
}

/// One run and the person's screen.
#[derive(Default)]
struct Screen {
    /// eDE's yes, for this question id (eDE only).
    yes: Option<String>,
    /// Closed until the chat's next turn, and why (a no, the person's Stop,
    /// the desktop ending the yes).
    closed: Option<String>,
    /// A space run's calls go to the person's screen now.
    on_person: bool,
    /// The open question's stop (the run's end, the person's Stop).
    asking: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// eDE's question before a run touches the person's screen (until #EXP-2898
/// PR 2 replaces it with the compositor's own gate); a stand-in in tests.
pub(crate) trait Gate: Send + Sync {
    /// Whether this desktop asks at all (Exponential Desktop).
    fn needed(&self) -> bool;
    /// Ask whether `session`'s run (question id `run`, a fresh one per
    /// question) may use the person's screen; blocks until the answer or
    /// `cancelled`. `Err` = the refusal the agent reads.
    fn ask(&self, session: &str, run: &str, label: &str, cancelled: &dyn Fn() -> bool) -> Result<(), String>;
    /// That yes ends; the desktop drops it too.
    fn end(&self, session: &str, run: &str);
}

/// This machine's desktop.
struct Desktop;

impl Gate for Desktop {
    fn needed(&self) -> bool {
        backend::confirms_screen_runs()
    }

    fn ask(&self, session: &str, run: &str, label: &str, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        backend::confirm_screen_run(session, run, label, cancelled)
    }

    fn end(&self, session: &str, _run: &str) {
        backend::end_screen_run(session);
    }
}

/// A run with no agent space to go back to.
const NO_SPACE_OF_ITS_OWN: &str = "This run has no agent space: it works on the person's screen, where this device's Work screen setting placed it.";
/// Agent space only.
pub(crate) const SPACE_ONLY: &str = "This device's Work screen is set to Agent space only: no run works on the person's screen here, and nothing was asked. Keep working in your agent space; only the person can change that setting.";
/// The person's screen is closed to the run until the chat's next turn.
pub(crate) const CLOSED: &str = "The person's screen is closed to this run until the chat's next turn (they took it back, or their desktop ended or refused it). Nothing was done; tell them what you need.";
const ON_PERSON: &str = "You now work on the person's own screen. Every coordinate is in your next screenshot's pixels, so take one first. Their keyboard and pointer are held only while you act; Esc gives them back. Call use_screen with screen \"space\" to go back to your agent space; launch_app works only there.";
const IN_SPACE: &str = "You work in your agent space again. Take a screenshot before you act.";

/// A space run's `use_screen` tool.
pub(crate) fn use_screen_tool() -> Value {
    json!({
        "name": "use_screen",
        "description": "Choose where your next calls work. You start in your agent space. Only when the task is about the person's own screen (they ask you to look at or act on what they see), switch to \"person\". \"space\" goes back.",
        "inputSchema": { "type": "object", "properties": {
            "screen": { "type": "string", "enum": ["person", "space"], "description": "\"person\" = the person's own screen, \"space\" = your agent space" } },
            "required": ["screen"] }
    })
}

impl Hosts {
    fn host(&self, target: Target) -> Arc<Host> {
        if let Some(host) = self.hosts.lock().unwrap().get(&target) {
            return host.clone();
        }
        let (host, made) = match self.hosts.lock().unwrap().entry(target) {
            std::collections::hash_map::Entry::Occupied(host) => (host.get().clone(), false),
            std::collections::hash_map::Entry::Vacant(slot) => (slot.insert(Host::on(target)).clone(), true),
        };
        // Told outside the map's mutex: the banner may read the host.
        if made && target == Target::Person {
            // The person's Esc ends a run's yes; the desktop is told off
            // the lock's thread.
            let (screens, gate) = (self.screens.clone(), self.gate());
            *host.on_abort.lock().unwrap() = Some(Arc::new(move |session_id: &str| {
                let yes = screens.lock().unwrap().get_mut(session_id).and_then(|screen| {
                    screen.on_person = false;
                    screen.yes.take()
                });
                if let Some(run) = yes {
                    let (gate, session) = (gate.clone(), session_id.to_string());
                    let _ = std::thread::Builder::new().name("computer-use-yes-end".into()).spawn(move || gate.end(&session, &run));
                }
            }));
            if let Some(presence) = self.presence.lock().unwrap().clone() {
                host.set_presence(presence);
            }
        }
        host
    }

    fn home(&self, session_id: &str) -> Option<Target> {
        self.runs.lock().unwrap().get(session_id).copied()
    }

    /// Where the run's calls go now: its own target, or the person's
    /// screen for a space run switched to it.
    fn current(&self, session_id: &str, home: Target) -> Target {
        if home != Target::Person && self.screens.lock().unwrap().get(session_id).is_some_and(|screen| screen.on_person) {
            Target::Person
        } else {
            home
        }
    }

    /// The host the run's calls go to now; `None` = never admitted.
    #[cfg(test)]
    fn of(&self, session_id: &str) -> Option<Arc<Host>> {
        let home = self.home(session_id)?;
        Some(self.host(self.current(session_id, home)))
    }

    /// Every host the run holds a grant on: its own, and the person's once
    /// a space run switched there.
    fn all_of(&self, session_id: &str) -> Vec<Arc<Host>> {
        let Some(home) = self.home(session_id) else { return Vec::new() };
        let mut hosts = vec![self.host(home)];
        if home != Target::Person {
            let person = self.hosts.lock().unwrap().get(&Target::Person).cloned();
            hosts.extend(person.filter(|person| person.admitted(session_id)));
        }
        hosts
    }

    /// The device's Work screen is Agent space only.
    fn space_only(&self) -> bool {
        #[cfg(test)]
        if let Some(pick) = self.pick.lock().unwrap().clone() {
            return pick.as_deref() == Some(crate::work_screen::SPACE_PICK);
        }
        crate::work_display().as_deref().map(str::trim) == Some(crate::work_screen::SPACE_PICK)
    }

    fn gate(&self) -> Arc<dyn Gate> {
        self.gate.lock().unwrap().clone().unwrap_or_else(|| Arc::new(Desktop))
    }

    /// The banner hears the person's seat's host (made here when it is not
    /// yet), at once with its state.
    pub(crate) fn set_presence(&self, presence: Presence) {
        *self.presence.lock().unwrap() = Some(presence.clone());
        let person = self.hosts.lock().unwrap().get(&Target::Person).cloned();
        match person {
            Some(person) => person.set_presence(presence),
            None => drop(self.host(Target::Person)),
        }
    }

    /// Idle or acting ([`State`]; the switch is the caller's).
    pub(crate) fn acting(&self) -> bool {
        self.hosts.lock().unwrap().get(&Target::Person).is_some_and(|host| host.engaged() || host.banner.lock().unwrap().up)
    }

    /// [`Host::admit`] on `target`'s host. A new grant is a new run: what
    /// the session's earlier run had of the person's screen is gone.
    pub(crate) fn admit(&self, session_id: &str, target: Target) {
        self.forget_screen(session_id);
        self.runs.lock().unwrap().insert(session_id.to_string(), target);
        self.host(target).admit(session_id);
    }

    /// #EDE-126: admit `session_id` as a space run: a target, and so a
    /// host, of its own; the one it has when it was admitted before.
    pub(crate) fn admit_space(&self, session_id: &str) -> Target {
        let known = self.runs.lock().unwrap().get(session_id).copied().filter(|target| *target != Target::Person);
        let target = known.unwrap_or_else(|| Target::Space(self.spaces.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1));
        self.admit(session_id, target);
        target
    }

    pub(crate) fn set_hook(&self, session_id: &str, hook: AbortHook) {
        for host in self.all_of(session_id) {
            host.set_hook(session_id, hook.clone());
        }
    }

    /// The chat's next turn: an Esc is answered, a closed screen opens again.
    pub(crate) fn turn_started(&self, session_id: &str) {
        if let Some(screen) = self.screens.lock().unwrap().get_mut(session_id) {
            screen.closed = None;
        }
        for host in self.all_of(session_id) {
            host.turn_started(session_id);
        }
    }

    /// The person stopped the chat: its call in flight stops, an open
    /// question closes, and the person's screen is closed to it until its
    /// next turn.
    pub(crate) fn stop(&self, session_id: &str) {
        for host in self.all_of(session_id) {
            host.turn_cancelled(session_id);
        }
        if self.home(session_id).is_some() {
            self.close_screen(session_id);
        }
    }

    /// [`Host::release_hold`] of the person's seat.
    pub(crate) fn release_person_hold(&self) {
        let person = self.hosts.lock().unwrap().get(&Target::Person).cloned();
        if let Some(person) = person {
            person.release_hold();
        }
    }

    pub(crate) fn shutdown(&self) {
        let screens: Vec<String> = self.screens.lock().unwrap().keys().cloned().collect();
        for session_id in screens {
            self.forget_screen(&session_id);
        }
        let hosts: Vec<Arc<Host>> = self.hosts.lock().unwrap().values().cloned().collect();
        for host in hosts {
            host.shutdown();
        }
    }

    /// Whether `session_id` is a run in an agent space (#EDE-126).
    fn in_space(&self, session_id: &str) -> bool {
        self.home(session_id).is_some_and(|target| target != Target::Person)
    }

    /// The run's screen state goes (its end, a new grant, the switch off):
    /// an open question closes, a yes ends at the desktop.
    fn forget_screen(&self, session_id: &str) {
        let Some(screen) = self.screens.lock().unwrap().remove(session_id) else { return };
        if let Some(asking) = screen.asking {
            asking.store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(run) = screen.yes {
            self.gate().end(session_id, &run);
        }
    }

    /// The person's screen closes to the run until the chat's next turn:
    /// its calls go back to its own target, an open question closes, a yes
    /// ends at the desktop.
    fn close_screen(&self, session_id: &str) {
        let (asking, yes) = {
            let mut screens = self.screens.lock().unwrap();
            let screen = screens.entry(session_id.to_string()).or_default();
            screen.on_person = false;
            screen.closed.get_or_insert_with(|| CLOSED.to_string());
            (screen.asking.take(), screen.yes.take())
        };
        if let Some(asking) = asking {
            asking.store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(run) = yes {
            self.gate().end(session_id, &run);
        }
    }

    /// What stands between the run's call and the person's screen: `None`
    /// = it may go on (the person's host still refuses Agent space only,
    /// an Esc, a locked screen). Only eDE asks, once per run; a no closes
    /// the screen until the chat's next turn.
    fn person_gate(&self, session_id: &str, label: &str) -> Option<Value> {
        // Closed (a Stop, a no) until the chat's next turn, on every desktop.
        if let Some(closed) = self.screens.lock().unwrap().get(session_id).and_then(|screen| screen.closed.clone()) {
            return Some(tools::error(closed));
        }
        let gate = self.gate();
        if !gate.needed() || self.space_only() {
            return None;
        }
        // An Esc answers until the run's next turn; nothing is asked meanwhile.
        if self.hosts.lock().unwrap().get(&Target::Person).is_some_and(|person| person.aborted(session_id)) {
            return None;
        }
        let (asking, run) = {
            let mut screens = self.screens.lock().unwrap();
            let screen = screens.entry(session_id.to_string()).or_default();
            if screen.yes.is_some() {
                return None;
            }
            if screen.asking.is_some() {
                return Some(tools::error("The person is being asked for their screen right now. Nothing was done; wait for their answer."));
            }
            let asking = Arc::new(std::sync::atomic::AtomicBool::new(false));
            screen.asking = Some(asking.clone());
            (asking, uuid::Uuid::new_v4().simple().to_string())
        };
        let stopped = || asking.load(std::sync::atomic::Ordering::Acquire);
        log::info!("[computer] asking the person for their screen for session {session_id}");
        let answer = gate.ask(session_id, &run, label, &stopped);
        let mut screens = self.screens.lock().unwrap();
        let mine = screens.get_mut(session_id).filter(|screen| screen.asking.as_ref().is_some_and(|a| Arc::ptr_eq(a, &asking)));
        match (mine, answer) {
            (Some(screen), Ok(())) if !stopped() => {
                screen.asking = None;
                screen.yes = Some(run);
                None
            }
            (Some(screen), Err(refusal)) if !stopped() => {
                screen.asking = None;
                screen.closed = Some(refusal.clone());
                Some(tools::error(refusal))
            }
            // The run ended, or the person stopped it, while the question waited.
            (_, answer) => {
                drop(screens);
                if answer.is_ok() {
                    gate.end(session_id, &run);
                }
                Some(tools::error(ENDED))
            }
        }
    }

    /// The `use_screen` tool: where a space run's next calls go.
    fn use_screen(&self, session_id: &str, label: &str, home: Target, arguments: &Value) -> Value {
        let said = |text: &str, on: &str| json!({ "content": [{ "type": "text", "text": text }], "structuredContent": { "screen": on } });
        match (home, arguments.get("screen").and_then(Value::as_str)) {
            (_, Some(screen)) if screen != "person" && screen != "space" => tools::error("`screen` must be \"person\" or \"space\"."),
            (_, None) => tools::error("`screen` must be \"person\" or \"space\"."),
            (Target::Person, Some("person")) => said("You already work on the person's screen.", "person"),
            (Target::Person, _) => tools::error(NO_SPACE_OF_ITS_OWN),
            (_, Some("space")) => {
                if let Some(screen) = self.screens.lock().unwrap().get_mut(session_id) {
                    screen.on_person = false;
                }
                said(IN_SPACE, "space")
            }
            (_, _) => {
                if self.space_only() {
                    let mut refused = tools::error(SPACE_ONLY);
                    refused["structuredContent"] = json!({ "refusal": "wrong_display", "kind": "spaceOnly", "work": [] });
                    return refused;
                }
                // An Esc answers until the run's next turn.
                if self.hosts.lock().unwrap().get(&Target::Person).is_some_and(|person| person.aborted(session_id)) {
                    return tools::error(tools::ABORTED);
                }
                if let Some(refused) = self.person_gate(session_id, label) {
                    return refused;
                }
                let person = self.host(Target::Person);
                person.admit(session_id);
                if let Some(hook) = self.host(home).hook_of(session_id) {
                    person.set_hook(session_id, hook);
                }
                // The run ended between the answer and here.
                if self.home(session_id).is_none() {
                    person.end(session_id);
                    return tools::error(ENDED);
                }
                self.screens.lock().unwrap().entry(session_id.to_string()).or_default().on_person = true;
                log::info!("[computer] session {session_id} works on the person's screen");
                said(ON_PERSON, "person")
            }
        }
    }
}

/// The desktop took the person's screen back from the run (the tray's
/// Stop, or eDE ending its yes: every such refusal names
/// `confirm_screen_run` or says "stopped by user").
fn taken_back(reply: &Value) -> bool {
    reply["isError"] == true && reply["content"][0]["text"].as_str().is_some_and(|text| text.contains("stopped by user") || text.contains("(confirm_screen_run)"))
}

/// #FEED-313: the run's last try at the screen, for its end's words: a
/// refusal of the screen itself (never a bad argument), or a call that worked.
fn note_reply(session_id: &str, name: &str, reply: &Value) {
    if reply["isError"] != true {
        if name != "wait" {
            crate::note_cannot_run(session_id, None);
        }
        return;
    }
    let text = reply["content"][0]["text"].as_str().unwrap_or_default();
    let refused = reply["structuredContent"]["refusal"].is_string() || text == tools::ABORTED || text.starts_with(LOCK_REFUSED);
    if refused {
        crate::note_cannot_run(session_id, Some(text));
    }
}

impl ToolHost for Hosts {
    fn tools(&self) -> Result<Value, String> {
        Ok(tools::list())
    }

    fn tools_for(&self, session_id: &str) -> Result<Value, String> {
        Ok(tools::list_for(self.in_space(session_id)))
    }

    fn instructions_for(&self, session_id: &str) -> Option<String> {
        self.in_space(session_id).then(|| crate::server::SPACE_INSTRUCTIONS.to_string())
    }

    fn call(&self, session_id: &str, label: &str, name: &str, arguments: Value) -> Value {
        let Some(home) = self.home(session_id) else { return tools::error(ENDED) };
        if name == "use_screen" {
            return self.use_screen(session_id, label, home, &arguments);
        }
        let target = self.current(session_id, home);
        if target == Target::Person {
            if let Some(refused) = self.person_gate(session_id, label) {
                return refused;
            }
        }
        let mut reply = self.host(target).call(session_id, label, name, arguments);
        if target == Target::Person && taken_back(&reply) {
            self.close_screen(session_id);
            reply = tools::error(CLOSED);
        }
        note_reply(session_id, name, &reply);
        reply
    }

    fn end(&self, session_id: &str) {
        self.forget_screen(session_id);
        // Forgotten first: a grant for the same id from here on is a new run.
        let target = self.runs.lock().unwrap().remove(session_id);
        if let Some(target) = target {
            self.host(target).end(session_id);
            // A space's host is its one run's: it goes with it, and so does
            // its grant on the person's screen.
            if target != Target::Person {
                self.hosts.lock().unwrap().remove(&target);
                let person = self.hosts.lock().unwrap().get(&Target::Person).cloned();
                if let Some(person) = person.filter(|person| person.admitted(session_id)) {
                    person.end(session_id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #FEED-313: what a run's end says when its agent says nothing.
    #[test]
    fn the_last_refusal_of_the_screen_is_kept_until_a_call_works() {
        let session = "feed-313";
        let refusal = |kind: &str, text: &str| json!({ "content": [{ "type": "text", "text": text }], "isError": true, "structuredContent": { "refusal": "wrong_display", "kind": kind } });
        note_reply(session, "screenshot", &refusal("screenLocked", "The person's screen is locked."));
        note_reply(session, "wait", &json!({ "content": [] }));
        note_reply(session, "left_click", &tools::error("`x` is missing."));
        assert_eq!(crate::cannot_run(session).as_deref(), Some("The person's screen is locked."));
        note_reply(session, "screenshot", &json!({ "content": [] }));
        assert_eq!(crate::cannot_run(session), None);
        note_reply(session, "left_click", &tools::error(format!("{LOCK_REFUSED} (grabbed); nothing was done.")));
        assert!(crate::cannot_run(session).is_some());
        crate::note_cannot_run(session, None);
    }

    #[test]
    fn esc_aborts_every_user_of_the_lock_until_their_next_turn() {
        let host = Host::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        host.set_presence({
            let seen = seen.clone();
            Arc::new(move |banner: Option<Banner>| seen.lock().unwrap().push(banner.map(|banner| banner.label)))
        });
        let cancelled = Arc::new(Mutex::new(0));
        host.set_hook("s1", {
            let cancelled = cancelled.clone();
            Arc::new(move || *cancelled.lock().unwrap() += 1)
        });
        let backend = tools::tests::FakeBackend::default();
        assert!(host.lease("s1", "EXP-1", &backend).is_ok());
        assert!(host.lease("s2", "Chat", &backend).is_ok());
        assert!(host.engaged());
        host.abort();
        assert!(!host.engaged());
        assert_eq!(*cancelled.lock().unwrap(), 1);
        assert!(host.aborted("s1") && host.aborted("s2"));
        assert_eq!(host.call("s1", "EXP-1", "cursor_position", json!({}))["isError"], true);
        host.turn_started("s1");
        assert!(!host.aborted("s1"));
        assert_eq!(seen.lock().unwrap().as_slice(), [None, Some("EXP-1".to_string()), None]);
    }

    /// #EXP-1514 (row 11): the pick Agent space only releases the hold a
    /// person run still has at once, not after the idle time, once the
    /// driving call in flight returned; nobody is aborted.
    #[test]
    fn the_pick_agent_space_only_releases_a_held_input() {
        let host = Host::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        host.set_presence({
            let seen = seen.clone();
            Arc::new(move |banner: Option<Banner>| seen.lock().unwrap().push(banner.map(|banner| banner.label)))
        });
        let backend = tools::tests::FakeBackend::default();
        assert!(host.lease("s1", "EXP-1", &backend).is_ok());
        host.lock.lock().unwrap().in_call = false;
        // A driving call is in flight: the release waits for it.
        let driving = host.calls.lock().unwrap();
        let releasing = std::thread::spawn({
            let host = host.clone();
            move || host.release_hold()
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(host.engaged(), "released under a driving call");
        drop(driving);
        releasing.join().unwrap();
        assert!(!host.engaged());
        assert!(!host.aborted("s1"), "a release, not an Esc");
        assert_eq!(seen.lock().unwrap().as_slice(), [None, Some("EXP-1".to_string()), None]);
        host.release_hold();
        assert_eq!(seen.lock().unwrap().len(), 3, "nothing held, nothing said");
    }

    #[test]
    fn the_last_users_end_releases_and_a_refused_lock_does_nothing() {
        let host = Host::new();
        let backend = tools::tests::FakeBackend::default();
        host.lease("s1", "EXP-1", &backend).unwrap();
        host.lease("s2", "EXP-2", &backend).unwrap();
        host.end("s1");
        assert!(host.engaged());
        host.end("s2");
        assert!(!host.engaged());
        let refusing = tools::tests::FakeBackend { fail_lock: true, ..Default::default() };
        let Err(Refused::Os(err)) = host.lease("s3", "EXP-3", &refusing) else { panic!("the lock was not refused") };
        assert!(err.contains("keyboard"));
        assert!(!host.engaged());
        host.lease("s3", "EXP-3", &backend).unwrap();
        host.shutdown();
        assert!(!host.engaged());
    }

    /// The fake backend with a hook at the window list (read by the gate,
    /// between a call's abort check and its lease) and one at every typed
    /// character (the middle of an action).
    #[derive(Default)]
    struct Hooked {
        inner: tools::tests::FakeBackend,
        on_windows: Option<Box<dyn Fn() + Send + Sync>>,
        on_type: Option<Box<dyn Fn() + Send + Sync>>,
    }

    impl backend::Backend for Hooked {
        fn displays(&self) -> Result<Vec<backend::DisplayInfo>, String> {
            self.inner.displays()
        }
        fn screenshot(&self, display: &backend::DisplayInfo) -> Result<backend::Image, String> {
            self.inner.screenshot(display)
        }
        fn cursor_position(&self) -> Result<(i32, i32), String> {
            self.inner.cursor_position()
        }
        fn list_windows(&self) -> Result<Vec<backend::WindowInfo>, String> {
            if let Some(hook) = &self.on_windows {
                hook();
            }
            self.inner.list_windows()
        }
        fn activate_window(&self, id: u64) -> Result<(), String> {
            self.inner.activate_window(id)
        }
        fn mouse_move(&self, x: i32, y: i32) -> Result<(), String> {
            self.inner.mouse_move(x, y)
        }
        fn mouse_button(&self, button: backend::Button, down: bool) -> Result<(), String> {
            self.inner.mouse_button(button, down)
        }
        fn scroll(&self, dx: i32, dy: i32) -> Result<(), String> {
            self.inner.scroll(dx, dy)
        }
        fn key(&self, key: crate::keys::Key, down: bool) -> Result<(), String> {
            self.inner.key(key, down)
        }
        fn char_stroke(&self, ch: char, down: bool) -> Result<(), String> {
            self.inner.char_stroke(ch, down)
        }
        fn type_char(&self, ch: char) -> Result<(), String> {
            if let Some(hook) = &self.on_type {
                hook();
            }
            self.inner.type_char(ch)
        }
        fn lock(&self, on_esc: Box<dyn Fn() + Send + Sync>) -> Result<Box<dyn LockGuard>, String> {
            self.inner.lock(on_esc)
        }
        fn clipboard(&self) -> Result<Box<dyn backend::Clipboard + '_>, String> {
            self.inner.clipboard()
        }
    }

    /// A host whose runs `s1` and `s2` hold a grant.
    fn granted() -> Arc<Host> {
        let host = Host::new();
        host.admit("s1");
        host.admit("s2");
        host
    }

    fn typed(backend: &Hooked) -> Vec<String> {
        backend.inner.log.lock().unwrap().iter().filter(|line| line.starts_with("type ")).cloned().collect()
    }

    /// #EXP-1893: 40 s into one call (a long `type`, a drag, a wait) the
    /// janitor leaves the hold alone; idle past the call's end it releases.
    #[test]
    fn a_call_longer_than_idle_keeps_the_hold() {
        let host = granted();
        let held_mid_call = Arc::new(Mutex::new(Vec::new()));
        let backend = Hooked {
            on_type: Some({
                let (host, held) = (host.clone(), held_mid_call.clone());
                Box::new(move || {
                    host.sweep(Instant::now() + Duration::from_secs(40));
                    held.lock().unwrap().push(host.engaged());
                })
            }),
            ..Default::default()
        };
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "ab" }));
        assert_eq!(reply["isError"], Value::Null, "{reply}");
        assert_eq!(held_mid_call.lock().unwrap().as_slice(), [true, true]);
        assert_eq!(typed(&backend), ["type a", "type b"]);
        assert!(host.engaged());
        host.sweep(Instant::now() + Duration::from_secs(20));
        assert!(host.engaged());
        host.sweep(Instant::now() + Duration::from_secs(40));
        assert!(!host.engaged(), "an idle hold still releases");
    }

    /// #EXP-1920: `read_clipboard`'s mark is good for the hold it was armed
    /// under and until another run's paste or copy: once the person had
    /// their input back, or another run put their clipboard back, a changed
    /// clipboard is theirs, never the run's own copy.
    #[test]
    fn read_clipboard_never_reads_past_the_hold_or_another_runs_paste() {
        let host = granted();
        let backend = Hooked::default();
        let person_copies = |text: &str| {
            let mut clip = backend.inner.clip.lock().unwrap();
            clip.text = Some(text.to_string());
            clip.count += 1;
        };
        let refused = |reply: &Value| reply["isError"] == true && !reply.to_string().contains("password");
        // A click that copies nothing; the hold goes (idle); the person
        // copies; the run reads.
        host.call_on(&backend, "s1", "EXP-1", "left_click", json!({ "x": 1, "y": 1 }));
        host.sweep(Instant::now() + Duration::from_secs(40));
        assert!(!host.engaged());
        person_copies("the person's password");
        let reply = host.call_on(&backend, "s1", "EXP-1", "read_clipboard", json!({}));
        assert!(refused(&reply), "after the hold went: {reply}");
        // The same through a call that arms nothing in between.
        host.call_on(&backend, "s1", "EXP-1", "left_click", json!({ "x": 1, "y": 1 }));
        host.sweep(Instant::now() + Duration::from_secs(40));
        person_copies("another password");
        host.call_on(&backend, "s1", "EXP-1", "mouse_move", json!({ "x": 2, "y": 2 }));
        let reply = host.call_on(&backend, "s1", "EXP-1", "read_clipboard", json!({}));
        assert!(refused(&reply), "after a later hold: {reply}");
        // Under one hold: run 1 clicks, run 2 pastes (its set and restore
        // change the clipboard and leave the person's on it), run 1 reads.
        host.call_on(&backend, "s1", "EXP-1", "left_click", json!({ "x": 1, "y": 1 }));
        let pasted = host.call_on(&backend, "s2", "EXP-2", "paste_text", json!({ "text": "hello" }));
        assert_eq!(pasted["isError"], Value::Null, "{pasted}");
        let reply = host.call_on(&backend, "s1", "EXP-1", "read_clipboard", json!({}));
        assert!(refused(&reply), "after another run's paste: {reply}");
        // The run's own copy under the hold still reads, once.
        backend.inner.clip.lock().unwrap().copies = Some("a token".into());
        host.call_on(&backend, "s1", "EXP-1", "key", json!({ "combo": "ctrl+c" }));
        assert!(host.engaged());
        assert_eq!(host.call_on(&backend, "s1", "EXP-1", "read_clipboard", json!({}))["content"][0]["text"], "a token");
        assert_eq!(host.call_on(&backend, "s1", "EXP-1", "read_clipboard", json!({}))["isError"], true);
    }

    /// #EXP-1893: calls queue; two runs never drive the one pointer and
    /// keyboard at the same time.
    #[test]
    fn two_runs_calls_never_overlap() {
        let host = granted();
        let inside = Arc::new(Mutex::new((0, 0)));
        let backend = Hooked {
            on_type: Some({
                let inside = inside.clone();
                Box::new(move || {
                    {
                        let mut inside = inside.lock().unwrap();
                        inside.0 += 1;
                        inside.1 = inside.1.max(inside.0);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                    inside.lock().unwrap().0 -= 1;
                })
            }),
            ..Default::default()
        };
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for (session_id, text) in [("s1", "aaaaaa"), ("s2", "bbbbbb")] {
                let (host, backend, start) = (&host, &backend, &start);
                scope.spawn(move || {
                    start.wait();
                    let reply = host.call_on(backend, session_id, session_id, "type", json!({ "text": text }));
                    assert_eq!(reply["isError"], Value::Null, "{reply}");
                });
            }
        });
        assert_eq!(inside.lock().unwrap().1, 1, "two calls typed at once");
        let typed = typed(&backend).concat();
        assert!(typed == "type a".repeat(6) + &"type b".repeat(6) || typed == "type b".repeat(6) + &"type a".repeat(6), "{typed}");
        host.shutdown();
    }

    /// #EXP-1893: the person's Esc lands after a call's abort check and
    /// before its lease: the call answers the abort, does nothing and the
    /// hold stays released.
    #[test]
    fn esc_between_the_abort_check_and_the_lease_leaves_the_hold_released() {
        let host = granted();
        let armed = Arc::new(Mutex::new(false));
        let backend = Hooked {
            on_windows: Some({
                let (host, armed) = (host.clone(), armed.clone());
                Box::new(move || {
                    if std::mem::take(&mut *armed.lock().unwrap()) {
                        host.abort();
                    }
                })
            }),
            ..Default::default()
        };
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "a" }));
        assert_eq!(reply["isError"], Value::Null, "{reply}");
        assert!(host.engaged());
        *armed.lock().unwrap() = true;
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "b" }));
        assert_eq!(reply["isError"], true);
        assert_eq!(reply["content"][0]["text"], tools::ABORTED);
        assert!(!host.engaged(), "the call took the hold again after Esc");
        assert_eq!(typed(&backend), ["type a"]);
        assert_eq!(backend.inner.log.lock().unwrap().iter().filter(|line| *line == "lock").count(), 1);
    }

    /// #EXP-1893: the last user's end and another run's lease race: either
    /// order leaves the leasing run with the hold.
    #[test]
    fn an_end_never_takes_the_hold_from_a_run_that_just_leased() {
        let host = Host::new();
        let backend = tools::tests::FakeBackend::default();
        for round in 0..5_000 {
            host.lease("s1", "EXP-1", &backend).unwrap();
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    host.end("s1");
                });
                scope.spawn(|| {
                    start.wait();
                    host.lease("s2", "EXP-2", &backend).unwrap();
                });
            });
            assert!(host.engaged(), "round {round}: s2 leased and lost the hold");
            host.shutdown();
        }
    }

    /// #EXP-1898: looking and waiting never take the hold, and never renew
    /// one an input tool took.
    #[test]
    fn looking_and_waiting_never_take_or_extend_the_hold() {
        let host = granted();
        let backend = tools::tests::FakeBackend::default();
        let looks = [("screenshot", json!({})), ("list_windows", json!({})), ("cursor_position", json!({})), ("wait", json!({ "seconds": 0 }))];
        for (name, arguments) in &looks {
            let reply = host.call_on(&backend, "s1", "EXP-1", name, arguments.clone());
            assert_eq!(reply["isError"], Value::Null, "{name}: {reply}");
            assert!(!host.engaged(), "{name} took the person's input");
        }
        assert!(!backend.log.lock().unwrap().iter().any(|line| line == "lock"));
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "a" }));
        assert_eq!(reply["isError"], Value::Null, "{reply}");
        assert!(host.engaged(), "an input tool takes the hold");
        // 10 s after the input call, a look; past its 30 s the hold is idle.
        // #EXP-1905: 20 s of room before the real janitor releases it (the
        // four looks took 3.5 s on a loaded CI runner, and 1 s was not enough).
        let used = Instant::now().checked_sub(Duration::from_secs(10)).expect("a clock past 10 s");
        for (name, arguments) in &looks {
            host.lock.lock().unwrap().last_used = Some(used);
            host.call_on(&backend, "s1", "EXP-1", name, arguments.clone());
            assert_eq!(host.lock.lock().unwrap().last_used, Some(used), "{name} renewed the hold");
        }
        host.sweep(used + IDLE + Duration::from_secs(1));
        assert!(!host.engaged(), "a look kept the hold past its 30 s");
    }

    /// #EXP-1898: a look or a wait is not in the queue: run A's long `wait`
    /// never stalls run B's click.
    #[test]
    fn a_wait_never_stalls_another_runs_click() {
        let host = granted();
        let (waiting, entered) = std::sync::mpsc::channel();
        let waiter = Hooked {
            on_windows: Some({
                let waiting = Mutex::new(waiting);
                Box::new(move || {
                    let _ = waiting.lock().unwrap().send(());
                })
            }),
            ..Default::default()
        };
        let backend = tools::tests::FakeBackend::default();
        std::thread::scope(|scope| {
            let wait = scope.spawn(|| host.call_on(&waiter, "s1", "EXP-1", "wait", json!({ "seconds": 5 })));
            entered.recv_timeout(Duration::from_secs(5)).expect("the wait never started");
            let began = Instant::now();
            let reply = host.call_on(&backend, "s2", "EXP-2", "left_click", json!({ "x": 1, "y": 1 }));
            let took = began.elapsed();
            assert_eq!(reply["isError"], Value::Null, "{reply}");
            assert!(!wait.is_finished(), "the wait was over before the click");
            // The wait's run ends: it stops between two of its 50 ms steps.
            host.end("s1");
            assert_eq!(wait.join().unwrap()["content"][0]["text"], ENDED);
            assert!(took < Duration::from_secs(2), "the click queued behind another run's wait for {took:?}");
        });
        host.shutdown();
    }

    /// #EXP-1898: a screenshot in the middle of another run's `type`
    /// returns without waiting for it.
    #[test]
    fn a_screenshot_never_waits_for_another_runs_type() {
        let host = granted();
        let shown = Arc::new(Mutex::new(Vec::new()));
        let backend = Hooked {
            on_type: Some({
                let (host, shown) = (host.clone(), shown.clone());
                Box::new(move || {
                    let (done, shot) = std::sync::mpsc::channel();
                    let host = host.clone();
                    std::thread::spawn(move || {
                        let backend = tools::tests::FakeBackend::default();
                        let _ = done.send(host.call_on(&backend, "s2", "EXP-2", "screenshot", json!({})));
                    });
                    // Room for a slow runner: a screenshot that waited for
                    // this type would wait the whole time.
                    shown.lock().unwrap().push(shot.recv_timeout(Duration::from_secs(20)).ok());
                })
            }),
            ..Default::default()
        };
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "a" }));
        assert_eq!(reply["isError"], Value::Null, "{reply}");
        let shown = shown.lock().unwrap();
        let shot = shown[0].as_ref().expect("the screenshot waited for the other run's type");
        assert_eq!(shot["isError"], Value::Null, "{shot}");
        host.shutdown();
    }

    /// #EXP-1898: a call the HTTP layer admitted just before the run's grant
    /// went reaches the host after the run's end: it answers the end, takes
    /// no hold and touches nothing.
    #[test]
    fn a_call_after_the_runs_end_answers_the_end_and_does_nothing() {
        let host = granted();
        let backend = tools::tests::FakeBackend::default();
        host.end("s1");
        for name in ["type", "screenshot"] {
            let reply = host.call_on(&backend, "s1", "EXP-1", name, json!({ "text": "a" }));
            assert_eq!(reply["isError"], true, "{name}: {reply}");
            assert_eq!(reply["content"][0]["text"], ENDED);
        }
        // The other run's grant stands; a new grant admits the run again.
        assert_eq!(host.call_on(&backend, "s2", "EXP-2", "cursor_position", json!({}))["isError"], Value::Null);
        assert!(backend.log.lock().unwrap().is_empty(), "{:?}", backend.log.lock().unwrap());
        host.shutdown();
        let reply = host.call_on(&backend, "s2", "EXP-2", "type", json!({ "text": "a" }));
        assert_eq!(reply["content"][0]["text"], ENDED, "the switch going off ends every grant");
        host.admit("s1");
        assert_eq!(host.call_on(&backend, "s1", "EXP-1", "cursor_position", json!({}))["isError"], Value::Null);
        host.end("s1");
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "a" }));
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(reply["content"][0]["text"], ENDED);
        assert!(!host.engaged(), "a call after the run's end took the person's input");
        assert!(backend.log.lock().unwrap().is_empty(), "{:?}", backend.log.lock().unwrap());
    }

    /// #EXP-1894: `stop` (the run's end, the switch going off) lands on
    /// another thread in the middle of a long `type`. Every character sent
    /// was sent under the hold and before `stop` returned; the rest is not
    /// sent.
    fn a_long_type_stops_at(stop: fn(&Host)) -> Value {
        use std::sync::atomic::{AtomicBool, Ordering};
        let host = granted();
        let returned = Arc::new(AtomicBool::new(false));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let stopper = Arc::new(Mutex::new(None));
        let backend = Hooked {
            on_type: Some({
                let (host, returned, sent, stopper) = (host.clone(), returned.clone(), sent.clone(), stopper.clone());
                Box::new(move || {
                    let count = {
                        let mut sent = sent.lock().unwrap();
                        sent.push((host.engaged(), returned.load(Ordering::SeqCst)));
                        sent.len()
                    };
                    if count == 2 {
                        let (host, returned) = (host.clone(), returned.clone());
                        *stopper.lock().unwrap() = Some(std::thread::spawn(move || {
                            stop(&host);
                            returned.store(true, Ordering::SeqCst);
                        }));
                    }
                    // Room for the stop to land: it waits for this call.
                    let until = Instant::now() + Duration::from_millis(50);
                    while count >= 2 && !returned.load(Ordering::SeqCst) && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                })
            }),
            ..Default::default()
        };
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "a".repeat(40) }));
        stopper.lock().unwrap().take().expect("the stop never ran").join().unwrap();
        let sent = sent.lock().unwrap();
        assert!(sent.len() < 40, "the call typed to its end");
        assert!(sent.iter().all(|(held, _)| *held), "typed with the person's input unlocked: {sent:?}");
        assert!(sent.iter().all(|(_, returned)| !*returned), "typed after the stop returned: {sent:?}");
        assert!(!host.engaged());
        reply
    }

    #[test]
    fn a_runs_end_stops_its_call_in_flight_before_the_hold_goes() {
        let reply = a_long_type_stops_at(|host| host.end("s1"));
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(reply["content"][0]["text"], ENDED);
    }

    /// #EDE-69: the person's Stop of the turn stops the typing; the run keeps
    /// its grant and the hold, so its next turn's call works.
    #[test]
    fn a_stopped_turn_stops_its_call_in_flight_only() {
        let host = granted();
        let backend = Hooked {
            on_type: Some({
                let host = host.clone();
                Box::new(move || host.turn_cancelled("s1"))
            }),
            ..Default::default()
        };
        let reply = host.call_on(&backend, "s1", "EXP-1", "type", json!({ "text": "abcdef" }));
        assert_eq!(reply["content"][0]["text"], CANCELLED, "{reply}");
        assert_eq!(typed(&backend).len(), 1, "the rest is not typed");
        assert!(host.engaged());
        let next = host.call_on(&Hooked::default(), "s1", "EXP-1", "type", json!({ "text": "g" }));
        assert_ne!(next["isError"], true, "{next}");
    }

    #[test]
    fn the_switch_going_off_stops_a_call_in_flight_before_the_hold_goes() {
        let reply = a_long_type_stops_at(|host| host.shutdown());
        assert_eq!(reply["isError"], true, "{reply}");
    }

    /// #EXP-1894: the last user's end and another run's engage race: the
    /// banner ends on what the hold is, never on the release that came first.
    #[test]
    fn the_banner_ends_on_the_holds_state() {
        let host = Host::new();
        let last = Arc::new(Mutex::new(None));
        host.set_presence({
            let last = last.clone();
            Arc::new(move |banner: Option<Banner>| *last.lock().unwrap() = banner.map(|banner| banner.label))
        });
        let backend = tools::tests::FakeBackend::default();
        for round in 0..5_000 {
            host.lease("s1", "EXP-1", &backend).unwrap();
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    host.end("s1");
                });
                scope.spawn(|| {
                    start.wait();
                    host.lease("s2", "EXP-2", &backend).unwrap();
                });
            });
            assert!(host.engaged());
            assert!(last.lock().unwrap().is_some(), "round {round}: the hold is on and the banner says released");
            host.shutdown();
            assert_eq!(*last.lock().unwrap(), None, "round {round}");
        }
    }

    /// #EXP-1924: two targets' hosts share no hold, no Esc and no queue.
    #[test]
    fn two_targets_share_no_lock_state_queue_or_abort() {
        let (a, b) = (Host::new(), Host::on(Target::Person));
        a.admit("s1");
        b.admit("s2");
        let backend = tools::tests::FakeBackend::default();
        a.lease("s1", "EXP-1", &backend).unwrap();
        assert!(a.engaged() && !b.engaged(), "a lease on one host engaged the other");
        // A driving call holds `a`'s queue: `b`'s driving call still runs.
        let (typing, inside) = std::sync::mpsc::channel();
        let (go, release) = std::sync::mpsc::channel::<()>();
        let blocked = Hooked {
            on_type: Some({
                let (typing, release) = (Mutex::new(typing), Mutex::new(release));
                Box::new(move || {
                    let _ = typing.lock().unwrap().send(());
                    let _ = release.lock().unwrap().recv_timeout(Duration::from_secs(5));
                })
            }),
            ..Default::default()
        };
        std::thread::scope(|scope| {
            let typed = scope.spawn(|| a.call_on(&blocked, "s1", "EXP-1", "type", json!({ "text": "a" })));
            inside.recv_timeout(Duration::from_secs(5)).expect("the type never started");
            let began = Instant::now();
            let reply = b.call_on(&backend, "s2", "EXP-2", "left_click", json!({ "x": 1, "y": 1 }));
            assert_eq!(reply["isError"], Value::Null, "{reply}");
            assert!(began.elapsed() < Duration::from_secs(2), "the other host's call queued behind this one");
            assert!(!typed.is_finished());
            go.send(()).unwrap();
            assert_eq!(typed.join().unwrap()["isError"], Value::Null);
        });
        assert!(b.engaged());
        // Esc on `a` aborts its users only; `b` keeps its hold.
        a.abort();
        assert!(a.aborted("s1") && !a.engaged());
        assert!(!b.aborted("s2") && b.engaged(), "an Esc on one host reached the other");
        a.shutdown();
        b.shutdown();
    }

    /// #EDE-126: a space has no person to hold out: a driving call takes
    /// no lock, starts no janitor and is no banner; the run's end still
    /// stops its calls.
    #[test]
    fn a_space_run_takes_no_hold_and_its_end_stops_it() {
        let host = Host::on(Target::Space(43));
        host.admit("s1");
        let backend = tools::tests::FakeBackend { space: Some(43), ..Default::default() };
        let click = json!({ "x": 10, "y": 10 });
        let reply = host.call_on(&backend, "s1", "EXP-1", "left_click", click.clone());
        assert_eq!(reply["isError"], Value::Null, "{reply}");
        assert!(backend.log.lock().unwrap().iter().any(|line| line == "Left down"));
        assert!(!backend.log.lock().unwrap().iter().any(|line| line == "lock"), "a space run took the hold");
        assert!(!host.engaged() && !*host.janitor.lock().unwrap());
        host.end("s1");
        assert_eq!(host.call_on(&backend, "s1", "EXP-1", "left_click", click)["content"][0]["text"], ENDED);
    }

    /// #EDE-126: each space run has a target, and so a host, of its own; a
    /// run granted again keeps its target, and its end takes its host along.
    #[test]
    fn each_space_run_has_its_own_host() {
        let hosts = Hosts::default();
        hosts.admit("p", Target::Person);
        let (one, two) = (hosts.admit_space("s1"), hosts.admit_space("s2"));
        assert!(matches!((one, two), (Target::Space(a), Target::Space(b)) if a != b));
        assert_eq!(hosts.admit_space("s1"), one, "the same run, the same space");
        let (a, b, person) = (hosts.of("s1").unwrap(), hosts.of("s2").unwrap(), hosts.of("p").unwrap());
        assert!(!Arc::ptr_eq(&a, &b) && !Arc::ptr_eq(&a, &person) && !Arc::ptr_eq(&b, &person));
        assert_eq!((a.target, b.target), (one, two));
        ToolHost::end(&hosts, "s1");
        assert!(hosts.of("s1").is_none());
        assert_eq!(hosts.hosts.lock().unwrap().len(), 2, "an ended space run leaves no host");
        assert_ne!(hosts.admit_space("s1"), one, "a new run, a new space");
        ToolHost::end(&hosts, "p");
        assert!(hosts.hosts.lock().unwrap().contains_key(&Target::Person), "the person's host stays");
    }

    /// #EXP-1924: `Hosts` sends each run's admit, call, turn and end to its
    /// target's host, and a shutdown to every host. (No call here reaches
    /// a backend: each answers before one opens.)
    #[test]
    fn hosts_route_each_run_to_its_targets_host() {
        let hosts = Hosts::default();
        hosts.admit("s1", Target::Person);
        hosts.admit("s2", Target::Person);
        let person = hosts.host(Target::Person);
        assert!(Arc::ptr_eq(&person, &hosts.host(Target::Person)));
        assert!(person.in_flight.lock().unwrap().granted.contains("s1"));
        let cancelled = Arc::new(Mutex::new(0));
        hosts.set_hook("s1", {
            let cancelled = cancelled.clone();
            Arc::new(move || *cancelled.lock().unwrap() += 1)
        });
        let backend = tools::tests::FakeBackend::default();
        person.lease("s1", "EXP-1", &backend).unwrap();
        assert!(hosts.acting());
        person.abort();
        assert_eq!(*cancelled.lock().unwrap(), 1);
        assert_eq!(hosts.call("s1", "EXP-1", "cursor_position", json!({}))["content"][0]["text"], tools::ABORTED);
        hosts.turn_started("s1");
        assert!(!person.aborted("s1"));
        hosts.end("s2");
        assert!(!person.in_flight.lock().unwrap().granted.contains("s2"));
        assert_eq!(hosts.call("s2", "EXP-2", "cursor_position", json!({}))["content"][0]["text"], ENDED);
        assert_eq!(hosts.call("s9", "EXP-9", "cursor_position", json!({}))["content"][0]["text"], ENDED);
        person.lease("s1", "EXP-1", &backend).unwrap();
        hosts.shutdown();
        assert!(!hosts.acting() && !person.engaged());
        assert!(person.in_flight.lock().unwrap().granted.is_empty());
    }

    /// eDE's question, answered from a list (an empty list says no).
    #[derive(Default)]
    struct FakeGate {
        answers: Mutex<Vec<Result<(), String>>>,
        asked: Mutex<Vec<String>>,
        ended: Mutex<Vec<String>>,
        /// A desktop that asks nothing.
        off: Mutex<bool>,
    }

    impl Gate for FakeGate {
        fn needed(&self) -> bool {
            !*self.off.lock().unwrap()
        }
        fn ask(&self, _session: &str, run: &str, _label: &str, _cancelled: &dyn Fn() -> bool) -> Result<(), String> {
            self.asked.lock().unwrap().push(run.to_string());
            let mut answers = self.answers.lock().unwrap();
            if answers.is_empty() { Err("no".to_string()) } else { answers.remove(0) }
        }
        fn end(&self, _session: &str, run: &str) {
            self.ended.lock().unwrap().push(run.to_string());
        }
    }

    fn asked_by(answers: Vec<Result<(), String>>) -> (Hosts, Arc<FakeGate>) {
        let hosts = Hosts::default();
        let fake = Arc::new(FakeGate { answers: Mutex::new(answers), ..Default::default() });
        *hosts.gate.lock().unwrap() = Some(fake.clone());
        *hosts.pick.lock().unwrap() = Some(None);
        (hosts, fake)
    }

    fn text(reply: &Value) -> &str {
        reply["content"][0]["text"].as_str().unwrap_or_default()
    }

    fn to_person() -> Value {
        json!({ "screen": "person" })
    }

    /// Agent space only is a hard no: `use_screen` is refused `spaceOnly`
    /// and nothing is asked.
    #[test]
    fn agent_space_only_refuses_the_persons_screen_without_asking() {
        let (hosts, fake) = asked_by(vec![Ok(())]);
        *hosts.pick.lock().unwrap() = Some(Some(crate::work_screen::SPACE_PICK.to_string()));
        let space = hosts.admit_space("s1");
        let refused = hosts.call("s1", "EXP-1", "use_screen", to_person());
        assert_eq!(text(&refused), SPACE_ONLY);
        assert_eq!(refused["structuredContent"]["kind"], "spaceOnly");
        hosts.admit("p1", Target::Person);
        assert!(hosts.person_gate("p1", "EXP-2").is_none(), "the host's own gate answers spaceOnly");
        assert!(fake.asked.lock().unwrap().is_empty(), "nothing is asked");
        assert_eq!(hosts.of("s1").unwrap().target, space);
    }

    /// On eDE a run reaches the person's screen after one yes, which holds
    /// for the run across its turns; a no closes the screen until the
    /// chat's next turn; the run's end ends the yes at the desktop.
    #[test]
    fn edes_yes_is_asked_once_per_run_and_a_no_holds_until_the_next_turn() {
        let (hosts, fake) = asked_by(vec![Err("declined".to_string()), Ok(())]);
        let space = hosts.admit_space("s1");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), "declined");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), "declined");
        assert_eq!(fake.asked.lock().unwrap().len(), 1, "a no is not asked again in the turn");
        assert_eq!(hosts.of("s1").unwrap().target, space);
        hosts.turn_started("s1");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), ON_PERSON);
        assert_eq!(hosts.of("s1").unwrap().target, Target::Person);
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", json!({ "screen": "space" }))), IN_SPACE);
        assert_eq!(hosts.of("s1").unwrap().target, space);
        hosts.turn_started("s1");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), ON_PERSON);
        assert_eq!(fake.asked.lock().unwrap().len(), 2, "the yes holds for the run");
        let yes = fake.asked.lock().unwrap()[1].clone();
        ToolHost::end(&hosts, "s1");
        assert_eq!(fake.ended.lock().unwrap().as_slice(), [yes]);
    }

    /// The person's Stop, the tray's Stop and eDE ending the yes close the
    /// person's screen until the chat's next turn; the person's Esc ends
    /// the yes (the next turn asks again).
    #[test]
    fn stop_and_a_withdrawn_yes_close_the_screen_until_the_next_turn() {
        let (hosts, fake) = asked_by(vec![Ok(()), Ok(()), Ok(())]);
        let space = hosts.admit_space("s1");
        hosts.call("s1", "EXP-1", "use_screen", to_person());
        hosts.stop("s1");
        assert_eq!(hosts.of("s1").unwrap().target, space);
        assert_eq!(fake.ended.lock().unwrap().len(), 1);
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), CLOSED);
        hosts.turn_started("s1");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), ON_PERSON);

        assert!(taken_back(&tools::error("eDE (/run/x.sock): conflict: stopped by user: the person pressed Stop")));
        assert!(taken_back(&tools::error("eDE: forbidden: the person has not allowed this run to see their screen (confirm_screen_run)")));
        assert!(!taken_back(&tools::error("The person's screen is locked.")));

        let person = hosts.host(Target::Person);
        person.lease("s1", "EXP-1", &tools::tests::FakeBackend::default()).unwrap();
        person.abort();
        assert_eq!(hosts.of("s1").unwrap().target, space, "Esc ends the yes");
        let deadline = Instant::now() + Duration::from_secs(5);
        while fake.ended.lock().unwrap().len() < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(fake.ended.lock().unwrap().len(), 2, "and at the desktop");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), tools::ABORTED, "not in the aborted turn");
        hosts.turn_started("s1");
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), ON_PERSON);
        assert_eq!(fake.asked.lock().unwrap().len(), 3, "asked again after the Esc");
        hosts.shutdown();
        assert_eq!(fake.ended.lock().unwrap().len(), 3, "the switch off ends the yes");
    }

    /// Stop is the same everywhere: on a desktop that asks nothing (macOS,
    /// Windows, X11) the person's screen is closed to the chat until its
    /// next turn too.
    #[test]
    fn stop_closes_the_persons_screen_on_every_desktop() {
        let (hosts, fake) = asked_by(Vec::new());
        *fake.off.lock().unwrap() = true;
        hosts.admit("p", Target::Person);
        assert!(hosts.person_gate("p", "EXP-1").is_none());
        hosts.stop("p");
        assert_eq!(text(&hosts.call("p", "EXP-1", "screenshot", json!({}))), CLOSED);
        hosts.turn_started("p");
        assert!(hosts.person_gate("p", "EXP-1").is_none());
        assert!(fake.asked.lock().unwrap().is_empty());
    }

}

#[cfg(test)]
mod banner_tests {
    use super::*;
    use crate::tools::tests::FakeBackend;

    /// A banner whose observer records what it was told and says it is on
    /// screen only while `on_screen` is set.
    fn host_with_banner(on_screen: bool) -> (Arc<Host>, Arc<Mutex<Vec<Option<(String, bool)>>>>, Arc<std::sync::atomic::AtomicBool>) {
        let host = Host::new();
        let told = Arc::new(Mutex::new(Vec::new()));
        let shows = Arc::new(std::sync::atomic::AtomicBool::new(on_screen));
        host.set_presence({
            let (told, shows) = (told.clone(), shows.clone());
            Arc::new(move |banner: Option<Banner>| {
                told.lock().unwrap().push(banner.as_ref().map(|banner| (banner.label.clone(), banner.holds)));
                if let Some(banner) = banner {
                    banner.visible(shows.load(std::sync::atomic::Ordering::SeqCst));
                }
            })
        });
        host.admit("s1");
        (host, told, shows)
    }

    /// Arguments each tool takes past the work-screen gate on the fake.
    fn args_for(name: &str) -> Value {
        match name {
            "activate_window" => json!({ "id": 7 }),
            "mouse_move" | "left_click" | "right_click" | "middle_click" | "double_click" => json!({ "x": 10, "y": 10 }),
            "drag" => json!({ "from_x": 10, "from_y": 10, "to_x": 90, "to_y": 50 }),
            "scroll" => json!({ "x": 10, "y": 10, "direction": "down", "amount": 1 }),
            "type" | "paste_text" => json!({ "text": "a" }),
            "key" => json!({ "combo": "ctrl+s" }),
            "wait" => json!({ "seconds": 0 }),
            _ => json!({}),
        }
    }

    fn every_tool() -> Vec<String> {
        tools::list().as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect()
    }

    fn has_image(reply: &Value) -> bool {
        reply["content"].as_array().is_some_and(|content| content.iter().any(|item| item["type"] == "image"))
    }

    /// THE rule: a banner that never shows refuses EVERY tool, looking
    /// included, and says why; nothing is shot, pressed, moved or held.
    #[test]
    fn no_call_reaches_the_screen_while_the_banner_is_not_on_it() {
        let (host, told, _) = host_with_banner(false);
        let backend = FakeBackend::default();
        for name in every_tool() {
            let reply = host.call_on(&backend, "s1", "EXP-2842", &name, args_for(&name));
            assert_eq!(reply["isError"], true, "{name}: {reply}");
            assert_eq!(reply["structuredContent"]["kind"], BANNER_NOT_SHOWN, "{name}: {reply}");
            assert_eq!(reply["content"][0]["text"], crate::notice::refusal(), "{name}");
            assert!(!has_image(&reply), "{name}: a picture without the banner");
            assert!(backend.log.lock().unwrap().is_empty(), "{name} reached the screen: {:?}", backend.log.lock().unwrap());
            assert!(!host.engaged(), "{name} held the person's input without the banner");
        }
        // It was asked for: the observer heard it.
        assert!(told.lock().unwrap().iter().any(|banner| banner.as_ref().is_some_and(|(label, _)| label == "EXP-2842")));
    }

    /// A banner on screen lets every look through, without the hold: the
    /// bar has no Esc then; a driving call takes the hold and the bar says so.
    #[test]
    fn a_look_raises_the_banner_without_the_hold() {
        let (host, told, _) = host_with_banner(true);
        let backend = FakeBackend::default();
        let reply = host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        assert!(has_image(&reply), "{reply}");
        assert!(!host.engaged(), "a look held the person's input");
        assert!(host.banner_on_screen());
        assert_eq!(told.lock().unwrap().last().cloned().flatten(), Some(("EXP-2842".to_string(), false)));
        let reply = host.call_on(&backend, "s1", "EXP-2842", "left_click", json!({ "x": 10, "y": 10 }));
        assert_ne!(reply["isError"], true, "{reply}");
        assert!(host.engaged());
        assert_eq!(told.lock().unwrap().last().cloned().flatten(), Some(("EXP-2842".to_string(), true)));
        host.end("s1");
        assert_eq!(told.lock().unwrap().last().cloned(), Some(None), "the banner outlived its last run");
    }

    /// The banner left the screen (hidden, closed): the next call waits for
    /// it again and is refused; once it is back, calls go through.
    #[test]
    fn a_banner_that_left_the_screen_stops_the_next_call() {
        let (host, _, shows) = host_with_banner(true);
        let backend = FakeBackend::default();
        assert!(has_image(&host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}))));
        shows.store(false, std::sync::atomic::Ordering::SeqCst);
        // The observer's next word (the IDE says it every tick).
        let shown = host.banner.lock().unwrap().shown.unwrap();
        host.banner_visible(shown, false);
        backend.log.lock().unwrap().clear();
        let reply = host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        assert_eq!(reply["structuredContent"]["kind"], BANNER_NOT_SHOWN, "{reply}");
        assert!(backend.log.lock().unwrap().is_empty());
        host.banner_visible(shown, true);
        assert!(has_image(&host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}))));
    }

    /// A word for a banner that went since is no word for the next one.
    #[test]
    fn a_late_word_for_an_older_banner_confirms_nothing() {
        let (host, _, shows) = host_with_banner(true);
        let backend = FakeBackend::default();
        host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        let old = host.banner.lock().unwrap().shown.unwrap();
        host.take_banner(None);
        assert!(!host.banner_on_screen());
        shows.store(false, std::sync::atomic::Ordering::SeqCst);
        host.banner_visible(old, true);
        let reply = host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        assert_eq!(reply["structuredContent"]["kind"], BANNER_NOT_SHOWN, "{reply}");
    }

    /// The banner goes [`IDLE`] after the last screen call, never while one
    /// runs, and not while the hold lasts.
    #[test]
    fn the_banner_goes_after_the_idle_time_of_its_last_call() {
        let (host, told, _) = host_with_banner(true);
        let backend = FakeBackend::default();
        host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        let now = Instant::now();
        host.sweep(now);
        assert!(host.banner_on_screen(), "gone right after a call");
        host.sweep(now + IDLE + Duration::from_secs(1));
        assert!(!host.banner_on_screen());
        assert_eq!(told.lock().unwrap().last().cloned(), Some(None));
        // A call in flight keeps it, however long it takes.
        host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        let presented = host.present("s1", "EXP-2842").unwrap();
        host.sweep(Instant::now() + IDLE * 10);
        assert!(host.banner_on_screen(), "gone under a call");
        drop(presented);
    }

    /// An agent space has no banner: its calls never wait for one.
    #[test]
    fn a_space_waits_for_no_banner() {
        let host = Host::on(Target::Space(1));
        host.set_presence(Arc::new(|_: Option<Banner>| {}));
        host.admit("s1");
        let backend = FakeBackend { space: Some(1), ..Default::default() };
        let reply = host.call_on(&backend, "s1", "EXP-2842", "screenshot", json!({}));
        assert!(has_image(&reply), "{reply}");
    }
}
