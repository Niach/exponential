//! EXP-1489 / #EXP-2144: WHEN a pending update restarts its host — the one
//! policy the CLI daemon and the desktop app share. A session's agent is a
//! child of the host speaking ACP over pipes, so it cannot outlive the
//! restart and be re-adopted; instead the host
//!
//! 1. waits for a moment every session is between turns ([`TURN_GAP`]);
//! 2. past [`DRAIN_AFTER`] DRAINS: no new turn starts (messages wait in their
//!    rows, the new process delivers them) until every running turn reached
//!    its edge;
//! 3. past [`MAX_WAIT`] restarts anyway: a run cut mid-turn reads `restarted`
//!    (resume) and the new process continues it by itself (pickup `Continue`
//!    / NEW-5's re-claim), so no turn is lost and nothing waits for a person.
//!
//! What a resume cannot give back (a person mid-sentence or in a call, a
//! start whose first message was already taken) holds it longer, at most
//! [`HOLD_MAX`]: no focused window, no endless turn and no open call keeps a
//! build forever.

use std::time::{Duration, Instant};

/// How long every live session must sit between turns before the restart
/// goes through: enough for a turn's follow-up (a queued message, a
/// child's report) to start first.
pub const TURN_GAP: Duration = Duration::from_secs(10);

/// The same while draining: nothing new starts, so an edge is an edge.
pub const DRAIN_GAP: Duration = Duration::from_secs(3);

/// How long the host waits for such a moment on its own before it makes one.
pub const DRAIN_AFTER: Duration = Duration::from_secs(45 * 60);

/// The longest a live turn may hold a ready update. Past it the host
/// restarts anyway and the cut turns continue on the new version.
/// EXP-1675: an hour. A continuation loses the turn's live tool state, so
/// it is the last resort. A person's "Update now" and a build the server
/// refuses still go at once.
pub const MAX_WAIT: Duration = Duration::from_secs(60 * 60);

/// A key or a click this recent = a person works in the app right now. A
/// focused window alone says nothing (it stays focused over night).
pub const TYPING_GAP: Duration = Duration::from_secs(60);

/// The longest anything a resume cannot give back holds it.
pub const HOLD_MAX: Duration = Duration::from_secs(4 * 60 * 60);

/// What a ready update may do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartGate {
    /// Suspend every live session and restart.
    Now,
    /// Not yet, and new turns start as usual.
    Wait,
    /// Not yet: new turns wait for the restart, running ones finish.
    Drain,
}

/// What the host sees right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    /// The server refuses this build (below `CLIENT_MIN_VERSION`, HTTP 426),
    /// or a person asked for the update now: nothing is waited for.
    pub required: bool,
    /// #FEED-321: some session's engine is live here (mid-turn or between
    /// turns). With none (and nothing working) a drain has no turn to wait
    /// for: the gate never drains then.
    pub live: bool,
    /// Some live session has a turn or a background task (EXP-1675: a build,
    /// a test run) in flight.
    pub working: bool,
    /// Something whose cut the new process could not make good: a session
    /// between its claim and its first turn, an agent sign-in or CLI update.
    pub unresumable: bool,
    /// How long ago a person last typed or clicked in the app.
    pub typed_ago: Option<Duration>,
    /// A voice call, a meeting recording or a Local desktop's turn runs here.
    pub engaged: bool,
    /// #EXP-2174: CI jobs run here; how long until the last one's own
    /// timeout (the server stops it then anyway). `None` = no job runs.
    pub ci_left: Option<Duration>,
}

/// The gate for one tick. `rested` = how long no session has been working
/// (read from [`Watch`]); `waited` = how long the update has been ready.
/// Pure.
///
/// #EXP-2174: a running CI job holds the restart until it ends, capped at
/// the job's own timeout: a job cannot resume like a turn, and a cut one
/// would only run again from the start. It holds no session's turns. The
/// runner stops taking new jobs only once the sessions would let the restart
/// go ([`Watch::ci_drains`], #EXP-2377): an update waiting on busy sessions
/// for up to an hour no longer starves the team's CI all that time. A person's
/// "Update now" asks before it cuts jobs; then, like a build the server
/// refuses, it waits for nothing.
pub fn decide(seen: &Observed, rested: Duration, waited: Duration) -> RestartGate {
    let gate = decide_sessions(seen, rested, waited);
    let ci_holds = !seen.required && seen.ci_left.is_some_and(|left| !left.is_zero());
    if gate == RestartGate::Now && ci_holds {
        RestartGate::Wait
    } else {
        gate
    }
}

/// #EXP-2377 / #EXP-2796: whether a host's CI runner stops taking new jobs
/// for the update: only once the sessions would let the restart go (now or
/// draining). Before that the update waits on turns anyway, and CI keeps
/// running. What [`Watch::ci_drains`] reads, for a host that keeps its own
/// clocks (the CLI daemon). Pure.
pub fn ci_drains(seen: &Observed, rested: Duration, waited: Duration) -> bool {
    decide_sessions(seen, rested, waited) != RestartGate::Wait
}

fn decide_sessions(seen: &Observed, rested: Duration, waited: Duration) -> RestartGate {
    if seen.required {
        return RestartGate::Now;
    }
    let holdable = waited < HOLD_MAX;
    // A drain would mute the very chat a call speaks to, or the answer to
    // what the person just typed: neither holds any turns.
    if holdable && (seen.engaged || seen.typed_ago.is_some_and(|ago| ago < TYPING_GAP)) {
        return RestartGate::Wait;
    }
    // #FEED-321: nothing live, nothing working: no turn could reach an edge,
    // so holding new ones back only strands them (mint drained 67 min with 0
    // live and picked up no new root). A start still in flight holds it
    // without a drain (its host bounds how long one counts); else go now.
    if !seen.live && !seen.working {
        return if holdable && seen.unresumable { RestartGate::Wait } else { RestartGate::Now };
    }
    let draining = waited >= DRAIN_AFTER;
    let wait = if draining { RestartGate::Drain } else { RestartGate::Wait };
    if holdable && seen.unresumable {
        // #FEED-356: past the cap a hold that is not a turn drains nothing:
        // the turns it would hold back reach their edge either way, and new
        // ones then waited up to HOLD_MAX (the MacBook's idle sessions took
        // no input for 3 h behind one sign-in claim). They start again; the
        // restart goes the tick the hold clears.
        return if waited >= MAX_WAIT { RestartGate::Wait } else { wait };
    }
    let gap = if draining { DRAIN_GAP } else { TURN_GAP };
    if waited >= MAX_WAIT || (!seen.working && rested >= gap) {
        RestartGate::Now
    } else {
        wait
    }
}

/// [`decide`] over time: the caller ticks it with its clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    ready_since: Option<Instant>,
    last_working: Option<Instant>,
    speed: u32,
    ci_drains: bool,
}

impl Watch {
    /// DEV: a watch whose wait passes `speed` times as fast.
    pub fn at_speed(speed: u32) -> Self {
        Watch { speed, ..Watch::default() }
    }

    /// One tick at `now`. `ready` = an update waits for the restart; its
    /// clock starts at the first such tick and stops with it.
    pub fn tick(&mut self, now: Instant, ready: bool, seen: &Observed) -> RestartGate {
        if seen.working {
            self.last_working = Some(now);
        }
        if !ready {
            self.ready_since = None;
            self.ci_drains = false;
            return RestartGate::Wait;
        }
        let since = *self.ready_since.get_or_insert(now);
        let rested = self.last_working.map_or(Duration::MAX, |at| now.saturating_duration_since(at));
        let waited = now.saturating_duration_since(since) * self.speed.max(1);
        self.ci_drains = ci_drains(seen, rested, waited);
        decide(seen, rested, waited)
    }

    /// #EXP-2377: whether the CI runner should stop taking new jobs: only
    /// once the sessions would let the restart go (now or draining), as of
    /// the last [`tick`](Self::tick). Before that the update waits on turns
    /// anyway, and CI keeps running.
    pub fn ci_drains(&self) -> bool {
        self.ci_drains
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);
    const MIN: Duration = Duration::from_secs(60);
    const WORKING: Observed = Observed {
        required: false,
        live: true,
        working: true,
        unresumable: false,
        typed_ago: None,
        engaged: false,
        ci_left: None,
    };
    const RESTING: Observed = Observed { working: false, ..WORKING };
    const EMPTY: Observed = Observed { live: false, ..RESTING };

    /// Ticks every 5 s with what `seen` says at that offset; the offset and
    /// the gates up to the restart.
    fn run(mut seen: impl FnMut(Duration) -> Observed) -> (Duration, Vec<RestartGate>) {
        let start = Instant::now();
        let mut watch = Watch::default();
        let mut gates = Vec::new();
        let mut at = Duration::ZERO;
        while at <= HOLD_MAX * 2 {
            let gate = watch.tick(start + at, true, &seen(at));
            if gate == RestartGate::Now {
                return (at, gates);
            }
            gates.push(gate);
            at += 5 * SEC;
        }
        panic!("never restarted");
    }

    #[test]
    fn the_daemons_runner_drains_only_with_its_sessions() {
        // #EXP-2796: the CLI daemon drained CI the moment an update was armed;
        // with sessions that never rested together, mint's only runner took
        // no job until a person paused them all. Same rule as the app now.
        assert!(!ci_drains(&WORKING, Duration::ZERO, Duration::ZERO));
        assert!(!ci_drains(&WORKING, Duration::ZERO, DRAIN_AFTER - SEC));
        assert!(!ci_drains(&RESTING, TURN_GAP - SEC, MIN), "a turn's follow-up may still start");
        assert!(ci_drains(&WORKING, Duration::ZERO, DRAIN_AFTER));
        assert!(ci_drains(&RESTING, TURN_GAP, MIN), "the sessions would restart now");
        assert!(ci_drains(&Observed { ci_left: Some(MIN), ..EMPTY }, Duration::MAX, Duration::ZERO));
        assert!(ci_drains(&Observed { required: true, ..WORKING }, Duration::ZERO, Duration::ZERO));
    }

    #[test]
    fn ci_keeps_taking_jobs_while_the_update_waits_on_working_sessions() {
        // #EXP-2377: 0.14.195 waited on busy sessions and the runner took no
        // job for the whole wait. Now CI drains only with the sessions.
        let start = Instant::now();
        let mut watch = Watch::default();
        assert_eq!(watch.tick(start, true, &WORKING), RestartGate::Wait);
        assert!(!watch.ci_drains(), "a working session's wait starves no CI");
        assert_eq!(watch.tick(start + 10 * MIN, true, &WORKING), RestartGate::Wait);
        assert!(!watch.ci_drains());
        // Past DRAIN_AFTER the sessions drain: so does CI.
        assert_eq!(watch.tick(start + DRAIN_AFTER, true, &WORKING), RestartGate::Drain);
        assert!(watch.ci_drains());
        // Sessions at rest would restart now; a running job holds it, and the
        // runner takes nothing new meanwhile.
        let mut watch = Watch::default();
        let held = Observed { ci_left: Some(MIN), ..EMPTY };
        assert_eq!(watch.tick(start, true, &held), RestartGate::Wait);
        assert!(watch.ci_drains());
        // No update: never draining.
        assert_eq!(watch.tick(start, false, &held), RestartGate::Wait);
        assert!(!watch.ci_drains());
    }

    /// #EXP-2174: a CI job holds the update until its own timeout, never
    /// past it, and holds no session's turns meanwhile.
    #[test]
    fn a_running_ci_job_holds_the_restart_until_its_timeout() {
        let timeout = 90 * MIN;
        let (at, gates) = run(|at| Observed { ci_left: Some(timeout.saturating_sub(at)), ..RESTING });
        assert_eq!(at, timeout);
        assert!(gates.iter().all(|gate| *gate == RestartGate::Wait));
        // The job ends early: the restart follows at once.
        let (at, _) = run(|at| Observed { ci_left: (at < 10 * MIN).then_some(timeout), ..RESTING });
        assert_eq!(at, 10 * MIN);
    }

    #[test]
    fn update_now_and_a_refused_build_cut_ci_jobs() {
        let seen = Observed { required: true, ci_left: Some(MIN), ..RESTING };
        assert_eq!(decide(&seen, Duration::ZERO, Duration::ZERO), RestartGate::Now);
    }

    #[test]
    fn nothing_live_restarts_at_once() {
        assert_eq!(run(|_| RESTING).0, Duration::ZERO);
    }

    #[test]
    fn a_pause_between_turns_lets_it_through_after_the_gap() {
        let (at, gates) = run(|at| if at < 5 * MIN { WORKING } else { RESTING });
        assert_eq!(at, 5 * MIN + TURN_GAP - 5 * SEC);
        assert!(gates.iter().all(|gate| *gate == RestartGate::Wait));
    }

    /// A turn's follow-up starts within the gap: no restart between them.
    #[test]
    fn back_to_back_turns_are_no_pause_until_the_drain_makes_one() {
        // A 5 s breath every minute; draining, the next turn never starts.
        let mut held = false;
        let start = Instant::now();
        let mut watch = Watch::default();
        let mut at = Duration::ZERO;
        loop {
            let breath = at.as_secs() % 60 >= 55;
            let seen = if breath || (held && at > DRAIN_AFTER + MIN) { RESTING } else { WORKING };
            match watch.tick(start + at, true, &seen) {
                RestartGate::Now => break,
                gate => held = gate == RestartGate::Drain,
            }
            at += 5 * SEC;
        }
        assert!(held);
        assert!(at > DRAIN_AFTER && at <= DRAIN_AFTER + MIN + 10 * SEC, "{at:?}");
    }

    /// One endless turn (or background task) is cut at the cap, never later.
    #[test]
    fn an_endless_turn_drains_then_is_cut_at_the_cap() {
        let (at, gates) = run(|_| WORKING);
        assert_eq!(at, MAX_WAIT);
        let first = gates.iter().position(|gate| *gate == RestartGate::Drain).unwrap();
        assert_eq!(first as u64 * 5, DRAIN_AFTER.as_secs());
        assert!(gates[first..].iter().all(|gate| *gate == RestartGate::Drain));
    }

    /// #EXP-2144: the MacBook. The window stays focused all day, nobody
    /// types: the build that read that as a person never restarted.
    #[test]
    fn a_focused_window_nobody_types_in_holds_nothing() {
        let idle = Observed { typed_ago: Some(TYPING_GAP), ..RESTING };
        assert_eq!(run(|_| idle).0, Duration::ZERO);
        let (at, _) = run(|at| Observed { typed_ago: Some(at), ..RESTING });
        assert_eq!(at, TYPING_GAP, "a minute after the last key");
    }

    #[test]
    fn typing_holds_it_bounded() {
        let typing = Observed { typed_ago: Some(SEC), ..WORKING };
        let (at, gates) = run(|_| typing);
        assert_eq!(at, HOLD_MAX);
        assert!(gates.iter().all(|gate| *gate == RestartGate::Wait), "their messages still get a turn");
        // Stopped after the cap: the next tick past the gap goes.
        let (at, _) = run(|at| if at < 2 * MAX_WAIT { typing } else { Observed { typed_ago: Some(MIN), ..WORKING } });
        assert_eq!(at, 2 * MAX_WAIT);
    }

    /// A call holds it, and never holds the turns of the chat it talks to.
    #[test]
    fn a_call_holds_it_bounded_and_drains_nothing() {
        let call = Observed { engaged: true, ..WORKING };
        let (at, gates) = run(|_| call);
        assert_eq!(at, HOLD_MAX);
        assert!(gates.iter().all(|gate| *gate == RestartGate::Wait));
    }

    /// A session between its claim and its first turn has nothing to resume
    /// from: waited for past the cap, with no new start beside it.
    #[test]
    fn a_start_in_flight_is_never_cut_before_the_bound() {
        let starting = Observed { unresumable: true, ..WORKING };
        let (at, gates) = run(|_| starting);
        assert_eq!(at, HOLD_MAX);
        assert_eq!(gates[(DRAIN_AFTER.as_secs() / 5) as usize], RestartGate::Drain);
        assert_eq!(run(|at| if at < 65 * MIN { starting } else { WORKING }).0, 65 * MIN);
    }

    /// #FEED-356 (MacBook, 0.14.197): a claim that never cleared held the
    /// update 4 h, and from DRAIN_AFTER on every new turn waited (inputs to
    /// idle sessions sat unclaimed for 3 h). A hold drains at most from
    /// DRAIN_AFTER to MAX_WAIT; then turns start again until it clears.
    #[test]
    fn a_hold_past_the_cap_starves_no_turns() {
        let held = Observed { unresumable: true, ..WORKING };
        let (at, gates) = run(|_| held);
        assert_eq!(at, HOLD_MAX);
        let drained = gates.iter().filter(|gate| **gate == RestartGate::Drain).count() as u64 * 5;
        assert_eq!(drained, (MAX_WAIT - DRAIN_AFTER).as_secs());
        assert!(gates[(MAX_WAIT.as_secs() / 5) as usize..].iter().all(|gate| *gate == RestartGate::Wait));
        // The hold clears past the cap: the restart goes at once.
        assert_eq!(run(|at| if at < 2 * MAX_WAIT { held } else { WORKING }).0, 2 * MAX_WAIT);
    }

    #[test]
    fn a_refused_build_restarts_at_once_whatever_runs() {
        let seen = Observed { unresumable: true, typed_ago: Some(SEC), engaged: true, ci_left: Some(MIN), required: true, ..WORKING };
        assert_eq!(run(|_| seen).0, Duration::ZERO);
    }

    /// #FEED-321 (mint, 0.14.189): nothing live, a start in flight. It held
    /// a drain for 67 minutes and new roots waited; now new turns keep
    /// starting beside it and the restart goes the moment it clears.
    #[test]
    fn nothing_live_never_drains() {
        let starting = Observed { unresumable: true, ..EMPTY };
        let (at, gates) = run(|at| if at < 2 * MAX_WAIT { starting } else { EMPTY });
        assert_eq!(at, 2 * MAX_WAIT);
        assert!(gates.iter().all(|gate| *gate == RestartGate::Wait), "new roots start meanwhile");
        // Past the drain bound with nothing live: at once, no drain first.
        assert_eq!(decide(&EMPTY, Duration::MAX, DRAIN_AFTER + MIN), RestartGate::Now);
        assert_eq!(decide(&starting, Duration::MAX, DRAIN_AFTER + MIN), RestartGate::Wait);
        // Still bounded, and a person typing still holds it.
        assert_eq!(decide(&starting, Duration::MAX, HOLD_MAX), RestartGate::Now);
        let typing = Observed { typed_ago: Some(SEC), ..EMPTY };
        assert_eq!(decide(&typing, Duration::MAX, DRAIN_AFTER), RestartGate::Wait);
        // A live session between turns with a start beside it drains as before.
        let beside = Observed { unresumable: true, ..RESTING };
        assert_eq!(decide(&beside, Duration::MAX, DRAIN_AFTER), RestartGate::Drain);
    }

    /// The clock is the update's: work before it counts for the gap only.
    #[test]
    fn the_clock_starts_with_the_ready_update() {
        let start = Instant::now();
        let mut watch = Watch::default();
        assert_eq!(watch.tick(start, false, &WORKING), RestartGate::Wait);
        assert_eq!(watch.tick(start + MAX_WAIT * 3, true, &WORKING), RestartGate::Wait);
        assert_eq!(watch.tick(start + MAX_WAIT * 3 + DRAIN_AFTER, true, &WORKING), RestartGate::Drain);
        assert_eq!(watch.tick(start + MAX_WAIT * 4, true, &WORKING), RestartGate::Now);
    }
}
