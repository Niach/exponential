//! EXP-936: the host's half of `exponential_sessions_compact` — the run asks
//! to compact its own context, the HOST decides and executes.
//!
//! The web server only checks ownership and the agent, then relays a
//! `compact_request` to the run's publisher and awaits the verdict; this
//! policy is what answers it. It lives on the device because the device holds
//! every fact the verdict needs: the latest `usage` slot (the context meter),
//! the compaction fold (`compaction started`/`ended`) and the turn edges.
//!
//! The guardrails, so an agent cannot compact itself into a loop:
//!
//! - `too_early` below [`COMPACT_MIN_CONTEXT_FRACTION`] of the context window
//!   (or before any measurement at all — a run with no meter has nothing to
//!   show for its claim);
//! - `cooldown` while a compaction is open or one is already pending, and
//!   after a compaction until EITHER [`COMPACT_COOLDOWN_TURNS`] turns ended or
//!   [`COMPACT_COOLDOWN`] elapsed — either lifts it, because an unattended run
//!   works in ONE long turn and a turn count alone would lock it out for good,
//!   while a chatty run turns over fast and a clock alone would not slow it.
//!
//! An accepted ask is TWO steps, both taken on an idle edge by the command
//! loop ([`CompactionPolicy::take_step`]): the agent's own `/compact <keep>`
//! once the running turn ends (the ask arrives mid-turn — it IS a tool call
//! of that turn), then [`COMPACT_CONTINUE_PROMPT`] once the compaction turn
//! ends, because `/compact` leaves every agent idle and an unattended run
//! that asked to compact must not stop there. A compaction the agent ran on
//! its own (auto-compaction) while the first step waited fulfils the ask and
//! the step is dropped; a Stop drops whatever is pending.
//!
//! #EXP-2342: with the device history index on (`settings.json`
//! `historyIndex: true`, [`history_on`]), compaction HANDS OFF to history
//! search instead of trusting the summary alone: the `/compact` line asks
//! the summary to keep POINTERS (the exact strings that re-find a dropped
//! detail), and the continuation names `exponential_sessions {op:
//! "history"}` over this session's own log. The eval (#EXP-2339) measured
//! why: summaries kept 0–10 % of tried-and-failed details, search over the
//! log 90–100 %. Off (the default), both lines are exactly what they were.
//!
//! The floor and the cooldown stay where they are (revisited for #EXP-2342):
//! they guard COST and LOOPS, not loss. A compaction re-reads the whole
//! context once, and every detail re-found afterwards costs a search (the
//! eval: 3–10 tool calls, 6–8 s each), so cheaper recovery does not make an
//! earlier or more frequent compaction cheaper; and nothing measured yet
//! says a run under half its window does better compacted.

use std::time::{Duration, Instant};

use crate::wire::frames::{CompactRefusal, CompactVerdict, CompactionPhase};
use crate::wire::{ActivityEvent, TurnState};

/// Below this share of the context window an ask is `too_early`.
pub const COMPACT_MIN_CONTEXT_FRACTION: f64 = 0.5;
/// After a compaction, `cooldown` until this many turns ended …
pub const COMPACT_COOLDOWN_TURNS: u32 = 20;
/// … or this long passed, whichever comes first.
pub const COMPACT_COOLDOWN: Duration = Duration::from_secs(10 * 60);

/// The prompt that follows the compaction turn, so the run picks its work
/// back up instead of idling on the summary. Reads as the user's row on
/// every client's feed, after the "Context compacted" strip.
pub const COMPACT_CONTINUE_PROMPT: &str = "Your context was compacted at your own request (exponential_sessions_compact). Continue the task where you left off, working from the summary above.";

/// #EXP-2342: the `settings.json` switch of the device history index
/// (#EXP-2340); only a literal `true` turns the hand-off on.
pub const HISTORY_SETTINGS_KEY: &str = "historyIndex";

/// What the `/compact` line adds to `keep` with the history index on, so the
/// summary carries pointers into the log instead of copies.
pub const COMPACT_POINTERS_INSTRUCTION: &str = "Keep pointers, not copies: for every detail you leave out, name the exact string that finds it again (file path, command, error text, issue or PR id); exponential_sessions {op: \"history\"} searches this session's log.";

/// Is the history index on in the host's shared `settings.json` root?
pub fn history_on_value(settings: &serde_json::Value) -> bool {
    settings.get(HISTORY_SETTINGS_KEY).and_then(serde_json::Value::as_bool) == Some(true)
}

/// [`history_on_value`] of `{data_dir}/settings.json`; a missing or
/// unreadable file is off. Read per step (a compaction is rare), so a
/// switch flipped mid-run applies to the next compaction.
pub fn history_on(data_dir: &std::path::Path) -> bool {
    std::fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .is_some_and(|root| history_on_value(&root))
}

/// The continuation the agent gets after its compaction. With the history
/// index on it names the op and this session's id, so pre-compaction
/// details are re-found in the same session's log, verbatim.
pub fn continue_prompt(session_id: &str, history: bool) -> String {
    if !history {
        return COMPACT_CONTINUE_PROMPT.to_string();
    }
    format!(
        "{COMPACT_CONTINUE_PROMPT} Details from before the compaction are still in this session's log: exponential_sessions {{op: \"history\", mode: \"search\", sessionId: \"{session_id}\", query}} finds them (the summary's pointers are good queries), mode \"read\" with a hit's ref shows it verbatim. Search before you redo or guess."
    )
}

/// What the command loop owes next for an accepted ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompactionStep {
    /// Send the agent's `/compact <keep>` (the text is [`compact_command`]).
    Compact { keep: Option<String> },
    /// The compaction turn ended: send [`COMPACT_CONTINUE_PROMPT`].
    Continue,
}

/// The `/compact` line the agent gets. `keep` rides verbatim as the
/// command's argument — claude reads it as the summary's instructions; codex
/// gets it as a developer message injected right before its
/// `thread/compact/start`, which takes none (#EXP-2312).
///
/// #EXP-2342: with the history index on, [`COMPACT_POINTERS_INSTRUCTION`]
/// follows `keep` (or stands alone), so the summary carries pointers.
pub fn compact_command(keep: Option<&str>, history: bool) -> String {
    let keep = keep.map(str::trim).filter(|keep| !keep.is_empty());
    match (keep, history) {
        (Some(keep), false) => format!("/compact {keep}"),
        (None, false) => "/compact".to_string(),
        (Some(keep), true) => format!("/compact {keep}. {COMPACT_POINTERS_INSTRUCTION}"),
        (None, true) => format!("/compact {COMPACT_POINTERS_INSTRUCTION}"),
    }
}

#[derive(Debug)]
struct LastCompaction {
    ended_at: Instant,
    turns_since: u32,
}

/// The per-session compaction state the verdict reads and the two steps
/// advance. Fed by [`CompactionPolicy::observe`] with every wire event the
/// session dispatches; every method is cheap (the publisher's hook runs it
/// on the socket loop).
#[derive(Debug, Default)]
pub struct CompactionPolicy {
    context_used: i64,
    context_size: i64,
    compacting: bool,
    last_compaction: Option<LastCompaction>,
    pending: Option<CompactionStep>,
}

impl CompactionPolicy {
    /// Fold one dispatched wire event into the state. Only the `usage` slot,
    /// the compaction fold and the turn edges matter; everything else is a
    /// no-op.
    pub fn observe(&mut self, event: &ActivityEvent) {
        self.observe_at(event, Instant::now());
    }

    pub fn observe_at(&mut self, event: &ActivityEvent, now: Instant) {
        match event {
            ActivityEvent::Usage {
                context_used,
                context_size,
                ..
            } => {
                self.context_used = *context_used;
                self.context_size = *context_size;
            }
            ActivityEvent::Compaction { phase, .. } => match phase {
                CompactionPhase::Started => self.compacting = true,
                CompactionPhase::Ended => {
                    self.compacting = false;
                    self.last_compaction = Some(LastCompaction {
                        ended_at: now,
                        turns_since: 0,
                    });
                    // The agent compacted on its own while the ask waited for
                    // the turn boundary: the ask is fulfilled, not owed twice.
                    if matches!(self.pending, Some(CompactionStep::Compact { .. })) {
                        self.pending = None;
                    }
                }
            },
            ActivityEvent::Turn {
                state: TurnState::Ended,
                ..
            } => {
                if let Some(last) = &mut self.last_compaction {
                    last.turns_since = last.turns_since.saturating_add(1);
                }
            }
            _ => {}
        }
    }

    /// The verdict for an ask made now, WITHOUT committing to it.
    pub fn decide(&self) -> Result<(), CompactRefusal> {
        self.decide_at(Instant::now())
    }

    pub fn decide_at(&self, now: Instant) -> Result<(), CompactRefusal> {
        if self.compacting || self.pending.is_some() {
            return Err(CompactRefusal::Cooldown);
        }
        if let Some(last) = &self.last_compaction {
            let turns_fresh = last.turns_since < COMPACT_COOLDOWN_TURNS;
            let clock_fresh = now.saturating_duration_since(last.ended_at) < COMPACT_COOLDOWN;
            if turns_fresh && clock_fresh {
                return Err(CompactRefusal::Cooldown);
            }
        }
        if self.context_size <= 0
            || (self.context_used as f64) < (self.context_size as f64) * COMPACT_MIN_CONTEXT_FRACTION
        {
            return Err(CompactRefusal::TooEarly);
        }
        Ok(())
    }

    /// The publisher hook's entry: decide, and on acceptance owe the
    /// `/compact` step. The caller then nudges the command loop
    /// ([`CompactionPolicy::has_pending`] is what the loop reads).
    pub fn request(&mut self, keep: Option<String>) -> CompactVerdict {
        self.request_at(keep, Instant::now())
    }

    pub fn request_at(&mut self, keep: Option<String>, now: Instant) -> CompactVerdict {
        match self.decide_at(now) {
            Ok(()) => {
                self.pending = Some(CompactionStep::Compact { keep });
                CompactVerdict::Accepted
            }
            Err(reason) => CompactVerdict::Refused(reason),
        }
    }

    /// Is a step owed? The dispatch path reads this on every idle edge.
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The command loop, idle: take the step owed now and advance. The
    /// `/compact` step leaves [`CompactionStep::Continue`] behind; the
    /// continuation clears the slate.
    pub fn take_step(&mut self) -> Option<CompactionStep> {
        let step = self.pending.take()?;
        if matches!(step, CompactionStep::Compact { .. }) {
            self.pending = Some(CompactionStep::Continue);
        }
        Some(step)
    }

    /// A Stop: whatever was owed is dropped — the person said stop, and a
    /// `/compact` after that would read as the run ignoring them.
    pub fn cancel(&mut self) {
        self.pending = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(used: i64, size: i64) -> ActivityEvent {
        ActivityEvent::Usage {
            context_used: used,
            context_size: size,
            cost_usd: None,
            at: None,
        }
    }

    fn compaction(phase: CompactionPhase) -> ActivityEvent {
        ActivityEvent::compaction(phase, None)
    }

    fn turn_ended() -> ActivityEvent {
        ActivityEvent::turn_at(TurnState::Ended, None, None)
    }

    #[test]
    fn the_command_carries_keep_verbatim_and_drops_a_blank_one() {
        assert_eq!(compact_command(None, false), "/compact");
        assert_eq!(compact_command(Some("  "), false), "/compact");
        assert_eq!(
            compact_command(Some("open threads, file paths"), false),
            "/compact open threads, file paths"
        );
    }

    #[test]
    fn history_on_asks_for_pointers_and_names_the_op_in_the_continuation() {
        assert_eq!(
            compact_command(Some("open threads"), true),
            format!("/compact open threads. {COMPACT_POINTERS_INSTRUCTION}")
        );
        assert_eq!(
            compact_command(Some(" "), true),
            format!("/compact {COMPACT_POINTERS_INSTRUCTION}")
        );
        assert!(COMPACT_POINTERS_INSTRUCTION.contains("op: \"history\""));
        assert!(!COMPACT_POINTERS_INSTRUCTION.contains('\n'), "one feed row");

        let id = "0b7f5a52-6c1e-4f0e-9a43-6b3b1f6f2a10";
        assert_eq!(continue_prompt(id, false), COMPACT_CONTINUE_PROMPT);
        let on = continue_prompt(id, true);
        assert!(on.starts_with(COMPACT_CONTINUE_PROMPT));
        assert!(on.contains("op: \"history\""));
        assert!(on.contains(&format!("sessionId: \"{id}\"")));
        assert!(!on.contains('\n'), "one feed row");
    }

    #[test]
    fn only_a_literal_true_turns_the_history_hand_off_on() {
        use serde_json::json;
        assert!(history_on_value(&json!({"historyIndex": true})));
        for off in [
            json!({}),
            json!({"historyIndex": false}),
            json!({"historyIndex": "true"}),
            json!({"historyIndex": 1}),
            json!([true]),
        ] {
            assert!(!history_on_value(&off), "{off}");
        }
        let dir = std::env::temp_dir().join(format!(
            "exp-compaction-history-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!history_on(&dir), "no settings file");
        std::fs::write(dir.join("settings.json"), "not json").unwrap();
        assert!(!history_on(&dir), "an unreadable file");
        std::fs::write(dir.join("settings.json"), r#"{"historyIndex": true, "other": 1}"#).unwrap();
        assert!(history_on(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn too_early_below_half_the_window_or_before_any_measurement() {
        let mut policy = CompactionPolicy::default();
        assert_eq!(policy.decide(), Err(CompactRefusal::TooEarly));
        policy.observe(&usage(99_999, 200_000));
        assert_eq!(policy.decide(), Err(CompactRefusal::TooEarly));
        policy.observe(&usage(100_000, 200_000));
        assert_eq!(policy.decide(), Ok(()));
        // A cleared meter (zero size) is "unknown" again.
        policy.observe(&usage(0, 0));
        assert_eq!(policy.decide(), Err(CompactRefusal::TooEarly));
    }

    #[test]
    fn an_accepted_ask_owes_compact_then_continue_and_blocks_a_second_ask() {
        let mut policy = CompactionPolicy::default();
        policy.observe(&usage(150_000, 200_000));
        assert_eq!(
            policy.request(Some("open threads".to_string())),
            CompactVerdict::Accepted
        );
        assert!(policy.has_pending());
        // While the first waits for the turn boundary, a second is cooldown.
        assert_eq!(
            policy.request(None),
            CompactVerdict::Refused(CompactRefusal::Cooldown)
        );
        assert_eq!(
            policy.take_step(),
            Some(CompactionStep::Compact {
                keep: Some("open threads".to_string())
            })
        );
        // The compaction turn: still pending (the continuation), still
        // cooldown for anyone asking.
        assert!(policy.has_pending());
        policy.observe(&compaction(CompactionPhase::Started));
        assert_eq!(policy.decide(), Err(CompactRefusal::Cooldown));
        policy.observe(&compaction(CompactionPhase::Ended));
        policy.observe(&turn_ended());
        assert_eq!(policy.take_step(), Some(CompactionStep::Continue));
        assert!(!policy.has_pending());
        assert_eq!(policy.take_step(), None);
    }

    #[test]
    fn cooldown_lifts_after_twenty_turns_or_ten_minutes_whichever_first() {
        let t0 = Instant::now();
        let mut policy = CompactionPolicy::default();
        policy.observe_at(&usage(150_000, 200_000), t0);
        policy.observe_at(&compaction(CompactionPhase::Started), t0);
        policy.observe_at(&compaction(CompactionPhase::Ended), t0);
        // Right after a compaction: cooldown, even with the meter still high
        // (a compaction that freed little must not be re-run at once).
        assert_eq!(policy.decide_at(t0), Err(CompactRefusal::Cooldown));
        // 19 turns later, 1 minute in: still cooling.
        for _ in 0..19 {
            policy.observe_at(&turn_ended(), t0);
        }
        assert_eq!(
            policy.decide_at(t0 + Duration::from_secs(60)),
            Err(CompactRefusal::Cooldown)
        );
        // The 20th turn lifts it.
        policy.observe_at(&turn_ended(), t0);
        assert_eq!(policy.decide_at(t0 + Duration::from_secs(60)), Ok(()));

        // Or the clock alone: one long unattended turn, ten minutes on.
        let mut policy = CompactionPolicy::default();
        policy.observe_at(&usage(150_000, 200_000), t0);
        policy.observe_at(&compaction(CompactionPhase::Started), t0);
        policy.observe_at(&compaction(CompactionPhase::Ended), t0);
        assert_eq!(
            policy.decide_at(t0 + COMPACT_COOLDOWN - Duration::from_secs(1)),
            Err(CompactRefusal::Cooldown)
        );
        assert_eq!(policy.decide_at(t0 + COMPACT_COOLDOWN), Ok(()));
        // The meter still gates once the cooldown is over.
        policy.observe_at(&usage(20_000, 200_000), t0);
        assert_eq!(
            policy.decide_at(t0 + COMPACT_COOLDOWN),
            Err(CompactRefusal::TooEarly)
        );
    }

    #[test]
    fn an_auto_compaction_fulfils_a_waiting_ask_and_a_stop_drops_it() {
        let mut policy = CompactionPolicy::default();
        policy.observe(&usage(190_000, 200_000));
        assert_eq!(policy.request(None), CompactVerdict::Accepted);
        // Claude auto-compacted before the turn ended: nothing left to send.
        policy.observe(&compaction(CompactionPhase::Started));
        policy.observe(&compaction(CompactionPhase::Ended));
        assert!(!policy.has_pending());
        assert_eq!(policy.take_step(), None);

        // But OUR compaction's end keeps the continuation owed.
        let mut policy = CompactionPolicy::default();
        policy.observe(&usage(190_000, 200_000));
        assert_eq!(policy.request(None), CompactVerdict::Accepted);
        assert!(matches!(
            policy.take_step(),
            Some(CompactionStep::Compact { keep: None })
        ));
        policy.observe(&compaction(CompactionPhase::Started));
        policy.observe(&compaction(CompactionPhase::Ended));
        assert_eq!(policy.take_step(), Some(CompactionStep::Continue));

        // A Stop drops whatever is owed.
        let mut policy = CompactionPolicy::default();
        policy.observe(&usage(190_000, 200_000));
        assert_eq!(policy.request(None), CompactVerdict::Accepted);
        policy.cancel();
        assert!(!policy.has_pending());
        assert_eq!(policy.take_step(), None);
    }
}
