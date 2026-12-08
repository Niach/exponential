//! FEED-25 — the stall watchdog: no live turn may wedge forever.
//!
//! The reported run (claude, ACP) issued seven parallel MCP `tools/call`s and
//! never saw a single result: the CLI's HTTP client lost the responses, its
//! own per-call timeout defaults to 27 hours, and nothing above it had a
//! clock — so the turn never ended, every later steer message sat in the
//! CLI's queue, and the row stayed `running` (`needs_input` true, zero CPU)
//! for hours until a human noticed. `coding::launcher` now bounds claude's
//! MCP calls, but that closes ONE hole in ONE agent; this is the generic
//! backstop the engine owns for every adapter.
//!
//! The rule, evaluated on the lifecycle's one-second tick:
//!
//! 1. A LIVE session with a turn in flight (`TurnSignal` not idle) that is
//!    not waiting on a person (`needs_input` false) and has produced no event
//!    for [`STALL_AFTER`] is stalled → `session/cancel` — as
//!    `EngineCommand::Interrupt`, NOT the user's Stop (EXP-784): the
//!    notification carries `CANCEL_QUEUED_META_KEY: false`, which claude maps
//!    onto `interrupt.cancel_queued = false`, so only the wedged turn is
//!    aborted. A CLI whose promise is merely lost unwinds on the abort,
//!    answers the prompt with `Cancelled`, and the user messages that queued
//!    up behind it FLOW — a Stop (`cancel_queued = true`) would have thrown
//!    those away, which is the opposite of rescuing the run.
//! 2. A stalled turn that stays silent for another [`STALL_KILL_GRACE`] after
//!    the interrupt is dead → the run ends with a
//!    [`super::local::EnginePhase::Failed`] banner that says why, so the
//!    session tab / CLI show the reason instead of an empty "ended", and the
//!    user wakes it with a message (EXP-1292) rather than hunting a zombie.
//!
//! Silence is measured on the mapper's output (see `SessionCtx::dispatch`):
//! the worktree `diff` ticker does not count (a wedged run has no new diff,
//! and a busy one has events anyway), nor does the interrupt's own
//! bookkeeping — nor the watchdog's OWN notice, or the interrupt it announces
//! could never escalate. Only what the AGENT says or does (or a turn-end
//! edge) resets the clock. `needs_input` gates it because a permission or
//! question card can legitimately sit for a day. The thresholds are deliberately generous:
//! a foreground Bash call caps at 10 minutes, a Task subagent streams its
//! tool events, API retry storms settle within minutes, compaction has its
//! own 5-minute bound — twenty silent minutes mid-turn is not any of those.

use std::time::{Duration, Instant};

/// How long a live turn may go without any event before it is interrupted.
pub const STALL_AFTER: Duration = Duration::from_secs(20 * 60);

/// How long after the interrupt the turn gets to settle before the run ends.
pub const STALL_KILL_GRACE: Duration = Duration::from_secs(5 * 60);

/// What the lifecycle should do after one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallAction {
    None,
    /// Send `session/cancel`: the turn has been silent for [`STALL_AFTER`].
    Interrupt,
    /// End the run: the interrupt changed nothing for [`STALL_KILL_GRACE`].
    End,
}

/// One tick's view of the session.
#[derive(Clone, Copy, Debug)]
pub struct StallInput {
    pub now: Instant,
    /// `EnginePhase::Live` — connecting and ended sessions are never stalled.
    pub live: bool,
    /// `TurnSignal::is_idle()`: between turns nothing is expected.
    pub idle: bool,
    /// The EXP-214 flag: a card is waiting on a person.
    pub needs_input: bool,
    /// EXP-804: the agent is behind its usage wall. A rate-limited wait looks
    /// EXACTLY like the silence this watchdog exists to break — an agent that
    /// cannot make a call says nothing — so the wall suspends the clock
    /// instead. Interrupting there would cancel a turn that was never stuck,
    /// and the kill grace behind it would end a run that was only waiting.
    pub blocked: bool,
    /// When the agent last said anything (`SessionCtx::last_activity`).
    pub last_activity: Instant,
    /// #EXP-2594: the turn waits for or holds a device lane (a `lane.sh` or
    /// a `take_lock` below the agent, [`super::stall_diag::in_lane`]): a
    /// cargo build queued behind another for 30 minutes is silent for a
    /// reason. 18 of 69 interrupts on mint (2026-11-20..12-07) hit such a
    /// turn. Probed only when [`StallWatchdog::lane_probe_due`] says so;
    /// a lane seen counts as activity, so the clock restarts from it.
    pub lane: bool,
}

#[derive(Debug, Default)]
pub struct StallWatchdog {
    interrupted_at: Option<Instant>,
    ended: bool,
    /// #EXP-2594: when the turn was last seen in a lane.
    lane_seen: Option<Instant>,
}

impl StallWatchdog {
    pub fn new() -> Self {
        Self::default()
    }

    /// #EXP-2594: whether this tick should look for a lane (the `/proc`
    /// walk): only once the turn is silent for [`STALL_AFTER`], counted from
    /// its last activity or the last lane seen, so a turn in a lane is
    /// probed once per quiet stretch, not every second.
    pub fn lane_probe_due(&self, now: Instant, last_activity: Instant) -> bool {
        !self.ended && now.saturating_duration_since(self.quiet_since(last_activity)) >= STALL_AFTER
    }

    fn quiet_since(&self, last_activity: Instant) -> Instant {
        self.lane_seen.map_or(last_activity, |seen| seen.max(last_activity))
    }

    /// The action for this tick. At most one `Interrupt` per silent stretch,
    /// and `End` exactly once for the life of the watchdog.
    pub fn tick(&mut self, input: StallInput) -> StallAction {
        if self.ended {
            return StallAction::None;
        }
        if !input.live || input.idle || input.needs_input || input.blocked {
            self.interrupted_at = None;
            return StallAction::None;
        }
        if input.lane {
            self.lane_seen = Some(input.now);
            self.interrupted_at = None;
            return StallAction::None;
        }
        let silent = input.now.saturating_duration_since(self.quiet_since(input.last_activity));
        match self.interrupted_at {
            None if silent >= STALL_AFTER => {
                self.interrupted_at = Some(input.now);
                StallAction::Interrupt
            }
            None => StallAction::None,
            Some(interrupted_at) => {
                if input.last_activity > interrupted_at {
                    // The interrupt got a reaction: the turn is settling (or
                    // the agent woke up). Start over from the new activity.
                    self.interrupted_at = None;
                    return StallAction::None;
                }
                if input.now.saturating_duration_since(interrupted_at) >= STALL_KILL_GRACE {
                    self.ended = true;
                    StallAction::End
                } else {
                    StallAction::None
                }
            }
        }
    }

    /// The transcript notice for a turn this watchdog interrupted. Without it
    /// the cancel is a `log::warn!` nobody reads and the feed just stops
    /// mid-turn — an unattended run loses that work with no trace at all.
    pub fn interrupt_notice(silent_for: Duration) -> String {
        let minutes = silent_for.as_secs() / 60;
        format!(
            "Interrupted after {minutes} minutes without progress: the turn produced nothing, so \
             the engine cancelled it and told the agent to carry on."
        )
    }

    /// #FEED-274: what the AGENT is told once the turn this watchdog
    /// interrupted has settled. The CLI words the interrupt as the user's
    /// ("STOP what you are doing and wait for the user"), and an agent left
    /// with that halted and reported "I've stopped as you asked".
    pub fn agent_note(silent_for: Duration) -> String {
        let minutes = silent_for.as_secs() / 60;
        format!(
            "Note from Exponential: this device interrupted your last step, not a person. It had \
             produced nothing for {minutes} minutes, so the engine cancelled it. Nobody asked you to \
             stop and nothing was rejected. Carry on with your task from where \
             you were; if a command hung, run it another way (in the background, or with a timeout)."
        )
    }

    /// The banner text for a run this watchdog ended.
    pub fn end_reason(silent_for: Duration) -> String {
        let minutes = silent_for.as_secs() / 60;
        format!(
            "The agent stopped responding: no activity for {minutes} minutes and the interrupt \
             changed nothing, so the run was ended. Resume it to continue where it left off."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(now: Instant, last_activity: Instant) -> StallInput {
        StallInput {
            now,
            live: true,
            idle: false,
            needs_input: false,
            blocked: false,
            last_activity,
            lane: false,
        }
    }

    /// #EXP-2594: a turn waiting for (or holding) a lane is never
    /// interrupted; once out of it, it gets a full quiet stretch from the
    /// last time it was seen there.
    #[test]
    fn a_turn_in_a_lane_is_not_interrupted() {
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        assert!(!dog.lane_probe_due(start + STALL_AFTER / 2, start));
        let at = start + STALL_AFTER;
        assert!(dog.lane_probe_due(at, start));
        assert_eq!(dog.tick(StallInput { lane: true, ..input(at, start) }), StallAction::None);
        // Probed once per quiet stretch, not every tick.
        assert!(!dog.lane_probe_due(at + STALL_AFTER / 2, start));
        let later = at + STALL_AFTER;
        assert!(dog.lane_probe_due(later, start));
        assert_eq!(dog.tick(StallInput { lane: true, ..input(later, start) }), StallAction::None);
        // Out of the lane and still silent: a full stretch from the last
        // sighting, then the usual interrupt.
        assert_eq!(dog.tick(input(later + STALL_AFTER / 2, start)), StallAction::None);
        assert_eq!(dog.tick(input(later + STALL_AFTER, start)), StallAction::Interrupt);
    }

    /// #EXP-2594: a lane entered after the interrupt still spares the run
    /// its kill.
    #[test]
    fn a_lane_after_the_interrupt_cancels_the_kill() {
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        assert_eq!(dog.tick(input(start + STALL_AFTER, start)), StallAction::Interrupt);
        let at = start + STALL_AFTER + STALL_KILL_GRACE / 2;
        assert!(dog.lane_probe_due(at, start));
        assert_eq!(dog.tick(StallInput { lane: true, ..input(at, start) }), StallAction::None);
        assert_eq!(dog.tick(input(start + STALL_AFTER + STALL_KILL_GRACE, start)), StallAction::None);
    }

    #[test]
    fn a_usage_wall_suspends_the_clock_instead_of_cancelling() {
        // EXP-804: a rate-limited wait is INDISTINGUISHABLE from the silence
        // this watchdog breaks — the agent cannot make a call, so it says
        // nothing. Interrupting there cancels a turn that was never stuck,
        // and the kill grace behind it ends a run that was only waiting.
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        let walled = |at: Instant| StallInput {
            blocked: true,
            ..input(at, start)
        };
        assert_eq!(dog.tick(walled(start + STALL_AFTER)), StallAction::None);
        assert_eq!(
            dog.tick(walled(start + STALL_AFTER + STALL_KILL_GRACE)),
            StallAction::None
        );
        // The wall lifts and the agent is STILL silent: the clock resumes
        // from scratch, so the run gets a full quiet stretch before anything
        // is cancelled rather than being interrupted the instant it clears.
        assert_eq!(
            dog.tick(input(start + STALL_AFTER + STALL_KILL_GRACE, start)),
            StallAction::Interrupt
        );
    }

    #[test]
    fn a_silent_live_turn_is_interrupted_once_then_ended() {
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        assert_eq!(dog.tick(input(start + STALL_AFTER / 2, start)), StallAction::None);
        assert_eq!(dog.tick(input(start + STALL_AFTER, start)), StallAction::Interrupt);
        // Still silent, inside the grace: nothing more is sent.
        let after = start + STALL_AFTER + Duration::from_secs(1);
        assert_eq!(dog.tick(input(after, start)), StallAction::None);
        assert_eq!(
            dog.tick(input(start + STALL_AFTER + STALL_KILL_GRACE - Duration::from_secs(1), start)),
            StallAction::None
        );
        assert_eq!(
            dog.tick(input(start + STALL_AFTER + STALL_KILL_GRACE, start)),
            StallAction::End
        );
        // Ended is terminal.
        assert_eq!(
            dog.tick(input(start + STALL_AFTER + STALL_KILL_GRACE + Duration::from_secs(60), start)),
            StallAction::None
        );
    }

    #[test]
    fn activity_after_the_interrupt_starts_over() {
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        let interrupted = start + STALL_AFTER;
        assert_eq!(dog.tick(input(interrupted, start)), StallAction::Interrupt);
        // The agent answered the cancel (a tool error, a stop): the clock
        // restarts from that event, and a new silence needs a new full stretch.
        let woke = interrupted + Duration::from_secs(5);
        assert_eq!(dog.tick(input(woke + Duration::from_secs(1), woke)), StallAction::None);
        assert_eq!(
            dog.tick(input(woke + STALL_KILL_GRACE + Duration::from_secs(1), woke)),
            StallAction::None,
            "the kill grace never outlives the interrupt it belonged to"
        );
        assert_eq!(dog.tick(input(woke + STALL_AFTER, woke)), StallAction::Interrupt);
    }

    #[test]
    fn idle_connecting_and_waiting_sessions_are_never_stalled() {
        let start = Instant::now();
        let long_ago = start + 10 * STALL_AFTER;
        let mut dog = StallWatchdog::new();
        let idle = StallInput {
            idle: true,
            ..input(long_ago, start)
        };
        assert_eq!(dog.tick(idle), StallAction::None);
        let connecting = StallInput {
            live: false,
            ..input(long_ago, start)
        };
        assert_eq!(dog.tick(connecting), StallAction::None);
        let waiting = StallInput {
            needs_input: true,
            ..input(long_ago, start)
        };
        assert_eq!(dog.tick(waiting), StallAction::None);
    }

    #[test]
    fn a_pending_card_or_turn_end_forgets_a_pending_interrupt() {
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        assert_eq!(dog.tick(input(start + STALL_AFTER, start)), StallAction::Interrupt);
        // The cancel dismissed the turn: idle, no events needed. Deep into
        // what would have been the grace, nothing ends.
        let idle = StallInput {
            idle: true,
            ..input(start + STALL_AFTER + STALL_KILL_GRACE, start)
        };
        assert_eq!(dog.tick(idle), StallAction::None);
        // The next turn starts silent again: a fresh stretch, not the old
        // grace.
        let next = start + STALL_AFTER + STALL_KILL_GRACE + Duration::from_secs(1);
        assert_eq!(dog.tick(input(next, next)), StallAction::None);
        assert_eq!(dog.tick(input(next + STALL_AFTER, next)), StallAction::Interrupt);
    }

    /// Activity that keeps coming, however sparse, keeps a long turn alive:
    /// the clock never gets [`STALL_AFTER`] of silence.
    #[test]
    fn streaming_activity_keeps_the_turn_alive() {
        let start = Instant::now();
        let mut dog = StallWatchdog::new();
        // One chunk every five minutes for an hour: the clock never gets
        // STALL_AFTER of silence, so nothing is ever sent.
        let step = Duration::from_secs(5 * 60);
        let mut last_activity = start;
        for tick in 1..=12u32 {
            let now = start + step * tick;
            assert_eq!(dog.tick(input(now, last_activity)), StallAction::None);
            last_activity = now;
        }
        // The command finishes and the agent goes quiet for real.
        assert_eq!(
            dog.tick(input(last_activity + STALL_AFTER, last_activity)),
            StallAction::Interrupt
        );
    }

    #[test]
    fn the_reason_names_the_silence() {
        let reason = StallWatchdog::end_reason(Duration::from_secs(25 * 60 + 30));
        assert!(reason.starts_with("The agent stopped responding: no activity for 25 minutes"));
        assert!(reason.contains("Resume it"));
    }

    #[test]
    fn the_interrupt_notice_names_the_silence() {
        let notice = StallWatchdog::interrupt_notice(STALL_AFTER + Duration::from_secs(42));
        assert!(notice.starts_with("Interrupted after 20 minutes without progress"));
    }
}
