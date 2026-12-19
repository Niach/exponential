//! The host behind the hub: one desktop, many runs, ONE lock.
//!
//! The lock (the person's keyboard and pointer taken, see `backend`) engages
//! on a run's first DRIVING call (`work_screen::drives`; a look or a wait
//! never takes or renews it, #EXP-1898) and stays while runs keep driving: a model thinks
//! for seconds between a screenshot and the click it decides on, and an
//! unlocked gap there would let the person's own keystrokes land in the
//! window the agent is about to drive. It releases when every run that used
//! it has ended, after [`IDLE`] without a call, or on Esc.
//!
//! Esc = abort: the lock goes, every run that used it is marked aborted
//! (its calls answer [`tools::ABORTED`] until its next turn,
//! [`Host::turn_started`]), and the host's hook for each (the engine's
//! Cancel) interrupts the turn. The presence observer (the IDE's banner)
//! hears every engage and release.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::backend::{self, LockGuard, Target};
use crate::screen_run::{self, Answer, Confirm};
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
    /// #EXP-2804: told each run the person's Esc aborted ([`Hosts`] drops
    /// its yes for their screen).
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

/// Every target's host, made on its first run, and each run's target
/// (#EXP-1924): the endpoint's [`ToolHost`]; a call or an end goes to the
/// run's target's host only.
///
/// #EXP-2804: a run's own target is where its launch placed it; a space
/// run that the person allowed onto their screen (`use_screen`) has the
/// person's host too, and its calls go there until it switches back. A
/// run's first call on the person's screen asks the person on Exponential
/// Desktop ([`crate::screen_run`]); the yes holds for the run, until its
/// end, the person's Esc on their screen or the tray's Stop.
#[derive(Default)]
pub(crate) struct Hosts {
    hosts: Mutex<HashMap<Target, Arc<Host>>>,
    runs: Mutex<HashMap<String, Target>>,
    /// The banner: the person's seat's ([`Host::set_presence`]).
    presence: Mutex<Option<Presence>>,
    /// The last [`Target::Space`] number handed out.
    spaces: std::sync::atomic::AtomicU32,
    /// #EXP-2804: each run's yes (or no) for the person's screen.
    screens: Mutex<HashMap<String, ScreenRun>>,
    /// #EXP-2818: the sessions that were handed the app's screen memory
    /// (the screen's last ten minutes), each with the root session of its
    /// tree as its launch row said it (`None` = the launch named none, or
    /// two launches named different ones: it reads nothing). Only they
    /// ever read it, and every read is checked for that root.
    remembers: Mutex<HashMap<String, Option<String>>>,
    /// #EXP-2818: those of them that are a CALL's own session: they read
    /// only while this desk's own microphone holds their call
    /// ([`screen_run::call_is_here`]).
    call_readers: Mutex<HashSet<String>>,
    /// #EXP-2804: the runs the person's Esc aborted on their screen, as
    /// the person's host tells them (on its lock thread); their yes is
    /// dropped at the next call ([`Hosts::settle_escapes`]).
    escaped: Arc<Mutex<HashSet<String>>>,
    /// Who asks the person; `None` = this machine's desktop.
    confirm: Mutex<Option<Arc<dyn Confirm>>>,
    /// #EXP-2804: per session, no question before this, and the wait the
    /// next no adds (it grows).
    backoff: Mutex<HashMap<String, (Instant, Duration)>>,
    /// #EXP-2804: the last question on this host, any session's.
    last_ask: Mutex<Option<Instant>>,
    /// #EDE-322: the sessions whose last question the desktop ended
    /// because its display changed; a second such end in a row counts as
    /// an unanswered prompt.
    display_changed: Mutex<HashSet<String>>,
    /// #EXP-2804: per session, the id of the last turn whose yes the
    /// desktop keeps parked for the chat's next turn
    /// ([`screen_run::carries_over`]).
    parked: Mutex<HashMap<String, String>>,
    /// #EXP-2804: per session, who wrote the prompts of its running turn
    /// (the one furthest from the person's own, [`screen_run::Opener::and`]);
    /// gone at the turn's end, so a turn nobody told of is nobody's.
    openers: Mutex<HashMap<String, screen_run::Opener>>,
    /// #EXP-2818: per session, the `messages` row the person's own prompt
    /// of its running turn is ([`Hosts::turn_prompt_of`]); gone at the
    /// turn's end. The turn is a spoken one when that row is an utterance
    /// of the session's voice conversation ([`screen_run::voice_spoke`]).
    rows: Mutex<HashMap<String, String>>,
    /// A test's Work screen pick (`Some(None)` = Auto), instead of the
    /// process's.
    #[cfg(test)]
    pick: Mutex<Option<Option<String>>>,
}

/// #EXP-2804: one run's turn and the person's screen.
#[derive(Default)]
struct ScreenRun {
    /// The person allowed it, for this turn.
    allowed: bool,
    /// The id the turn's question was asked (and its yes given) for.
    run: Option<String>,
    /// Why this turn asks no more ([`Answer::Declined`], or
    /// [`Answer::Closed`] after Esc, Stop or no answer).
    closed: Option<Answer>,
    /// A space run's calls go to the person's screen now.
    on_person: bool,
    /// The open prompt's stop (the run's end, its turn stopped).
    asking: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// #EXP-2804: the least time between two questions on this host.
const ASK_GAP: Duration = Duration::from_secs(5);
/// The first wait a no (a decline, no answer, Esc, Stop) puts on the
/// session's next question; each further no doubles it, up to [`BACKOFF_MAX`].
const BACKOFF_FIRST: Duration = Duration::from_secs(30);
const BACKOFF_MAX: Duration = Duration::from_secs(600);

/// #EXP-2804: what a run reads when it has no agent space to go back to.
const NO_SPACE_OF_ITS_OWN: &str = "This run has no agent space: it works on the person's screen, where this device's Work screen setting placed it.";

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
            let escaped = self.escaped.clone();
            *host.on_abort.lock().unwrap() = Some(Arc::new(move |session_id: &str| {
                escaped.lock().unwrap().insert(session_id.to_string());
            }));
            if let Some(presence) = self.presence.lock().unwrap().clone() {
                host.set_presence(presence);
            }
        }
        host
    }

    /// The run's own target; `None` = never admitted.
    /// The VM check's view of a run's own target ([`crate::vm_run`]).
    #[cfg(test)]
    pub(crate) fn home_of(&self, session_id: &str) -> Option<Target> {
        self.home(session_id)
    }

    /// The VM check's view of a session's parked yes.
    #[cfg(test)]
    pub(crate) fn parked_of(&self, session_id: &str) -> Option<String> {
        self.parked.lock().unwrap().get(session_id).cloned()
    }

    /// #EXP-2818: the VM check's view of the turn id the session's live yes
    /// was given for ([`crate::vm_run`]).
    #[cfg(test)]
    pub(crate) fn turn_of(&self, session_id: &str) -> Option<String> {
        self.screens.lock().unwrap().get(session_id).filter(|run| run.allowed).and_then(|run| run.run.clone())
    }

    fn home(&self, session_id: &str) -> Option<Target> {
        self.runs.lock().unwrap().get(session_id).copied()
    }

    /// Where the run's calls go now: its own target, or the person's
    /// screen for a space run allowed there and switched to it.
    fn current(&self, session_id: &str, home: Target) -> Target {
        if home != Target::Person && self.screens.lock().unwrap().get(session_id).is_some_and(|run| run.on_person) {
            Target::Person
        } else {
            home
        }
    }

    /// The host the run's calls go to now; `None` = never admitted.
    fn of(&self, session_id: &str) -> Option<Arc<Host>> {
        let home = self.home(session_id)?;
        Some(self.host(self.current(session_id, home)))
    }

    /// Every host the run holds a grant on: its own, and the person's once
    /// a space run was allowed there.
    fn all_of(&self, session_id: &str) -> Vec<Arc<Host>> {
        let Some(home) = self.home(session_id) else { return Vec::new() };
        let mut hosts = vec![self.host(home)];
        if home != Target::Person {
            let person = self.hosts.lock().unwrap().get(&Target::Person).cloned();
            hosts.extend(person.filter(|person| person.admitted(session_id)));
        }
        hosts
    }

    /// The person's yes is asked by `confirm` from here on (tests).
    #[cfg(test)]
    pub(crate) fn set_confirm(&self, confirm: Arc<dyn Confirm>) {
        *self.confirm.lock().unwrap() = Some(confirm);
    }

    /// The device's Work screen is Agent space only.
    fn space_only(&self) -> bool {
        #[cfg(test)]
        if let Some(pick) = self.pick.lock().unwrap().clone() {
            return pick.as_deref() == Some(crate::work_screen::SPACE_PICK);
        }
        crate::work_display().as_deref().map(str::trim) == Some(crate::work_screen::SPACE_PICK)
    }

    fn confirm(&self) -> Arc<dyn Confirm> {
        self.confirm.lock().unwrap().clone().unwrap_or_else(|| Arc::new(crate::screen_run::Desktop))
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

    /// Whether the person's input is taken right now ([`Host::engaged`]).
    pub(crate) fn engaged(&self) -> bool {
        self.hosts.lock().unwrap().get(&Target::Person).is_some_and(|host| host.engaged())
    }

    /// [`Host::admit`] on `target`'s host. A new grant is a new run: a yes
    /// the session's earlier run had is gone.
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

    pub(crate) fn turn_started(&self, session_id: &str) {
        // #EXP-2804: a yes is one turn's: a new turn asks again (or
        // continues a parked one, [`screen_run::carries_over`]).
        self.end_turn(session_id);
        for host in self.all_of(session_id) {
            host.turn_started(session_id);
        }
    }

    /// #EXP-2804: the run's turn ended: its yes for the person's screen ends
    /// (or is parked), and what opened it is forgotten.
    pub(crate) fn turn_ended(&self, session_id: &str) {
        self.end_turn(session_id);
        self.openers.lock().unwrap().remove(session_id);
        self.rows.lock().unwrap().remove(session_id);
    }

    /// #EXP-2804: a prompt went into the session's turn, written by `opener`.
    pub(crate) fn turn_prompt(&self, session_id: &str, opener: screen_run::Opener) {
        self.turn_prompt_of(session_id, opener, None);
    }

    /// #EXP-2818: [`Hosts::turn_prompt`]; `message_id` = the `messages` row
    /// the prompt is. The person's own prompt names the turn's row (one
    /// without a row, a steer or a run's seed, names none).
    pub(crate) fn turn_prompt_of(&self, session_id: &str, opener: screen_run::Opener, message_id: Option<&str>) {
        if opener == screen_run::Opener::Own {
            let mut rows = self.rows.lock().unwrap();
            match message_id {
                Some(id) => rows.insert(session_id.to_string(), id.to_string()),
                None => rows.remove(session_id),
            };
        }
        let mut openers = self.openers.lock().unwrap();
        let now = openers.get(session_id).map_or(opener, |was| was.and(opener));
        openers.insert(session_id.to_string(), now);
    }

    /// The turn's yes ends: at once, or parked for the chat's next turn
    /// when the policy lets it carry over. An open prompt closes.
    fn end_turn(&self, session_id: &str) {
        // An Esc the person pressed is settled first: its yes is never parked.
        self.settle_escapes();
        let Some(run) = self.screens.lock().unwrap().remove(session_id) else { return };
        if let Some(asking) = run.asking {
            asking.store(true, std::sync::atomic::Ordering::Release);
        }
        let (true, Some(id)) = (run.allowed, run.run) else { return };
        // #EXP-2818: a spoken turn's yes is parked for its voice
        // conversation whoever started the run (the reader is an agent's
        // conversation: its run is never "the person's own account's").
        let keep = screen_run::carries_over(session_id) || self.talks(session_id).is_some();
        self.confirm().end(session_id, &id, keep);
        if keep {
            self.parked.lock().unwrap().insert(session_id.to_string(), id);
        }
    }

    /// A yes the desktop keeps parked for the session ends for good.
    fn end_parked(&self, session_id: &str) {
        let parked = self.parked.lock().unwrap().remove(session_id);
        if let Some(id) = parked {
            self.confirm().end(session_id, &id, false);
        }
    }

    pub(crate) fn turn_cancelled(&self, session_id: &str) {
        // A prompt waiting for the person closes with the turn.
        if let Some(asking) = self.screens.lock().unwrap().get(session_id).and_then(|run| run.asking.clone()) {
            asking.store(true, std::sync::atomic::Ordering::Release);
        }
        for host in self.all_of(session_id) {
            host.turn_cancelled(session_id);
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
        // A parked yes of a session with no turn now ends too.
        let parked: Vec<String> = self.parked.lock().unwrap().keys().cloned().collect();
        for session_id in parked {
            self.end_parked(&session_id);
        }
        self.openers.lock().unwrap().clear();
        self.rows.lock().unwrap().clear();
        // The readers' voice conversations end with the switch (their yes
        // ended above); nobody else's conversation ever asks for one.
        let readers: Vec<String> = self.remembers.lock().unwrap().keys().cloned().collect();
        for session_id in readers {
            screen_run::voice_ended(Some(&session_id));
        }
        self.escaped.lock().unwrap().clear();
        let hosts: Vec<Arc<Host>> = self.hosts.lock().unwrap().values().cloned().collect();
        for host in hosts {
            host.shutdown();
        }
    }

    /// Whether `session_id` is a run in an agent space (#EDE-126).
    fn in_space(&self, session_id: &str) -> bool {
        self.home(session_id).is_some_and(|target| target != Target::Person)
    }

    /// #EXP-2804: the person took their screen back (Esc, the tray's
    /// Stop): the run's calls go back to its own target, nothing is asked
    /// again in this turn, and the session's next question waits.
    fn drop_screen(&self, session_id: &str) {
        let ended = {
            let mut screens = self.screens.lock().unwrap();
            let run = screens.entry(session_id.to_string()).or_default();
            let ended = run.allowed.then(|| run.run.take()).flatten();
            run.allowed = false;
            run.on_person = false;
            run.closed.get_or_insert(Answer::Closed);
            ended
        };
        self.back_off(session_id);
        self.end_parked(session_id);
        if let Some(run) = ended {
            log::info!("[computer] the person's screen is no longer allowed for session {session_id}");
            self.confirm().end(session_id, &run, false);
        }
    }

    /// #EXP-2804: the desktop ended the run's yes on its own (the screen
    /// locked, it sat idle, a question for another run of the session):
    /// an ended run, not an error to retry. Nothing is asked again in this
    /// turn; it was no no of the person's, so no wait is added.
    fn withdraw_screen(&self, session_id: &str) {
        let ended = {
            let mut screens = self.screens.lock().unwrap();
            let run = screens.entry(session_id.to_string()).or_default();
            let ended = run.allowed.then(|| run.run.take()).flatten();
            run.allowed = false;
            run.on_person = false;
            run.closed.get_or_insert(Answer::Withdrawn);
            ended
        };
        self.end_parked(session_id);
        // Its grant and its connection go too (the desktop's yes is gone).
        if let Some(run) = ended {
            self.confirm().end(session_id, &run, false);
        }
        log::info!("[computer] the desktop ended session {session_id}'s yes for the person's screen");
    }

    /// A no: the session's next question waits, longer each time.
    fn back_off(&self, session_id: &str) {
        let mut backoff = self.backoff.lock().unwrap();
        let wait = backoff.get(session_id).map_or(BACKOFF_FIRST, |(_, wait)| (*wait * 2).min(BACKOFF_MAX));
        backoff.insert(session_id.to_string(), (Instant::now() + wait, wait));
    }

    /// The run's whole screen state goes (its end, a new grant, the switch
    /// off): an open prompt closes, a yes (a parked one too) ends at the
    /// desktop for good.
    fn forget_screen(&self, session_id: &str) {
        self.end_parked(session_id);
        let Some(run) = self.screens.lock().unwrap().remove(session_id) else { return };
        if let Some(asking) = run.asking {
            asking.store(true, std::sync::atomic::Ordering::Release);
        }
        if let (true, Some(id)) = (run.allowed, run.run) {
            self.confirm().end(session_id, &id, false);
        }
    }

    /// The person's Esc on their screen ended the yes of every run it
    /// aborted.
    fn settle_escapes(&self) {
        let escaped: Vec<String> = self.escaped.lock().unwrap().drain().collect();
        for session_id in escaped {
            self.drop_screen(&session_id);
        }
    }

    /// #EXP-2804: the person's answer for `session_id`: the yes or no it
    /// gave earlier in this run, else asked now (one prompt per run at a
    /// time). A run that ended, or whose turn stopped, while the prompt
    /// waited keeps no yes.
    fn ask(&self, session_id: &str, label: &str) -> Answer {
        // #EXP-2804 (review S1): only a turn the person's own message opened
        // continues a parked yes; any other ends it, and asks.
        let opener = self.openers.lock().unwrap().get(session_id).copied();
        let own_turn = opener == Some(screen_run::Opener::Own);
        // #EXP-2818: only the screen-memory reader's spoken turn, opened by
        // the person's own message, names its voice conversation: every
        // other turn is asked as one turn.
        let voice = self.talks(session_id).filter(|_| own_turn);
        // A turn that continues nothing ends what is parked.
        if !own_turn || !(screen_run::carries_over(session_id) || voice.is_some()) {
            self.end_parked(session_id);
        }
        let (asking, id, continues) = {
            let mut screens = self.screens.lock().unwrap();
            let run = screens.entry(session_id.to_string()).or_default();
            if run.allowed {
                return Answer::Allowed;
            }
            if let Some(closed) = &run.closed {
                return closed.clone();
            }
            if run.asking.is_some() {
                return Answer::Busy;
            }
            // Asking is never free: a session that got a no waits, and
            // nothing on this host asks twice within [`ASK_GAP`] (a turn
            // continuing a parked yes is not a new question).
            let continues = if own_turn && (screen_run::carries_over(session_id) || voice.is_some()) { self.parked.lock().unwrap().remove(session_id) } else { None };
            let now = Instant::now();
            if let Some((until, _)) = self.backoff.lock().unwrap().get(session_id).filter(|(until, _)| *until > now) {
                return Answer::Later(until.saturating_duration_since(now).as_secs().max(1));
            }
            // The gap runs from the last question's answer or close.
            if continues.is_none() {
                if let Some(next) = self.last_ask.lock().unwrap().map(|at| at + ASK_GAP).filter(|next| *next > now) {
                    return Answer::Later(next.saturating_duration_since(now).as_secs().max(1));
                }
            }
            let asking = Arc::new(std::sync::atomic::AtomicBool::new(false));
            run.asking = Some(asking.clone());
            (asking, screen_run::run_id(), continues)
        };
        let confirm = self.confirm();
        let stopped = || asking.load(std::sync::atomic::Ordering::Acquire);
        log::info!("[computer] asking the person for their screen for session {session_id}");
        let answer = confirm.ask(session_id, &id, &screen_run::summary(session_id, label, opener), continues.as_deref(), voice.as_deref(), &stopped);
        // The gap is against question after question: a turn that
        // continued a yes asked nothing new, so it starts no gap (a new
        // voice conversation right after it is asked, not put off). The
        // desktop may have shown a prompt for the continuation (the person
        // was not there) and they allowed it: no gap then either; its own
        // back-off per asker still holds. A refused continuation, a fresh
        // yes or no and a timeout all start it.
        if !(continues.is_some() && answer == Answer::Allowed) {
            *self.last_ask.lock().unwrap() = Some(Instant::now());
        }
        // A display change ends a question unanswered: ask again once; a
        // second in a row is a prompt nobody answered (its wait, closed
        // for the turn), never a loop.
        let answer = {
            let mut changed = self.display_changed.lock().unwrap();
            match answer {
                Answer::DisplayChanged if !changed.insert(session_id.to_string()) => {
                    changed.remove(session_id);
                    Answer::Timeout
                }
                Answer::DisplayChanged => Answer::DisplayChanged,
                other => {
                    changed.remove(session_id);
                    other
                }
            }
        };
        let refused = matches!(answer, Answer::Declined | Answer::Timeout);
        let kept = {
            let mut screens = self.screens.lock().unwrap();
            match screens.get_mut(session_id).filter(|run| run.asking.as_ref().is_some_and(|mine| Arc::ptr_eq(mine, &asking))) {
                Some(run) if !stopped() => {
                    run.asking = None;
                    match answer {
                        Answer::Allowed => {
                            run.allowed = true;
                            run.run = Some(id.clone());
                        }
                        Answer::Declined => run.closed = Some(Answer::Declined),
                        Answer::Timeout => run.closed = Some(Answer::Closed),
                        _ => {}
                    }
                    true
                }
                // The turn was stopped while the prompt waited: nothing more
                // is asked in it (no wait added: the person said no no).
                Some(run) => {
                    run.asking = None;
                    run.closed.get_or_insert(Answer::Closed);
                    false
                }
                None => false,
            }
        };
        if refused {
            self.back_off(session_id);
        }
        if kept && answer == Answer::Allowed {
            self.backoff.lock().unwrap().remove(session_id);
        }
        if kept {
            return answer;
        }
        // The yes came too late for this turn: the desktop forgets it too.
        if answer == Answer::Allowed {
            confirm.end(session_id, &id, false);
        }
        Answer::Cancelled
    }

    /// #EXP-2804: what stands between a call and the person's screen:
    /// `None` = the person's host takes it (its own gate still refuses
    /// Agent space only, an Esc, a locked screen).
    fn person_gate(&self, session_id: &str, label: &str) -> Option<Value> {
        if !self.confirm().needed() {
            return None;
        }
        // Agent space only: the host refuses it, and nothing is asked.
        if self.space_only() {
            return None;
        }
        // An Esc answers until the run's next turn; nothing is asked meanwhile.
        if self.hosts.lock().unwrap().get(&Target::Person).is_some_and(|person| person.aborted(session_id)) {
            return None;
        }
        match self.ask(session_id, label) {
            Answer::Allowed => None,
            answer => Some(tools::error(screen_run::refusal(&answer))),
        }
    }

    /// #EXP-2818: `session_id` was handed the app's screen memory (`Some`:
    /// the root session of its tree, from its launch row, never from
    /// anything the agent says) or lost it (`None`). The root is kept as
    /// first said: a later launch naming another one leaves the session
    /// without a root, and it reads nothing.
    pub(crate) fn set_remembers(&self, session_id: &str, root: Option<&str>) {
        if let Some(root) = root {
            let root = Some(root.trim().to_string()).filter(|root| !root.is_empty());
            let mut remembers = self.remembers.lock().unwrap();
            match remembers.get(session_id) {
                Some(known) if *known != root => {
                    log::warn!("[computer] session {session_id} was handed screen memory for another tree than before: it reads nothing");
                    remembers.insert(session_id.to_string(), None);
                }
                Some(_) => {}
                None => drop(remembers.insert(session_id.to_string(), root)),
            }
            return;
        }
        // The run ended: so did its voice conversation, and its yes (while
        // it still counts as the reader's).
        self.voice_over(Some(session_id));
        self.remembers.lock().unwrap().remove(session_id);
        self.call_readers.lock().unwrap().remove(session_id);
    }

    /// #EXP-2818: `session_id`, a CALL's own session, holds screen memory
    /// ([`Hosts::set_remembers`] too).
    pub(crate) fn set_call_reader(&self, session_id: &str) {
        self.call_readers.lock().unwrap().insert(session_id.to_string());
    }

    /// A call's session whose call this desk's microphone does not hold.
    fn call_elsewhere(&self, session_id: &str) -> bool {
        self.call_readers.lock().unwrap().contains(session_id) && !screen_run::call_is_here(session_id)
    }

    /// #EXP-2818: the voice conversation of `session_id`'s running turn:
    /// the screen-memory reader's, and the turn began with an utterance.
    fn talks(&self, session_id: &str) -> Option<String> {
        let reader = self.remembers.lock().unwrap().contains_key(session_id);
        let spoken = self.rows.lock().unwrap().get(session_id).is_some_and(|row| screen_run::voice_spoke(session_id, row));
        if reader && spoken && !self.call_elsewhere(session_id) { screen_run::voice_of(session_id) } else { None }
    }

    /// #EXP-2818: `session_id`'s voice conversation ended (`None` = every
    /// session's, [`screen_run::VOICES`]): its yes ends at the desktop at
    /// once, the parked one between two turns and a spoken turn's own; the
    /// next turn is asked.
    pub(crate) fn voice_over(&self, session_id: Option<&str>) {
        let over = match session_id {
            Some(session_id) => vec![session_id.to_string()],
            None => screen_run::voice_sessions(),
        };
        for session_id in over {
            // A spoken turn's yes is the conversation's: it ends with it.
            let talking = self.talks(&session_id).is_some();
            if screen_run::voice_ended(Some(&session_id)).is_empty() {
                continue;
            }
            self.end_parked(&session_id);
            if talking {
                self.forget_screen(&session_id);
            }
            log::info!("[computer] session {session_id}'s voice conversation ended");
        }
    }

    /// #EXP-2818: what stands between a session and the STORED screen
    /// (screen memory's last ten minutes): `None` = it may read. Nothing
    /// here ever asks the person: they allowed the app to read it once
    /// (`screenMemoryRead`) and withdraw that in Settings.
    /// - "Agent space only" refuses;
    /// - a call's session reads only while this desk's microphone holds
    ///   its call;
    /// - only a session screen memory was handed to reads, and only for
    ///   the tree its launch named;
    /// - where a desktop keeps the permission (Exponential Desktop), it is
    ///   asked at this very read whether it holds for that session and
    ///   tree: the permission itself, the lock, Agent space only and a
    ///   take-back in the tray all end the reading at the next call;
    /// - elsewhere the person's Screen memory switch is the consent, as
    ///   before.
    pub(crate) fn memory_gate(&self, session_id: &str) -> Option<Value> {
        if self.space_only() {
            return Some(tools::error(screen_run::MEMORY_SPACE_ONLY));
        }
        // A call reads only while this desk's microphone holds it, on
        // every desktop.
        if self.call_elsewhere(session_id) {
            return Some(tools::error(screen_run::MEMORY_CALL_ELSEWHERE));
        }
        let confirm = self.confirm();
        if !confirm.needed() {
            return None;
        }
        let root = match self.remembers.lock().unwrap().get(session_id) {
            None => return Some(tools::error(screen_run::MEMORY_NOT_READER)),
            Some(None) => return Some(tools::error(screen_run::MEMORY_NO_ROOT)),
            Some(Some(root)) => root.clone(),
        };
        match confirm.permits(session_id, &root, screen_run::Permission::ScreenMemoryRead) {
            Ok(screen_run::Verdict::Allowed) => None,
            Ok(verdict) => Some(tools::error(screen_run::memory_refusal(verdict))),
            Err(why) => Some(tools::error(screen_run::memory_unknown(&why))),
        }
    }

    /// #EXP-2818: may the app's own capture for Screen memory keep what is
    /// on the screen NOW? The same verdict as a read, asked as
    /// [`screen_run::CAPTURER`]: where no session may read, nothing new is
    /// kept either. `None` = the desktop could not say (no connection, a
    /// restart, one older than the check): nothing new is kept, and what
    /// was kept is NOT forgotten for it; only an answer forgets.
    pub(crate) fn capture_verdict(&self) -> Option<screen_run::Verdict> {
        if self.space_only() {
            return Some(screen_run::Verdict::SpaceOnly);
        }
        let confirm = self.confirm();
        if !confirm.needed() {
            return Some(screen_run::Verdict::Allowed);
        }
        confirm.permits(screen_run::CAPTURER, screen_run::CAPTURER, screen_run::Permission::ScreenMemoryRead).ok()
    }

    /// #EXP-2804: the `use_screen` tool: where a space run's next calls go.
    fn use_screen(&self, session_id: &str, label: &str, home: Target, arguments: &Value) -> Value {
        let said = |text: &str, on: &str| json!({ "content": [{ "type": "text", "text": text }], "structuredContent": { "screen": on } });
        let screen = arguments.get("screen").and_then(Value::as_str);
        match (home, screen) {
            (_, Some(screen)) if screen != "person" && screen != "space" => tools::error("`screen` must be \"person\" or \"space\"."),
            (_, None) => tools::error("`screen` must be \"person\" or \"space\"."),
            (Target::Person, Some("person")) => said("You already work on the person's screen.", "person"),
            (Target::Person, _) => tools::error(NO_SPACE_OF_ITS_OWN),
            (_, Some("space")) => {
                if let Some(run) = self.screens.lock().unwrap().get_mut(session_id) {
                    run.on_person = false;
                }
                said(screen_run::IN_SPACE, "space")
            }
            (_, _) => {
                // Agent space only is a hard no: nothing is asked.
                if self.space_only() {
                    let mut refused = tools::error(screen_run::SPACE_ONLY);
                    refused["structuredContent"] = json!({ "refusal": "wrong_display", "kind": "spaceOnly", "work": [] });
                    return refused;
                }
                let confirm = self.confirm();
                if !confirm.needed() {
                    return tools::error(screen_run::refusal(&Answer::Unavailable("this desktop cannot ask".to_string())));
                }
                match self.ask(session_id, label) {
                    Answer::Allowed => {}
                    answer => return tools::error(screen_run::refusal(&answer)),
                }
                let person = self.host(Target::Person);
                person.admit(session_id);
                if let Some(hook) = self.host(home).hook_of(session_id) {
                    person.set_hook(session_id, hook);
                }
                let switched = match self.screens.lock().unwrap().get_mut(session_id) {
                    Some(run) if run.allowed => {
                        run.on_person = true;
                        true
                    }
                    _ => false,
                };
                // The run ended, or its yes went, between the answer and here.
                if !switched || self.home(session_id).is_none() {
                    person.end(session_id);
                    return tools::error(ENDED);
                }
                log::info!("[computer] session {session_id} works on the person's screen");
                said(screen_run::ON_PERSON, "person")
            }
        }
    }
}

/// #EDE-272: the tray's Stop, as a person-screen call's refusal says it.
fn stopped_by_tray(reply: &Value) -> bool {
    reply["isError"] == true && reply["content"][0]["text"].as_str().is_some_and(|text| text.contains("stopped by user"))
}

/// #EXP-2804: the compositor refused a call for want of the run's yes:
/// the desktop ended it (every such refusal names `confirm_screen_run`).
fn yes_withdrawn(reply: &Value) -> bool {
    reply["isError"] == true && reply["content"][0]["text"].as_str().is_some_and(|text| text.contains("(confirm_screen_run)"))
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
        self.settle_escapes();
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
        if target == Target::Person && stopped_by_tray(&reply) {
            self.drop_screen(session_id);
        } else if target == Target::Person && yes_withdrawn(&reply) {
            self.withdraw_screen(session_id);
            reply = tools::error(screen_run::WITHDRAWN);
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
            // A space's host is its one run's: it goes with it.
            if target != Target::Person {
                self.hosts.lock().unwrap().remove(&target);
                // #EXP-2804: and its grant on the person's screen.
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
        assert!(hosts.engaged());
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
        assert!(!hosts.engaged() && !person.engaged());
        assert!(person.in_flight.lock().unwrap().granted.is_empty());
    }

    /// #EXP-2804: a [`Hosts`] whose person is asked by `fake`, on Auto.
    fn asked_by(fake: crate::screen_run::tests::FakeConfirm) -> (Hosts, Arc<crate::screen_run::tests::FakeConfirm>) {
        let hosts = Hosts::default();
        let fake = Arc::new(fake);
        hosts.set_confirm(fake.clone());
        *hosts.pick.lock().unwrap() = Some(None);
        (hosts, fake)
    }

    /// The host's own pause between two questions has passed.
    fn rested(hosts: &Hosts) {
        *hosts.last_ask.lock().unwrap() = None;
    }

    fn text(reply: &Value) -> &str {
        reply["content"][0]["text"].as_str().unwrap_or_default()
    }

    fn to_person() -> Value {
        json!({ "screen": "person" })
    }

    fn asked(fake: &crate::screen_run::tests::FakeConfirm) -> usize {
        fake.asked.lock().unwrap().len()
    }

    /// #EXP-2804: "Agent space only" is a hard no: `use_screen` is refused
    /// `spaceOnly` and nothing is asked; a person run's call there goes to
    /// the host's own gate (which refuses it) without a prompt either.
    #[test]
    fn agent_space_only_refuses_the_persons_screen_without_asking() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        *hosts.pick.lock().unwrap() = Some(Some(crate::work_screen::SPACE_PICK.to_string()));
        let space = hosts.admit_space("s1");
        let refused = hosts.call("s1", "EXP-1", "use_screen", to_person());
        assert_eq!(refused["isError"], true);
        assert_eq!(text(&refused), screen_run::SPACE_ONLY);
        assert_eq!(refused["structuredContent"]["kind"], "spaceOnly");
        hosts.admit("p1", Target::Person);
        assert!(hosts.person_gate("p1", "EXP-2").is_none(), "the host's gate answers spaceOnly");
        assert_eq!(asked(&fake), 0, "nothing is asked");
        assert_eq!(hosts.of("s1").unwrap().target, space, "the run stays in its space");
    }

    /// #EXP-2804: a space run reaches the person's screen only after the
    /// person's yes, asked once per turn with a fresh id and who started
    /// the run; it switches back and forth without a second prompt. A no
    /// holds for the turn and makes the session's next question wait; a
    /// new turn asks again.
    #[test]
    fn a_space_run_works_on_the_persons_screen_only_after_the_persons_yes() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Declined, Answer::Allowed, Answer::Allowed]));
        let declined = hosts.admit_space("no");
        assert_eq!(text(&hosts.call("no", "EXP-1", "use_screen", to_person())), screen_run::DECLINED);
        rested(&hosts);
        assert_eq!(text(&hosts.call("no", "EXP-1", "use_screen", to_person())), screen_run::DECLINED);
        assert_eq!(asked(&fake), 1, "a no is not asked again in the turn");
        assert_eq!(hosts.of("no").unwrap().target, declined);
        assert!(!hosts.host(Target::Person).admitted("no"), "no grant on the person's screen");
        hosts.turn_started("no");
        assert!(text(&hosts.call("no", "EXP-1", "use_screen", to_person())).contains("too recently"), "the next turn waits after a no");
        assert_eq!(asked(&fake), 1);

        rested(&hosts);
        let space = hosts.admit_space("yes");
        crate::set_run_origin("yes", "queued by a team agent", false);
        let hook = Arc::new(Mutex::new(0));
        hosts.set_hook("yes", {
            let hook = hook.clone();
            Arc::new(move || *hook.lock().unwrap() += 1)
        });
        hosts.turn_prompt("yes", screen_run::Opener::Own);
        let allowed = hosts.call("yes", "EXP-2804", "use_screen", to_person());
        assert_eq!(text(&allowed), screen_run::ON_PERSON, "{allowed}");
        let (session, first, summary) = fake.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((session.as_str(), summary.as_str()), ("yes", "EXP-2804 · queued by a team agent"), "asked for this run, saying who started it");
        assert_eq!(hosts.of("yes").unwrap().target, Target::Person);
        assert!(hosts.host(Target::Person).hook_of("yes").is_some(), "Esc on the person's screen stops its turn too");
        assert_eq!(text(&hosts.call("yes", "EXP-2804", "use_screen", json!({ "screen": "space" }))), screen_run::IN_SPACE);
        assert_eq!(hosts.of("yes").unwrap().target, space, "back in its own space, which it kept");
        assert_eq!(text(&hosts.call("yes", "EXP-2804", "use_screen", to_person())), screen_run::ON_PERSON);
        assert_eq!(asked(&fake), 2, "the yes holds for the turn");
        assert_eq!(hosts.call("yes", "EXP-2804", "use_screen", json!({ "screen": "theirs" }))["isError"], true);

        // The turn ends: so does the yes, at the desktop too; the next turn asks with a new id.
        hosts.turn_ended("yes");
        assert_eq!(fake.ended.lock().unwrap().as_slice(), [("yes".to_string(), first.clone())]);
        assert_eq!(hosts.of("yes").unwrap().target, space);
        hosts.turn_started("yes");
        rested(&hosts);
        assert_eq!(text(&hosts.call("yes", "EXP-2804", "use_screen", to_person())), screen_run::ON_PERSON);
        let (_, second, _) = fake.asked.lock().unwrap().last().cloned().unwrap();
        assert!(second != first && second.len() == 32, "a fresh id per turn");
    }

    /// #EXP-2804: the person's Esc on their screen ends the turn's yes: its
    /// calls go back to its space, the desktop forgets the yes, and nothing
    /// is asked again in that turn; the tray's Stop (a parked session's
    /// refusal) does the same.
    #[test]
    fn esc_and_the_trays_stop_end_the_yes_for_the_turn() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed, Answer::Allowed]));
        let space = hosts.admit_space("s1");
        hosts.call("s1", "EXP-1", "use_screen", to_person());
        let person = hosts.host(Target::Person);
        person.lease("s1", "EXP-1", &tools::tests::FakeBackend::default()).unwrap();
        person.abort();
        hosts.settle_escapes();
        assert_eq!(hosts.of("s1").unwrap().target, space);
        assert_eq!(fake.ended.lock().unwrap().len(), 1);
        rested(&hosts);
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), screen_run::ENDED_THIS_TURN);
        assert_eq!(asked(&fake), 1, "not asked again in the turn");
        hosts.turn_started("s1");
        assert!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())).contains("too recently"), "the session waits after an Esc");

        assert!(stopped_by_tray(&tools::error("eDE (/run/x.sock): conflict: stopped by user: the person pressed Stop")));
        assert!(!stopped_by_tray(&tools::error("The person's screen is locked.")));
        hosts.backoff.lock().unwrap().clear();
        rested(&hosts);
        hosts.call("s1", "EXP-1", "use_screen", to_person());
        assert_eq!(hosts.of("s1").unwrap().target, Target::Person);
        hosts.drop_screen("s1");
        assert_eq!(hosts.of("s1").unwrap().target, space);
        assert_eq!(fake.ended.lock().unwrap().len(), 2);
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), screen_run::ENDED_THIS_TURN);
    }

    /// #EXP-2804: the desktop ending a yes itself (a lock, idle, another
    /// run of the session asking) is an ended run: the next calls go back
    /// to the space, nothing is asked again in the turn, and no wait is
    /// added for the next one.
    #[test]
    fn a_yes_the_desktop_ended_is_an_ended_run_not_a_retry() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed, Answer::Allowed]));
        let space = hosts.admit_space("s1");
        hosts.call("s1", "EXP-1", "use_screen", to_person());
        assert_eq!(hosts.of("s1").unwrap().target, Target::Person);
        let refused = tools::error("eDE (/run/x.sock): forbidden: the person has not allowed this run to use their screen (confirm_screen_run)");
        assert!(yes_withdrawn(&refused));
        assert!(!yes_withdrawn(&tools::error("The person's screen is locked.")));
        hosts.withdraw_screen("s1");
        assert_eq!(hosts.of("s1").unwrap().target, space);
        assert_eq!(fake.ended.lock().unwrap().len(), 1);
        rested(&hosts);
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), screen_run::WITHDRAWN);
        assert_eq!(asked(&fake), 1, "not asked again in the turn");
        hosts.turn_started("s1");
        rested(&hosts);
        hosts.call("s1", "EXP-1", "use_screen", to_person());
        assert_eq!(asked(&fake), 2, "the next turn asks without a wait");
    }

    /// #EXP-2804: the run's end closes a prompt still waiting (no yes is
    /// kept for it) and ends a yes it had, its grant on the person's
    /// screen included; a stopped turn closes the prompt too. While one
    /// prompt waits, the run gets no second one.
    #[test]
    fn the_runs_end_or_a_stopped_turn_closes_the_prompt_and_ends_the_yes() {
        let mut hanging = crate::screen_run::tests::FakeConfirm::answering(Vec::new());
        hanging.hang = true;
        let (hosts, fake) = asked_by(hanging);
        let hosts = Arc::new(hosts);
        hosts.admit_space("s1");
        let asking = |hosts: &Arc<Hosts>| {
            let hosts = hosts.clone();
            std::thread::spawn(move || hosts.call("s1", "EXP-1", "use_screen", json!({ "screen": "person" })))
        };
        let wait_asked = |count: usize| {
            while asked(&fake) < count {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let first = asking(&hosts);
        wait_asked(1);
        let second = hosts.call("s1", "EXP-1", "use_screen", to_person());
        assert!(text(&second).contains("another Exponential Desktop prompt is open"), "{second}");
        hosts.turn_cancelled("s1");
        assert_eq!(text(&first.join().unwrap()), CANCELLED);
        // The stopped turn asks no more; the next one does.
        hosts.turn_ended("s1");
        rested(&hosts);
        let again = asking(&hosts);
        wait_asked(2);
        ToolHost::end(&*hosts, "s1");
        assert_eq!(text(&again.join().unwrap()), CANCELLED);
        assert!(!hosts.host(Target::Person).admitted("s1"));

        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        hosts.admit_space("s2");
        hosts.call("s2", "EXP-2", "use_screen", to_person());
        assert!(hosts.host(Target::Person).admitted("s2"));
        ToolHost::end(&hosts, "s2");
        assert!(!hosts.host(Target::Person).admitted("s2"), "its grant on the person's screen ends with it");
        assert_eq!(fake.ended.lock().unwrap().len(), 1);
        assert_eq!(hosts.call("s2", "EXP-2", "use_screen", to_person())["content"][0]["text"], ENDED);

        // The switch going off ends every yes.
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        hosts.admit_space("s3");
        hosts.call("s3", "EXP-3", "use_screen", to_person());
        hosts.shutdown();
        assert_eq!(fake.ended.lock().unwrap().len(), 1);
    }

    /// #EXP-2804 (#EXP-2805 route B): a run the launch placed on the
    /// person's screen is asked for too, before its first call reaches it,
    /// however it was started; a no answers before any backend opens. A new
    /// grant of the session is a new run: an earlier yes is gone. Nothing on
    /// this host asks twice within a few seconds. Where no desktop asks
    /// (X11, macOS, Windows) nothing changes.
    #[test]
    fn a_run_placed_on_the_persons_screen_is_asked_before_its_first_call() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Declined, Answer::Allowed]));
        hosts.admit("p1", Target::Person);
        let refused = hosts.call("p1", "EXP-1", "screenshot", json!({}));
        assert_eq!(text(&refused), screen_run::DECLINED);
        assert_eq!(text(&hosts.call("p1", "EXP-1", "use_screen", json!({ "screen": "space" }))), NO_SPACE_OF_ITS_OWN);
        hosts.admit("p2", Target::Person);
        assert!(text(&hosts.person_gate("p2", "EXP-2").unwrap()).contains("too recently"), "the host's pause between questions");
        rested(&hosts);
        assert!(hosts.person_gate("p2", "EXP-2").is_none(), "allowed");
        assert!(hosts.person_gate("p2", "EXP-2").is_none());
        assert_eq!(asked(&fake), 2, "asked once per turn");
        hosts.admit("p2", Target::Person);
        assert_eq!(fake.ended.lock().unwrap().len(), 1, "a new grant ends the earlier run's yes");
        assert!(hosts.screens.lock().unwrap().get("p2").is_none());

        let elsewhere = crate::screen_run::tests::FakeConfirm::default();
        let (hosts, fake) = asked_by(elsewhere);
        hosts.admit("p3", Target::Person);
        assert!(hosts.person_gate("p3", "EXP-3").is_none());
        assert_eq!(asked(&fake), 0);
        hosts.admit_space("s3");
        assert!(text(&hosts.call("s3", "EXP-3", "use_screen", to_person())).contains("could not be asked"), "never the screen without a prompt");
    }

    /// #EXP-2804 (decided): a turn of a run the person's own account
    /// started parks its yes at its end, and the chat's next turn asks with
    /// `continues` (eDE answers it without a prompt only while the person
    /// is at the machine), outside the host's pause between questions. A
    /// run an app, a team agent or another session started never carries
    /// over; Esc or the run's end ends a parked yes for good.
    #[test]
    fn the_persons_own_chat_continues_a_parked_yes_on_its_next_turn() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed, Answer::Allowed, Answer::Allowed, Answer::Allowed]));
        hosts.admit("own", Target::Person);
        crate::set_run_origin("own", "from your account", true);
        assert!(hosts.person_gate("own", "EXP-1").is_none());
        hosts.turn_ended("own");
        let (_, first, _) = fake.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!(fake.kept.lock().unwrap().as_slice(), [true], "the turn's grants end, its yes is parked");
        hosts.turn_prompt("own", screen_run::Opener::Own);
        hosts.turn_started("own");
        assert!(hosts.person_gate("own", "EXP-1").is_none(), "no pause for a continued yes");
        assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), Some(first.clone()));
        let (_, second, _) = fake.asked.lock().unwrap().last().cloned().unwrap();
        assert_ne!(second, first, "every turn has its own id");
        ToolHost::end(&hosts, "own");
        assert_eq!(fake.kept.lock().unwrap().last(), Some(&false), "the run's end ends it for good");

        rested(&hosts);
        hosts.admit("app", Target::Person);
        crate::set_run_origin("app", "queued by an app", false);
        assert!(hosts.person_gate("app", "EXP-2").is_none());
        hosts.turn_ended("app");
        assert_eq!(fake.kept.lock().unwrap().last(), Some(&false), "an app's run never parks");
        hosts.turn_started("app");
        rested(&hosts);
        assert!(hosts.person_gate("app", "EXP-2").is_none());
        assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), None, "it asks anew");
    }

    /// #EDE-322: a question the desktop ended because its display changed
    /// is nobody's no: the run may ask once more; a second such end in a
    /// row counts as a prompt nobody answered (closed for the turn, a wait).
    #[test]
    fn a_display_change_is_asked_again_once_never_in_a_loop() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::DisplayChanged, Answer::DisplayChanged, Answer::DisplayChanged, Answer::Allowed]));
        hosts.admit("moved", Target::Person);
        crate::set_run_origin("moved", "from your account", true);
        hosts.turn_prompt("moved", screen_run::Opener::Own);
        let first = hosts.person_gate("moved", "EXP-1").expect("not allowed");
        assert_eq!(text(&first), screen_run::refusal(&Answer::DisplayChanged), "nobody's no");
        rested(&hosts);
        let second = hosts.person_gate("moved", "EXP-1").expect("not allowed");
        assert_eq!(text(&second), screen_run::refusal(&Answer::Timeout), "a second in a row: unanswered");
        assert_eq!(asked(&fake), 2);
        rested(&hosts);
        let third = hosts.person_gate("moved", "EXP-1").expect("closed for the turn");
        assert_eq!(asked(&fake), 2, "not asked again in the turn");
        assert!(!text(&third).is_empty());
        assert!(hosts.backoff.lock().unwrap().contains_key("moved"), "it waits like an unanswered prompt");
    }

    /// The person's own chat with a yes parked by its last turn.
    fn parked_for(hosts: &Hosts, session: &str) {
        hosts.admit(session, Target::Person);
        crate::set_run_origin(session, "from your account", true);
        hosts.turn_prompt(session, screen_run::Opener::Own);
        assert!(hosts.person_gate(session, "EXP-1").is_none());
        hosts.turn_ended(session);
        assert!(hosts.parked.lock().unwrap().contains_key(session));
        rested(hosts);
    }

    /// #EXP-2804 (review S1): a parked yes is continued only by a turn the
    /// person's own message opened. A teammate's message, a wake (a
    /// child's report, CI, a trigger, another session) or a turn nobody
    /// told of (the reviewer's run: no `turn_started`, no prompt) ends it
    /// and asks anew, naming what opened the turn; so does a turn that
    /// read the person's message AND another's.
    #[test]
    fn only_the_persons_own_message_continues_a_parked_yes() {
        use screen_run::Opener;
        let cases: [(&str, &[Opener], &str); 4] = [
            ("teammate", &[Opener::Member], screen_run::MEMBER_OPENED),
            ("wake", &[Opener::Other], screen_run::WOKEN),
            ("untold", &[], screen_run::WOKEN),
            ("mixed", &[Opener::Own, Opener::Other], screen_run::WOKEN),
        ];
        for (session, prompts, said) in cases {
            let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed, Answer::Allowed]));
            parked_for(&hosts, session);
            for opener in prompts {
                hosts.turn_prompt(session, *opener);
            }
            assert!(hosts.person_gate(session, "EXP-1").is_none());
            assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), None, "{session}: asked anew");
            assert!(!hosts.parked.lock().unwrap().contains_key(session), "{session}");
            assert_eq!(fake.kept.lock().unwrap().as_slice(), [true, false], "{session}: the parked yes ended for good");
            let (_, _, summary) = fake.asked.lock().unwrap().last().cloned().unwrap();
            assert!(summary.contains(said), "{session}: {summary}");
        }
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed, Answer::Allowed]));
        parked_for(&hosts, "own");
        hosts.turn_prompt("own", Opener::Own);
        assert!(hosts.person_gate("own", "EXP-1").is_none());
        assert!(fake.continued.lock().unwrap().last().cloned().unwrap().is_some(), "the person's own message continues it");
        let (_, _, summary) = fake.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!(summary, "EXP-1 · from your account");
    }

    /// #EXP-2804 (review S2): an Esc just before the turn's end, or the
    /// switch going off, never leaves a yes parked.
    #[test]
    fn an_esc_or_the_switch_off_ends_a_parked_yes_at_once() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        hosts.admit("s1", Target::Person);
        crate::set_run_origin("s1", "from your account", true);
        hosts.turn_prompt("s1", screen_run::Opener::Own);
        assert!(hosts.person_gate("s1", "EXP-1").is_none());
        let person = hosts.host(Target::Person);
        person.lease("s1", "EXP-1", &tools::tests::FakeBackend::default()).unwrap();
        person.abort();
        hosts.turn_ended("s1");
        assert!(!hosts.parked.lock().unwrap().contains_key("s1"), "an Esc's yes is not parked");
        assert_eq!(fake.kept.lock().unwrap().as_slice(), [false]);

        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        parked_for(&hosts, "s2");
        hosts.shutdown();
        assert!(hosts.parked.lock().unwrap().is_empty());
        assert_eq!(fake.kept.lock().unwrap().as_slice(), [true, false], "the switch off ends the parked yes");
    }

    /// #EXP-2804: a chat Stop while the prompt waits closes the turn's
    /// screen (no second prompt in it) without a wait for the next turn;
    /// a yes clears the waits an earlier no put on the session.
    #[test]
    fn a_stop_closes_the_turn_and_a_yes_clears_the_wait() {
        let mut hanging = crate::screen_run::tests::FakeConfirm::answering(Vec::new());
        hanging.hang = true;
        let (hosts, fake) = asked_by(hanging);
        let hosts = Arc::new(hosts);
        hosts.admit_space("s1");
        let asking = {
            let hosts = hosts.clone();
            std::thread::spawn(move || hosts.call("s1", "EXP-1", "use_screen", json!({ "screen": "person" })))
        };
        while asked(&fake) < 1 {
            std::thread::sleep(Duration::from_millis(5));
        }
        hosts.turn_cancelled("s1");
        asking.join().unwrap();
        rested(&hosts);
        assert_eq!(text(&hosts.call("s1", "EXP-1", "use_screen", to_person())), screen_run::ENDED_THIS_TURN);
        assert!(!hosts.backoff.lock().unwrap().contains_key("s1"), "a Stop is no no");

        let (hosts, _fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        hosts.admit_space("s2");
        hosts.back_off("s2");
        hosts.backoff.lock().unwrap().insert("s2".into(), (Instant::now(), BACKOFF_FIRST));
        hosts.call("s2", "EXP-1", "use_screen", to_person());
        assert!(!hosts.backoff.lock().unwrap().contains_key("s2"), "a yes clears the wait");
    }

    fn refused(reply: Option<Value>) -> String {
        text(&reply.expect("refused")).to_string()
    }

    use screen_run::{Permission, Verdict};

    /// A desktop that keeps permissions and never shows a prompt here.
    fn permitting(verdict: Verdict) -> (Hosts, Arc<crate::screen_run::tests::FakeConfirm>) {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(Vec::new()));
        fake.permit(Permission::ScreenMemoryRead, verdict);
        (hosts, fake)
    }

    /// #EXP-2818 (decided: asked once per app): the stored ten minutes open
    /// to the reader by the permission the person gave the app, and no read
    /// ever asks them. ATTACK: off = refused; the desktop is asked at EVERY
    /// read, so a withdrawal in Settings, the lock and a Stop in the tray
    /// each refuse the very next one.
    #[test]
    fn the_stored_screen_opens_by_the_apps_permission_and_never_by_a_question() {
        let (hosts, fake) = permitting(Verdict::NotAllowed);
        hosts.set_remembers("voice", Some("voice"));
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::memory_refusal(Verdict::NotAllowed));
        fake.permit(Permission::ScreenMemoryRead, Verdict::Allowed);
        assert!(hosts.memory_gate("voice").is_none());
        assert!(hosts.memory_gate("voice").is_none());
        // Whatever opened the turn, and with no turn at all: the permission
        // is the app's, not a turn's.
        hosts.turn_prompt("voice", screen_run::Opener::Other);
        hosts.turn_started("voice");
        assert!(hosts.memory_gate("voice").is_none());
        hosts.turn_ended("voice");
        assert!(hosts.memory_gate("voice").is_none());
        for verdict in [Verdict::Withdrawn, Verdict::Locked, Verdict::NotAllowed] {
            fake.permit(Permission::ScreenMemoryRead, verdict);
            let said = refused(hosts.memory_gate("voice"));
            assert_eq!(said, screen_run::memory_refusal(verdict));
            assert!(said.contains("No stored screenshot was read"), "{said}");
        }
        fake.permit(Permission::ScreenMemoryRead, Verdict::Allowed);
        assert!(hosts.memory_gate("voice").is_none(), "unlocked, allowed again: read");
        fake.taken_back.lock().unwrap().insert("voice".to_string());
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::memory_refusal(Verdict::TakenBack));
        assert_eq!(asked(&fake), 0, "no read ever raised a prompt");
        let checked = fake.checked.lock().unwrap().clone();
        assert_eq!(checked.len(), 10, "the desktop was asked at every read");
        assert!(checked.iter().all(|check| *check == ("voice".to_string(), "voice".to_string(), Permission::ScreenMemoryRead)));
    }

    /// ATTACK (#EXP-2818): "Agent space only" never shows the person's
    /// screen, its last ten minutes included, whatever the permission says;
    /// the desktop is not even asked.
    #[test]
    fn agent_space_only_reads_no_stored_screen() {
        let (hosts, fake) = permitting(Verdict::Allowed);
        *hosts.pick.lock().unwrap() = Some(Some(crate::work_screen::SPACE_PICK.to_string()));
        hosts.set_remembers("voice", Some("voice"));
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::MEMORY_SPACE_ONLY);
        assert!(fake.checked.lock().unwrap().is_empty());
        // The desktop's own word for it refuses as well.
        *hosts.pick.lock().unwrap() = Some(None);
        fake.permit(Permission::ScreenMemoryRead, Verdict::SpaceOnly);
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::MEMORY_SPACE_ONLY);
    }

    /// ATTACK (#EXP-2818): the permission is the app's, but only a session
    /// screen memory was handed to reads. A coding run the person allowed
    /// on their LIVE screen, and a session nobody knows, read nothing
    /// whatever the switches say, and the desktop is not asked for them.
    #[test]
    fn a_session_that_is_not_the_reader_reads_nothing_whatever_the_switches_say() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed]));
        for permission in [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead] {
            fake.permit(permission, Verdict::Allowed);
        }
        hosts.admit("coder", Target::Person);
        assert!(hosts.person_gate("coder", "EXP-1").is_none());
        assert_eq!(refused(hosts.memory_gate("coder")), screen_run::MEMORY_NOT_READER);
        assert_eq!(refused(hosts.memory_gate("stranger")), screen_run::MEMORY_NOT_READER);
        assert!(fake.checked.lock().unwrap().is_empty());
        // A reader that lost screen memory (its run ended) is one of them.
        hosts.set_remembers("voice", Some("voice"));
        assert!(hosts.memory_gate("voice").is_none());
        hosts.set_remembers("voice", None);
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::MEMORY_NOT_READER);
    }

    /// ATTACK (#EXP-2818, the reader's read of #459): a take-back is kept
    /// per TREE, so every read names the root its launch row gave, and
    /// nothing else ever sets it. No root = refused, the desktop not asked;
    /// a session launched again under another root reads nothing; a tree
    /// the person stopped stays stopped for a session it starts afterwards
    /// (its call), which would escape a take-back kept per session id.
    #[test]
    fn every_read_names_the_launch_rows_root_and_a_stopped_tree_stops_its_children() {
        let (hosts, fake) = permitting(Verdict::Allowed);
        hosts.set_remembers("orphan", Some("  "));
        assert_eq!(refused(hosts.memory_gate("orphan")), screen_run::MEMORY_NO_ROOT);
        assert!(fake.checked.lock().unwrap().is_empty(), "a read without a root never reaches the desktop");

        hosts.set_remembers("voice", Some("voice"));
        assert!(hosts.memory_gate("voice").is_none());
        // The same root again changes nothing; another one closes it.
        hosts.set_remembers("voice", Some("voice"));
        assert!(hosts.memory_gate("voice").is_none());
        hosts.set_remembers("voice", Some("elsewhere"));
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::MEMORY_NO_ROOT);
        hosts.set_remembers("voice", Some("voice"));
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::MEMORY_NO_ROOT, "it stays closed until its run ends");
        assert!(fake.checked.lock().unwrap().iter().all(|(_, root, _)| root == "voice"), "no other root was ever sent");

        // The person stops the conversation's tree; it starts a call.
        let (hosts, fake) = permitting(Verdict::Allowed);
        hosts.set_remembers("talk", Some("talk"));
        assert!(hosts.memory_gate("talk").is_none());
        fake.taken_back.lock().unwrap().insert("talk".to_string());
        hosts.set_remembers("talk-call", Some("talk"));
        hosts.set_call_reader("talk-call");
        screen_run::call_here("talk-call", true);
        assert_eq!(refused(hosts.memory_gate("talk-call")), screen_run::memory_refusal(Verdict::TakenBack));
        assert_eq!(fake.checked.lock().unwrap().last().cloned().unwrap(), ("talk-call".to_string(), "talk".to_string(), Permission::ScreenMemoryRead));
        // Another member's tree on this desktop is not stopped by it.
        hosts.set_remembers("other", Some("other"));
        assert!(hosts.memory_gate("other").is_none());
        screen_run::call_here("talk-call", false);
    }

    /// #EXP-2818: a desktop that cannot say whether the permission holds
    /// (older than the check, no connection) is a no, never a yes.
    #[test]
    fn a_desktop_that_cannot_say_reads_nothing() {
        let mute = crate::screen_run::tests::FakeConfirm { mute: true, ..crate::screen_run::tests::FakeConfirm::answering(Vec::new()) };
        let (hosts, fake) = asked_by(mute);
        fake.permit(Permission::ScreenMemoryRead, Verdict::Allowed);
        hosts.set_remembers("voice", Some("voice"));
        let said = refused(hosts.memory_gate("voice"));
        assert!(said.contains("could not say") && said.contains("No stored screenshot was read"), "{said}");
        assert_eq!(hosts.capture_verdict(), None, "and nothing new is kept, nothing forgotten: it gave no answer");
        assert_eq!(asked(&fake), 0);
    }

    /// #EXP-2818: where no desktop keeps such a permission (X11, macOS,
    /// Windows) the Screen memory switch is the consent, as before; "Agent
    /// space only" still closes both the reading and the keeping there.
    #[test]
    fn without_a_desktop_that_keeps_permissions_the_switch_is_the_consent() {
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::default());
        hosts.set_remembers("voice", Some("voice"));
        assert!(hosts.memory_gate("voice").is_none());
        assert_eq!(hosts.capture_verdict(), Some(Verdict::Allowed));
        *hosts.pick.lock().unwrap() = Some(Some(crate::work_screen::SPACE_PICK.to_string()));
        assert_eq!(refused(hosts.memory_gate("voice")), screen_run::MEMORY_SPACE_ONLY);
        assert_eq!(hosts.capture_verdict(), Some(Verdict::SpaceOnly));
        assert!(fake.checked.lock().unwrap().is_empty());
        assert_eq!(asked(&fake), 0);
    }

    /// #EXP-2818: the app's own capture for Screen memory passes the same
    /// verdict as a read, asked as the capturer: where nothing may be read,
    /// nothing new is kept. ATTACK: nothing is kept with the permission off
    /// or withdrawn, under Agent space only, while locked, and while any
    /// tree of the app is stopped in the tray (the desktop answers that for
    /// the capturer's id).
    #[test]
    fn the_capture_passes_the_same_verdict_as_a_read() {
        let (hosts, fake) = permitting(Verdict::NotAllowed);
        assert_eq!(hosts.capture_verdict(), Some(Verdict::NotAllowed));
        for verdict in [Verdict::Allowed, Verdict::Withdrawn, Verdict::Locked, Verdict::SpaceOnly] {
            fake.permit(Permission::ScreenMemoryRead, verdict);
            assert_eq!(hosts.capture_verdict(), Some(verdict));
        }
        fake.permit(Permission::ScreenMemoryRead, Verdict::Allowed);
        fake.taken_back.lock().unwrap().insert(screen_run::CAPTURER.to_string());
        assert_eq!(hosts.capture_verdict(), Some(Verdict::TakenBack));
        let checked = fake.checked.lock().unwrap().clone();
        assert!(checked.iter().all(|check| *check == (screen_run::CAPTURER.to_string(), screen_run::CAPTURER.to_string(), Permission::ScreenMemoryRead)), "{checked:?}");
        // The live screen's permission is not the capture's.
        let (hosts, fake) = permitting(Verdict::NotAllowed);
        fake.permit(Permission::ComputerUse, Verdict::Allowed);
        fake.permit(Permission::VoiceScreenRead, Verdict::Allowed);
        assert_eq!(hosts.capture_verdict(), Some(Verdict::NotAllowed));
        *hosts.pick.lock().unwrap() = Some(Some(crate::work_screen::SPACE_PICK.to_string()));
        fake.permit(Permission::ScreenMemoryRead, Verdict::Allowed);
        let before = fake.checked.lock().unwrap().len();
        assert_eq!(hosts.capture_verdict(), Some(Verdict::SpaceOnly));
        assert_eq!(fake.checked.lock().unwrap().len(), before, "Agent space only is this device's own rule too");
    }

    /// A turn of `session`: `spoken` = an utterance of this microphone was
    /// sent before it, `opener` wrote its prompt.
    fn turn(hosts: &Hosts, session: &str, spoken: bool, opener: screen_run::Opener) {
        let row = screen_run::run_id();
        if spoken {
            screen_run::voice_said(session, &row);
        }
        hosts.turn_prompt_of(session, opener, Some(&row));
        hosts.turn_started(session);
        rested(hosts);
    }

    fn voiced(fake: &crate::screen_run::tests::FakeConfirm) -> Option<String> {
        fake.voiced.lock().unwrap().last().cloned().unwrap()
    }

    /// #EXP-2818 (decided): the screen-memory reader's SPOKEN turns name
    /// their voice conversation to the desktop, turn after turn the same
    /// one, each continuing the yes the turn before parked: the desktop
    /// asks once for the conversation and keeps its 30 minutes.
    /// ATTACK: every other turn is asked as one turn: a typed one, one a
    /// child, an event or a card woke, and whatever follows it.
    #[test]
    fn only_the_readers_spoken_turns_name_their_voice_conversation() {
        use screen_run::Opener;
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed; 6]));
        // The Assistant's conversation is an agent's: its run is never
        // "from your account", and a turn's yes of it is never parked.
        crate::set_run_origin("talk-a", "queued by a team agent", false);
        hosts.admit("talk-a", Target::Person);
        hosts.set_remembers("talk-a", Some("talk-a"));
        turn(&hosts, "talk-a", true, Opener::Own);
        assert!(hosts.person_gate("talk-a", "Assistant").is_none());
        let conversation = voiced(&fake).expect("the spoken turn names its conversation");
        assert_eq!(conversation.len(), 32, "an id nobody guesses");
        hosts.turn_ended("talk-a");
        assert_eq!(fake.kept.lock().unwrap().as_slice(), [true], "parked for the conversation's next turn");
        let (_, first, _) = fake.asked.lock().unwrap().last().cloned().unwrap();
        // The next utterance: the same conversation, continuing that yes.
        turn(&hosts, "talk-a", true, Opener::Own);
        assert!(hosts.person_gate("talk-a", "Assistant").is_none());
        assert_eq!(voiced(&fake), Some(conversation.clone()));
        assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), Some(first));
        hosts.turn_ended("talk-a");
        // A typed message of the person's: one turn's question.
        turn(&hosts, "talk-a", false, Opener::Own);
        assert!(hosts.person_gate("talk-a", "Assistant").is_none());
        assert_eq!(voiced(&fake), None, "nothing was spoken for this turn");
        assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), None, "and it continues nothing");
        hosts.turn_ended("talk-a");
        assert_eq!(fake.kept.lock().unwrap().last(), Some(&false), "one turn's yes of an agent's run is never parked");
        // An utterance was sent, but a child's report opens the turn: not
        // the conversation's, and the parked yes ends at the desktop.
        screen_run::voice_said("talk-a", "row-woken");
        let ended = fake.ended.lock().unwrap().len();
        hosts.turn_prompt_of("talk-a", Opener::Other, Some("row-woken"));
        hosts.turn_started("talk-a");
        rested(&hosts);
        assert!(hosts.person_gate("talk-a", "Assistant").is_none());
        assert_eq!(voiced(&fake), None);
        assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), None, "asked, never continued");
        assert_eq!(fake.kept.lock().unwrap().len(), ended, "nothing was parked to end");
        hosts.turn_ended("talk-a");
        // The person's own message next to a teammate's in one turn.
        screen_run::voice_said("talk-a", "row-mixed");
        hosts.turn_prompt_of("talk-a", Opener::Own, Some("row-mixed"));
        hosts.turn_prompt_of("talk-a", Opener::Member, Some("row-mate"));
        hosts.turn_started("talk-a");
        rested(&hosts);
        assert!(hosts.person_gate("talk-a", "Assistant").is_none());
        assert_eq!(voiced(&fake), None);
    }

    /// ATTACK (#EXP-2818): nothing but the reader asks for a conversation.
    /// A coding run on the person's screen whose session this microphone
    /// spoke to is asked as one turn, each turn, and so is the reader's
    /// spoken turn once a teammate's message or a wake is in it.
    #[test]
    fn a_run_that_is_not_the_reader_never_asks_for_a_conversation() {
        use screen_run::Opener;
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed; 3]));
        crate::set_run_origin("talk-coder", "from your account", true);
        hosts.admit("talk-coder", Target::Person);
        turn(&hosts, "talk-coder", true, Opener::Own);
        assert!(hosts.person_gate("talk-coder", "EXP-1").is_none());
        assert_eq!(voiced(&fake), None, "no screen memory: no conversation");

        hosts.turn_ended("talk-coder");
        // The same session's next spoken turn continues by the turn rule.
        turn(&hosts, "talk-coder", true, Opener::Own);
        assert!(hosts.person_gate("talk-coder", "EXP-1").is_none());
        assert_eq!(voiced(&fake), None);

        crate::set_run_origin("talk-woken", "queued by a team agent", false);
        hosts.admit("talk-woken", Target::Person);
        hosts.set_remembers("talk-woken", Some("talk-woken"));
        turn(&hosts, "talk-woken", true, Opener::Other);
        assert!(hosts.person_gate("talk-woken", "Assistant").is_none());
        assert_eq!(voiced(&fake), None, "a wake opened it");
        hosts.turn_ended("talk-woken");
        assert_eq!(fake.kept.lock().unwrap().last(), Some(&false), "and its yes is not parked");
    }

    /// #EXP-2818: the conversation's end ends its yes at the desktop at
    /// once, parked between two turns or in a spoken turn, and the next
    /// utterance begins ANOTHER conversation, which is asked: it names a
    /// new id and continues nothing. The run's end (its screen memory handed
    /// back) ends the conversation too.
    #[test]
    fn the_conversations_end_ends_its_yes_and_the_next_one_is_asked() {
        use screen_run::Opener;
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed; 5]));
        crate::set_run_origin("talk-b", "queued by a team agent", false);
        hosts.admit("talk-b", Target::Person);
        hosts.set_remembers("talk-b", Some("talk-b"));
        turn(&hosts, "talk-b", true, Opener::Own);
        assert!(hosts.person_gate("talk-b", "Assistant").is_none());
        let first = voiced(&fake).unwrap();
        hosts.turn_ended("talk-b");
        // A continued spoken turn shows no prompt, so it starts no pause
        // between questions: the next conversation is asked at once.
        turn(&hosts, "talk-b", true, Opener::Own);
        assert!(hosts.person_gate("talk-b", "Assistant").is_none());
        assert!(fake.continued.lock().unwrap().last().cloned().unwrap().is_some());
        assert!(hosts.last_ask.lock().unwrap().is_none(), "a continued yes is no new question");
        hosts.turn_ended("talk-b");
        // Between two turns (Mute, a call, voice switched off, sign-out:
        // every session's then; here this one's, other tests run beside it).
        hosts.voice_over(Some("talk-b"));
        assert_eq!(fake.kept.lock().unwrap().as_slice(), [true, true, false], "the parked yes ended at the desktop");
        hosts.turn_prompt_of("talk-b", Opener::Own, Some("talk-b-next"));
        screen_run::voice_said("talk-b", "talk-b-next");
        hosts.turn_started("talk-b");
        assert!(hosts.person_gate("talk-b", "Assistant").is_none(), "asked without waiting");
        let second = voiced(&fake).unwrap();
        assert_ne!(first, second, "another conversation");
        assert_eq!(fake.continued.lock().unwrap().last().cloned().unwrap(), None, "asked, never continued");
        // In a spoken turn: the yes ends at once, and the turn asks again
        // as one turn.
        assert_eq!(fake.held.lock().unwrap().len(), 1);
        hosts.voice_over(Some("talk-b"));
        assert!(fake.held.lock().unwrap().is_empty(), "the turn's yes ended with the conversation");
        rested(&hosts);
        assert!(hosts.person_gate("talk-b", "Assistant").is_none());
        assert_eq!(voiced(&fake), None);
        hosts.turn_ended("talk-b");
        // The run's end.
        turn(&hosts, "talk-b", true, Opener::Own);
        assert!(hosts.person_gate("talk-b", "Assistant").is_none());
        let third = voiced(&fake).unwrap();
        hosts.set_remembers("talk-b", None);
        assert!(fake.held.lock().unwrap().is_empty());
        assert_eq!(screen_run::voice_of("talk-b"), None);
        assert!(third != second);
    }

    /// #EXP-2818 (decided): a CALL's own session reads the stored screen by
    /// the app's permission, as the conversation it belongs to does, checked
    /// for that conversation's tree.
    /// ATTACK: only while this desk's own microphone holds that call. A
    /// call session a program started on the server with the member's key
    /// while no call is on this desk, a call streamed in from a phone, the
    /// web or another desktop, one dialled out and one that is over read
    /// nothing, whatever the permission says and also where no desktop
    /// keeps one (macOS, Windows, X11); the desktop is not asked for them.
    #[test]
    fn a_calls_session_reads_only_while_this_desks_microphone_holds_the_call() {
        let (hosts, fake) = permitting(Verdict::Allowed);
        hosts.set_remembers("call-a", Some("talk-root"));
        hosts.set_call_reader("call-a");
        // Not this desk's microphone (yet, or ever).
        assert_eq!(refused(hosts.memory_gate("call-a")), screen_run::MEMORY_CALL_ELSEWHERE);
        assert!(fake.checked.lock().unwrap().is_empty(), "nothing is asked for a desk nobody sits at");
        // This desk's microphone holds the call.
        screen_run::call_here("call-a", true);
        assert!(hosts.memory_gate("call-a").is_none());
        assert_eq!(fake.checked.lock().unwrap().last().cloned().unwrap(), ("call-a".to_string(), "talk-root".to_string(), Permission::ScreenMemoryRead));
        // The permission still decides while the call is here.
        fake.permit(Permission::ScreenMemoryRead, Verdict::Withdrawn);
        assert_eq!(refused(hosts.memory_gate("call-a")), screen_run::memory_refusal(Verdict::Withdrawn));
        fake.permit(Permission::ScreenMemoryRead, Verdict::Allowed);
        // The hang-up (as `voice_call_ended` does): it reads no more.
        hosts.voice_over(Some("call-a"));
        screen_run::call_here("call-a", false);
        assert_eq!(refused(hosts.memory_gate("call-a")), screen_run::MEMORY_CALL_ELSEWHERE);
        // The same session's call again.
        screen_run::call_here("call-a", true);
        assert!(hosts.memory_gate("call-a").is_none());
        screen_run::call_here("call-a", false);
        assert_eq!(asked(&fake), 0, "no read ever raised a prompt");

        // Where no desktop keeps a permission, the same rule stands.
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::default());
        hosts.set_remembers("call-b", Some("talk-root"));
        hosts.set_call_reader("call-b");
        assert_eq!(refused(hosts.memory_gate("call-b")), screen_run::MEMORY_CALL_ELSEWHERE);
        screen_run::call_here("call-b", true);
        assert!(hosts.memory_gate("call-b").is_none());
        screen_run::call_here("call-b", false);
        assert_eq!(asked(&fake), 0);
        // The run's end forgets that it was a call's.
        hosts.set_remembers("call-b", None);
        assert!(hosts.call_readers.lock().unwrap().is_empty());
    }

    /// #EXP-2818 (#339, until the conversation form goes): a call on this
    /// desk IS its session's voice conversation for the LIVE screen: one
    /// yes for the call, ended at the hang-up; a call elsewhere is asked as
    /// one turn.
    #[test]
    fn a_call_on_this_desk_is_its_sessions_voice_conversation() {
        use screen_run::Opener;
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed; 3]));
        crate::set_run_origin("call-c", "queued by another agent session", false);
        hosts.admit("call-c", Target::Person);
        hosts.set_remembers("call-c", Some("talk-root"));
        hosts.set_call_reader("call-c");
        turn(&hosts, "call-c", true, Opener::Own);
        assert!(hosts.person_gate("call-c", "Call").is_none());
        assert_eq!(voiced(&fake), None, "not this desk's microphone: one turn's question");
        hosts.turn_ended("call-c");
        screen_run::call_here("call-c", true);
        turn(&hosts, "call-c", true, Opener::Own);
        assert!(hosts.person_gate("call-c", "Call").is_none());
        let call = voiced(&fake).expect("the call is the voice conversation");
        hosts.turn_ended("call-c");
        assert_eq!(fake.kept.lock().unwrap().last(), Some(&true));
        turn(&hosts, "call-c", true, Opener::Own);
        assert!(hosts.person_gate("call-c", "Call").is_none());
        assert_eq!(voiced(&fake), Some(call));
        assert!(fake.continued.lock().unwrap().last().cloned().unwrap().is_some());
        hosts.voice_over(Some("call-c"));
        screen_run::call_here("call-c", false);
        assert!(fake.held.lock().unwrap().is_empty(), "the call's yes ended with the call");
        hosts.set_remembers("call-c", None);
    }

    /// ATTACK (#EXP-2818, review): the spoken mark is the utterance's own
    /// `messages` row, never "the next prompt". A message typed, steered or
    /// sent with the person's key right after a real utterance is another
    /// row and is asked as one turn; an utterance nothing was stored for
    /// (not recognised, the send failed) leaves no mark for a later turn;
    /// a prompt without a row (a steer, a run's seed) is never spoken.
    #[test]
    fn only_the_utterances_own_message_opens_a_spoken_turn() {
        use screen_run::Opener;
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed; 5]));
        crate::set_run_origin("mark-a", "queued by a team agent", false);
        hosts.admit("mark-a", Target::Person);
        hosts.set_remembers("mark-a", Some("mark-a"));
        let ask = |row: Option<&str>| {
            hosts.turn_prompt_of("mark-a", Opener::Own, row);
            hosts.turn_started("mark-a");
            rested(&hosts);
            assert!(hosts.person_gate("mark-a", "Assistant").is_none());
            let voice = voiced(&fake);
            hosts.turn_ended("mark-a");
            voice
        };
        // The utterance was stored as `said-1`; another message of the
        // person's own arrives first.
        screen_run::voice_said("mark-a", "said-1");
        assert_eq!(ask(Some("typed-1")), None, "typed, or sent with the key, right after the utterance");
        assert_eq!(ask(None), None, "a steer has no row");
        let conversation = ask(Some("said-1"));
        assert!(conversation.is_some(), "the utterance's own turn");
        // Nothing was stored for the next utterance: no mark waits.
        assert_eq!(ask(Some("typed-2")), None);
        // The turn begins before the send's answer names its row (the
        // device heard of the row first): spoken once the row is known.
        hosts.turn_prompt_of("mark-a", Opener::Own, Some("said-2"));
        hosts.turn_started("mark-a");
        rested(&hosts);
        screen_run::voice_said("mark-a", "said-2");
        assert!(hosts.person_gate("mark-a", "Assistant").is_none());
        assert_eq!(voiced(&fake), conversation);
        hosts.set_remembers("mark-a", None);
    }

    /// #EXP-2818: only a continuation the person's yes still covered
    /// starts no pause between questions; one the desktop refused does.
    #[test]
    fn a_refused_continuation_still_starts_the_pause_between_questions() {
        use screen_run::Opener;
        let (hosts, fake) = asked_by(crate::screen_run::tests::FakeConfirm::answering(vec![Answer::Allowed, Answer::Declined]));
        hosts.admit("gap-a", Target::Person);
        crate::set_run_origin("gap-a", "from your account", true);
        hosts.turn_prompt("gap-a", Opener::Own);
        hosts.turn_started("gap-a");
        assert!(hosts.person_gate("gap-a", "EXP-1").is_none());
        assert!(hosts.last_ask.lock().unwrap().is_some(), "a fresh yes starts it");
        hosts.turn_ended("gap-a");
        rested(&hosts);
        hosts.turn_prompt("gap-a", Opener::Own);
        hosts.turn_started("gap-a");
        assert!(hosts.person_gate("gap-a", "EXP-1").is_some(), "the person said no to the continuation");
        assert!(fake.continued.lock().unwrap().last().cloned().unwrap().is_some());
        assert!(hosts.last_ask.lock().unwrap().is_some(), "a refused continuation starts the pause");
    }
}

/// #EXP-2842: no call reaches the person's screen unless the banner is on it.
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
