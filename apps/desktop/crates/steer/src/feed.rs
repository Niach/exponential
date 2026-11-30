//! The steering VIEWER's feed model (EXP-696) — a PURE, synchronous reducer
//! over [`ActivityEvent`]s, with no tokio, no gpui and no clock of its own.
//!
//! This is the desktop mirror of the web viewer's reducer
//! (`apps/web/src/lib/steer-session-store.ts` `handleActivity` + the pure
//! helpers in `apps/web/src/lib/agent-feed.ts`) and of the native ones
//! (`AgentSessionModel.swift`, `SteerConnection.kt`). [`viewer`] drives it
//! with what comes off the socket; the UI renders [`SteerFeed::items`] (or
//! the [`SteerFeed::rows`] projection) and never decides protocol semantics
//! itself.
//!
//! [`viewer`]: crate::viewer
//!
//! ## The rules that are NOT obvious from the wire
//!
//! * **A reset does not clear anything** (EXP-656). The relay answers every
//!   join with `activity_reset` + a full replay, and a publisher reconnect
//!   fans out the same pair. Clearing on the spot empties the feed under a
//!   reader who is halfway through a plan, and the replay then re-appends
//!   the whole history — the feed collapses and the reader is yanked to the
//!   bottom. So [`SteerFeed::apply_reset`] opens a STAGING window: activity
//!   buffers, the visible feed is frozen, and the whole thing swaps in as ONE
//!   commit on `activity_synced` ([`SteerFeed::apply_synced`]) or on the
//!   caller's quiet/deadline timer ([`SteerFeed::force_swap`]).
//! * **Questions are keyed by wire id, not by position.** A re-emitted
//!   question REPLACES its card in place (the desktop augments the options as
//!   it learns them) and keeps whatever resolution the card already had.
//! * **Narration can arrive after the card it was written before** (EXP-483):
//!   `beforeQuestionId` splices it back above the matching question, and an
//!   unmatched anchor just appends.
//! * **A message this client sent is echoed locally AND comes back** in the
//!   transcript as a `user_message` — the echo FIFO consumes the twin.
//! * **Diffs never enter the feed**: the latest replaces the previous one
//!   behind the pinned "Latest changes" strip, and an EMPTY diff clears it
//!   (EXP-688 — the branch no longer differs).
//! * **`config_state` and `usage` are SLOTS too** (EXP-746): the publisher
//!   re-sends the whole snapshot on every change, so the newest replaces the
//!   previous one behind the composer chips / the context meter, and a
//!   zero-size usage clears the meter the way an empty diff clears the strip.
//!   EXP-1051 adds `context_layout` right behind `usage` — the same rule,
//!   latest-wins whole, with `conversation`/`free` derived off `usage`.
//!
//! ## Timers belong to the caller
//!
//! Nothing here reads a clock. The answer-ack deadline
//! ([`ANSWER_ACK_TIMEOUT`]), the staged-replay quiet window
//! ([`REPLAY_QUIET`]) and its hard cap ([`REPLAY_MAX`]) are published as
//! constants for the UI to arm; the feed only exposes the state they act on
//! ([`SteerFeed::is_staging`], [`SteerFeed::fail_answer`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use crate::frames::{
    rate_limit_clears, ActivityEvent, CompactionPhase, ConfigCommand, ConfigMode, ConfigOption,
    QuestionOption, SubagentStatus, ToolKind, ToolUpdateStatus,
};

/// EXP-783: the transcript keeps the WHOLE run. These are safety ceilings on
/// a client's memory, not a display cap — the renderer paints a WINDOW over
/// the feed and grows it upward, so keeping everything costs nothing per
/// frame. Sized to the device journal (`JOURNAL_FILE_CAP`), because that file
/// is exactly what a replay reads back.
///
/// The relay's `ACTIVITY_LOG_CAP` is deliberately NOT matched any more: it
/// bounds the tail a joining viewer replays, and older pages are asked for
/// (`history_page`) rather than pushed.
///
/// The contract's `steerFeed` section (EXP-795): web, iOS and Android read
/// the same generated numbers, so the budgets and the trim target cannot
/// drift per client.
pub const FEED_BYTE_CAP: usize = domain::contract::STEER_FEED_BYTE_CAP;

/// The companion item ceiling: a run of 200k one-word events would sit far
/// under [`FEED_BYTE_CAP`] while costing a `Vec` entry each (web
/// `FEED_ITEM_CAP` / iOS `feedItemCap` / Android `FEED_ITEM_CAP`).
pub const FEED_ITEM_CAP: usize = domain::contract::STEER_FEED_ITEM_CAP;

/// At most this many un-matched local echoes are remembered (web `ECHO_CAP`).
pub const ECHO_CAP: usize = 8;

/// No `answer_ack` within this long re-enables a locked card with an inline
/// note. Derived from the desktop publisher's worst-case ack budget
/// (EXP-347): ANSWER_RETRY_TTL 4s + ANSWER_SETTLE 2s + PLAN_SUBMIT_PROBE 0.5s
/// + ~1.5s tick/relay margin. Web `ANSWER_ACK_TIMEOUT_MS` / iOS
/// `answerLockSeconds` / Android parity — move all four in lockstep. The
/// CALLER arms the timer and calls [`SteerFeed::fail_answer`].
pub const ANSWER_ACK_TIMEOUT: Duration = Duration::from_secs(8);

/// EXP-656 staged-replay fallback for a publisher-driven republish that
/// carries no `activity_synced` marker: the replay arrives as one burst, so
/// this much silence means it is over (iOS `replayQuietSeconds`).
pub const REPLAY_QUIET: Duration = Duration::from_millis(400);

/// The hard cap on a staging window — a stalled republish commits what it has
/// (and appends the rest) instead of holding the buffer forever (iOS
/// `replayMaxSeconds`).
pub const REPLAY_MAX: Duration = Duration::from_secs(3);

/// EXP-724: a lone `compaction started` (its `ended` lost, or a replayed
/// start from long ago) drops the strip after this long. Web
/// `COMPACTION_TIMEOUT_MS` / iOS / Android parity — move all four in
/// lockstep. The CALLER arms the timer and calls
/// [`SteerFeed::clear_compaction`].
pub const COMPACTION_TIMEOUT: Duration = Duration::from_secs(180);

/// The strip's caption while [`SteerFeed::compacting`] is set — byte-identical
/// to the web/iOS/Android label.
pub const COMPACTING_LABEL: &str = "Compacting context…";

/// The feed marker left behind by `compaction ended` — byte-identical ×4.
pub const COMPACTED_LABEL: &str = "Context compacted";

/// EXP-861: the queue bar's accessibility name — byte-identical ×4.
pub const QUEUE_STRIP_TITLE: &str = "Queued";
/// EXP-861: the × on a queued line — byte-identical ×4.
pub const QUEUE_REMOVE_LABEL: &str = "Remove from queue";

// ---------------------------------------------------------------------------
// Feed items
// ---------------------------------------------------------------------------

/// A feed item's local identity — monotonic per feed, stable across
/// re-emissions of the same question, and preserved across the EXP-656 swap
/// for the unchanged prefix so the UI keeps its row identity (and the
/// reader's scroll anchor).
pub type FeedItemId = u64;

/// EXP-783 — where a feed's ids start.
///
/// Ids must stay STRICTLY INCREASING in feed order: the renderer prunes its
/// per-row state with `id >= oldest`, the list diff keys rows by id, and
/// [`SteerFeed::prepend_page`] gives an older page ids BELOW everything on
/// screen so no row on the reader's side is renumbered. That needs headroom
/// under the first id, and a feed that started at 0 has none. 2^32 of it is
/// four billion prepends' worth, and stays far from `u64::MAX` (the desktop's
/// synthetic "Working…" row key).
pub const FEED_ID_BASE: FeedItemId = 1 << 32;

/// One rendered row's payload. `diff` is deliberately absent: diffs are not
/// feed items ([`SteerFeed::latest_diff`]).
#[derive(Clone, Debug, PartialEq)]
pub enum FeedKind {
    Narration {
        text: String,
        /// EXP-772: the ACP coalescer's flush key. Consecutive narration
        /// events carrying the same id are ONE assistant message, so the
        /// second appends to this row instead of opening its own.
        message_id: Option<String>,
        /// EXP-773: set when the prose came from a subagent's transcript —
        /// the row is nested under that subagent's card, never the main feed.
        subagent_id: Option<String>,
        /// #EXP-1864: the `at` (epoch ms) of the message's FIRST fragment,
        /// the bubble's `HH:mm`; later fragments merge and keep it.
        at: Option<i64>,
    },
    Tool {
        name: String,
        detail: Option<String>,
        /// Set when the call came from a subagent's transcript — the row is
        /// nested under that subagent's card.
        subagent_id: Option<String>,
        /// EXP-785: the ACP tool-call id — the key a `tool_update` folds
        /// into this row by. Absent from a REPLAYED journal line older than
        /// EXP-785 (the device may keep them indefinitely), which then never
        /// settles.
        call_id: Option<String>,
        /// EXP-785: ACP's kind bucket (`edit`, `execute`, …), when the
        /// publisher sent one.
        tool_kind: Option<ToolKind>,
        /// EXP-785: a `tool_update` with a status landed — the call ENDED.
        settled: bool,
        /// EXP-785: that status was `failed` (a later `completed` clears it;
        /// the last word is the agent's). Group captions sort these last.
        failed: bool,
        /// EXP-786: the per-call unified diff an `edit` published, already
        /// cut to the contract's caps on the publisher.
        diff: Option<String>,
        /// EXP-895: what an `execute` call PRINTED, as its settle published it
        /// — redacted and tail-cut to the contract's caps. `None` until the
        /// call settles, and for every kind but `execute`.
        output: Option<String>,
        /// EXP-846: what an Exponential MCP call settled on (the issue it
        /// created, the PR it opened, `N results`). Plumbed and stored in
        /// phase 1; the custom rendering is a later one.
        preview: Option<crate::frames::ToolPreview>,
        /// EXP-1279: a `script` call's log (the calls its script made, the
        /// script itself), as its settle published it. `None` until then,
        /// and for every other kind.
        script: Option<crate::frames::ScriptLog>,
        /// EXP-1241: the settling `tool_update`'s `at` (epoch ms), when it
        /// carried one — the comment card's time until its row syncs.
        settled_at: Option<i64>,        /// EXP-1259: the call's own `at` (epoch ms), when the publisher
        /// stamped one — the Work card's elapsed counts from it.
        started_at: Option<i64>,
    },
    /// EXP-1324: the Reasoning line — a thought's lifecycle off the wire's
    /// `thought` edges (`started` = running, `ended` = its duration). The
    /// text never rides the wire; the desktop's own run keeps it locally.
    Thought {
        thought_id: String,
        running: bool,
        duration_ms: Option<u64>,
        subagent_id: Option<String>,
    },
    UserMessage {
        text: String,
        /// EXP-773: a turn addressed to a SUBAGENT, shown inside its card.
        subagent_id: Option<String>,
        /// #EXP-1756: when it was sent (epoch ms), the bubble's `HH:mm`.
        at: Option<i64>,
    },
    /// Informational only — a permission prompt is never answerable remotely.
    Permission {
        tool: String,
        detail: Option<String>,
    },
    Subagent {
        subagent_id: String,
        agent_type: String,
        status: SubagentStatus,
        detail: Option<String>,
        /// EXP-748: the tool calls the publisher counted for this subagent.
        /// The journal drops a subagent's oldest calls long before the main
        /// transcript, so the marker's own number is what the caption falls
        /// back on when the rows themselves were evicted.
        tool_calls: Option<u32>,
        /// EXP-847: what the spawning `Agent` call said this subagent is FOR
        /// (its `description` input). Clients render it and keep `agent_type`
        /// as a secondary caption; `None` for publishers that name neither.
        title: Option<String>,
        /// EXP-850 §4: the workflow this agent belongs to — the row nests
        /// under that card instead of the main feed, and a `duplicate` marker
        /// renders as an amber warning inside it.
        workflow_id: Option<String>,        /// EXP-1259: the marker's `at` (epoch ms), when the publisher stamped
        /// one — the subagent Work card's elapsed runs from the `started`
        /// marker to the settling one.
        at: Option<i64>,
    },
    Question(QuestionCard),
    /// EXP-724: the quiet "Context compacted" divider `compaction ended`
    /// leaves in the timeline (the strip itself is [`SteerFeed::compacting`],
    /// never an item).
    Compaction,
    /// A transient failure the agent CLI reported inline (claude's
    /// `API Error: …`): a prose-class row where it happened, never the
    /// rate-limit slot. `error_type` is the CLI's own word (`server_error`).
    ApiError {
        message: String,
        error_type: Option<String>,
        /// Set when the failure came from a subagent's turn — the row nests
        /// under that subagent's card like its prose.
        subagent_id: Option<String>,
    },
}

/// EXP-724: the in-flight compaction behind the pinned "Compacting context…"
/// strip. `trigger` is claude's `manual`/`auto` when known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compaction {
    pub trigger: Option<String>,
}

/// EXP-746: the agent's live configuration behind the composer chips — the
/// vocabulary AND the values in force. A SLOT beside [`SteerFeed::latest_diff`],
/// never a feed row: the publisher always sends the FULL snapshot, so the
/// newest one replaces the previous whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionConfig {
    pub options: Vec<ConfigOption>,
    pub current_mode: Option<String>,
    pub modes: Vec<ConfigMode>,
    /// The agent's OWN slash commands — the `/` menu shows the contract
    /// catalog union these, contract first.
    pub commands: Vec<ConfigCommand>,
}

/// EXP-746: the run's context/spend meter. Tokens, not a percent (the
/// device-reported usage windows own the 0-100 rate-limit vocabulary).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SessionUsage {
    pub context_used: i64,
    pub context_size: i64,
    pub cost_usd: Option<f64>,
}

/// EXP-784: the agent's rate-limit window as it last reported it — the
/// fourth latest-wins slot beside [`SessionUsage`]. `status` is the agent's
/// own word (`allowed_warning`, `rejected`, …); the slot is CLEARED, never
/// filled, by an empty/`ok` status ([`rate_limit_clears`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRateLimit {
    pub status: String,
    /// Unix ms when the window resets, if the agent named one.
    pub resets_at: Option<i64>,
    pub message: Option<String>,
}

/// One item of the visible feed.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedItem {
    pub id: FeedItemId,
    pub kind: FeedKind,
    /// EXP-783: the publisher's wire sequence for the event behind this row.
    /// `None` on a LOCAL row (this client's own echo, a synthetic card): the
    /// wire numbers every event, the feed's own rows are not on it. The only
    /// monotonic anchor a client has: it is what lets a replay be spliced
    /// onto a prefix already on screen, and what an older-page request is
    /// addressed relative to.
    pub seq: Option<u64>,
}

impl FeedItem {
    pub fn question(&self) -> Option<&QuestionCard> {
        match &self.kind {
            FeedKind::Question(card) => Some(card),
            _ => None,
        }
    }

    pub fn question_mut(&mut self) -> Option<&mut QuestionCard> {
        match &mut self.kind {
            FeedKind::Question(card) => Some(card),
            _ => None,
        }
    }

    /// The subagent a row belongs to — a tool call attributed to one, the
    /// subagent's own lifecycle marker, or (EXP-773) the prose and user turns
    /// the ACP mapper stamped with its parent tool call. Web `subagentIdOf`.
    pub fn subagent_id(&self) -> Option<&str> {
        match &self.kind {
            FeedKind::Tool { subagent_id, .. }
            | FeedKind::Narration { subagent_id, .. }
            | FeedKind::Thought { subagent_id, .. }
            | FeedKind::UserMessage { subagent_id, .. }
            | FeedKind::ApiError { subagent_id, .. } => subagent_id.as_deref(),
            FeedKind::Subagent { subagent_id, .. } => Some(subagent_id.as_str()),
            _ => None,
        }
    }

    pub fn is_tool(&self) -> bool {
        matches!(self.kind, FeedKind::Tool { .. })
    }

    /// EXP-916 — this row's ACP tool kind, when it is a tool call carrying
    /// one. The edited-files rule reads it (and nothing else about the call).
    pub fn tool_kind(&self) -> Option<ToolKind> {
        match &self.kind {
            FeedKind::Tool { tool_kind, .. } => *tool_kind,
            _ => None,
        }
    }

    /// EXP-916 — whether this row is a call that belongs in an edited-files
    /// card ([`domain::edit_card::is_edit_call`]): a tool call of kind
    /// `edit`/`delete`/`move` that is not a workflow's own `Workflow` call.
    pub fn is_edit_call(&self, workflow_ids: &[&str]) -> bool {
        domain::edit_card::is_edit_call(
            self.is_tool(),
            self.tool_kind().map(ToolKind::as_str),
            self.is_workflow_call(workflow_ids),
        )
    }

    /// EXP-948 — this row's tool NAME, when it is a tool call. The
    /// Exponential-group rule reads it (and nothing else about the call).
    pub fn tool_name(&self) -> Option<&str> {
        match &self.kind {
            FeedKind::Tool { name, .. } => Some(name.as_str()),
            _ => None,
        }
    }

    /// EXP-948 — whether this row is a call to one of OUR MCP tools
    /// ([`crate::exp_tool_group::is_exp_tool_call`]): a tool call whose name
    /// resolves to an `expToolDisplay` row and that is not a workflow's own
    /// `Workflow` call.
    pub fn is_exp_tool_call(&self, workflow_ids: &[&str]) -> bool {
        crate::exp_tool_group::is_exp_tool_call(
            self.is_tool(),
            self.tool_name(),
            self.is_workflow_call(workflow_ids),
        )
    }

    /// EXP-948 — the contract row this call belongs to (`issues_get`), or
    /// `None` for anything that is not one of ours. Two consecutive calls
    /// group only when their rows are EQUAL.
    pub fn exp_tool_row(&self, workflow_ids: &[&str]) -> Option<&'static str> {
        if !self.is_exp_tool_call(workflow_ids) {
            return None;
        }
        self.tool_name().and_then(crate::exp_tool::exp_tool_row)
    }

    /// EXP-948: this item as a member of an Exponential group — the fields
    /// the caption reads (a non-tool is an unnamed, settled member).
    pub fn exp_tool_group_call(&self) -> crate::exp_tool_group::ExpToolGroupCall<'_> {
        let (name, settled, failed) = match &self.kind {
            FeedKind::Tool {
                name,
                settled,
                failed,
                ..
            } => (name.as_str(), *settled, *failed),
            _ => ("", true, false),
        };
        crate::exp_tool_group::ExpToolGroupCall {
            name,
            settled,
            failed,
        }
    }

    /// EXP-938: this item as a member of an edited-files card — the fields
    /// [`domain::edit_card::edit_card`] reads (a non-tool is an empty member).
    pub fn edit_card_member(&self) -> domain::edit_card::EditCardMember<'_> {
        let (detail, diff, settled, failed) = match &self.kind {
            FeedKind::Tool {
                detail,
                diff,
                settled,
                failed,
                ..
            } => (detail.as_deref(), diff.as_deref(), *settled, *failed),
            _ => (None, None, true, false),
        };
        domain::edit_card::EditCardMember {
            id: self.id,
            detail,
            diff,
            settled,
            failed,
        }
    }

    /// EXP-850 §3: this tool call's id, when it has one — the key a workflow
    /// card is matched on (the card's `id` IS the `Workflow` call's id).
    pub fn call_id(&self) -> Option<&str> {
        match &self.kind {
            FeedKind::Tool { call_id, .. } => call_id.as_deref(),
            _ => None,
        }
    }

    /// EXP-850 §3: whether this row IS a workflow's `Workflow` call, given
    /// the ids the feed holds cards for. Such a row renders as the CARD, so
    /// it is never folded into a collapsed "N tool calls" run (×4).
    pub fn is_workflow_call(&self, workflow_ids: &[&str]) -> bool {
        self.call_id()
            .is_some_and(|id| workflow_ids.contains(&id))
    }

    /// EXP-1279 — whether this row is a code-mode `exec` call: a tool call of
    /// kind `script`, or (a publisher that predates the kind) one whose name
    /// passes [`crate::script_card::is_script_tool`]. It renders as its own
    /// Script card, so it is never folded into a run and it ENDS the run
    /// before it (web `isScriptCall`, ×4).
    pub fn is_script_call(&self) -> bool {
        match &self.kind {
            FeedKind::Tool { name, tool_kind, .. } => {
                *tool_kind == Some(ToolKind::Script) || crate::script_card::is_script_tool(name)
            }
            _ => false,
        }
    }

    /// #EXP-1864 NOTICES: the inline marker's label when this row is a call
    /// to an Exponential tool the transcript draws as a notice
    /// ([`domain::transcript_grouping::trace_notice`], `Ended turn quietly`):
    /// its own full-width line, never a trace, never in a run.
    pub fn notice(&self) -> Option<&'static str> {
        match &self.kind {
            FeedKind::Tool { name, .. } => domain::transcript_grouping::trace_notice(name),
            _ => None,
        }
    }

    /// [`Self::notice`] as a flag.
    pub fn is_notice(&self) -> bool {
        self.notice().is_some()
    }
}

/// An interactive question card. `question_id` is the wire identity every
/// publisher stamps; `ask_id`/`index`/`total` group the steps of one
/// multi-question ask.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionCard {
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
    /// An `ExitPlanMode` plan-approval picker (EXP-97) — a dedicated card.
    pub plan_mode: bool,
    /// The wire id (protocol v2): what the semantic `answer` frame echoes,
    /// and a re-emission of it replaces the card in place.
    pub question_id: String,
    /// Groups the steps of one multi-question ask. A card with `ask_id` and
    /// no `index` is that ask's final review/submit step.
    pub ask_id: Option<String>,
    pub index: Option<u32>,
    pub total: Option<u32>,
    pub header: Option<String>,
    /// Set once the question resolved — a resolved card renders its `answer`
    /// (or "Dismissed") and is never active again.
    pub resolved: bool,
    pub answer: Option<String>,
    pub dismissed: bool,
}

/// The key a card's answer state is tracked under: its wire question id (web
/// `answerKey`). `None` only when the item is not a question card.
pub fn answer_key(item: &FeedItem) -> Option<String> {
    item.question().map(|card| card.question_id.clone())
}

// ---------------------------------------------------------------------------
// Answer lock state machine (protocol v2)
// ---------------------------------------------------------------------------

/// Where a submitted answer stands. `Sending` and `Acked` both LOCK the card;
/// `Error` re-enables it with an inline note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerStatus {
    /// Sent, awaiting `answer_ack`.
    Sending,
    /// The desktop confirmed it injected the answer — stay locked until the
    /// matching `question_resolved`.
    Acked,
    /// [`ANSWER_ACK_TIMEOUT`] passed with neither — the card is answerable
    /// again.
    Error,
}

/// What a card's lock renders while it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct AnswerState {
    /// What was sent — option keys for a semantic answer, keystrokes legacy.
    pub keys: Vec<String>,
    /// Option labels, rendered while the card is locked.
    pub labels: Vec<String>,
    pub status: AnswerStatus,
}

impl AnswerState {
    /// True while a card must stay locked — no button may fire twice.
    pub fn is_locked(&self) -> bool {
        matches!(self.status, AnswerStatus::Sending | AnswerStatus::Acked)
    }
}

// ---------------------------------------------------------------------------
// The feed
// ---------------------------------------------------------------------------

/// EXP-1245 — one fact of the owner's per-turn conversation, in arrival order: a
/// person's message (main transcript only) or a turn edge, each with the
/// publisher's time (unix ms; this client's clock for a local echo). The
/// twin of the web `SessionTurnEvent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEdge {
    Message { at: i64, text: String },
    Started { at: i64 },
    Ended { at: i64 },
}

/// The most edges [`SteerFeed::turn_log`] keeps (oldest dropped first).
const TURN_LOG_CAP: usize = 512;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// EXP-1245 — the turn log after a replay swap that RETAINED an EXP-783
/// prefix: the prior edges older than the replay's first (the prefix's,
/// which the replay does not carry; every prior edge when it logged none)
/// then the replay's own. Messages sent while the replay staged are left
/// out: the replay carries them or the commit re-logs them. Pure.
fn retained_turn_edges(
    prior: Vec<TurnEdge>,
    replay: Vec<TurnEdge>,
    staged_echoes: &[(String, i64)],
) -> Vec<TurnEdge> {
    let at = |edge: &TurnEdge| match edge {
        TurnEdge::Message { at, .. } | TurnEdge::Started { at } | TurnEdge::Ended { at } => *at,
    };
    let cutoff = replay.first().map(at);
    let mut log: Vec<TurnEdge> = prior
        .into_iter()
        .filter(|edge| cutoff.is_none_or(|cutoff| at(edge) < cutoff))
        .filter(|edge| match edge {
            TurnEdge::Message { at, text } => !staged_echoes
                .iter()
                .any(|(echo, echo_at)| echo == text && echo_at == at),
            _ => true,
        })
        .collect();
    log.extend(replay);
    if log.len() > TURN_LOG_CAP {
        let over = log.len() - TURN_LOG_CAP;
        log.drain(..over);
    }
    log
}

/// #EXP-1538: the stream's latest-wins slots THE Dock reads
/// ([`SteerFeed::stream_slots`]): what a host keeps per session so a view
/// built later draws them at once ([`SteerFeed::seed_stream_slots`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreamSlots {
    pub task_list: Vec<crate::frames::TaskListEntry>,
    pub background_tasks: Vec<crate::frames::BackgroundTask>,
    pub queue: Vec<crate::frames::QueuedMessage>,
    pub compacting: Option<Compaction>,
    pub rate_limit: Option<SessionRateLimit>,
}

impl StreamSlots {
    /// Nothing worth keeping.
    pub fn is_empty(&self) -> bool {
        self.task_list.is_empty()
            && self.background_tasks.is_empty()
            && self.queue.is_empty()
            && self.compacting.is_none()
            && self.rate_limit.is_none()
    }
}

/// The staged half of an EXP-656 replay swap.
#[derive(Default)]
struct Staged {
    events: Vec<(Option<u64>, ActivityEvent)>,
    /// Messages sent WHILE the replay was staging: the replay predates them,
    /// so the commit re-appends (and re-logs, at its send time) whatever it
    /// did not carry back.
    local_echoes: Vec<(String, i64)>,
    /// #FEED-327: the replay answering this viewer's `join` commits only at
    /// its marker or a keepalive ([`crate::enet_steer::replay_commits`]).
    join: bool,
}

/// The viewer's whole rendering state. Feed it frames, read it for rendering.
#[derive(Default)]
pub struct SteerFeed {
    items: Vec<FeedItem>,
    latest_diff: Option<String>,
    /// EXP-724: set by `compaction started`, cleared by `ended`, the swap,
    /// the caller's [`COMPACTION_TIMEOUT`] and session end.
    compacting: Option<Compaction>,
    /// EXP-746: latest-wins state slots, exactly like `latest_diff` — the
    /// composer chips and the context meter, never feed rows.
    config: Option<SessionConfig>,
    usage: Option<SessionUsage>,
    /// EXP-1051: what the context window is spent on, latest-wins WHOLE — a
    /// frame REPLACES the vec (empty = the publisher never measured one).
    /// `conversation` and `free` are derived off `usage`, never stored here.
    context_layout: Vec<crate::frames::ContextSegment>,
    /// EXP-784: the rate-limit banner's state, same slot rule.
    rate_limit: Option<SessionRateLimit>,
    /// EXP-848: the turn slot — `Ended` until a `turn` event says otherwise,
    /// so a feed that has never seen one never reads as working.
    turn_state: crate::frames::TurnState,
    /// EXP-850 §5: the current turn's start (unix ms) and the output tokens
    /// it has produced, off the same slot — the working caption's inputs.
    turn_started_at: Option<i64>,
    turn_tokens: Option<u64>,
    /// EXP-1501: the tool call whose input is streaming (`turn.writing`).
    turn_writing: Option<crate::frames::TurnWriting>,
    /// EXP-1245: the person's messages and the turn EDGES, in order — what
    /// the owner's conversation splits into turns (the slot above is latest-wins).
    turn_log: Vec<TurnEdge>,
    /// EXP-850 §2: the background-task strip, latest-wins whole.
    background_tasks: Vec<crate::frames::BackgroundTask>,
    /// EXP-927: the agent's own task list, latest-wins whole.
    task_list: Vec<crate::frames::TaskListEntry>,
    /// EXP-861: the messages the device holds queued behind the running
    /// turn, latest-wins whole (empty = nothing queued, the bar closes).
    queue: Vec<crate::frames::QueuedMessage>,
    /// EXP-850 §3: the workflow cards, latest-wins PER ID, in
    /// first-appearance order. A SIDE map rather than a feed item: the card
    /// renders on the `tool` row with the same id (`workflow_for`), so
    /// `FeedRowSpec` grouping never has to know about it.
    workflows: Vec<crate::workflow::WorkflowState>,
    answers: HashMap<String, AnswerState>,
    next_id: FeedItemId,
    /// Locally-echoed sent messages awaiting their transcript-derived twin.
    /// FIFO, capped at [`ECHO_CAP`]; deliberately clock-free (the web's 5min
    /// TTL is a refinement this port leaves out — the cap alone bounds it).
    echoes: VecDeque<String>,
    staged: Option<Staged>,
    /// EXP-783: the running size of `items`, maintained at every mutation so
    /// [`SteerFeed::trim`] is an integer compare rather than a walk.
    bytes: usize,
    /// EXP-783: the wire sequence of the event being folded in right now, so
    /// `push_item` can stamp it without threading it through every arm of
    /// `handle_activity`. Set for exactly the duration of one fold.
    seq: Option<u64>,
    /// EXP-884: bumped by EVERY mutating entry point (`touch`), so a renderer
    /// can memoise whole-feed derivations (the open cards, the subagent
    /// summaries, the per-turn file cards …) and recompute them only when the
    /// feed actually moved — never on a scroll frame. A counter rather than
    /// a dirty flag: several views may read one feed, and each keeps the
    /// generation it last derived from.
    generation: u64,
}

impl SteerFeed {
    pub fn new() -> Self {
        Self {
            next_id: FEED_ID_BASE,
            ..Self::default()
        }
    }

    // ── Reading ────────────────────────────────────────────────────────────

    pub fn items(&self) -> &[FeedItem] {
        &self.items
    }

    /// EXP-884: the mutation counter — equal between two reads iff nothing
    /// in this feed changed in between (items, slots, answers, staging).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// EXP-783: the feed's current byte weight, against [`FEED_BYTE_CAP`].
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The worktree diff behind the pinned "Latest changes" strip — the
    /// latest replaces the previous one, and an empty diff clears it.
    pub fn latest_diff(&self) -> Option<&str> {
        self.latest_diff.as_deref()
    }

    /// EXP-724: the compaction in flight, if any — renders the indeterminate
    /// [`COMPACTING_LABEL`] strip.
    pub fn compacting(&self) -> Option<&Compaction> {
        self.compacting.as_ref()
    }

    /// Drop the strip without an `ended` frame: the caller's
    /// [`COMPACTION_TIMEOUT`], or the session ending under it.
    pub fn clear_compaction(&mut self) {
        self.touch();
        self.compacting = None;
    }

    /// EXP-746: the agent's live configuration behind the composer chips.
    /// `None` = this run publishes none (every PTY run), so no chips render.
    pub fn config(&self) -> Option<&SessionConfig> {
        self.config.as_ref()
    }

    /// EXP-746: the context/spend meter, `None` while unknown.
    /// EXP-784: the rate-limit slot; `None` = not limited (or cleared).
    pub fn rate_limit(&self) -> Option<&SessionRateLimit> {
        self.rate_limit.as_ref()
    }

    /// EXP-848: whether the agent is executing a turn right now — the ONE
    /// input to every client's `working` predicate. `Ended` until a `turn`
    /// event arrives, so an idle-looking run never pulses.
    /// EXP-850 §2: the agent's background tasks as the publisher last listed
    /// them (empty = nothing running, so the strip closes).
    pub fn background_tasks(&self) -> &[crate::frames::BackgroundTask] {
        &self.background_tasks
    }

    /// EXP-927: the agent's own task list as the publisher last sent it, in
    /// order (empty = the agent keeps none).
    pub fn task_list(&self) -> &[crate::frames::TaskListEntry] {
        &self.task_list
    }

    /// EXP-861: the messages the device holds queued behind the running
    /// turn, oldest first; empty = nothing queued.
    pub fn queue(&self) -> &[crate::frames::QueuedMessage] {
        &self.queue
    }

    /// EXP-861: drop one queued message locally — the optimistic half of an
    /// `unqueue`; the device's next `queue` frame is the truth.
    pub fn remove_queued(&mut self, id: &str) {
        self.touch();
        self.queue.retain(|message| message.id != id);
    }

    /// #EXP-1538 (dock.json LOCAL FIRST): the stream's latest-wins slots the
    /// Dock draws from (THE Queue's task_list + background_tasks, the relay
    /// queue, compaction, the rate limit), as they stand now.
    pub fn stream_slots(&self) -> StreamSlots {
        StreamSlots {
            task_list: self.task_list.clone(),
            background_tasks: self.background_tasks.clone(),
            queue: self.queue.clone(),
            compacting: self.compacting.clone(),
            rate_limit: self.rate_limit.clone(),
        }
    }

    /// #EXP-1538: seed a fresh feed with the session's LAST-KNOWN slots, so
    /// the Dock draws them in the view's first frame while the stream joins.
    /// The live replay restates every one of them in its one commit
    /// ([`Self::apply_synced`] clears the slots before folding it in), and a
    /// live frame replaces its slot whole, so a seed never outlives the
    /// stream's own word.
    pub fn seed_stream_slots(&mut self, slots: StreamSlots) {
        self.touch();
        let StreamSlots { task_list, background_tasks, queue, compacting, rate_limit } = slots;
        self.task_list = task_list;
        self.background_tasks = background_tasks;
        self.queue = queue;
        self.compacting = compacting;
        self.rate_limit = rate_limit;
    }

    /// EXP-873: take every unread message out of the bar — the optimistic
    /// half of a Stop, whose text the composer takes back; the device's
    /// empty `queue` frame is the truth.
    pub fn take_queue(&mut self) -> Vec<crate::frames::QueuedMessage> {
        if self.queue.is_empty() {
            return Vec::new();
        }
        self.touch();
        std::mem::take(&mut self.queue)
    }

    /// EXP-850 §3: every workflow card this feed holds, in first-appearance
    /// order.
    pub fn workflows(&self) -> &[crate::workflow::WorkflowState] {
        &self.workflows
    }

    /// The workflow card for a `tool` row's call id, if this feed holds one.
    pub fn workflow_for(&self, id: &str) -> Option<&crate::workflow::WorkflowState> {
        self.workflows.iter().find(|workflow| workflow.id == id)
    }

    /// EXP-850 §3/§7: the NEWEST workflow still running — what the local
    /// session caption ([`crate::CaptionSignal`]) and the working strip speak
    /// for.
    pub fn running_workflow(&self) -> Option<&crate::workflow::WorkflowState> {
        self.workflows
            .iter()
            .rev()
            .find(|workflow| workflow.status == crate::workflow::WorkflowStatus::Running)
    }

    /// EXP-850 §5: when the CURRENT turn started (unix ms), when the
    /// publisher said. The working caption's duration clock.
    pub fn turn_started_at(&self) -> Option<i64> {
        self.turn_started_at
    }

    /// EXP-850 §5: output tokens the current turn has produced so far.
    pub fn turn_tokens(&self) -> Option<u64> {
        self.turn_tokens
    }

    /// EXP-1501: the tool call the agent is writing right now, if any.
    pub fn turn_writing(&self) -> Option<&crate::frames::TurnWriting> {
        self.turn_writing.as_ref()
    }

    pub fn turn_state(&self) -> crate::frames::TurnState {
        self.turn_state
    }

    pub fn usage(&self) -> Option<SessionUsage> {
        self.usage
    }

    /// EXP-1051: the context breakdown's segments, in the order the publisher
    /// sent them (contract order). Empty = no `context_layout` yet.
    pub fn context_layout(&self) -> &[crate::frames::ContextSegment] {
        &self.context_layout
    }

    pub fn answer_state(&self, key: &str) -> Option<&AnswerState> {
        self.answers.get(key)
    }

    /// Whether a card's answer button must stay disabled.
    pub fn is_answer_locked(&self, key: &str) -> bool {
        self.answers.get(key).is_some_and(AnswerState::is_locked)
    }

    // ── Applying frames ────────────────────────────────────────────────────

    /// One `activity` frame. Buffered instead of applied while a replay is
    /// staging ([`SteerFeed::apply_reset`]).
    pub fn apply(&mut self, event: ActivityEvent) {
        self.apply_seq(None, event);
    }

    /// EXP-783: one `activity` frame WITH its wire sequence.
    pub fn apply_seq(&mut self, seq: Option<u64>, event: ActivityEvent) {
        self.touch();
        if let Some(staged) = self.staged.as_mut() {
            staged.events.push((seq, event));
            return;
        }
        self.seq = seq;
        self.handle_activity(event);
        self.seq = None;
    }

    /// `activity_reset` — the relay/desktop is about to (re)publish the whole
    /// history. EXP-656: this CLEARS NOTHING. It opens (or restarts) a
    /// staging window; a second reset means the relay superseded the replay
    /// being buffered, not that the reader should lose what is on screen.
    pub fn apply_reset(&mut self) {
        self.touch();
        self.staged = Some(Staged::default());
    }

    /// #FEED-327 (steer-enet.json JOIN REPLAY COMMIT): the FIRST
    /// `activity_reset` after this viewer's `join` was sent. It stages like
    /// [`SteerFeed::apply_reset`], but [`SteerFeed::commit_on`] commits it
    /// only at its marker or a keepalive: a slow link pauses mid-burst, and
    /// a quiet/cap commit swapped the painted stored tail (the newest rows)
    /// for the replay's OLDEST stretch.
    pub fn apply_join_reset(&mut self) {
        self.touch();
        self.staged = Some(Staged { join: true, ..Staged::default() });
    }

    /// #FEED-327: which replay is staging, `None` when nothing is.
    pub fn staging_kind(&self) -> Option<crate::enet_steer::ReplayKind> {
        use crate::enet_steer::ReplayKind;
        self.staged.as_ref().map(|s| if s.join { ReplayKind::Join } else { ReplayKind::Republish })
    }

    /// #FEED-327: the markerless commit ([`SteerFeed::force_swap`]) on
    /// `trigger`, only when [`crate::enet_steer::replay_commits`] lets this
    /// staging commit on it (a join replay waits for its marker or a
    /// keepalive; a republish commits on any). `true` = it committed.
    pub fn commit_on(&mut self, trigger: crate::enet_steer::ReplayTrigger) -> bool {
        match self.staging_kind() {
            Some(kind) if crate::enet_steer::replay_commits(kind, trigger) => {
                self.force_swap();
                true
            }
            _ => false,
        }
    }

    /// `activity_synced` (EXP-656) — "the picture is complete, commit it".
    /// A no-op when nothing is staging.
    pub fn apply_synced(&mut self) {
        self.touch();
        self.commit_staged(None);
    }

    /// EXP-783 — the span-aware commit. `first_seq` is the OLDEST sequence
    /// the replay carried: everything the feed already holds BELOW it is a
    /// prefix the replay does not restate, so it is KEPT and the replay is
    /// spliced on top. The marker always names its span; the markerless
    /// paths ([`SteerFeed::apply_synced`], [`SteerFeed::force_swap`]) are the
    /// ones that still swap the whole transcript.
    pub fn apply_synced_from(&mut self, first_seq: u64) {
        self.touch();
        self.commit_staged(Some(first_seq));
    }

    /// The caller's fallback for a replay that ends without a marker: commit
    /// once the stream has been quiet for [`REPLAY_QUIET`], and
    /// unconditionally at [`REPLAY_MAX`]. Identical to
    /// [`SteerFeed::apply_synced`] — named apart so the call sites read as
    /// what they are.
    pub fn force_swap(&mut self) {
        self.touch();
        self.commit_staged(None);
    }

    /// Whether a replay is buffering right now. The caller arms its
    /// quiet/deadline timer off this (and disarms when it goes false).
    pub fn is_staging(&self) -> bool {
        self.staged.is_some()
    }

    /// How many events the in-flight replay has buffered (observability, and
    /// the caller's quiet-timer bookkeeping).
    pub fn staged_len(&self) -> usize {
        self.staged.as_ref().map_or(0, |s| s.events.len())
    }

    /// EXP-783 — PREPEND one older page (a `history_chunk`), oldest first.
    ///
    /// The page is transcript from BELOW everything on screen, so it is folded
    /// into a scratch feed and its rows are spliced in front rather than
    /// appended: the reader's rows keep their ids, their answer state and
    /// their position, and the renderer sees exactly one front insertion. A
    /// page overlapping what is already held is trimmed against the oldest
    /// sequence in the feed — a re-asked page must never double the
    /// transcript. Returns how many rows were added.
    ///
    /// Ignored while a replay is staging: the replay is authoritative and is
    /// about to decide what the prefix even is.
    ///
    /// EXP-846/848 — the LATEST-WINS SLOTS (`config_state`, `usage`,
    /// `context_layout`, `rate_limit`, `turn`, the in-flight compaction)
    /// belong to the NEWEST
    /// frames, and a page is the oldest transcript there is. The scratch feed
    /// below is what guards them: the page's own slot events land in ITS slots
    /// and only its `items` are ever taken, so history can never repaint the
    /// header's mode chip, the usage meter or the working spinner (a stale
    /// `turn started` folded into the live feed made a finished run pulse).
    /// Web `steer-session-store.ts` `prependPage` saves and restores the same
    /// set; here the scratch makes the same guarantee structurally, and
    /// `an_older_page_never_touches_the_latest_wins_slots` locks it.
    pub fn prepend_page(&mut self, page: Vec<(Option<u64>, ActivityEvent)>) -> usize {
        self.touch();
        if self.staged.is_some() || page.is_empty() {
            return 0;
        }
        let oldest = self.items.iter().find_map(|item| item.seq);
        // The fold target: a FRESH feed, never `self` (see above).
        let mut scratch = SteerFeed::new();
        for (seq, event) in page {
            if oldest.is_some_and(|oldest| seq.is_some_and(|seq| seq >= oldest)) {
                continue;
            }
            scratch.apply_seq(seq, event);
        }
        // EXP-1245: the page's messages and turn edges join the owner's
        // conversation input too (all older than anything logged so far).
        if !scratch.turn_log.is_empty() {
            let mut log = std::mem::take(&mut scratch.turn_log);
            log.append(&mut self.turn_log);
            self.turn_log = log;
            if self.turn_log.len() > TURN_LOG_CAP {
                // The cap keeps the NEWEST edges, as `log_turn_edge` does.
                let over = self.turn_log.len() - TURN_LOG_CAP;
                self.turn_log.drain(..over);
            }
        }
        if scratch.items.is_empty() {
            return 0;
        }
        // The prepended rows take ids BELOW every id in the feed, so the
        // renderer's `>= first` pruning and the list's key diff both still
        // see one strictly increasing sequence.
        let added = scratch.items.len();
        let base = self.items.first().map(|item| item.id).unwrap_or(added as u64);
        let base = base.saturating_sub(added as u64);
        let mut prepended = scratch.items;
        for (offset, item) in prepended.iter_mut().enumerate() {
            item.id = base + offset as u64;
        }
        self.bytes += prepended
            .iter()
            .map(|item| item_bytes(&item.kind))
            .sum::<usize>();
        prepended.append(&mut self.items);
        self.items = prepended;
        self.trim();
        added
    }

    /// EXP-783: the oldest wire sequence the feed still holds — what the next
    /// older-page request is asked relative to. `None` when nothing on screen
    /// is numbered (a feed of purely LOCAL rows: echoes and synthetic cards),
    /// which is also the signal that there is nothing to page back from.
    pub fn oldest_seq(&self) -> Option<u64> {
        self.items.iter().find_map(|item| item.seq)
    }

    /// Drop a staged replay and KEEP the visible feed: the socket went away
    /// mid-burst, so the buffer is a partial history of a room this client is
    /// no longer joined to. The next join replays from scratch.
    pub fn discard_staging(&mut self) {
        self.touch();
        self.staged = None;
    }

    // ── Local (client-originated) state ────────────────────────────────────

    /// A message this client just sent: it renders IMMEDIATELY, and the echo
    /// FIFO makes its transcript-derived `user_message` twin a no-op when it
    /// arrives. Returns the new item's id.
    pub fn push_local_message(&mut self, text: &str) -> FeedItemId {
        self.touch();
        self.push_echo(text);
        let at = now_ms();
        if let Some(staged) = self.staged.as_mut() {
            // The replay predates this message; the commit re-appends it if
            // the replay did not carry it back.
            staged.local_echoes.push((text.to_string(), at));
        }
        self.log_turn_edge(TurnEdge::Message { at, text: text.to_string() });
        self.push_item(FeedKind::UserMessage {
            text: text.to_string(),
            subagent_id: None,
            at: Some(at),
        })
    }

    /// EXP-1245: the owner's conversation input — every main-transcript message
    /// and turn edge so far, oldest first.
    pub fn turn_log(&self) -> &[TurnEdge] {
        &self.turn_log
    }

    fn log_turn_edge(&mut self, edge: TurnEdge) {
        self.turn_log.push(edge);
        if self.turn_log.len() > TURN_LOG_CAP {
            let over = self.turn_log.len() - TURN_LOG_CAP;
            self.turn_log.drain(..over);
        }
    }

    /// Record a local echo WITHOUT rendering anything — for a message whose
    /// item the caller appends itself.
    pub fn note_local_echo(&mut self, text: &str) {
        self.touch();
        self.push_echo(text);
    }

    /// Lock a card the instant its answer goes out (web `beginAnswer`). The
    /// caller then arms an [`ANSWER_ACK_TIMEOUT`] timer that calls
    /// [`SteerFeed::fail_answer`].
    pub fn note_answer_sent(&mut self, key: &str, keys: Vec<String>, labels: Vec<String>) {
        self.touch();
        self.answers.insert(
            key.to_string(),
            AnswerState {
                keys,
                labels,
                status: AnswerStatus::Sending,
            },
        );
    }

    /// The ack never came — re-enable the card. An already-acked card stays
    /// locked (web `failAnswer`).
    pub fn fail_answer(&mut self, key: &str) {
        self.touch();
        if let Some(state) = self.answers.get_mut(key) {
            if state.status == AnswerStatus::Sending {
                state.status = AnswerStatus::Error;
            }
        }
    }

    // ── Internals ──────────────────────────────────────────────────────────

    /// EXP-884: every `pub fn (&mut self)` calls this first. Cheap enough to
    /// be unconditional; a bump nobody needed costs one recompute.
    fn touch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn take_id(&mut self) -> FeedItemId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn push_item(&mut self, kind: FeedKind) -> FeedItemId {
        let id = self.take_id();
        let seq = self.seq;
        self.bytes += item_bytes(&kind);
        self.items.push(FeedItem { id, kind, seq });
        self.trim();
        id
    }

    /// EXP-783: evict from the OLDEST end only once the run exceeds
    /// [`FEED_BYTE_CAP`] or [`FEED_ITEM_CAP`]. A transcript that fits — which
    /// is every real run — is never trimmed at all, so the renderer's window
    /// is the only thing that bounds per-frame work. The newest item always
    /// survives, however large it is: a feed that evicted everything would
    /// render blank.
    fn trim(&mut self) {
        if self.bytes <= FEED_BYTE_CAP && self.items.len() <= FEED_ITEM_CAP {
            return;
        }
        // Evicting down to the budget would then evict again on the very next
        // event, and each eviction shifts the whole `Vec`. Drop to the
        // contract's target (90%) instead, so the cost is paid once per ~10%
        // of a full transcript.
        let percent = domain::contract::STEER_FEED_TRIM_TARGET_PERCENT;
        let byte_target = FEED_BYTE_CAP * percent / 100;
        let item_target = FEED_ITEM_CAP * percent / 100;
        let mut bytes = self.bytes;
        let mut drop_to = 0usize;
        while drop_to + 1 < self.items.len()
            && (bytes > byte_target || self.items.len() - drop_to > item_target)
        {
            bytes = bytes.saturating_sub(item_bytes(&self.items[drop_to].kind));
            drop_to += 1;
        }
        if drop_to > 0 {
            self.items.drain(..drop_to);
            self.bytes = bytes;
        }
    }

    /// Re-derive [`Self::bytes`] from scratch. Used after the bulk in-place
    /// edits whose per-item deltas are not worth threading through.
    fn recount_bytes(&mut self) {
        self.bytes = self.items.iter().map(|item| item_bytes(&item.kind)).sum();
    }

    fn push_echo(&mut self, text: &str) {
        self.echoes.push_back(text.trim().to_string());
        while self.echoes.len() > ECHO_CAP {
            self.echoes.pop_front();
        }
    }

    /// Whether an incoming `user_message` matches a recent local echo.
    /// Consumes the match — true means SKIP the event (web `consumeEcho`).
    fn consume_echo(&mut self, text: &str) -> bool {
        let needle = text.trim();
        match self.echoes.iter().position(|echo| echo == needle) {
            Some(index) => {
                self.echoes.remove(index);
                true
            }
            None => false,
        }
    }

    /// A resolved card carries its own answer — drop its lock so a stale ack
    /// deadline can't flip a finished card into the retry state (web
    /// `reconcileResolvedAnswers`). Only a resolution can newly resolve a
    /// card, so this runs on that edge (and on a replay commit) rather than
    /// per event.
    fn reconcile_resolved_answers(&mut self) {
        let stale: Vec<String> = self
            .items
            .iter()
            .filter(|item| item.question().is_some_and(|card| card.resolved))
            .filter_map(answer_key)
            .filter(|key| self.answers.contains_key(key))
            .collect();
        for key in stale {
            self.answers.remove(&key);
        }
    }

    fn handle_activity(&mut self, event: ActivityEvent) {
        match event {
            // EXP-1324: `started` opens the Reasoning line, `ended` settles
            // the SAME row (by id) with its duration; a lone `ended` (its
            // start evicted) is a settled line of its own.
            ActivityEvent::Thought {
                id,
                state,
                duration_ms: ended_ms,
                subagent_id,
                ..
            } => {
                let existing = self.items.iter_mut().rev().find(|item| {
                    matches!(&item.kind, FeedKind::Thought { thought_id, .. } if *thought_id == id)
                });
                match (state, existing) {
                    (crate::frames::ThoughtState::Started, Some(_)) => {}
                    (crate::frames::ThoughtState::Ended, Some(item)) => {
                        if let FeedKind::Thought {
                            running,
                            duration_ms,
                            ..
                        } = &mut item.kind
                        {
                            *running = false;
                            *duration_ms = ended_ms;
                        }
                    }
                    (state, None) => {
                        self.push_item(FeedKind::Thought {
                            thought_id: id,
                            running: state == crate::frames::ThoughtState::Started,
                            duration_ms: ended_ms,
                            subagent_id,
                        });
                    }
                }
            }
            // An inline API failure: one prose-class row, appended where it
            // landed; a blank message says nothing.
            ActivityEvent::ApiError {
                message,
                error_type,
                subagent_id,
                ..
            } => {
                if message.trim().is_empty() {
                    return;
                }
                self.push_item(FeedKind::ApiError {
                    message,
                    error_type,
                    subagent_id,
                });
            }
            ActivityEvent::Narration {
                text,
                before_question_id,
                message_id,
                subagent_id,
                at,
            } => {
                // #FEED-256: a blank narration (a lone U+200B) is no reply.
                if domain::transcript_grouping::is_blank_text(&text) {
                    return;
                }
                // EXP-483: prose from the withheld ask/plan entry flushes
                // AFTER its already-published card — splice it back above.
                if let Some(anchor) = before_question_id {
                    if let Some(position) = self.question_position(&anchor) {
                        let id = self.take_id();
                        let kind = FeedKind::Narration {
                            text,
                            message_id,
                            subagent_id,
                            at,
                        };
                        self.bytes += item_bytes(&kind);
                        let seq = self.seq;
                        self.items.insert(position, FeedItem { id, kind, seq });
                        self.trim();
                        return;
                    }
                }
                // EXP-772: the engine flushes ONE assistant message in
                // several narration events keyed by `message_id` — a fragment
                // landing right behind its own message appends to that bubble
                // instead of shredding the paragraph into rows.
                if merge_narration_fragment(
                    &mut self.items,
                    message_id.as_deref(),
                    subagent_id.as_deref(),
                    &text,
                ) {
                    self.bytes += text.len();
                    return;
                }
                self.push_item(FeedKind::Narration {
                    text,
                    message_id,
                    subagent_id,
                    at,
                });
            }
            ActivityEvent::Tool {
                name,
                detail,
                id,
                tool_kind,
                subagent_id,
                at,
                ..
            } => {
                self.push_item(FeedKind::Tool {
                    name,
                    detail: non_blank(detail),
                    subagent_id,
                    call_id: non_blank(id),
                    tool_kind,
                    settled: false,
                    failed: false,
                    diff: None,
                    output: None,
                    preview: None,
                    script: None,
                    settled_at: None,
                    started_at: at,
                });
            }
            // EXP-785/786: folded INTO the tool row with that call id — the
            // newest one, since a re-run under the same id is a fresh row.
            // Never a row of its own; one for an id this feed does not hold
            // (evicted, or below the window) is dropped.
            ActivityEvent::ToolUpdate {
                id,
                status,
                diff: patch,
                output: printed,
                preview: settled_preview,
                script: settled_script,
                at: settled_at_ms,
            } => {
                let Some(item) = self.items.iter_mut().rev().find(|item| {
                    matches!(&item.kind, FeedKind::Tool { call_id: Some(call_id), .. } if *call_id == id)
                }) else {
                    return;
                };
                let before = item_bytes(&item.kind);
                if let FeedKind::Tool {
                    settled,
                    failed,
                    diff,
                    output,
                    preview,
                    script,
                    settled_at,
                    ..
                } = &mut item.kind
                {
                    if let Some(status) = status {
                        *settled = true;
                        *failed = status == ToolUpdateStatus::Failed;
                        if settled_at_ms.is_some() {
                            *settled_at = settled_at_ms;
                        }
                    }
                    if let Some(patch) = non_blank(patch) {
                        *diff = Some(patch);
                    }
                    // EXP-895: the settle's command output. An update that
                    // carries none never clears what an earlier one did.
                    if let Some(printed) = non_blank(printed) {
                        *output = Some(printed);
                    }
                    // EXP-846: an empty preview says nothing and never
                    // replaces one a previous update carried.
                    if let Some(settled_preview) =
                        settled_preview.filter(|preview| !preview.is_empty())
                    {
                        *preview = Some(settled_preview);
                    }
                    // EXP-1279: same rule for a script's log.
                    if let Some(settled_script) = settled_script {
                        *script = Some(settled_script);
                    }
                }
                let after = item_bytes(&item.kind);
                self.bytes = self.bytes.saturating_sub(before) + after;
                self.trim();
            }
            ActivityEvent::UserMessage {
                text, subagent_id, at,
            } => {
                if domain::transcript_grouping::is_blank_text(&text) {
                    return;
                }
                // A message this client just sent was already echoed locally
                // (and logged) — skip its transcript-derived twin.
                if self.consume_echo(&text) {
                    return;
                }
                if subagent_id.is_none() {
                    self.log_turn_edge(TurnEdge::Message {
                        at: at.unwrap_or_else(now_ms),
                        text: text.clone(),
                    });
                }
                self.push_item(FeedKind::UserMessage { text, subagent_id, at });
            }
            ActivityEvent::Question {
                text,
                options,
                multi_select,
                plan_mode,
                id,
                ask_id,
                index,
                total,
                header,
                ..
            } => {
                if text.trim().is_empty() || options.is_empty() {
                    return;
                }
                let card = QuestionCard {
                    text,
                    options,
                    multi_select: multi_select == Some(true),
                    plan_mode: plan_mode == Some(true),
                    question_id: id,
                    ask_id,
                    index,
                    total,
                    header,
                    resolved: false,
                    answer: None,
                    dismissed: false,
                };
                // A re-emission of a known id replaces the card IN PLACE (the
                // desktop augments the options as it learns them), keeping
                // the feed position, the local id and any resolution.
                let question_id = card.question_id.clone();
                if let Some(existing) = self
                    .items
                    .iter_mut()
                    .find(|item| item.question().is_some_and(|c| c.question_id == question_id))
                {
                    let previous = existing
                        .question()
                        .cloned()
                        .expect("the item matched as a question");
                    let before = item_bytes(&existing.kind);
                    *existing.question_mut().expect("still a question") = QuestionCard {
                        resolved: previous.resolved,
                        answer: previous.answer,
                        dismissed: previous.dismissed,
                        ..card
                    };
                    let after = item_bytes(&existing.kind);
                    self.bytes = self.bytes.saturating_sub(before) + after;
                    return;
                }
                self.push_item(FeedKind::Question(card));
            }
            ActivityEvent::QuestionResolved {
                id,
                ask_id,
                answers,
                dismissed,
                ..
            } => {
                self.apply_question_resolved(id, ask_id, answers.unwrap_or_default(), dismissed);
                self.reconcile_resolved_answers();
            }
            ActivityEvent::AnswerAck { id, .. } => {
                if id.is_empty() {
                    return;
                }
                if let Some(state) = self.answers.get_mut(&id) {
                    if state.status != AnswerStatus::Acked {
                        state.status = AnswerStatus::Acked;
                    }
                }
            }
            ActivityEvent::Subagent {
                id,
                agent_type,
                status,
                detail,
                tool_calls,
                title,
                workflow_id,
                at,
            } => {
                if id.is_empty() {
                    return;
                }
                self.push_item(FeedKind::Subagent {
                    subagent_id: id,
                    agent_type,
                    status,
                    detail: non_blank(detail),
                    tool_calls,
                    title: non_blank(title),
                    workflow_id: non_blank(workflow_id),
                    at,
                });
            }
            ActivityEvent::Permission { tool, detail, .. } => {
                if tool.trim().is_empty() {
                    return;
                }
                self.push_item(FeedKind::Permission {
                    tool,
                    detail: non_blank(detail),
                });
            }
            ActivityEvent::Diff { diff, .. } => {
                // Diffs never enter the feed — the latest replaces the
                // previous one behind the pinned strip. EXP-688: an EMPTY
                // frame is the publisher saying the branch no longer differs.
                self.latest_diff = if diff.trim().is_empty() {
                    None
                } else {
                    Some(diff)
                };
            }
            ActivityEvent::Compaction { phase, trigger, .. } => match phase {
                // EXP-724: the strip is state beside the diff, never a row;
                // the end leaves a marker so "why did it forget" has an
                // answer later. A bare `ended` (codex auto-compaction) still
                // marks.
                CompactionPhase::Started => {
                    self.compacting = Some(Compaction {
                        trigger: non_blank(trigger),
                    });
                }
                CompactionPhase::Ended => {
                    self.compacting = None;
                    self.push_item(FeedKind::Compaction);
                }
            },
            ActivityEvent::ConfigState {
                options,
                current_mode,
                modes,
                commands,
                ..
            } => {
                // EXP-746: latest-wins, never a row — the publisher always
                // sends the FULL config, so the whole snapshot replaces the
                // previous one.
                self.config = Some(SessionConfig {
                    options,
                    current_mode: current_mode.filter(|mode| !mode.trim().is_empty()),
                    modes: modes.unwrap_or_default(),
                    commands: commands.unwrap_or_default(),
                });
            }
            ActivityEvent::Usage {
                context_used,
                context_size,
                cost_usd,
                ..
            } => {
                // A zero-size context is the engine saying "unknown" — clear
                // the meter rather than draw 0/0 (the EXP-688 empty-diff
                // rule, applied to the other latest-wins slot).
                self.usage = (context_size > 0).then_some(SessionUsage {
                    context_used: context_used.max(0),
                    context_size,
                    cost_usd,
                });
            }
            // EXP-1051: the slot right after `usage`, latest-wins WHOLE — one
            // frame per conversation (and one more after a `/clear`), so the
            // newest simply replaces whatever the meter was drawing.
            ActivityEvent::ContextLayout { segments, .. } => {
                self.context_layout = segments;
            }
            // EXP-784: the fourth slot. An empty/`ok` status CLEARS it (the
            // zero-size `usage` rule); anything else is the newest word.
            ActivityEvent::RateLimit {
                status,
                resets_at,
                message,
                ..
            } => {
                self.rate_limit = (!rate_limit_clears(&status)).then(|| SessionRateLimit {
                    status: status.trim().to_string(),
                    resets_at,
                    message: non_blank(message),
                });
            }
            // EXP-848: the fifth slot — latest-wins, never a row. EXP-850 §5
            // hung the working caption's two inputs off it; a republish that
            // OMITS them (an older publisher) must not blank what this feed
            // already learned about the same turn.
            ActivityEvent::Turn {
                state,
                started_at,
                tokens,
                writing,
                at,
            } => {
                let started = crate::frames::TurnState::Started;
                let new_turn = state == started
                    && (self.turn_state != started
                        || (started_at.is_some() && started_at != self.turn_started_at));
                if new_turn {
                    let at = started_at.or(at).unwrap_or_else(now_ms);
                    self.log_turn_edge(TurnEdge::Started { at });
                } else if state != started && self.turn_state == started {
                    self.log_turn_edge(TurnEdge::Ended { at: at.unwrap_or_else(now_ms) });
                }
                if state == crate::frames::TurnState::Started
                    && started_at.is_some()
                    && started_at != self.turn_started_at
                {
                    // A NEW turn: its token counter starts from nothing.
                    self.turn_tokens = None;
                }
                self.turn_state = state;
                if started_at.is_some() {
                    self.turn_started_at = started_at;
                }
                if tokens.is_some() {
                    self.turn_tokens = tokens;
                }
                // EXP-1501: the frame's whole state, never "keep the last".
                self.turn_writing = writing.filter(|_| state == crate::frames::TurnState::Started);
            }
            // EXP-850 §2: latest-wins whole, exactly like `config_state` — an
            // EMPTY list is the publisher saying nothing runs any more.
            ActivityEvent::BackgroundTasks { tasks, .. } => self.background_tasks = tasks,
            // EXP-927: latest-wins whole, the agent's list as it stands.
            ActivityEvent::TaskList { entries, .. } => self.task_list = entries,
            // EXP-861: latest-wins whole — an EMPTY list is the engine saying
            // nothing is held any more.
            ActivityEvent::Queue { messages, .. } => self.queue = messages,
            // EXP-850 §3: latest-wins PER ID. The newest frame for an id
            // replaces its predecessor in place (the card keeps its position
            // among the others); a new id appends.
            ActivityEvent::Workflow(workflow) => {
                if workflow.id.is_empty() {
                    return;
                }
                match self
                    .workflows
                    .iter_mut()
                    .find(|held| held.id == workflow.id)
                {
                    Some(held) => *held = workflow,
                    None => self.workflows.push(workflow),
                }
            }
        }
    }

    /// Index of the first question card matching `anchor` by `ask_id` or wire
    /// `question_id` — resolved cards match too (the withheld prose normally
    /// flushes post-answer).
    fn question_position(&self, anchor: &str) -> Option<usize> {
        self.items.iter().position(|item| {
            item.question().is_some_and(|card| {
                card.ask_id.as_deref() == Some(anchor) || card.question_id == anchor
            })
        })
    }

    /// Retire the card with the matching wire id, else EVERY card of `ask_id`,
    /// else every still-pending card (web `applyQuestionResolved`). Answers
    /// land positionally on the answer-consuming cards; a by-id resolution
    /// folds all of its answers into that one card.
    fn apply_question_resolved(
        &mut self,
        id: Option<String>,
        ask_id: Option<String>,
        answers: Vec<String>,
        dismissed: Option<bool>,
    ) {
        let dismissed = dismissed == Some(true);
        let joined = answers.join(", ");
        let mut cursor = 0usize;
        for item in self.items.iter_mut() {
            let Some(card) = item.question_mut() else {
                continue;
            };
            let matches = match (&id, &ask_id) {
                (Some(id), _) => &card.question_id == id,
                (None, Some(ask)) => card.ask_id.as_deref() == Some(ask.as_str()),
                (None, None) => !card.resolved,
            };
            if !matches {
                continue;
            }
            // The submit step of an ask (ask_id, no index) is a confirmation,
            // not a question — it never consumes one of the ask's answers.
            let consumes_answer = card.ask_id.is_none() || card.index.is_some();
            let mut answer = None;
            if !dismissed && consumes_answer {
                answer = if id.is_some() {
                    (!joined.is_empty()).then(|| joined.clone())
                } else {
                    let taken = answers.get(cursor).cloned();
                    cursor += 1;
                    taken
                };
            }
            card.resolved = true;
            card.dismissed = card.dismissed || dismissed;
            if answer.is_some() {
                card.answer = answer;
            }
        }
        // A resolution rewrites cards anywhere in the transcript; the running
        // byte count is cheaper to re-derive here than to thread through.
        self.recount_bytes();
    }

    /// Swap a staged replay in as ONE change: the old feed and the replayed
    /// one never coexist and the feed is never momentarily empty, so no
    /// scroll observer sees the collapse that used to yank the reader.
    fn commit_staged(&mut self, first_seq: Option<u64>) {
        let Some(staged) = self.staged.take() else {
            return;
        };
        // EXP-783: everything the client already holds BELOW the replay's
        // oldest sequence is a prefix the replay does not restate — pages a
        // reader scrolled back to load, which a full swap used to throw away.
        // It is kept only when the WHOLE prefix is numbered: an unnumbered row
        // cannot be proved to be older than the replay, so one of them makes
        // this today's full swap.
        let retained: Vec<FeedItem> = match first_seq {
            Some(first) => {
                let split = self
                    .items
                    .iter()
                    .position(|item| item.seq.is_none_or(|seq| seq >= first))
                    .unwrap_or(self.items.len());
                self.items.drain(..split).collect()
            }
            None => Vec::new(),
        };
        // Locks still waiting for their `answer_ack` when the replay started:
        // a tap made DURING the staging window must not be undone by the swap
        // (the replay predates it and brings the card back unanswered).
        let carried: Vec<(String, AnswerState)> = self
            .answers
            .iter()
            .filter(|(_, state)| state.is_locked())
            .map(|(key, state)| (key.clone(), state.clone()))
            .collect();
        // The oldest visible item's id: replaying the same history from here
        // hands the unchanged prefix the ids it already had, so the UI keeps
        // every row's identity (and the reader's anchor) across the swap.
        let anchor_id = self.items.first().map(|item| item.id);

        self.items.clear();
        self.bytes = 0;
        let retained_next_id = retained.last().map(|item| item.id + 1);
        self.latest_diff = None;
        self.compacting = None;
        // EXP-746: the replay reinstates both slots inside the SAME staged
        // burst (the relay replays its latest-wins entries after the log), so
        // clearing them here never blanks the chips for a visible moment.
        self.config = None;
        self.usage = None;
        // EXP-1051: the breakdown rides the same burst as `usage`.
        self.context_layout.clear();
        self.rate_limit = None;
        // EXP-861: the replay carries the queue slot too, in the same burst.
        self.queue.clear();
        // EXP-927: and the strip's two slots — a replay with no `task_list`
        // or `background_tasks` in it means the run has none (web and iOS
        // blank both on the swap too).
        self.background_tasks.clear();
        self.task_list.clear();
        // EXP-848: a swap with no `turn` in its replay means nobody has said
        // the agent is working, which is exactly `Ended`.
        self.turn_state = crate::frames::TurnState::default();
        // EXP-1245: the replay re-logs the turns it carries; the retained
        // prefix's edges (older than the replay's first) are kept below.
        let prior_log = std::mem::take(&mut self.turn_log);
        self.answers.clear();
        self.echoes.clear();
        if let Some(anchor) = anchor_id {
            self.next_id = anchor;
        }
        // The retained prefix keeps its rows AND its ids; the replay continues
        // numbering above them, so no row identity is reused.
        if !retained.is_empty() {
            self.items = retained;
            self.bytes = self.items.iter().map(|item| item_bytes(&item.kind)).sum();
            if let Some(next) = retained_next_id {
                self.next_id = next;
            }
        }

        for (seq, event) in staged.events {
            self.seq = seq;
            self.handle_activity(event);
            self.seq = None;
        }
        if retained_next_id.is_some() {
            let replay = std::mem::take(&mut self.turn_log);
            self.turn_log = retained_turn_edges(prior_log, replay, &staged.local_echoes);
        }
        for (text, at) in staged.local_echoes {
            if self.tail_carries_echo(&text) {
                continue;
            }
            // Not in the replay: re-show it, and re-arm the dedupe so its
            // transcript-derived twin doesn't render a second copy — which
            // is why it is logged HERE (the twin never will be).
            self.push_echo(&text);
            self.log_turn_edge(TurnEdge::Message { at, text: text.clone() });
            self.push_item(FeedKind::UserMessage {
                text,
                subagent_id: None,
                at: Some(at),
            });
        }
        for (key, state) in carried {
            if self.carries_question(&key) {
                self.answers.insert(key, state);
            }
        }
        self.reconcile_resolved_answers();
    }

    /// Whether the committed feed already ends with this echo — the replay is
    /// authoritative, so anything it carried back must not be duplicated.
    fn tail_carries_echo(&self, text: &str) -> bool {
        let needle = text.trim();
        self.items
            .iter()
            .rev()
            .take(ECHO_CAP)
            .any(|item| match &item.kind {
                FeedKind::UserMessage { text, .. } => text.trim() == needle,
                _ => false,
            })
    }

    fn carries_question(&self, key: &str) -> bool {
        self.items
            .iter()
            .any(|item| answer_key(item).is_some_and(|id| id == key))
    }

    // ── Projections ────────────────────────────────────────────────────────

    /// Ids of the question cards still answerable ([`active_question_ids`]).
    pub fn active_question_ids(&self) -> HashSet<FeedItemId> {
        active_question_ids(&self.items)
    }

    /// The feed grouped into render rows ([`group_feed_rows`]).
    pub fn rows(&self) -> Vec<FeedRow<'_>> {
        group_feed_rows(&self.items, &self.workflow_ids())
    }

    /// EXP-850 §3: the ids this feed holds workflow cards for — the grouping's
    /// "never fold this tool row" set (at most `JOURNAL_WORKFLOW_CAP` of them).
    pub fn workflow_ids(&self) -> Vec<&str> {
        self.workflows
            .iter()
            .map(|workflow| workflow.id.as_str())
            .collect()
    }

    /// The same grouping as [`Self::rows`], as OWNED index specs
    /// ([`group_feed_row_specs`]) — what a renderer caches between frames.
    pub fn row_specs(&self) -> Vec<FeedRowSpec> {
        group_feed_row_specs(&self.items, &self.workflow_ids())
    }

    /// EXP-783: the same specs over `items[start..]` only, with ABSOLUTE
    /// indices — the transcript window. `start = 0` is [`Self::row_specs`].
    pub fn row_specs_from(&self, start: usize) -> Vec<FeedRowSpec> {
        group_feed_row_specs_from(&self.items, start, &self.workflow_ids())
    }

    /// [`Self::row_specs_from`] into a caller-owned buffer, so a renderer that
    /// reprojects every frame reuses one allocation.
    pub fn row_specs_from_into(&self, start: usize, out: &mut Vec<FeedRowSpec>) {
        group_feed_row_specs_into(&self.items, start, &self.workflow_ids(), out);
    }

    /// The index of the first item at or after `id` — what a renderer turns
    /// its remembered window anchor back into. Feed ids only ever increase,
    /// so this is a binary search.
    pub fn position_of(&self, id: FeedItemId) -> usize {
        self.items.partition_point(|item| item.id < id)
    }

    /// Every subagent seen in the feed ([`collect_subagents`]).
    pub fn subagents(&self) -> Vec<SubagentSummary> {
        collect_subagents(&self.items)
    }
}

/// EXP-772 — append a narration fragment onto the newest row of its OWN lane
/// when both carry the same `message_id`: the ACP coalescer flushes one
/// assistant message in several events, and a row per flush shredded a
/// paragraph into bubbles. `true` = the fragment was merged and must not be
/// pushed.
///
/// EXP-846 — the merge LOOKS BACK past every row that belongs to a different
/// LANE (a row whose subagent scope differs from the fragment's): a subagent's
/// edges, its tool rows and the `tool_update`s patching them flush between two
/// fragments of one main-lane message all the time, and a merge that only
/// looked at the row immediately behind broke on them — the message arrived as
/// two bubbles. Latest-wins state (`config_state`, `usage`, `context_layout`,
/// `rate_limit`, the compaction strip) is no row at all, so it never sat in
/// the way either.
///
/// The first row in the fragment's own lane still decides: a MAIN-lane tool
/// row, a user message or a question behind a main-lane fragment breaks the
/// merge, exactly as before. Nothing merges without an id. Web
/// `mergeNarrationFragment`, mirrored ×4.
fn merge_narration_fragment(
    items: &mut [FeedItem],
    message_id: Option<&str>,
    subagent_id: Option<&str>,
    fragment: &str,
) -> bool {
    let Some(message_id) = message_id.filter(|id| !id.is_empty()) else {
        return false;
    };
    for item in items.iter_mut().rev() {
        // Another lane's row — invisible to this merge (it renders inside that
        // subagent's card, never between these two fragments).
        if item.subagent_id() != subagent_id {
            continue;
        }
        let FeedKind::Narration {
            text,
            message_id: last_id,
            ..
        } = &mut item.kind
        else {
            return false;
        };
        if last_id.as_deref() != Some(message_id) {
            return false;
        }
        text.push_str(fragment);
        return true;
    }
    false
}

fn non_blank(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

/// EXP-783: what one item weighs against [`FEED_BYTE_CAP`] — the text it
/// carries plus a flat per-item overhead standing in for the struct itself.
/// An estimate on purpose: this budget bounds memory, it does not account for
/// it, and an exact `size_of_val` walk per push would cost more than it saves.
fn item_bytes(kind: &FeedKind) -> usize {
    const OVERHEAD: usize = domain::contract::STEER_FEED_ITEM_OVERHEAD_BYTES;
    let text = match kind {
        FeedKind::Narration { text, .. } | FeedKind::UserMessage { text, .. } => text.len(),
        FeedKind::Tool {
            name,
            detail,
            diff,
            output,
            script,
            ..
        } => {
            name.len()
                + detail.as_ref().map_or(0, String::len)
                + diff.as_ref().map_or(0, String::len)
                // EXP-895: the folded command output weighs too.
                + output.as_ref().map_or(0, String::len)
                // EXP-1279: and a script's log.
                + script.as_ref().map_or(0, crate::frames::ScriptLog::weight)
        }
        FeedKind::Permission { tool, detail } => {
            tool.len() + detail.as_ref().map_or(0, String::len)
        }
        FeedKind::Subagent {
            subagent_id,
            agent_type,
            detail,
            ..
        } => subagent_id.len() + agent_type.len() + detail.as_ref().map_or(0, String::len),
        FeedKind::Question(card) => {
            card.text.len()
                + card.answer.as_ref().map_or(0, String::len)
                + card.header.as_ref().map_or(0, String::len)
                + card
                    .options
                    .iter()
                    .map(|option| option.key.len() + option.label.len())
                    .sum::<usize>()
        }
        FeedKind::Compaction => 0,
        FeedKind::Thought { thought_id, .. } => thought_id.len(),
        FeedKind::ApiError {
            message,
            error_type,
            ..
        } => message.len() + error_type.as_ref().map_or(0, String::len),
    };
    OVERHEAD + text
}

// ---------------------------------------------------------------------------
// Pure projections (ports of agent-feed.ts)
// ---------------------------------------------------------------------------

/// Ids of the `question` items still answerable.
///
/// Every card carries a wire `question_id` (EXP-730: publishers stamp one on
/// every card), and those are IDENTITY-scoped — they stay answerable until an
/// explicit `question_resolved` retires them, no matter what flushes in behind
/// them.
pub fn active_question_ids(items: &[FeedItem]) -> HashSet<FeedItemId> {
    items
        .iter()
        .filter(|item| item.question().is_some_and(|card| !card.resolved))
        .map(|item| item.id)
        .collect()
}

/// A render row over the flat feed: one item, a run of ≥2 CONSECUTIVE plain
/// tool items collapsed into a "N tool calls" row (EXP-97), one ask's question
/// cards collapsed into a stepper, or a subagent's events plus the tool calls
/// it made. A group's `id` is its FIRST item's id, so the row key (and its
/// expanded state) stays stable while the group keeps growing.
#[derive(Clone, Debug, PartialEq)]
pub enum FeedRow<'a> {
    Single(&'a FeedItem),
    ToolRun {
        id: FeedItemId,
        items: Vec<&'a FeedItem>,
    },
    Ask {
        id: FeedItemId,
        ask_id: String,
        items: Vec<&'a FeedItem>,
    },
    Subagent {
        id: FeedItemId,
        subagent_id: String,
        items: Vec<&'a FeedItem>,
    },
    /// EXP-916 — a maximal run of consecutive same-lane EDIT calls, rendered
    /// as the ONE edited-files card (`domain::edit_card`). Never pending: the
    /// rule reads only kind/tool-kind/workflow/lane, so the card exists from
    /// the first call and a later `tool_update` can never re-split it.
    Edits {
        id: FeedItemId,
        items: Vec<&'a FeedItem>,
    },
    /// EXP-948 — a maximal run of ≥2 consecutive same-lane calls to the SAME
    /// Exponential MCP tool, rendered as its own captioned, foldable row
    /// ([`crate::exp_tool_group`]). Our tools never disappear into a generic
    /// "N other tools" fold.
    ExpRun {
        id: FeedItemId,
        items: Vec<&'a FeedItem>,
    },
}

impl FeedRow<'_> {
    /// The row's stable key.
    pub fn id(&self) -> FeedItemId {
        match self {
            FeedRow::Single(item) => item.id,
            FeedRow::ToolRun { id, .. }
            | FeedRow::Ask { id, .. }
            | FeedRow::Edits { id, .. }
            | FeedRow::ExpRun { id, .. }
            | FeedRow::Subagent { id, .. } => *id,
        }
    }

    /// The row's rhythm class ([`RowClass`]).
    pub fn class(&self) -> RowClass {
        match self {
            FeedRow::Single(item) => item.class(),
            // A collapsed run of calls, an edited-files card and a subagent's
            // group are machine work, exactly like the single tool row they
            // collapse.
            FeedRow::ToolRun { .. }
            | FeedRow::Edits { .. }
            | FeedRow::ExpRun { .. }
            | FeedRow::Subagent { .. } => RowClass::Tool,
            // A stepper card is a question the reader answers — prose.
            FeedRow::Ask { .. } => RowClass::Prose,
        }
    }
}

// ---------------------------------------------------------------------------
// EXP-787 — the transcript's gap ladder
// ---------------------------------------------------------------------------

/// What a transcript row is, for the purpose of the space ABOVE it.
///
/// Three classes only: a sent user TURN (the loudest seam in a run), the
/// agent's PROSE (narration, a question card, the compaction divider), and the
/// machine's TOOL chatter (tool rows and runs, subagent groups, permission
/// rows, the trailing "Working…" line). Mirrored ×4 — web
/// `lib/agent-feed.ts`, ExpCore `AgentFeed`, Android `domain/AgentFeed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowClass {
    Turn,
    Prose,
    Tool,
}

/// The space above a row, as a design-token NAME rather than a number: this
/// crate is gpui- and theme-free (the headless CLI links it), so the px live
/// in `theme::tokens::transcript` and the renderer maps a [`Gap`] onto them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// `gapTurn` — either side of a sent message.
    Turn,
    /// `gapBlock` — between two prose rows.
    Block,
    /// `gapTool` — where prose meets tool chatter.
    Tool,
    /// `gapDefault` — between two tool rows.
    Default,
}

/// EXP-787 — the ONE gap derivation, in ladder order:
///
/// 1. either side is a [`RowClass::Turn`] ⇒ [`Gap::Turn`];
/// 2. both are [`RowClass::Tool`] ⇒ [`Gap::Default`];
/// 3. exactly one is [`RowClass::Tool`] ⇒ [`Gap::Tool`];
/// 4. both prose ⇒ [`Gap::Block`].
///
/// The FIRST row of a transcript has no space above it at all — that is the
/// renderer's rule (there is no `prev` to pass), never a fifth [`Gap`].
pub fn transcript_gap(prev: RowClass, cur: RowClass) -> Gap {
    match (prev, cur) {
        (RowClass::Turn, _) | (_, RowClass::Turn) => Gap::Turn,
        (RowClass::Tool, RowClass::Tool) => Gap::Default,
        (RowClass::Tool, _) | (_, RowClass::Tool) => Gap::Tool,
        _ => Gap::Block,
    }
}

impl FeedKind {
    /// The rhythm class of a row rendering exactly this item.
    pub fn class(&self) -> RowClass {
        match self {
            FeedKind::UserMessage { .. } => RowClass::Turn,
            FeedKind::Narration { .. }
            | FeedKind::Question(_)
            | FeedKind::Compaction
            | FeedKind::ApiError { .. } => RowClass::Prose,
            FeedKind::Tool { .. }
            | FeedKind::Thought { .. }
            | FeedKind::Subagent { .. }
            | FeedKind::Permission { .. } => RowClass::Tool,
        }
    }
}

impl FeedItem {
    /// [`FeedKind::class`] — a single item classifies exactly as the row that
    /// renders it alone. #EXP-1864: a notice is THE inline marker, prose like
    /// the compaction divider.
    pub fn class(&self) -> RowClass {
        if self.is_notice() {
            return RowClass::Prose;
        }
        self.kind.class()
    }
}

/// EXP-895 — the ONE tool row that is still RUNNING, or `None`.
///
/// That row is the LAST feed item and only while it is an UNSETTLED tool call
/// — the moment its [`ActivityEvent::ToolUpdate`] settles, or the agent says
/// anything after it, the transcript has moved on. EXP-1206: the running row
/// is its headline ALONE (no output streams under it, so the transcript never
/// jumps); a settled row folds its output until the reader opens it.
///
/// A pure projection over the flat feed, mirrored ×4 (web `liveToolRowId`,
/// ExpCore `AgentFeed.liveToolRowId`, Android `liveToolRowId`). Callers that
/// know the run ENDED pass nothing through it — a feed whose last row never
/// settled (the publisher died mid-call) is history, not a live tail.
pub fn live_tool_row_id(items: &[FeedItem]) -> Option<FeedItemId> {
    let last = items.last()?;
    match &last.kind {
        FeedKind::Tool { settled: false, .. } => Some(last.id),
        _ => None,
    }
}

/// Group the flat feed into render rows — a PURE projection: the feed (and
/// [`active_question_ids`] over it) is never restructured, so answerability is
/// unaffected. Grouped items are pulled out of their in-place position into
/// the row their group opened (web `groupFeedRows`).
pub fn group_feed_rows<'a>(items: &'a [FeedItem], workflow_ids: &[&str]) -> Vec<FeedRow<'a>> {
    group_feed_row_specs(items, workflow_ids)
        .iter()
        .map(|spec| spec.resolve(items))
        .collect()
}

/// EXP-776: a [`FeedRow`] as OWNED item INDICES into the feed instead of
/// borrows of it — the shape a renderer can keep across frames (a virtualised
/// transcript resolves only the rows it paints). Same variants, same `id`
/// rule; [`Self::resolve`] turns one back into the borrowed row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedRowSpec {
    Single {
        id: FeedItemId,
        item: usize,
    },
    ToolRun {
        id: FeedItemId,
        items: Vec<usize>,
    },
    Ask {
        id: FeedItemId,
        ask_id: String,
        items: Vec<usize>,
    },
    Subagent {
        id: FeedItemId,
        subagent_id: String,
        items: Vec<usize>,
    },
    /// EXP-916 — [`FeedRow::Edits`] as indices.
    Edits {
        id: FeedItemId,
        items: Vec<usize>,
    },
    /// EXP-948 — [`FeedRow::ExpRun`] as indices.
    ExpRun {
        id: FeedItemId,
        items: Vec<usize>,
    },
}

impl FeedRowSpec {
    /// The row's stable key — its first item's id, like [`FeedRow::id`].
    pub fn id(&self) -> FeedItemId {
        match self {
            FeedRowSpec::Single { id, .. }
            | FeedRowSpec::ToolRun { id, .. }
            | FeedRowSpec::Ask { id, .. }
            | FeedRowSpec::Edits { id, .. }
            | FeedRowSpec::ExpRun { id, .. }
            | FeedRowSpec::Subagent { id, .. } => *id,
        }
    }

    /// EXP-787 — the row's rhythm class ([`FeedRow::class`]), WITHOUT
    /// resolving the row: a renderer classifies every row in its window every
    /// frame to pick the gaps, and that must not allocate. `items` is the
    /// same slice the spec was grouped from; an index the feed no longer
    /// holds reads as prose (the neutral rung).
    pub fn class(&self, items: &[FeedItem]) -> RowClass {
        match self {
            FeedRowSpec::Single { item, .. } => {
                items.get(*item).map_or(RowClass::Prose, FeedItem::class)
            }
            FeedRowSpec::ToolRun { .. }
            | FeedRowSpec::Edits { .. }
            | FeedRowSpec::ExpRun { .. }
            | FeedRowSpec::Subagent { .. } => RowClass::Tool,
            FeedRowSpec::Ask { .. } => RowClass::Prose,
        }
    }

    /// The indices of the items this row renders, in feed order.
    pub fn item_indices(&self) -> &[usize] {
        match self {
            FeedRowSpec::Single { item, .. } => std::slice::from_ref(item),
            FeedRowSpec::ToolRun { items, .. }
            | FeedRowSpec::Ask { items, .. }
            | FeedRowSpec::Edits { items, .. }
            | FeedRowSpec::ExpRun { items, .. }
            | FeedRowSpec::Subagent { items, .. } => items,
        }
    }

    /// The borrowed row over `items` — the SAME slice the spec was grouped
    /// from; a spec is only as current as the feed it came off.
    pub fn resolve<'a>(&self, items: &'a [FeedItem]) -> FeedRow<'a> {
        let pick = |indices: &[usize]| indices.iter().map(|&ix| &items[ix]).collect();
        match self {
            FeedRowSpec::Single { item, .. } => FeedRow::Single(&items[*item]),
            FeedRowSpec::ToolRun { id, items: ixs } => FeedRow::ToolRun {
                id: *id,
                items: pick(ixs),
            },
            FeedRowSpec::Edits { id, items: ixs } => FeedRow::Edits {
                id: *id,
                items: pick(ixs),
            },
            FeedRowSpec::ExpRun { id, items: ixs } => FeedRow::ExpRun {
                id: *id,
                items: pick(ixs),
            },
            FeedRowSpec::Ask {
                id,
                ask_id,
                items: ixs,
            } => FeedRow::Ask {
                id: *id,
                ask_id: ask_id.clone(),
                items: pick(ixs),
            },
            FeedRowSpec::Subagent {
                id,
                subagent_id,
                items: ixs,
            } => FeedRow::Subagent {
                id: *id,
                subagent_id: subagent_id.clone(),
                items: pick(ixs),
            },
        }
    }
}

/// The grouping behind [`group_feed_rows`], as index specs.
pub fn group_feed_row_specs(items: &[FeedItem], workflow_ids: &[&str]) -> Vec<FeedRowSpec> {
    group_feed_row_specs_from(items, 0, workflow_ids)
}

/// EXP-783 — the same grouping restricted to `items[start..]`, emitting
/// ABSOLUTE indices so [`FeedRowSpec::resolve`] still takes the WHOLE feed and
/// every row-rendering path is untouched.
///
/// A window that cuts through a tool run, an ask or a subagent's calls opens a
/// FRESH group at the boundary: the grouping state starts empty at `start`, so
/// the first in-window row of a cut group is keyed by the first in-window item
/// rather than by an item the reader cannot see. Extending the window upward
/// therefore re-keys that boundary row, which the list sync renders as a
/// replacement of one row alongside the front splice.
pub fn group_feed_row_specs_from(
    items: &[FeedItem],
    start: usize,
    workflow_ids: &[&str],
) -> Vec<FeedRowSpec> {
    let mut rows = Vec::new();
    group_feed_row_specs_into(items, start, workflow_ids, &mut rows);
    rows
}

/// [`group_feed_row_specs_from`] into a caller-owned buffer (cleared first).
pub fn group_feed_row_specs_into(
    items: &[FeedItem],
    start: usize,
    workflow_ids: &[&str],
    rows: &mut Vec<FeedRowSpec>,
) {
    rows.clear();
    // Row index of the open group, keyed by ask / subagent id.
    let mut ask_rows: HashMap<String, usize> = HashMap::new();
    let mut subagent_rows: HashMap<String, usize> = HashMap::new();
    let mut i = start.min(items.len());
    while i < items.len() {
        let item = &items[i];
        if let Some(ask_id) = item.question().and_then(|card| card.ask_id.clone()) {
            match ask_rows.get(&ask_id) {
                Some(&row) => {
                    if let FeedRowSpec::Ask { items, .. } = &mut rows[row] {
                        items.push(i);
                    }
                }
                None => {
                    ask_rows.insert(ask_id.clone(), rows.len());
                    rows.push(FeedRowSpec::Ask {
                        id: item.id,
                        ask_id,
                        items: vec![i],
                    });
                }
            }
            i += 1;
            continue;
        }
        if let Some(subagent_id) = item.subagent_id().map(str::to_string) {
            match subagent_rows.get(&subagent_id) {
                Some(&row) => {
                    if let FeedRowSpec::Subagent { items, .. } = &mut rows[row] {
                        items.push(i);
                    }
                }
                None => {
                    subagent_rows.insert(subagent_id.clone(), rows.len());
                    rows.push(FeedRowSpec::Subagent {
                        id: item.id,
                        subagent_id,
                        items: vec![i],
                    });
                }
            }
            i += 1;
            continue;
        }
        // EXP-850 §3: the `Workflow` call renders as its own CARD, so it is
        // never folded into a collapsed "N tool calls" run — neither as the
        // run's opener nor as a member of one (web `groupFeedRows`). EXP-1279:
        // so does a code-mode call (its Script card). #EXP-1864: and a notice
        // (THE inline marker on its own line).
        if !item.is_tool() || item.is_workflow_call(workflow_ids) || item.is_script_call() || item.is_notice() {
            rows.push(FeedRowSpec::Single {
                id: item.id,
                item: i,
            });
            i += 1;
            continue;
        }
        // EXP-916: a run of consecutive EDIT calls is the edited-files card,
        // never a "N tool calls" run — and an edit call ENDS the tool run it
        // would otherwise have joined (`domain::edit_card`, ×4).
        if item.is_edit_call(workflow_ids) {
            let end = domain::edit_card::edit_run_end(i, items.len(), |ix| {
                items[ix].is_edit_call(workflow_ids) && items[ix].subagent_id().is_none()
            });
            let run: Vec<usize> = (i..=end).collect();
            if edit_run_has_rows(items, &run) {
                rows.push(FeedRowSpec::Edits {
                    id: item.id,
                    items: run,
                });
            }
            i = end + 1;
            continue;
        }
        // EXP-948: one of OURS opens a group of its own — a lone call is the
        // single visible row it always was, ≥2 consecutive calls to the SAME
        // contract row are ONE captioned run (`exp_tool_group`, ×4).
        if let Some(row) = item.exp_tool_row(workflow_ids) {
            let end = crate::exp_tool_group::exp_tool_run_end(i, items.len(), item.tool_name(), |ix| {
                items[ix].subagent_id().is_none()
                    && items[ix].exp_tool_row(workflow_ids) == Some(row)
            });
            if end == i {
                rows.push(FeedRowSpec::Single {
                    id: item.id,
                    item: i,
                });
            } else {
                rows.push(FeedRowSpec::ExpRun {
                    id: item.id,
                    items: (i..=end).collect(),
                });
            }
            i = end + 1;
            continue;
        }
        let mut end = i;
        while end + 1 < items.len()
            && items[end + 1].is_tool()
            && items[end + 1].subagent_id().is_none()
            && !items[end + 1].is_workflow_call(workflow_ids)
            && !items[end + 1].is_edit_call(workflow_ids)
            // EXP-948: one of our own calls BREAKS the run and never joins it.
            && !items[end + 1].is_exp_tool_call(workflow_ids)
            // EXP-1279: so does a code-mode call.
            && !items[end + 1].is_script_call()
            // #EXP-1864: and a notice.
            && !items[end + 1].is_notice()
        {
            end += 1;
        }
        if end == i {
            rows.push(FeedRowSpec::Single {
                id: item.id,
                item: i,
            });
        } else {
            rows.push(FeedRowSpec::ToolRun {
                id: item.id,
                items: (i..=end).collect(),
            });
        }
        i = end + 1;
    }
}

/// EXP-789 — the FOCUSED-subagent projection: only the rows scoped to
/// `subagent_id` (its tool calls and, since EXP-773, the prose and user turns
/// the mapper stamped with it), as ABSOLUTE indices into `items` like
/// [`group_feed_row_specs_into`]. The lifecycle markers stay out — the strip's
/// tab and the conversation header already say what they say. Consecutive
/// tool calls still collapse into a [`FeedRowSpec::ToolRun`]; nothing else
/// groups (there is no ask and no nested subagent inside one). Web
/// `AgentConversation`'s `agentItems` filter, as a row projection.
pub fn group_subagent_row_specs_into(
    items: &[FeedItem],
    start: usize,
    subagent_id: &str,
    workflow_ids: &[&str],
    rows: &mut Vec<FeedRowSpec>,
) {
    rows.clear();
    let scoped = |item: &FeedItem| {
        item.subagent_id() == Some(subagent_id)
            && matches!(
                item.kind,
                FeedKind::Tool { .. }
                    | FeedKind::Narration { .. }
                    // EXP-1324: the lane's own Reasoning lines.
                    | FeedKind::Thought { .. }
                    | FeedKind::UserMessage { .. }
                    | FeedKind::ApiError { .. }
            )
    };
    let mut i = start.min(items.len());
    while i < items.len() {
        let item = &items[i];
        if !scoped(item) {
            i += 1;
            continue;
        }
        // EXP-850 §3: a workflow call is its OWN card here too — it never
        // joins the lane's tool run and never a card, exactly as in the main
        // projection (web/iOS/Android say the same). EXP-1279: a code-mode
        // call is its own Script card here too. #EXP-1864: a notice its marker.
        if !item.is_tool() || item.is_workflow_call(workflow_ids) || item.is_script_call() || item.is_notice() {
            rows.push(FeedRowSpec::Single {
                id: item.id,
                item: i,
            });
            i += 1;
            continue;
        }
        // EXP-916: inside the lane the edited-files rule is the SAME — the
        // lane's own consecutive edit calls are ONE card, and an edit call
        // ends the tool run beside it. Rows of another lane are invisible
        // here (the projection filters to this one), so they never split a
        // run, exactly like the fixture's `lane` cases. The `workflow_ids`
        // ride along (EXP-850 §3, web/iOS/Android thread them here too): a
        // workflow call is its own CARD, never a member of an edits row.
        let edits = item.is_edit_call(workflow_ids);
        // EXP-948: inside the lane our own calls follow the SAME rule — a run
        // of the same contract row is one captioned group, and a call of ours
        // never joins the generic run beside it (nor a generic call one of
        // ours), because the rows differ.
        let exp_row = item.exp_tool_row(workflow_ids);
        let mut run = vec![i];
        let mut j = i + 1;
        while j < items.len() {
            let next = &items[j];
            if scoped(next) {
                if !next.is_tool()
                    || next.is_workflow_call(workflow_ids)
                    || next.is_script_call()
                    || next.is_notice()
                    || next.is_edit_call(workflow_ids) != edits
                    || next.exp_tool_row(workflow_ids) != exp_row
                {
                    break;
                }
                run.push(j);
            }
            j += 1;
        }
        let after = run.last().copied().unwrap_or(i) + 1;
        if edits {
            if edit_run_has_rows(items, &run) {
                rows.push(FeedRowSpec::Edits {
                    id: item.id,
                    items: run,
                });
            }
        } else if exp_row.is_some() && run.len() > 1 {
            rows.push(FeedRowSpec::ExpRun {
                id: item.id,
                items: run,
            });
        } else if run.len() == 1 {
            rows.push(FeedRowSpec::Single {
                id: item.id,
                item: i,
            });
        } else {
            rows.push(FeedRowSpec::ToolRun {
                id: item.id,
                items: run,
            });
        }
        i = after;
    }
}

/// EXP-938: whether an edit run's card lists any file. `edit_card` drops a
/// member with neither a patch nor a `detail`; when it drops EVERY member the
/// run emits no row at all, never a "0 files edited" card (×4).
fn edit_run_has_rows(items: &[FeedItem], run: &[usize]) -> bool {
    let members: Vec<_> = run.iter().map(|&ix| items[ix].edit_card_member()).collect();
    // The grouping runs at the top of EVERY frame over the whole window, and
    // `edit_card` parses every member's patch. A member with NO patch and a
    // subject always yields a stub row (the card's pathless arm), so that
    // alone settles the question without a parse. A patch alone proves
    // nothing — a pathless one can parse to zero files — so the rest still
    // takes the full check.
    if members.iter().any(|member| {
        member.diff.is_none_or(str::is_empty)
            && member.detail.is_some_and(|detail| !detail.trim().is_empty())
    }) {
        return true;
    }
    !domain::edit_card::edit_card(&members, None).rows.is_empty()
}

/// `subagent.agent_type` when the desktop's hook payload carried none — old
/// builds also stamp it onto the COMPLETED edge, so it is a sentinel the label
/// selection must skip past, never a type to prefer (EXP-350).
pub const SUBAGENT_FALLBACK_TYPE: &str = "agent";

/// One subagent's summary for tab navigation (EXP-356).
#[derive(Clone, Debug, PartialEq)]
pub struct SubagentSummary {
    pub subagent_id: String,
    pub agent_type: String,
    pub done: bool,
    pub detail: Option<String>,
    pub tool_count: usize,
    /// EXP-847: what the spawning call said this subagent is FOR. The chip
    /// shows it and keeps [`Self::agent_type`] as a secondary caption; `None`
    /// for a publisher that named only a type.
    pub title: Option<String>,
    /// EXP-849 — what the subagent DID, as the contract `toolGroupSummary`
    /// over its OWN tool rows ("read 3 files · 1 failed").
    ///
    /// It rides the PROJECTION so the focused-subagent strip says the same
    /// thing the inline group row does: the strip used to caption the bare
    /// count ("done · 14 tool calls") because it had no access to the rows.
    /// `None` when this feed holds no tool row for the subagent (an evicted
    /// replay, EXP-748) — the caption falls back to the publisher's count.
    pub tool_summary: Option<String>,
    /// EXP-856: a `duplicate` edge landed for this id — a second copy started
    /// while the first was still running. Rendered as an amber warning row
    /// that SURVIVES the card collapsing.
    pub duplicate: bool,
    /// EXP-850 §4: the workflow this agent belongs to — its edges nest under
    /// the workflow card. EXP-1225: it is a tab like any other subagent.
    pub workflow_id: Option<String>,
}

/// Every subagent seen in the feed, in first-appearance order, each summarized
/// like its group row (web `collectSubagents`).
pub fn collect_subagents(items: &[FeedItem]) -> Vec<SubagentSummary> {
    let mut order: Vec<String> = Vec::new();
    let mut by_id: HashMap<String, Vec<&FeedItem>> = HashMap::new();
    for item in items {
        let Some(subagent_id) = item.subagent_id() else {
            continue;
        };
        let bucket = by_id.entry(subagent_id.to_string()).or_insert_with(|| {
            order.push(subagent_id.to_string());
            Vec::new()
        });
        bucket.push(item);
    }
    order
        .into_iter()
        .map(|subagent_id| {
            let rows = by_id.get(&subagent_id).map(Vec::as_slice).unwrap_or(&[]);
            let summary = summarize_subagent_row(rows);
            SubagentSummary {
                subagent_id,
                agent_type: summary.agent_type,
                done: summary.done,
                detail: summary.detail,
                tool_count: summary.tool_count,
                title: summary.title,
                tool_summary: subagent_tool_summary(rows),
                duplicate: summary.duplicate,
                workflow_id: summary.workflow_id,
            }
        })
        .collect()
}

/// EXP-849 — the contract `toolGroupSummary` over ONE subagent's tool rows,
/// `None` when it has none. The ONE derivation behind both the inline group
/// row's caption and the focused-subagent strip's.
pub fn subagent_tool_summary(items: &[&FeedItem]) -> Option<String> {
    let calls: Vec<crate::ToolCallSummary<'_>> = items
        .iter()
        .filter_map(|item| match &item.kind {
            FeedKind::Tool {
                detail,
                tool_kind,
                failed,
                ..
            } => Some(crate::ToolCallSummary {
                kind: tool_kind.map_or("other", crate::ToolKind::as_str),
                detail: detail.as_deref(),
                failed: *failed,
            }),
            _ => None,
        })
        .collect();
    (!calls.is_empty()).then(|| crate::tool_group_summary(&calls))
}

/// EXP-789 — the tabs the subagent strip actually shows (web
/// `visibleSubagentTabs`, EXP-387): the still-RUNNING subagents, plus the
/// focused one even once it is done — a completion never yanks the reader out
/// of a conversation they are reading; the tab goes when they click away.
/// Completed runs stay readable through their inline group row in Main.
/// EXP-1225: a workflow's agents are tabs by the same rule — their lanes are
/// the engine's synthesized rows; the workflow card only summarises them.
pub fn visible_subagent_tabs(
    agents: &[SubagentSummary],
    selected: Option<&str>,
) -> Vec<SubagentSummary> {
    agents
        .iter()
        .filter(|agent| !agent.done || Some(agent.subagent_id.as_str()) == selected)
        .cloned()
        .collect()
}

/// What a subagent group row displays (EXP-350) — one place for the label /
/// status / detail selection so all clients mirror it:
/// - `agent_type`: the first marker's REAL type — a later marker carrying the
///   fallback (an old desktop's completed edge) can never degrade the label;
/// - `done`: any marker completed;
/// - `detail`: the LATEST non-empty detail (the completed edge restates the
///   freshest);
/// - `tool_count`: the tool calls attributed to the subagent — the VISIBLE
///   rows, or the highest count a marker reported when that is larger
///   (EXP-748: the journal drops a subagent's oldest calls first, so a replay
///   carries the number even once the rows are gone);
/// - `title` (EXP-847): the FIRST non-empty one any marker carried — the
///   started edge names the job, and a completed edge that dropped it must not
///   blank the chip.
#[derive(Clone, Debug, PartialEq)]
pub struct SubagentRowSummary {
    pub agent_type: String,
    pub done: bool,
    pub detail: Option<String>,
    pub tool_count: usize,
    pub title: Option<String>,
    /// EXP-856: a `duplicate` edge landed under this id.
    pub duplicate: bool,
    /// EXP-850 §4: the workflow card this agent belongs to, when any edge
    /// named one.
    pub workflow_id: Option<String>,
}

pub fn summarize_subagent_row(items: &[&FeedItem]) -> SubagentRowSummary {
    type Marker<'a> = (
        &'a str,
        SubagentStatus,
        Option<&'a str>,
        Option<u32>,
        Option<&'a str>,
        Option<&'a str>,
    );
    let markers: Vec<Marker<'_>> = items
        .iter()
        .filter_map(|item| match &item.kind {
            FeedKind::Subagent {
                agent_type,
                status,
                detail,
                tool_calls,
                title,
                workflow_id,
                ..
            } => Some((
                agent_type.trim(),
                *status,
                detail.as_deref(),
                *tool_calls,
                title.as_deref(),
                workflow_id.as_deref(),
            )),
            _ => None,
        })
        .collect();
    let types: Vec<&str> = markers
        .iter()
        .map(|(agent_type, ..)| *agent_type)
        .filter(|agent_type| !agent_type.is_empty())
        .collect();
    // EXP-748: the rows this feed still holds, or the publisher's own count
    // when it is higher — a replay whose subagent tool calls were evicted
    // still captions "done · 240 tool calls".
    let reported = markers
        .iter()
        .filter_map(|(_, _, _, tool_calls, _, _)| *tool_calls)
        .max()
        .unwrap_or(0) as usize;
    SubagentRowSummary {
        agent_type: types
            .iter()
            .find(|agent_type| **agent_type != SUBAGENT_FALLBACK_TYPE)
            .or(types.first())
            .map(|agent_type| agent_type.to_string())
            .unwrap_or_else(|| SUBAGENT_FALLBACK_TYPE.to_string()),
        done: markers
            .iter()
            .any(|(_, status, ..)| *status == SubagentStatus::Completed),
        // EXP-856: a duplicate WARNING never becomes the row's caption — it
        // renders as its own amber marker, and the lifecycle detail beside it
        // stays whatever the started/completed edges said.
        detail: markers
            .iter()
            .rev()
            .filter(|(_, status, ..)| *status != SubagentStatus::Duplicate)
            .find_map(|(_, _, detail, _, _, _)| detail.filter(|d| !d.trim().is_empty()))
            .map(str::to_string),
        tool_count: items
            .iter()
            .filter(|item| item.is_tool())
            .count()
            .max(reported),
        // EXP-847: the FIRST one named — the started edge carries it, and a
        // later edge without it must not blank the chip.
        title: markers
            .iter()
            .find_map(|(_, _, _, _, title, _)| title.filter(|t| !t.trim().is_empty()))
            .map(|title| title.trim().to_string()),
        duplicate: markers
            .iter()
            .any(|(_, status, ..)| *status == SubagentStatus::Duplicate),
        workflow_id: markers
            .iter()
            .find_map(|(_, _, _, _, _, workflow_id)| {
                workflow_id.filter(|id| !id.trim().is_empty())
            })
            .map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{
        ConfigValue, ContextSegment, ContextSegmentKey, ContextSegmentSource,
    };

    /// EXP-884: the generation moves on every mutation — a row, a slot, an
    /// answer lock — and never on a read, so a renderer can memoise
    /// whole-feed derivations against it.
    #[test]
    fn the_generation_moves_on_every_mutation_and_no_read() {
        let mut feed = SteerFeed::new();
        let start = feed.generation();
        let _ = (feed.items(), feed.subagents(), feed.active_question_ids(), feed.row_specs());
        assert_eq!(feed.generation(), start, "reads never move it");
        feed.apply(ActivityEvent::narration("hello"));
        let after_row = feed.generation();
        assert_ne!(after_row, start);
        feed.apply(ActivityEvent::turn(crate::frames::TurnState::Started));
        let after_slot = feed.generation();
        assert_ne!(after_slot, after_row, "a latest-wins slot counts too");
        feed.note_answer_sent("q-1", vec!["1".into()], vec!["Yes".into()]);
        assert_ne!(feed.generation(), after_slot, "an answer lock counts");
        let before_echo = feed.generation();
        feed.push_local_message("sent");
        assert_ne!(feed.generation(), before_echo);
    }

    // Ported from apps/web/src/lib/steer-session-store.test.ts (the reducer
    // half — the socket half lives in `viewer`) and the agent-feed helpers.

    fn question(id: &str, text: &str) -> ActivityEvent {
        ActivityEvent::Question {
            text: text.into(),
            options: vec![QuestionOption::new("Yes", "1"), QuestionOption::new("No", "2")],
            multi_select: None,
            plan_mode: None,
            id: id.to_string(),
            ask_id: None,
            index: None,
            total: None,
            header: None,
            at: None,
        }
    }

    fn texts(feed: &SteerFeed) -> Vec<String> {
        feed.items()
            .iter()
            .map(|item| match &item.kind {
                FeedKind::Narration { text, .. } | FeedKind::UserMessage { text, .. } => {
                    text.clone()
                }
                FeedKind::Tool { name, .. } => name.clone(),
                FeedKind::Permission { tool, .. } => tool.clone(),
                FeedKind::Subagent { subagent_id, .. } => subagent_id.clone(),
                FeedKind::Question(card) => card.text.clone(),
                FeedKind::Compaction => COMPACTED_LABEL.to_string(),
                FeedKind::ApiError { message, .. } => message.clone(),
                FeedKind::Thought { thought_id, .. } => thought_id.clone(),
            })
            .collect()
    }

    // ── Appending, trimming, blanks ────────────────────────────────────────

    /// EXP-783: a run far past the OLD 2000-event cap keeps every event —
    /// the renderer windows, the feed does not truncate.
    #[test]
    fn applies_activity_frames_and_keeps_the_whole_run() {
        let mut feed = SteerFeed::new();
        for i in 0..5_000 {
            feed.apply(ActivityEvent::narration(format!("line {i}")));
        }
        assert_eq!(feed.len(), 5_000);
        assert_eq!(texts(&feed).first().unwrap(), "line 0");
        assert_eq!(texts(&feed).last().unwrap(), "line 4999");
    }

    /// The byte budget evicts from the oldest end, keeps the newest item
    /// however large, and leaves the running count consistent.
    #[test]
    fn the_byte_budget_evicts_the_oldest_and_always_keeps_one() {
        let mut feed = SteerFeed::new();
        let chunk = "x".repeat(64 * 1024);
        // 200 × 64 KiB = 12.8 MiB, comfortably inside the 16 MiB budget.
        for i in 0..200 {
            feed.apply(ActivityEvent::narration(format!("{i}{chunk}")));
        }
        assert_eq!(feed.len(), 200, "nothing is evicted under the budget");
        assert!(feed.bytes() <= FEED_BYTE_CAP, "{} bytes", feed.bytes());

        // Past it, the oldest go and the count lands under the budget.
        for i in 200..400 {
            feed.apply(ActivityEvent::narration(format!("{i}{chunk}")));
        }
        assert!(feed.len() < 400, "the oldest were evicted");
        assert!(feed.bytes() <= FEED_BYTE_CAP, "{} bytes", feed.bytes());
        assert!(texts(&feed).last().unwrap().starts_with("399"));

        let huge = "y".repeat(FEED_BYTE_CAP + 1);
        feed.apply(ActivityEvent::narration(huge));
        assert_eq!(feed.len(), 1, "the newest item survives on its own");
        assert!(texts(&feed)[0].starts_with('y'));
    }

    /// `row_specs_from(0)` is `row_specs()` — the window is a restriction,
    /// never a different grouping.
    #[test]
    fn a_window_from_zero_is_the_whole_projection() {
        let mut feed = SteerFeed::new();
        for i in 0..50 {
            feed.apply(ActivityEvent::narration(format!("line {i}")));
            feed.apply(ActivityEvent::tool(format!("Bash {i}"), None));
            feed.apply(ActivityEvent::tool(format!("Read {i}"), None));
        }
        assert_eq!(feed.row_specs_from(0), feed.row_specs());
        assert!(feed.row_specs().len() > 1);
    }

    /// A window that cuts a tool run re-keys the boundary row onto the first
    /// item the reader can actually see.
    #[test]
    fn a_window_cut_mid_tool_run_rekeys_the_boundary_row() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("hello"));
        for i in 0..6 {
            feed.apply(ActivityEvent::tool(format!("Bash {i}"), None));
        }
        let whole = feed.row_specs();
        // narration + one tool run.
        assert_eq!(whole.len(), 2);
        let windowed = feed.row_specs_from(4);
        assert_eq!(windowed.len(), 1);
        assert_eq!(windowed[0].item_indices(), &[4, 5, 6]);
        assert_eq!(windowed[0].id(), feed.items()[4].id);
        // The absolute indices still resolve against the WHOLE feed.
        assert_eq!(windowed[0].resolve(feed.items()).id(), feed.items()[4].id);
    }

    /// EXP-783: a replay that names its span keeps the pages the reader had
    /// already scrolled back to load, instead of swapping the run away.
    #[test]
    fn a_replay_that_names_its_span_keeps_the_prefix_below_it() {
        let mut feed = SteerFeed::new();
        for seq in 0..6u64 {
            feed.apply_seq(Some(seq), ActivityEvent::narration(format!("line {seq}")));
        }
        let first_ids: Vec<FeedItemId> = feed.items().iter().map(|item| item.id).collect();

        // The relay's log only reaches back to seq 3.
        feed.apply_reset();
        for seq in 3..8u64 {
            feed.apply_seq(Some(seq), ActivityEvent::narration(format!("line {seq}")));
        }
        feed.apply_synced_from(3);

        assert_eq!(
            texts(&feed),
            vec!["line 0", "line 1", "line 2", "line 3", "line 4", "line 5", "line 6", "line 7"]
        );
        // The retained rows kept their identity, so nothing the reader had
        // open or expanded moved.
        assert_eq!(
            feed.items()[..3].iter().map(|item| item.id).collect::<Vec<_>>(),
            first_ids[..3]
        );
        // …and the ids stay strictly increasing across the seam.
        assert!(feed.items().windows(2).all(|pair| pair[0].id < pair[1].id));

        // Without a span it is still the full swap.
        feed.apply_reset();
        feed.apply_seq(Some(9), ActivityEvent::narration("only"));
        feed.apply_synced();
        assert_eq!(texts(&feed), vec!["only"]);
    }

    /// EXP-783: an older page lands in FRONT, below every id on screen, and a
    /// re-asked page cannot double the transcript.
    #[test]
    fn an_older_page_is_prepended_and_never_doubles() {
        let mut feed = SteerFeed::new();
        for seq in 5..8u64 {
            feed.apply_seq(Some(seq), ActivityEvent::narration(format!("line {seq}")));
        }
        assert_eq!(feed.oldest_seq(), Some(5));

        let page: Vec<(Option<u64>, ActivityEvent)> = (2..5u64)
            .map(|seq| (Some(seq), ActivityEvent::narration(format!("line {seq}"))))
            .collect();
        assert_eq!(feed.prepend_page(page.clone()), 3);
        assert_eq!(
            texts(&feed),
            vec!["line 2", "line 3", "line 4", "line 5", "line 6", "line 7"]
        );
        assert!(feed.items().windows(2).all(|pair| pair[0].id < pair[1].id));
        assert_eq!(feed.oldest_seq(), Some(2));

        // The same page again is entirely at-or-above the oldest seq: nothing.
        assert_eq!(feed.prepend_page(page), 0);
        assert_eq!(feed.len(), 6);

        // A page arriving mid-replay is dropped — the replay decides the prefix.
        feed.apply_reset();
        assert_eq!(
            feed.prepend_page(vec![(Some(0), ActivityEvent::narration("nope"))]),
            0
        );
    }

    /// EXP-846/848: an older page carries its own `config_state`, `usage`,
    /// `rate_limit`, `turn` and compaction edges — history, all of it. Folding
    /// it must leave the LIVE latest-wins slots exactly as the newest frames
    /// set them (the scratch feed in `prepend_page` is that guard), while its
    /// ROWS still land in front.
    #[test]
    fn an_older_page_never_touches_the_latest_wins_slots() {
        use crate::frames::{CompactionPhase, ConfigMode, TurnState};

        let mut feed = SteerFeed::new();
        // The live tail: a settled run, configured in build mode, metered.
        feed.apply_seq(
            Some(10),
            ActivityEvent::ConfigState {
                options: Vec::new(),
                current_mode: Some("bypassPermissions".to_string()),
                modes: Some(vec![
                    ConfigMode::new("plan", "Plan"),
                    ConfigMode::new("bypassPermissions", "Build"),
                ]),
                commands: None,
                at: None,
            },
        );
        feed.apply_seq(Some(11), ActivityEvent::usage(1_000, 200_000, Some(0.5)));
        feed.apply_seq(Some(12), ActivityEvent::turn(TurnState::Ended));
        feed.apply_seq(Some(13), ActivityEvent::narration("the newest line"));

        let page: Vec<(Option<u64>, ActivityEvent)> = vec![
            (
                Some(1),
                ActivityEvent::ConfigState {
                    options: Vec::new(),
                    current_mode: Some("plan".to_string()),
                    modes: Some(vec![ConfigMode::new("plan", "Plan")]),
                    commands: None,
                    at: None,
                },
            ),
            (Some(2), ActivityEvent::usage(180_000, 200_000, Some(9.0))),
            (Some(3), ActivityEvent::turn(TurnState::Started)),
            (
                Some(4),
                ActivityEvent::rate_limit("rejected", Some(1), Some("walled".to_string())),
            ),
            (Some(5), ActivityEvent::compaction(CompactionPhase::Started, None)),
            (Some(6), ActivityEvent::narration("an old line")),
        ];
        assert!(feed.prepend_page(page) > 0);

        // The rows arrived…
        assert_eq!(texts(&feed), vec!["an old line", "the newest line"]);
        // …and NOT one slot moved.
        assert_eq!(
            feed.config().and_then(|config| config.current_mode.clone()),
            Some("bypassPermissions".to_string())
        );
        assert_eq!(
            feed.usage().map(|usage| usage.context_used),
            Some(1_000)
        );
        assert_eq!(feed.turn_state(), TurnState::Ended);
        assert!(feed.rate_limit().is_none(), "history cannot wall a live run");
        assert!(feed.compacting().is_none(), "history cannot start a compaction");
    }

    #[test]
    fn blank_events_never_enter_the_feed() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("   "));
        feed.apply(ActivityEvent::user_message("\n"));
        feed.apply(ActivityEvent::Permission {
            tool: " ".into(),
            detail: None,
            at: None,
        });
        // A question with no options is not answerable, so it is not a card.
        feed.apply(ActivityEvent::Question {
            text: "Which?".into(),
            options: vec![],
            multi_select: None,
            plan_mode: None,
            id: "q1".into(),
            ask_id: None,
            index: None,
            total: None,
            header: None,
            at: None,
        });
        assert!(feed.is_empty());
        // A blank tool detail is dropped, but the call itself renders.
        feed.apply(ActivityEvent::tool("Edit", Some("  ".into())));
        assert_eq!(
            feed.items()[0].kind,
            FeedKind::Tool {
                name: "Edit".into(),
                detail: None,
                subagent_id: None,
                call_id: None,
                tool_kind: None,
                settled: false,
                failed: false,
                diff: None,
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            }
        );
    }

    /// EXP-1279: a script's log folds into its tool row on the settle and
    /// weighs in the byte budget; an update without one keeps it.
    #[test]
    fn a_script_log_folds_into_its_tool_row() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Tool {
            name: "mcp__codemode__exec".into(),
            detail: None,
            id: Some("tc-s".into()),
            tool_kind: Some(ToolKind::Script),
            subagent_id: None,
            at: None,
        });
        let before = feed.bytes;
        let log = crate::frames::ScriptLog {
            count: Some(1),
            elapsed_ms: Some(10),
            calls: vec![crate::frames::ScriptLogCall {
                tool: "exponential.exponential_issues_get".into(),
                subject: Some("EXP-1".into()),
                ok: true,
                ms: Some(9),
            }],
            source: Some("return 1".into()),
        };
        feed.apply(ActivityEvent::ToolUpdate {
            id: "tc-s".into(),
            status: Some(ToolUpdateStatus::Completed),
            diff: None,
            output: None,
            at: None,
            preview: None,
            script: Some(log.clone()),
        });
        feed.apply(ActivityEvent::tool_update("tc-s", Some(ToolUpdateStatus::Completed), None));
        match &feed.items()[0].kind {
            FeedKind::Tool { script, settled, .. } => {
                assert!(*settled);
                assert_eq!(script.as_ref(), Some(&log));
            }
            other => panic!("{other:?}"),
        }
        assert!(feed.bytes > before, "the log weighs in the budget");
    }

    // ── EXP-785/786: tool_update folds into its tool row ─────────────────

    fn tool_with_id(id: &str, kind: ToolKind) -> ActivityEvent {
        ActivityEvent::Tool {
            name: "Edit".into(),
            detail: Some("src/a.rs".into()),
            id: Some(id.into()),
            tool_kind: Some(kind),
            subagent_id: None,
            at: None,
        }
    }

    fn tool_state(feed: &SteerFeed, at: usize) -> (bool, bool, Option<String>) {
        match &feed.items()[at].kind {
            FeedKind::Tool {
                settled,
                failed,
                diff,
                ..
            } => (*settled, *failed, diff.clone()),
            other => panic!("not a tool row: {other:?}"),
        }
    }

    /// EXP-1241: the settle's `at` rides on the row (the comment card's
    /// time until its comment syncs); a status-less update never sets it.
    #[test]
    fn a_settling_update_stamps_its_time() {
        let settled_at = |feed: &SteerFeed| match &feed.items()[0].kind {
            FeedKind::Tool { settled_at, .. } => *settled_at,
            other => panic!("not a tool row: {other:?}"),
        };
        let update = |status: Option<ToolUpdateStatus>, at: Option<i64>| ActivityEvent::ToolUpdate {
            id: "tc-1".into(),
            status,
            diff: None,
            output: None,
            at,
            preview: None,
            script: None,
        };
        let mut feed = SteerFeed::new();
        feed.apply(tool_with_id("tc-1", ToolKind::Other));
        feed.apply(update(None, Some(1_000)));
        assert_eq!(settled_at(&feed), None);
        feed.apply(update(Some(ToolUpdateStatus::Completed), Some(2_000)));
        assert_eq!(settled_at(&feed), Some(2_000));
        // A later settle without a time keeps the one it had.
        feed.apply(update(Some(ToolUpdateStatus::Completed), None));
        assert_eq!(settled_at(&feed), Some(2_000));
    }

    #[test]
    fn a_tool_update_settles_and_diffs_its_row_and_never_adds_one() {
        let mut feed = SteerFeed::new();
        feed.apply(tool_with_id("tc-1", ToolKind::Edit));
        feed.apply(ActivityEvent::narration("between"));
        feed.apply(tool_with_id("tc-2", ToolKind::Execute));
        let bytes = feed.bytes();

        feed.apply(ActivityEvent::tool_update(
            "tc-1",
            Some(ToolUpdateStatus::Completed),
            Some("--- a/src/a.rs\n+++ b/src/a.rs\n".into()),
        ));
        assert_eq!(feed.len(), 3, "an update is never a row");
        assert_eq!(
            tool_state(&feed, 0),
            (true, false, Some("--- a/src/a.rs\n+++ b/src/a.rs\n".to_string()))
        );
        assert_eq!(tool_state(&feed, 2), (false, false, None));
        // The diff weighs against the budget.
        assert_eq!(feed.bytes(), bytes + "--- a/src/a.rs\n+++ b/src/a.rs\n".len());
        assert!(matches!(
            &feed.items()[0].kind,
            FeedKind::Tool { call_id: Some(id), tool_kind: Some(ToolKind::Edit), .. } if id == "tc-1"
        ));

        // A failed settle wins over the completed one; the diff stays.
        feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Failed), None));
        assert!(tool_state(&feed, 0).0);
        assert!(tool_state(&feed, 0).1);
        assert!(tool_state(&feed, 0).2.is_some());
        // A status-less update carrying only a diff does not settle.
        feed.apply(ActivityEvent::tool_update("tc-2", None, Some("+x\n".into())));
        assert_eq!(tool_state(&feed, 2), (false, false, Some("+x\n".to_string())));
    }

    #[test]
    fn a_tool_update_for_an_unknown_id_is_dropped() {
        let mut feed = SteerFeed::new();
        feed.apply(tool_with_id("tc-1", ToolKind::Read));
        let bytes = feed.bytes();
        feed.apply(ActivityEvent::tool_update(
            "tc-evicted",
            Some(ToolUpdateStatus::Failed),
            Some("+never\n".into()),
        ));
        assert_eq!(feed.len(), 1);
        assert_eq!(feed.bytes(), bytes);
        assert_eq!(tool_state(&feed, 0), (false, false, None));
        // An id-less legacy tool row never matches either.
        feed.apply(ActivityEvent::tool("Grep", None));
        feed.apply(ActivityEvent::tool_update("", Some(ToolUpdateStatus::Completed), None));
        assert_eq!(tool_state(&feed, 1), (false, false, None));
    }

    #[test]
    fn a_tool_update_folds_into_the_newest_row_with_that_id() {
        let mut feed = SteerFeed::new();
        feed.apply(tool_with_id("tc-1", ToolKind::Edit));
        feed.apply(tool_with_id("tc-1", ToolKind::Edit));
        feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Completed), None));
        assert_eq!(tool_state(&feed, 0), (false, false, None));
        assert_eq!(tool_state(&feed, 1), (true, false, None));
    }

    /// EXP-846: a settle's MCP preview lands ON the tool row and an empty one
    /// never replaces what a previous update carried.
    #[test]
    fn a_tool_update_preview_lands_on_the_tool_row() {
        let mut feed = SteerFeed::new();
        feed.apply(tool_with_id("tc-1", ToolKind::Other));
        let preview = crate::frames::ToolPreview {
            identifier: Some("EXP-42".into()),
            title: Some("Fix the flicker".into()),
            ..crate::frames::ToolPreview::default()
        };
        feed.apply(ActivityEvent::ToolUpdate {
            id: "tc-1".into(),
            status: Some(ToolUpdateStatus::Completed),
            script: None,
            diff: None,
            output: None,
            at: None,
            preview: Some(preview.clone()),
        });
        let row_preview = |feed: &SteerFeed| match &feed.items()[0].kind {
            FeedKind::Tool { preview, .. } => preview.clone(),
            other => panic!("expected a tool row, got {other:?}"),
        };
        assert_eq!(row_preview(&feed), Some(preview.clone()));
        // An EMPTY preview says nothing, so the row keeps the one it has.
        feed.apply(ActivityEvent::ToolUpdate {
            id: "tc-1".into(),
            status: None,
            script: None,
            diff: Some("+x\n".into()),
            output: None,
            at: None,
            preview: Some(crate::frames::ToolPreview::default()),
        });
        assert_eq!(row_preview(&feed), Some(preview));
        // …and an update for a row nobody holds is still dropped whole.
        feed.apply(ActivityEvent::ToolUpdate {
            id: "tc-9".into(),
            status: Some(ToolUpdateStatus::Completed),
            script: None,
            diff: None,
            output: None,
            at: None,
            preview: None,
        });
        assert_eq!(feed.len(), 1);
    }

    /// EXP-895: an `execute` settle's command output folds onto the tool row,
    /// weighs against the byte budget, and is never cleared by a later update
    /// that carries none.
    #[test]
    fn a_tool_update_output_lands_on_the_tool_row_and_counts_its_bytes() {
        let mut feed = SteerFeed::new();
        feed.apply(tool_with_id("tc-1", ToolKind::Execute));
        let empty = feed.bytes();
        let printed = "\\ 2 more lines truncated\n12 passed\n";
        feed.apply(ActivityEvent::ToolUpdate {
            id: "tc-1".into(),
            status: Some(ToolUpdateStatus::Completed),
            script: None,
            diff: None,
            output: Some(printed.into()),
            at: None,
            preview: None,
        });
        let row_output = |feed: &SteerFeed| match &feed.items()[0].kind {
            FeedKind::Tool { output, .. } => output.clone(),
            other => panic!("expected a tool row, got {other:?}"),
        };
        assert_eq!(row_output(&feed), Some(printed.to_string()));
        assert_eq!(feed.bytes(), empty + printed.len());
        // A later update with no output leaves the settled one alone, and a
        // BLANK one says nothing either.
        feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Failed), None));
        assert_eq!(row_output(&feed), Some(printed.to_string()));
        feed.apply(ActivityEvent::ToolUpdate {
            id: "tc-1".into(),
            status: None,
            script: None,
            diff: None,
            output: Some("   ".into()),
            at: None,
            preview: None,
        });
        assert_eq!(row_output(&feed), Some(printed.to_string()));
        assert_eq!(feed.len(), 1, "an update is never a row of its own");
    }

    /// EXP-895: the ONE expanded row — the last item, and only while it is an
    /// unsettled tool call.
    #[test]
    fn the_live_tool_row_is_the_last_unsettled_tool_call_and_nothing_else() {
        let mut feed = SteerFeed::new();
        assert_eq!(live_tool_row_id(feed.items()), None, "an empty feed runs nothing");
        feed.apply(ActivityEvent::narration("Running the tests."));
        assert_eq!(live_tool_row_id(feed.items()), None, "prose is not a tool row");

        feed.apply(tool_with_id("tc-1", ToolKind::Execute));
        let running = feed.items()[1].id;
        assert_eq!(live_tool_row_id(feed.items()), Some(running));

        // Its settle folds INTO that row — the row stays last, and stops
        // being live.
        feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Completed), None));
        assert_eq!(live_tool_row_id(feed.items()), None);

        // A second call runs; the row before it is compact again even though
        // that one never settled.
        feed.apply(tool_with_id("tc-2", ToolKind::Execute));
        let second = feed.items()[2].id;
        assert_eq!(live_tool_row_id(feed.items()), Some(second));
        // Anything the agent says after a call moves the transcript on.
        feed.apply(ActivityEvent::narration("All green."));
        assert_eq!(live_tool_row_id(feed.items()), None);
    }

    // ── EXP-848: the turn slot ─────────────────────────────────────────────

    /// EXP-1245: the owner's conversation input — main-transcript messages and
    /// the turn EDGES (a republished identical edge logs nothing), with the
    /// publisher's time.
    #[test]
    fn the_turn_log_records_messages_and_edges() {
        use crate::frames::TurnState;
        let turn = |state: TurnState, started_at: Option<i64>, at: Option<i64>| ActivityEvent::Turn {
            state,
            started_at,
            tokens: None,
            writing: None,
            at,
        };
        let mut feed = SteerFeed::new();
        feed.apply(turn(TurnState::Started, Some(1_000), Some(1_000)));
        feed.apply(turn(TurnState::Started, Some(1_000), Some(1_500)));
        feed.apply(turn(TurnState::Ended, Some(1_000), Some(2_000)));
        feed.apply(turn(TurnState::Ended, Some(1_000), Some(2_100)));
        feed.apply(ActivityEvent::UserMessage { text: "next".into(), subagent_id: None, at: Some(3_000) });
        feed.apply(ActivityEvent::UserMessage {
            text: "to the subagent".into(),
            subagent_id: Some("s1".into()),
            at: Some(3_100),
        });
        feed.apply(turn(TurnState::Started, Some(3_010), Some(3_010)));
        assert_eq!(
            feed.turn_log(),
            &[
                TurnEdge::Started { at: 1_000 },
                TurnEdge::Ended { at: 2_000 },
                TurnEdge::Message { at: 3_000, text: "next".into() },
                TurnEdge::Started { at: 3_010 },
            ]
        );
        // A local send logs once: its transcript twin is consumed.
        feed.push_local_message("go");
        feed.apply(ActivityEvent::UserMessage { text: "go".into(), subagent_id: None, at: Some(9_000) });
        assert_eq!(
            feed.turn_log().iter().filter(|edge| matches!(edge, TurnEdge::Message { .. })).count(),
            2
        );
    }

    /// EXP-1245: the turn log survives an EXP-783 swap that retains a
    /// prefix (its edges stay), a message sent mid-replay is logged exactly
    /// once by the commit, and an older page's edges join it in front.
    #[test]
    fn the_turn_log_survives_swaps_and_older_pages() {
        use crate::frames::TurnState;
        let turn = |state: TurnState, at: i64| ActivityEvent::Turn {
            state,
            started_at: (state == TurnState::Started).then_some(at),
            tokens: None,
            writing: None,
            at: Some(at),
        };
        let message = |text: &str, at: i64| ActivityEvent::UserMessage {
            text: text.into(),
            subagent_id: None,
            at: Some(at),
        };
        let mut feed = SteerFeed::new();
        feed.apply_seq(Some(10), message("first", 1_000));
        feed.apply_seq(Some(11), turn(TurnState::Started, 1_010));
        feed.apply_seq(Some(12), turn(TurnState::Ended, 1_500));
        feed.apply_seq(Some(13), ActivityEvent::narration("old tail"));

        // The relay's log reaches back to seq 13 only; a message is sent
        // while the replay stages.
        feed.apply_reset();
        feed.push_local_message("steer me");
        feed.apply_seq(Some(13), ActivityEvent::narration("old tail"));
        feed.apply_seq(Some(14), turn(TurnState::Started, 2_000));
        feed.apply_synced_from(13);
        // Its transcript twin is swallowed, so the commit's log is the one.
        feed.apply(message("steer me", 9_000));
        let log = feed.turn_log();
        assert_eq!(
            &log[..4],
            &[
                TurnEdge::Message { at: 1_000, text: "first".into() },
                TurnEdge::Started { at: 1_010 },
                TurnEdge::Ended { at: 1_500 },
                TurnEdge::Started { at: 2_000 },
            ]
        );
        assert_eq!(log.len(), 5);
        assert!(matches!(&log[4], TurnEdge::Message { text, .. } if text == "steer me"));

        // An older page: its message and edges land in FRONT of the log.
        let page = vec![
            (Some(1), message("earliest", 100)),
            (Some(2), turn(TurnState::Started, 110)),
            (Some(3), turn(TurnState::Ended, 200)),
        ];
        assert_eq!(feed.prepend_page(page), 1);
        assert_eq!(
            &feed.turn_log()[..4],
            &[
                TurnEdge::Message { at: 100, text: "earliest".into() },
                TurnEdge::Started { at: 110 },
                TurnEdge::Ended { at: 200 },
                TurnEdge::Message { at: 1_000, text: "first".into() },
            ]
        );
        assert_eq!(feed.turn_log().len(), 8);
    }

    #[test]
    fn turn_is_a_slot_that_defaults_to_ended() {
        let mut feed = SteerFeed::new();
        // Before anything says otherwise a feed is IDLE — this is what keeps
        // every client from pulsing "Working…" at a run it just connected to.
        assert_eq!(feed.turn_state(), crate::frames::TurnState::Ended);
        feed.apply(ActivityEvent::turn(crate::frames::TurnState::Started));
        assert_eq!(feed.turn_state(), crate::frames::TurnState::Started);
        assert!(feed.is_empty(), "never a row");
        feed.apply(ActivityEvent::turn(crate::frames::TurnState::Ended));
        assert_eq!(feed.turn_state(), crate::frames::TurnState::Ended);
        assert!(feed.is_empty());
    }

    // ── EXP-861: the queue slot ────────────────────────────────────────────

    #[test]
    fn queue_is_a_slot_that_replaces_whole_and_clears_on_empty() {
        let mut feed = SteerFeed::new();
        assert!(feed.queue().is_empty());
        let held = |id: &str, text: &str| crate::frames::QueuedMessage {
            id: id.to_string(),
            text: text.to_string(),
            sent: false,
        };
        feed.apply(ActivityEvent::queue(vec![held("m1", "first")]));
        assert_eq!(feed.queue().len(), 1);
        assert!(feed.is_empty(), "never a row");
        feed.apply(ActivityEvent::queue(vec![held("m1", "first"), held("m2", "second")]));
        assert_eq!(feed.queue().len(), 2);
        // The optimistic half of an unqueue drops one line locally.
        feed.remove_queued("m1");
        assert_eq!(feed.queue().len(), 1);
        assert_eq!(feed.queue()[0].id, "m2");
        feed.remove_queued("no-such-id");
        assert_eq!(feed.queue().len(), 1);
        feed.apply(ActivityEvent::queue(Vec::new()));
        assert!(feed.queue().is_empty());
        assert_eq!(QUEUE_STRIP_TITLE, "Queued");
        assert_eq!(QUEUE_REMOVE_LABEL, "Remove from queue");
    }

    // ── EXP-784: the rate-limit slot ───────────────────────────────────────

    #[test]
    fn rate_limit_is_a_slot_and_an_empty_or_ok_status_clears_it() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::rate_limit(
            "allowed_warning",
            Some(1_700_000_000_000),
            Some("  80% of the 5-hour window  ".into()),
        ));
        assert!(feed.is_empty(), "never a row");
        assert_eq!(
            feed.rate_limit(),
            Some(&SessionRateLimit {
                status: "allowed_warning".into(),
                resets_at: Some(1_700_000_000_000),
                message: Some("  80% of the 5-hour window  ".into()),
            })
        );
        feed.apply(ActivityEvent::rate_limit("rejected", None, Some("".into())));
        assert_eq!(
            feed.rate_limit(),
            Some(&SessionRateLimit { status: "rejected".into(), resets_at: None, message: None })
        );
        feed.apply(ActivityEvent::rate_limit("ok", None, None));
        assert_eq!(feed.rate_limit(), None);
        feed.apply(ActivityEvent::rate_limit("rejected", None, None));
        feed.apply(ActivityEvent::rate_limit("", None, None));
        assert_eq!(feed.rate_limit(), None);
    }

    #[test]
    fn a_replay_swap_repaints_the_rate_limit_from_the_staged_events() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::rate_limit("rejected", None, None));
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("replayed"));
        feed.apply(ActivityEvent::rate_limit("allowed_warning", None, None));
        feed.apply_synced();
        assert_eq!(feed.rate_limit().map(|r| r.status.as_str()), Some("allowed_warning"));
        // A replay that carries none leaves the slot empty, not stale.
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("again"));
        feed.apply_synced();
        assert_eq!(feed.rate_limit(), None);
    }

    // ── Diff: latest replaces, empty clears (EXP-688) ──────────────────────

    #[test]
    fn diffs_replace_the_previous_one_and_never_enter_the_feed() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::diff("--- a\n+++ b\n"));
        assert_eq!(feed.latest_diff(), Some("--- a\n+++ b\n"));
        assert!(feed.is_empty());
        feed.apply(ActivityEvent::diff("--- c\n+++ d\n"));
        assert_eq!(feed.latest_diff(), Some("--- c\n+++ d\n"));
        // EXP-688: an empty diff means the branch no longer differs.
        feed.apply(ActivityEvent::diff("   "));
        assert_eq!(feed.latest_diff(), None);
    }

    // ── Compaction (EXP-724) ───────────────────────────────────────────────

    /// EXP-1324: `started` opens ONE Reasoning row, `ended` settles that
    /// same row with its duration; a lone `ended` is a settled row.
    #[test]
    fn thought_edges_fold_into_one_reasoning_row() {
        let edge = |id: &str, state, duration_ms| ActivityEvent::Thought {
            id: id.to_string(),
            state,
            duration_ms,
            subagent_id: None,
            at: None,
        };
        let mut feed = SteerFeed::new();
        feed.apply(edge("t1", crate::frames::ThoughtState::Started, None));
        feed.apply(edge("t1", crate::frames::ThoughtState::Started, None));
        assert_eq!(feed.len(), 1);
        assert!(matches!(feed.items()[0].kind, FeedKind::Thought { running: true, .. }));
        feed.apply(edge("t1", crate::frames::ThoughtState::Ended, Some(5400)));
        assert_eq!(feed.len(), 1);
        assert!(matches!(
            feed.items()[0].kind,
            FeedKind::Thought { running: false, duration_ms: Some(5400), .. }
        ));
        feed.apply(edge("t2", crate::frames::ThoughtState::Ended, Some(10)));
        assert_eq!(feed.len(), 2);
        assert!(matches!(feed.items()[1].kind, FeedKind::Thought { running: false, .. }));
    }

    #[test]
    fn a_compaction_shows_the_strip_until_ended_then_leaves_a_marker() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::compaction(CompactionPhase::Started, Some("manual")));
        assert_eq!(
            feed.compacting(),
            Some(&Compaction {
                trigger: Some("manual".into())
            })
        );
        // The strip is state, never a row.
        assert!(feed.is_empty());
        feed.apply(ActivityEvent::compaction(CompactionPhase::Ended, None));
        assert_eq!(feed.compacting(), None);
        assert_eq!(feed.items()[0].kind, FeedKind::Compaction);
        // A bare `ended` (codex auto-compaction) still marks the timeline.
        feed.apply(ActivityEvent::compaction(CompactionPhase::Ended, None));
        assert_eq!(feed.len(), 2);
        assert_eq!(COMPACTING_LABEL, "Compacting context…");
        assert_eq!(COMPACTED_LABEL, "Context compacted");
    }

    #[test]
    fn the_caller_can_drop_a_stale_compaction_and_the_swap_does_too() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::compaction(CompactionPhase::Started, None));
        feed.clear_compaction();
        assert_eq!(feed.compacting(), None);

        feed.apply(ActivityEvent::compaction(CompactionPhase::Started, None));
        feed.apply_reset();
        // Still up while staging — the reset clears nothing on the spot.
        assert!(feed.compacting().is_some());
        feed.apply(ActivityEvent::narration("replayed"));
        feed.apply_synced();
        // The replay carried no `started`, so the swap re-derived "not
        // compacting".
        assert_eq!(feed.compacting(), None);
        assert_eq!(texts(&feed), vec!["replayed".to_string()]);
    }

    // ── Live config + usage (EXP-746) ──────────────────────────────────────

    fn config_event(model: &str, mode: Option<&str>) -> ActivityEvent {
        ActivityEvent::ConfigState {
            options: vec![ConfigOption {
                value: Some(model.to_string()),
                values: Some(vec![
                    ConfigValue::new("opus", "Opus"),
                    ConfigValue::new("sonnet", "Sonnet"),
                ]),
                ..ConfigOption::new("model", "Model")
            }],
            current_mode: mode.map(str::to_string),
            modes: Some(vec![ConfigMode::new("plan", "Plan")]),
            commands: Some(vec![ConfigCommand::new("review", "Review the diff")]),
            at: None,
        }
    }

    /// EXP-1051: a two-segment breakdown — the measured base and an estimated
    /// project segment that carries the one `detail` string.
    fn context_layout_segments(base: i64, project: i64) -> Vec<ContextSegment> {
        vec![
            ContextSegment {
                key: ContextSegmentKey::Base,
                tokens: base,
                source: ContextSegmentSource::Measured,
                detail: None,
            },
            ContextSegment {
                key: ContextSegmentKey::Project,
                tokens: project,
                source: ContextSegmentSource::Estimated,
                detail: Some("CLAUDE.md".to_string()),
            },
        ]
    }

    fn context_layout_event(base: i64, project: i64) -> ActivityEvent {
        ActivityEvent::context_layout(context_layout_segments(base, project))
    }

    #[test]
    fn config_state_is_a_slot_not_a_row() {
        let mut feed = SteerFeed::new();
        assert_eq!(feed.config(), None);
        feed.apply(config_event("opus", Some("plan")));
        let config = feed.config().expect("a config snapshot");
        assert_eq!(config.options.len(), 1);
        assert_eq!(config.options[0].value.as_deref(), Some("opus"));
        assert_eq!(config.current_mode.as_deref(), Some("plan"));
        assert_eq!(config.modes, vec![ConfigMode::new("plan", "Plan")]);
        assert_eq!(
            config.commands,
            vec![ConfigCommand::new("review", "Review the diff")]
        );
        // The chips are state; nothing lands in the transcript.
        assert!(feed.is_empty());
        // A blank current_mode is "no mode", not a mode named "".
        feed.apply(config_event("opus", Some("  ")));
        assert_eq!(feed.config().unwrap().current_mode, None);
    }

    #[test]
    fn a_newer_config_state_replaces_the_snapshot() {
        let mut feed = SteerFeed::new();
        feed.apply(config_event("opus", Some("plan")));
        // The publisher always re-emits the FULL config — an absent modes /
        // commands list is authoritative, not "keep the old ones".
        feed.apply(ActivityEvent::ConfigState {
            options: vec![ConfigOption::new("effort", "Effort")],
            current_mode: None,
            modes: None,
            commands: None,
            at: None,
        });
        let config = feed.config().unwrap();
        assert_eq!(config.options, vec![ConfigOption::new("effort", "Effort")]);
        assert_eq!(config.current_mode, None);
        assert!(config.modes.is_empty());
        assert!(config.commands.is_empty());
        assert!(feed.is_empty());
    }

    #[test]
    fn usage_is_a_slot_and_a_zero_size_clears_it() {
        let mut feed = SteerFeed::new();
        assert_eq!(feed.usage(), None);
        feed.apply(ActivityEvent::usage(124_000, 200_000, Some(1.25)));
        assert_eq!(
            feed.usage(),
            Some(SessionUsage {
                context_used: 124_000,
                context_size: 200_000,
                cost_usd: Some(1.25),
            })
        );
        assert!(feed.is_empty());
        feed.apply(ActivityEvent::usage(130_000, 200_000, None));
        assert_eq!(feed.usage().unwrap().context_used, 130_000);
        assert_eq!(feed.usage().unwrap().cost_usd, None);
        // A zero context size is the engine saying "unknown" — clear the
        // meter rather than draw 0/0.
        feed.apply(ActivityEvent::usage(0, 0, None));
        assert_eq!(feed.usage(), None);
    }

    /// EXP-1051: `context_layout` is a slot right behind `usage`, latest-wins
    /// WHOLE — the frame published after a `/clear` REPLACES the vec rather
    /// than merging into it, and it never becomes a feed row.
    #[test]
    fn context_layout_is_a_slot_and_a_later_frame_replaces_the_whole_vec() {
        let mut feed = SteerFeed::new();
        assert!(feed.context_layout().is_empty());
        feed.apply(context_layout_event(21_000, 9_800));
        assert_eq!(
            feed.context_layout(),
            context_layout_segments(21_000, 9_800).as_slice()
        );
        assert!(feed.is_empty(), "state, never a transcript row");
        // A `/clear` republishes the whole breakdown — the newest frame is
        // the whole truth, not a patch onto the old segments.
        feed.apply(ActivityEvent::context_layout(vec![ContextSegment {
            key: ContextSegmentKey::Base,
            tokens: 18_500,
            source: ContextSegmentSource::Measured,
            detail: None,
        }]));
        assert_eq!(feed.context_layout().len(), 1);
        assert_eq!(feed.context_layout()[0].tokens, 18_500);
    }

    #[test]
    fn a_replay_swap_repaints_config_and_usage_from_the_staged_events() {
        let mut feed = SteerFeed::new();
        feed.apply(config_event("opus", Some("plan")));
        feed.apply(ActivityEvent::usage(10, 200, None));
        feed.apply(context_layout_event(21_000, 9_800));

        feed.apply_reset();
        // Still up while staging — the reset clears nothing on the spot.
        assert!(feed.config().is_some());
        assert!(feed.usage().is_some());
        assert!(!feed.context_layout().is_empty());

        // The relay replays its latest-wins slots after the log, inside the
        // same staged burst.
        feed.apply(ActivityEvent::narration("replayed"));
        feed.apply(config_event("sonnet", None));
        feed.apply(ActivityEvent::usage(20, 200, Some(0.5)));
        feed.apply(context_layout_event(18_500, 4_200));
        feed.apply_synced();
        assert_eq!(
            feed.config().unwrap().options[0].value.as_deref(),
            Some("sonnet")
        );
        assert_eq!(feed.usage().unwrap().context_used, 20);
        assert_eq!(
            feed.context_layout(),
            context_layout_segments(18_500, 4_200).as_slice()
        );
        assert_eq!(texts(&feed), vec!["replayed".to_string()]);

        // A replay that carried NONE of the kinds (an old publisher, a PTY
        // run) leaves the slots empty rather than showing stale chips.
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("second"));
        feed.apply_synced();
        assert_eq!(feed.config(), None);
        assert_eq!(feed.usage(), None);
        assert!(feed.context_layout().is_empty());
    }

    // ── Echo dedupe (EXP-78) ───────────────────────────────────────────────

    #[test]
    fn a_local_message_swallows_its_transcript_twin_once() {
        let mut feed = SteerFeed::new();
        feed.push_local_message("do the thing");
        assert_eq!(texts(&feed), vec!["do the thing"]);
        // The transcript echo of the SAME text is skipped…
        feed.apply(ActivityEvent::user_message("do the thing"));
        assert_eq!(feed.len(), 1);
        // …but only once: a genuinely repeated turn still renders.
        feed.apply(ActivityEvent::user_message("do the thing"));
        assert_eq!(feed.len(), 2);
    }

    #[test]
    fn the_echo_fifo_is_capped_at_eight() {
        let mut feed = SteerFeed::new();
        for i in 0..ECHO_CAP + 2 {
            feed.note_local_echo(&format!("msg {i}"));
        }
        // The two oldest fell off the FIFO, so their twins render.
        feed.apply(ActivityEvent::user_message("msg 0"));
        feed.apply(ActivityEvent::user_message("msg 1"));
        assert_eq!(texts(&feed), vec!["msg 0", "msg 1"]);
        // A still-remembered one is deduped away.
        feed.apply(ActivityEvent::user_message("msg 5"));
        assert_eq!(feed.len(), 2);
    }

    // ── Question identity (protocol v2) ────────────────────────────────────

    #[test]
    fn a_re_emitted_question_replaces_its_card_in_place() {
        let mut feed = SteerFeed::new();
        feed.apply(question("toolu_01", "Which color?"));
        feed.apply(ActivityEvent::narration("thinking"));
        let card_id = feed.items()[0].id;

        // The desktop learned another option and re-publishes the same id.
        feed.apply(ActivityEvent::Question {
            text: "Which color?".into(),
            options: vec![
                QuestionOption::new("Yes", "1"),
                QuestionOption::new("No", "2"),
                QuestionOption {
                    free_text: true,
                    ..QuestionOption::new("Type something.", "3")
                },
            ],
            multi_select: None,
            plan_mode: None,
            id: "toolu_01".into(),
            ask_id: None,
            index: None,
            total: None,
            header: Some("Color".into()),
            at: None,
        });
        assert_eq!(feed.len(), 2, "replaced, not appended");
        assert_eq!(feed.items()[0].id, card_id, "the card keeps its identity");
        let card = feed.items()[0].question().unwrap();
        assert_eq!(card.options.len(), 3);
        assert_eq!(card.header.as_deref(), Some("Color"));
        // Position holds: the narration is still after it.
        assert_eq!(texts(&feed)[1], "thinking");
    }

    #[test]
    fn a_re_emission_never_un_resolves_a_card() {
        let mut feed = SteerFeed::new();
        feed.apply(question("toolu_01", "Which color?"));
        feed.apply(ActivityEvent::QuestionResolved {
            id: Some("toolu_01".into()),
            ask_id: None,
            answers: Some(vec!["Red".into()]),
            dismissed: None,
            at: None,
        });
        feed.apply(question("toolu_01", "Which color?"));
        let card = feed.items()[0].question().unwrap();
        assert!(card.resolved);
        assert_eq!(card.answer.as_deref(), Some("Red"));
    }

    // ── question_resolved ──────────────────────────────────────────────────

    #[test]
    fn a_by_id_resolution_folds_every_answer_into_that_card() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        feed.apply(question("q2", "And?"));
        feed.apply(ActivityEvent::QuestionResolved {
            id: Some("q1".into()),
            ask_id: None,
            answers: Some(vec!["Red".into(), "Blue".into()]),
            dismissed: None,
            at: None,
        });
        let first = feed.items()[0].question().unwrap();
        assert!(first.resolved);
        assert_eq!(first.answer.as_deref(), Some("Red, Blue"));
        assert!(!feed.items()[1].question().unwrap().resolved);
    }

    #[test]
    fn an_ask_resolution_lands_answers_positionally_and_skips_the_submit_step() {
        let mut feed = SteerFeed::new();
        for index in 1..=2u32 {
            feed.apply(ActivityEvent::Question {
                text: format!("Step {index}"),
                options: vec![QuestionOption::new("Yes", "1")],
                multi_select: None,
                plan_mode: None,
                id: format!("ask#{index}"),
                ask_id: Some("ask".into()),
                index: Some(index),
                total: Some(2),
                header: None,
                at: None,
            });
        }
        // The ask's final review/submit step: askId, no index.
        feed.apply(ActivityEvent::Question {
            text: "Submit answers?".into(),
            options: vec![QuestionOption::new("Submit", "\r")],
            multi_select: None,
            plan_mode: None,
            id: "ask#submit".into(),
            ask_id: Some("ask".into()),
            index: None,
            total: None,
            header: None,
            at: None,
        });
        feed.apply(ActivityEvent::QuestionResolved {
            id: None,
            ask_id: Some("ask".into()),
            answers: Some(vec!["Red".into(), "Blue".into()]),
            dismissed: None,
            at: None,
        });
        let answers: Vec<Option<String>> = feed
            .items()
            .iter()
            .filter_map(|item| item.question())
            .map(|card| card.answer.clone())
            .collect();
        assert_eq!(
            answers,
            vec![
                Some("Red".to_string()),
                Some("Blue".to_string()),
                None, // the submit step consumes none
            ]
        );
        assert!(feed.items().iter().all(|item| item
            .question()
            .is_none_or(|card| card.resolved)));
    }

    #[test]
    fn a_dismissal_retires_every_card_of_the_ask_with_no_answer() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Question {
            text: "Step 1".into(),
            options: vec![QuestionOption::new("Yes", "1")],
            multi_select: None,
            plan_mode: None,
            id: "ask#1".into(),
            ask_id: Some("ask".into()),
            index: Some(1),
            total: Some(1),
            header: None,
            at: None,
        });
        feed.apply(ActivityEvent::QuestionResolved {
            id: None,
            ask_id: Some("ask".into()),
            answers: None,
            dismissed: Some(true),
            at: None,
        });
        let card = feed.items()[0].question().unwrap();
        assert!(card.resolved && card.dismissed);
        assert_eq!(card.answer, None);
    }

    #[test]
    fn an_id_less_ask_less_resolution_retires_every_pending_card() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "One"));
        feed.apply(question("q2", "Two"));
        feed.apply(ActivityEvent::QuestionResolved {
            id: None,
            ask_id: None,
            answers: Some(vec!["A".into(), "B".into()]),
            dismissed: None,
            at: None,
        });
        let answers: Vec<Option<String>> = feed
            .items()
            .iter()
            .filter_map(|item| item.question())
            .map(|card| card.answer.clone())
            .collect();
        assert_eq!(answers, vec![Some("A".into()), Some("B".into())]);
    }

    /// #EXP-1864: a narration row keeps the `at` of its FIRST fragment,
    /// the bubble's `HH:mm`; later fragments merge without moving it.
    #[test]
    fn a_narration_keeps_its_first_fragments_time() {
        let mut feed = SteerFeed::new();
        let fragment = |text: &str, at: i64| ActivityEvent::Narration {
            text: text.into(),
            before_question_id: None,
            message_id: Some("m1".into()),
            subagent_id: None,
            at: Some(at),
        };
        feed.apply(fragment("Hello ", 1_000));
        feed.apply(fragment("world", 9_000));
        assert_eq!(feed.items().len(), 1);
        assert!(matches!(&feed.items()[0].kind, FeedKind::Narration { text, at: Some(1_000), .. } if text == "Hello world"));
    }

    // ── Narration splicing (EXP-483) ───────────────────────────────────────

    #[test]
    fn anchored_narration_splices_above_its_question_by_ask_or_question_id() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("before"));
        feed.apply(question("toolu_01", "Approve?"));
        feed.apply(ActivityEvent::Narration {
            text: "the prose that was withheld".into(),
            before_question_id: Some("toolu_01".into()),
            message_id: None,
            subagent_id: None,
            at: None,
        });
        assert_eq!(
            texts(&feed),
            vec!["before", "the prose that was withheld", "Approve?"]
        );
    }

    #[test]
    fn an_unmatched_anchor_appends_as_ever() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("before"));
        feed.apply(ActivityEvent::Narration {
            text: "orphan".into(),
            before_question_id: Some("evicted".into()),
            message_id: None,
            subagent_id: None,
            at: None,
        });
        assert_eq!(texts(&feed), vec!["before", "orphan"]);
    }

    // ── Answer locks ───────────────────────────────────────────────────────

    #[test]
    fn an_answer_locks_its_card_until_the_ack_or_the_timeout() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        let key = answer_key(&feed.items()[0]).unwrap();
        assert!(!feed.is_answer_locked(&key));

        feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
        assert!(feed.is_answer_locked(&key));
        assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Sending);

        feed.apply(ActivityEvent::AnswerAck {
            id: "q1".into(),
            ask_id: None,
            at: None,
        });
        assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Acked);
        assert!(feed.is_answer_locked(&key));

        // An acked card stays locked even if a stale deadline fires.
        feed.fail_answer(&key);
        assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Acked);
    }

    #[test]
    fn a_missing_ack_re_enables_the_card() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        let key = answer_key(&feed.items()[0]).unwrap();
        feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
        feed.fail_answer(&key);
        assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Error);
        assert!(!feed.is_answer_locked(&key));
    }

    #[test]
    fn a_resolution_drops_the_lock_so_a_stale_deadline_cannot_reopen_it() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        let key = answer_key(&feed.items()[0]).unwrap();
        feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
        feed.apply(ActivityEvent::QuestionResolved {
            id: Some("q1".into()),
            ask_id: None,
            answers: Some(vec!["Yes".into()]),
            dismissed: None,
            at: None,
        });
        assert!(feed.answer_state(&key).is_none());
        feed.fail_answer(&key);
        assert!(feed.answer_state(&key).is_none());
    }

    // ── EXP-656 staged replay ──────────────────────────────────────────────

    #[test]
    fn a_reset_stages_instead_of_blanking_the_feed() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("already reading this"));

        feed.apply_reset();
        assert!(feed.is_staging());
        // The visible feed does NOT move while the replay buffers.
        feed.apply(ActivityEvent::narration("replayed 1"));
        feed.apply(ActivityEvent::narration("replayed 2"));
        assert_eq!(texts(&feed), vec!["already reading this"]);
        assert_eq!(feed.staged_len(), 2);

        feed.apply_synced();
        assert!(!feed.is_staging());
        assert_eq!(texts(&feed), vec!["replayed 1", "replayed 2"]);
    }

    #[test]
    fn the_quiet_timer_fallback_commits_the_same_swap() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("old"));
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("replayed"));
        // No `activity_synced` (a publisher-driven republish carries none).
        feed.force_swap();
        assert!(!feed.is_staging());
        assert_eq!(texts(&feed), vec!["replayed"]);
    }

    /// #FEED-327 regression: a join replay that pauses mid-burst past the
    /// quiet window and the cap keeps the painted (stored) tail exactly as it
    /// is until its marker; only then does the whole replay swap in.
    #[test]
    fn a_join_replay_keeps_the_painted_tail_past_quiet_and_cap_until_its_marker() {
        use crate::enet_steer::{ReplayKind, ReplayTrigger};
        let mut feed = SteerFeed::new();
        // The stored tail: the NEWEST rows, painted on open.
        feed.apply_seq(Some(498), ActivityEvent::narration("newest 1"));
        feed.apply_seq(Some(499), ActivityEvent::narration("newest 2"));
        feed.apply_join_reset();
        assert_eq!(feed.staging_kind(), Some(ReplayKind::Join));
        // The replay's OLDEST stretch arrives, then the link pauses.
        feed.apply_seq(Some(0), ActivityEvent::narration("oldest 1"));
        feed.apply_seq(Some(1), ActivityEvent::narration("oldest 2"));
        assert!(!feed.commit_on(ReplayTrigger::Quiet));
        assert!(!feed.commit_on(ReplayTrigger::Cap));
        assert!(feed.is_staging());
        assert_eq!(texts(&feed), vec!["newest 1", "newest 2"], "no jump to the replay's oldest rows");
        // The rest of the burst and its marker.
        feed.apply_seq(Some(498), ActivityEvent::narration("newest 1"));
        feed.apply_seq(Some(499), ActivityEvent::narration("newest 2"));
        feed.apply_synced_from(0);
        assert!(!feed.is_staging());
        assert_eq!(texts(&feed), vec!["oldest 1", "oldest 2", "newest 1", "newest 2"]);
    }

    #[test]
    fn a_join_replay_commits_on_a_keepalive_and_a_republish_on_quiet() {
        use crate::enet_steer::{ReplayKind, ReplayTrigger};
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("painted"));
        feed.apply_join_reset();
        feed.apply(ActivityEvent::narration("replayed"));
        assert!(feed.commit_on(ReplayTrigger::Keepalive));
        assert_eq!(texts(&feed), vec!["replayed"]);
        // A later reset is a republish: quiet commits it, as before.
        feed.apply_reset();
        assert_eq!(feed.staging_kind(), Some(ReplayKind::Republish));
        feed.apply(ActivityEvent::narration("republished"));
        assert!(feed.commit_on(ReplayTrigger::Quiet));
        assert_eq!(texts(&feed), vec!["republished"]);
        assert!(!feed.commit_on(ReplayTrigger::Cap), "nothing staging");
    }

    #[test]
    fn a_second_reset_restarts_the_window_and_keeps_the_visible_feed() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("visible"));
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("superseded"));
        feed.apply_reset();
        assert_eq!(feed.staged_len(), 0);
        assert_eq!(texts(&feed), vec!["visible"]);
        feed.apply(ActivityEvent::narration("the real replay"));
        feed.apply_synced();
        assert_eq!(texts(&feed), vec!["the real replay"]);
    }

    #[test]
    fn a_discarded_staging_keeps_the_visible_feed() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("visible"));
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("half a replay"));
        feed.discard_staging();
        assert!(!feed.is_staging());
        assert_eq!(texts(&feed), vec!["visible"]);
        // A synced with nothing staged is a no-op, never a wipe.
        feed.apply_synced();
        assert_eq!(texts(&feed), vec!["visible"]);
    }

    #[test]
    fn the_swap_preserves_the_leading_ids_so_rows_keep_their_identity() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("one"));
        feed.apply(ActivityEvent::narration("two"));
        let ids: Vec<FeedItemId> = feed.items().iter().map(|item| item.id).collect();

        feed.apply_reset();
        feed.apply(ActivityEvent::narration("one"));
        feed.apply(ActivityEvent::narration("two"));
        feed.apply(ActivityEvent::narration("three"));
        feed.apply_synced();

        let after: Vec<FeedItemId> = feed.items().iter().map(|item| item.id).collect();
        assert_eq!(after[..2], ids[..], "the unchanged prefix keeps its ids");
    }

    #[test]
    fn a_message_sent_during_a_replay_survives_the_swap_exactly_once() {
        let mut feed = SteerFeed::new();
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("history"));
        feed.push_local_message("steer me");
        assert_eq!(texts(&feed), vec!["steer me"], "it renders immediately");

        feed.apply_synced();
        // The replay predates the message, so the commit re-appends it.
        assert_eq!(texts(&feed), vec!["history", "steer me"]);
        // …and re-arms the dedupe, so the transcript twin is still swallowed.
        feed.apply(ActivityEvent::user_message("steer me"));
        assert_eq!(feed.len(), 2);
    }

    #[test]
    fn a_message_the_replay_carried_back_is_not_duplicated() {
        let mut feed = SteerFeed::new();
        feed.apply_reset();
        feed.push_local_message("steer me");
        // The desktop's republish already contains the message.
        feed.apply(ActivityEvent::narration("working"));
        feed.apply(ActivityEvent::user_message("steer me"));
        feed.apply_synced();
        assert_eq!(texts(&feed), vec!["working", "steer me"]);
    }

    #[test]
    fn an_in_flight_answer_lock_survives_the_swap() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        let key = answer_key(&feed.items()[0]).unwrap();
        feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);

        // The reconnect replays the card as UNANSWERED — the tap must stand.
        feed.apply_reset();
        feed.apply(question("q1", "Which?"));
        feed.apply_synced();
        assert!(feed.is_answer_locked(&key));
        assert_eq!(feed.answer_state(&key).unwrap().labels, vec!["Yes"]);
    }

    #[test]
    fn a_lock_for_a_card_the_replay_dropped_is_not_carried() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        let key = answer_key(&feed.items()[0]).unwrap();
        feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("the card aged out"));
        feed.apply_synced();
        assert!(feed.answer_state(&key).is_none());
    }

    #[test]
    fn the_swap_clears_the_stale_diff_before_replaying() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::diff("--- old\n"));
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("no diff this time"));
        feed.apply_synced();
        assert_eq!(feed.latest_diff(), None);
    }

    /// Release review R3: the edit-run gate never parses a patch when a
    /// member with NONE names its file — that member is a stub row on its
    /// own. A patchless member with no subject still takes the full check
    /// (and yields nothing).
    #[test]
    fn an_edit_run_with_a_subject_and_no_patch_has_rows_without_a_parse() {
        let tool = |id: u64, detail: Option<&str>| FeedItem {
            id,
            kind: FeedKind::Tool {
                name: "Edit".to_string(),
                detail: detail.map(str::to_string),
                subagent_id: None,
                call_id: None,
                tool_kind: ToolKind::parse("edit"),
                settled: false,
                failed: false,
                diff: None,
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            },
            seq: None,
        };
        let items = vec![tool(1, None), tool(2, Some("  src/a.rs ")), tool(3, Some("   "))];
        assert!(edit_run_has_rows(&items, &[1]));
        assert!(edit_run_has_rows(&items, &[0, 1, 2]));
        assert!(!edit_run_has_rows(&items, &[0]));
        assert!(!edit_run_has_rows(&items, &[0, 2]), "a blank subject is no subject");
    }

    /// EXP-927 (release review R2): the swap blanks the strip's two slots
    /// too — a replay that carries neither means the run has neither.
    #[test]
    fn the_swap_clears_the_task_list_and_background_tasks() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::task_list(vec![crate::frames::TaskListEntry {
            content: "Read the issue".to_string(),
            status: crate::frames::TaskListStatus::Pending,
        }]));
        feed.apply(ActivityEvent::background_tasks(vec![crate::BackgroundTask {
            id: "b1".to_string(),
            kind: crate::BackgroundTaskKind::Shell,
            description: "Sleep in the background".to_string(),
            tool_id: None,
            started_at: None,
        }]));
        assert_eq!(feed.task_list().len(), 1);
        assert_eq!(feed.background_tasks().len(), 1);
        feed.apply_reset();
        feed.apply(ActivityEvent::narration("no strip this time"));
        feed.apply_synced();
        assert!(feed.task_list().is_empty());
        assert!(feed.background_tasks().is_empty());
    }

    /// #EXP-1538 (dock.json LOCAL FIRST): a fresh feed seeded with the
    /// session's last-known slots holds them through the join's staging
    /// window, and the replay's ONE commit restates them (here: a new task
    /// list, no queue).
    #[test]
    fn seeded_slots_hold_until_the_replay_restates_them() {
        let entry = |content: &str| crate::frames::TaskListEntry {
            content: content.to_string(),
            status: crate::frames::TaskListStatus::Pending,
        };
        let mut live = SteerFeed::new();
        live.apply(ActivityEvent::task_list(vec![entry("Read the issue")]));
        live.apply(ActivityEvent::queue(vec![crate::frames::QueuedMessage {
            id: "q1".to_string(),
            text: "and then".to_string(),
            ..Default::default()
        }]));
        let kept = live.stream_slots();
        assert!(!kept.is_empty());

        // BEFORE (an unseeded fresh view): nothing to draw until the commit
        // that ends the join's whole replay.
        let mut unseeded = SteerFeed::new();
        unseeded.apply_reset();
        unseeded.apply(ActivityEvent::narration("the replayed history"));
        unseeded.apply(ActivityEvent::task_list(vec![entry("Read the issue")]));
        assert!(unseeded.stream_slots().is_empty(), "blank through the replay");
        unseeded.apply_synced();
        assert_eq!(unseeded.task_list(), &[entry("Read the issue")]);

        let mut fresh = SteerFeed::new();
        assert!(fresh.stream_slots().is_empty());
        fresh.seed_stream_slots(kept.clone());
        assert_eq!(fresh.stream_slots(), kept, "drawn before any frame");
        fresh.apply_reset();
        fresh.apply(ActivityEvent::narration("the replayed history"));
        fresh.apply(ActivityEvent::task_list(vec![entry("Write the fix")]));
        assert_eq!(fresh.stream_slots(), kept, "staging never blanks the seed");
        fresh.apply_synced();
        assert_eq!(fresh.task_list(), &[entry("Write the fix")]);
        assert!(fresh.queue().is_empty(), "a replay with no queue means none");
    }

    // ── Projections ────────────────────────────────────────────────────────

    #[test]
    fn consecutive_plain_tool_calls_collapse_into_one_row() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("prose"));
        feed.apply(ActivityEvent::tool("Read", None));
        feed.apply(ActivityEvent::tool("Edit", None));
        feed.apply(ActivityEvent::tool("Bash", None));
        feed.apply(ActivityEvent::narration("more prose"));
        feed.apply(ActivityEvent::tool("Grep", None));

        let rows = feed.rows();
        assert_eq!(rows.len(), 4);
        assert!(matches!(rows[0], FeedRow::Single(_)));
        match &rows[1] {
            FeedRow::ToolRun { items, .. } => assert_eq!(items.len(), 3),
            other => panic!("expected a tool run, got {other:?}"),
        }
        assert!(matches!(rows[2], FeedRow::Single(_)));
        // A LONE tool call is its own single row, never a run of one.
        assert!(matches!(rows[3], FeedRow::Single(_)));
    }

    /// EXP-776: the owned index specs are the SAME grouping as the borrowed
    /// rows — a renderer caching specs paints exactly what `rows()` would.
    #[test]
    fn row_specs_resolve_to_the_same_rows_as_the_borrowed_grouping() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("prose"));
        feed.apply(ActivityEvent::tool("Read", None));
        feed.apply(ActivityEvent::tool("Edit", None));
        feed.apply(ActivityEvent::Subagent {
            id: "agent_01".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        feed.apply(ActivityEvent::Tool {
            name: "Grep".into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("agent_01".into()),
            at: None,
        });
        for index in 1..=2u32 {
            feed.apply(ActivityEvent::Question {
                text: format!("Step {index}"),
                options: vec![QuestionOption::new("Yes", "1")],
                multi_select: None,
                plan_mode: None,
                id: format!("q{index}"),
                ask_id: Some("ask_1".into()),
                index: Some(index),
                total: Some(2),
                header: None,
                at: None,
            });
        }
        feed.apply(ActivityEvent::tool("Bash", None));
        feed.apply(ActivityEvent::narration("done"));

        let specs = feed.row_specs();
        let resolved: Vec<FeedRow<'_>> = specs
            .iter()
            .map(|spec| spec.resolve(feed.items()))
            .collect();
        assert_eq!(resolved, feed.rows());
        assert_eq!(
            specs.iter().map(FeedRowSpec::id).collect::<Vec<_>>(),
            feed.rows().iter().map(FeedRow::id).collect::<Vec<_>>()
        );
        // Every item lands in exactly one row, in feed order within it.
        let mut seen: Vec<usize> = specs
            .iter()
            .flat_map(|spec| spec.item_indices().iter().copied())
            .collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..feed.items().len()).collect::<Vec<_>>());
        assert!(matches!(specs[1], FeedRowSpec::ToolRun { ref items, .. } if items == &[1, 2]));
        assert!(matches!(specs[2], FeedRowSpec::Subagent { ref items, .. } if items == &[3, 4]));
        assert!(matches!(specs[3], FeedRowSpec::Ask { ref items, .. } if items == &[5, 6]));
    }

    #[test]
    fn ask_cards_and_subagent_events_collect_into_their_own_rows() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Subagent {
            id: "agent_01".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Started,
            detail: Some("Map the crate".into()),
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        feed.apply(ActivityEvent::Tool {
            name: "Grep".into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("agent_01".into()),
            at: None,
        });
        feed.apply(ActivityEvent::narration("meanwhile"));
        for index in 1..=2u32 {
            feed.apply(ActivityEvent::Question {
                text: format!("Step {index}"),
                options: vec![QuestionOption::new("Yes", "1")],
                multi_select: None,
                plan_mode: None,
                id: format!("ask#{index}"),
                ask_id: Some("ask".into()),
                index: Some(index),
                total: Some(2),
                header: None,
                at: None,
            });
        }
        // A later attributed call joins the subagent row it already opened.
        feed.apply(ActivityEvent::Tool {
            name: "Read".into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("agent_01".into()),
            at: None,
        });

        let rows = feed.rows();
        assert_eq!(rows.len(), 3);
        match &rows[0] {
            FeedRow::Subagent {
                subagent_id, items, ..
            } => {
                assert_eq!(subagent_id, "agent_01");
                assert_eq!(items.len(), 3, "marker + both attributed calls");
            }
            other => panic!("expected a subagent row, got {other:?}"),
        }
        assert!(matches!(rows[1], FeedRow::Single(_)));
        match &rows[2] {
            FeedRow::Ask { ask_id, items, .. } => {
                assert_eq!(ask_id, "ask");
                assert_eq!(items.len(), 2);
            }
            other => panic!("expected an ask row, got {other:?}"),
        }
    }

    #[test]
    fn subagents_are_summarized_in_first_appearance_order() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Started,
            detail: Some("first".into()),
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        feed.apply(ActivityEvent::Tool {
            name: "Grep".into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("a1".into()),
            at: None,
        });
        feed.apply(ActivityEvent::Subagent {
            id: "a2".into(),
            agent_type: "plan".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        // EXP-350: an old desktop stamps the FALLBACK type on the completed
        // edge — it must never degrade the label, and its detail wins.
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: SUBAGENT_FALLBACK_TYPE.into(),
            status: SubagentStatus::Completed,
            detail: Some("done exploring".into()),
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });

        let agents = feed.subagents();
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0].subagent_id, "a1");
        assert_eq!(agents[0].agent_type, "explore");
        // EXP-847: no publisher named a title, so the chip falls back to the
        // agent type.
        assert_eq!(agents[0].title, None);
        assert!(agents[0].done);
        assert_eq!(agents[0].detail.as_deref(), Some("done exploring"));
        assert_eq!(agents[0].tool_count, 1);
        assert_eq!(agents[1].subagent_id, "a2");
        assert_eq!(agents[1].agent_type, "plan");
        assert!(!agents[1].done);
    }

    /// EXP-847: the spawning call's title rides the STARTED edge; a later
    /// edge that dropped it must not blank the chip.
    #[test]
    fn a_subagent_title_is_the_first_one_any_edge_named() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: Some("  Audit the shape proxies  ".into()),
            workflow_id: None,
        });
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: SUBAGENT_FALLBACK_TYPE.into(),
            status: SubagentStatus::Completed,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        let agents = feed.subagents();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].title.as_deref(), Some("Audit the shape proxies"));
        // …and the TYPE survives beside it, for the secondary caption.
        assert_eq!(agents[0].agent_type, "explore");
        assert!(agents[0].done);
        // EXP-849: the projection carries what the subagent DID, so the strip
        // captions the same thing the inline group row does. No tool rows in
        // this fixture, so there is nothing to summarize.
        assert_eq!(agents[0].tool_summary, None);
    }

    // ── EXP-789: the subagent strip (web `visibleSubagentTabs`) ────────────

    fn run(subagent_id: &str, done: bool) -> SubagentSummary {
        SubagentSummary {
            subagent_id: subagent_id.to_string(),
            agent_type: "Explore".to_string(),
            done,
            detail: None,
            tool_count: 0,
            title: None,
            tool_summary: None,
            duplicate: false,
            workflow_id: None,
        }
    }

    /// The web test, case for case: completed runs drop, running ones stay.
    #[test]
    fn visible_tabs_drop_completed_runs_and_keep_running_ones() {
        let agents = [run("toolu_a", true), run("toolu_b", false)];
        assert_eq!(
            visible_subagent_tabs(&agents, None),
            vec![run("toolu_b", false)]
        );
    }

    #[test]
    fn the_focused_tab_survives_its_own_completion_until_deselected() {
        let agents = [run("toolu_a", true), run("toolu_b", false)];
        assert_eq!(visible_subagent_tabs(&agents, Some("toolu_a")), agents.to_vec());
        assert_eq!(
            visible_subagent_tabs(&agents, Some("toolu_b")),
            vec![run("toolu_b", false)]
        );
    }

    #[test]
    fn all_done_and_main_selected_leaves_the_strip_empty() {
        assert!(visible_subagent_tabs(&[run("toolu_a", true), run("toolu_b", true)], None)
            .is_empty());
    }

    /// EXP-789: the focused projection keeps ONLY the subagent's own rows —
    /// tool calls, prose and turns — with absolute indices, drops its
    /// lifecycle markers and everything on the main line, and still collapses
    /// its consecutive calls (skipping over foreign rows between them).
    #[test]
    fn the_focused_projection_keeps_only_the_subagents_own_rows() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("main prose")); // 0
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        }); // 1
        let scoped_tool = |name: &str, agent: &str| ActivityEvent::Tool {
            name: name.into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some(agent.into()),
            at: None,
        };
        feed.apply(scoped_tool("Grep", "a1")); // 2
        feed.apply(ActivityEvent::tool("Bash", None)); // 3 — main line
        feed.apply(scoped_tool("Read", "a2")); // 4 — another subagent
        feed.apply(scoped_tool("Read", "a1")); // 5
        feed.apply(ActivityEvent::Narration {
            text: "found it".into(),
            before_question_id: None,
            message_id: None,
            subagent_id: Some("a1".into()),
            at: None,
        }); // 6
        feed.apply(scoped_tool("Edit", "a1")); // 7
        // EXP-1324: the lane's reasoning line shows in its tab (another
        // lane's never does).
        feed.apply(ActivityEvent::Thought {
            id: "th-a1".into(),
            state: crate::frames::ThoughtState::Started,
            duration_ms: None,
            subagent_id: Some("a1".into()),
            at: None,
        }); // 8
        feed.apply(ActivityEvent::Thought {
            id: "th-a2".into(),
            state: crate::frames::ThoughtState::Started,
            duration_ms: None,
            subagent_id: Some("a2".into()),
            at: None,
        }); // 9
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Completed,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        }); // 10

        let items = feed.items();
        assert!(matches!(items[8].kind, FeedKind::Thought { .. }));
        let mut rows = Vec::new();
        group_subagent_row_specs_into(items, 0, "a1", &[], &mut rows);
        let indices: Vec<Vec<usize>> = rows.iter().map(|row| row.item_indices().to_vec()).collect();
        assert_eq!(indices, vec![vec![2, 5], vec![6], vec![7], vec![8]]);
        assert!(matches!(rows[0], FeedRowSpec::ToolRun { .. }));
        assert_eq!(rows[0].id(), items[2].id);
        assert!(matches!(rows[3], FeedRowSpec::Single { item: 8, .. }));
        // The window start restricts it exactly like the main projection.
        group_subagent_row_specs_into(items, 6, "a1", &[], &mut rows);
        let indices: Vec<Vec<usize>> = rows.iter().map(|row| row.item_indices().to_vec()).collect();
        assert_eq!(indices, vec![vec![6], vec![7], vec![8]]);
        // A subagent nobody scoped a row to projects nothing.
        group_subagent_row_specs_into(items, 0, "nobody", &[], &mut rows);
        assert!(rows.is_empty());
    }

    /// EXP-748: the journal evicts a subagent's oldest tool calls long before
    /// the main transcript, so a rejoining viewer sees a marker whose count
    /// outruns the rows it still has — the caption must follow the count.
    #[test]
    fn a_reported_tool_call_count_wins_over_the_visible_one() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        feed.apply(ActivityEvent::Tool {
            name: "Grep".into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("a1".into()),
            at: None,
        });
        feed.apply(ActivityEvent::Subagent {
            id: "a1".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Completed,
            detail: None,
            at: None,
            tool_calls: Some(240),
            title: None,
            workflow_id: None,
        });
        assert_eq!(feed.subagents()[0].tool_count, 240);

        // A count that UNDERSTATES what the feed holds never shrinks the row:
        // the rows on screen are the floor.
        feed.apply(ActivityEvent::Subagent {
            id: "a2".into(),
            agent_type: "plan".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        });
        for name in ["Read", "Edit"] {
            feed.apply(ActivityEvent::Tool {
                name: name.into(),
                detail: None,
                id: None,
                tool_kind: None,
                subagent_id: Some("a2".into()),
                at: None,
            });
        }
        feed.apply(ActivityEvent::Subagent {
            id: "a2".into(),
            agent_type: "plan".into(),
            status: SubagentStatus::Completed,
            detail: None,
            at: None,
            tool_calls: Some(1),
            title: None,
            workflow_id: None,
        });
        assert_eq!(feed.subagents()[1].tool_count, 2);
    }

    #[test]
    fn v2_cards_stay_answerable_until_they_are_resolved() {
        let mut feed = SteerFeed::new();
        feed.apply(question("q1", "Which?"));
        feed.apply(ActivityEvent::tool("Read", None));
        feed.apply(ActivityEvent::narration("still thinking"));
        let card_id = feed.items()[0].id;
        // Identity-scoped: whatever flushes in behind it, it stays active.
        assert!(feed.active_question_ids().contains(&card_id));

        feed.apply(ActivityEvent::QuestionResolved {
            id: Some("q1".into()),
            ask_id: None,
            answers: Some(vec!["Yes".into()]),
            dismissed: None,
            at: None,
        });
        assert!(!feed.active_question_ids().contains(&card_id));
    }

    #[test]
    fn a_plan_card_survives_prose_behind_it_until_it_resolves() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::Question {
            text: "The plan".into(),
            options: vec![QuestionOption::new("Approve", "1")],
            multi_select: None,
            plan_mode: Some(true),
            id: "plan-1".into(),
            ask_id: None,
            index: None,
            total: None,
            header: None,
            at: None,
        });
        let plan_id = feed.items()[0].id;
        // The transcript tail lags the live grid: rows flush in BEHIND a
        // picker that is still on screen — and a newer question no longer
        // retires it either, only its own resolution does.
        feed.apply(ActivityEvent::tool("Read", None));
        feed.apply(ActivityEvent::narration("prose"));
        feed.apply(question("q2", "Something else"));
        let newer_id = feed.items().last().unwrap().id;
        let active = feed.active_question_ids();
        assert!(active.contains(&plan_id));
        assert!(active.contains(&newer_id));

        feed.apply(ActivityEvent::QuestionResolved {
            id: Some("plan-1".into()),
            ask_id: None,
            answers: Some(vec!["Approve".into()]),
            dismissed: None,
            at: None,
        });
        assert!(!feed.active_question_ids().contains(&plan_id));
    }

    // ── EXP-772 / EXP-773: narration fragments and subagent scoping ───────

    fn fragment(text: &str, message_id: Option<&str>, subagent_id: Option<&str>) -> ActivityEvent {
        ActivityEvent::Narration {
            text: text.into(),
            before_question_id: None,
            message_id: message_id.map(str::to_string),
            subagent_id: subagent_id.map(str::to_string),
            at: None,
        }
    }

    /// EXP-772: the ACP coalescer flushes ONE assistant message in several
    /// narration events. Same `message_id` behind the same row appends;
    /// anything else opens a new bubble.
    #[test]
    fn narration_fragments_of_one_message_merge_into_one_row() {
        let mut feed = SteerFeed::new();
        feed.apply(fragment("Reading ", Some("msg_1"), None));
        feed.apply(fragment("the file.", Some("msg_1"), None));
        assert_eq!(texts(&feed), vec!["Reading the file."]);
        assert_eq!(feed.len(), 1);

        // A different message is a different bubble.
        feed.apply(fragment("Next thought.", Some("msg_2"), None));
        assert_eq!(texts(&feed), vec!["Reading the file.", "Next thought."]);

        // A row in between blocks the merge — the fragment lands behind it.
        feed.apply(ActivityEvent::tool("Read", None));
        feed.apply(fragment(" More.", Some("msg_2"), None));
        assert_eq!(
            texts(&feed),
            vec!["Reading the file.", "Next thought.", "Read", " More."]
        );

        // An id-less fragment never merges (every legacy publisher).
        let mut plain = SteerFeed::new();
        plain.apply(ActivityEvent::narration("one"));
        plain.apply(ActivityEvent::narration("two"));
        assert_eq!(plain.len(), 2);

        // A fragment stamped for a SUBAGENT is a different bubble even under
        // the same message id.
        let mut scoped = SteerFeed::new();
        scoped.apply(fragment("main", Some("msg_1"), None));
        scoped.apply(fragment("nested", Some("msg_1"), Some("toolu_task")));
        assert_eq!(texts(&scoped), vec!["main", "nested"]);

        // EXP-846: a latest-wins SLOT between two fragments is not a row, so
        // the idle-flush case off a real journal (`Now fil` + `ing the …`,
        // journal/e2a0382f rows 184-185) still merges into one paragraph.
        let mut slotted = SteerFeed::new();
        slotted.apply(fragment("Now fil", Some("msg_5"), None));
        slotted.apply(ActivityEvent::usage(10, 200, None));
        slotted.apply(ActivityEvent::turn(crate::frames::TurnState::Started));
        slotted.apply(fragment("ing the follow-up issue.", Some("msg_5"), None));
        assert_eq!(texts(&slotted), vec!["Now filing the follow-up issue."]);
    }

    /// EXP-846 (residual) — a SUBAGENT's rows between two fragments of one
    /// main-lane message are not rows of that message's lane, so the merge
    /// looks back past them. The real shape off a journal: the agent starts a
    /// sentence, a subagent it spawned flushes a tool call and that call's
    /// `tool_update` lands, then the idle flush delivers the rest of the
    /// sentence — ONE paragraph, not two bubbles around a nested card.
    #[test]
    fn a_subagents_rows_do_not_break_a_main_lane_fragment_merge() {
        let mut feed = SteerFeed::new();
        feed.apply(fragment("Opening the ", Some("msg_7"), None));
        feed.apply(ActivityEvent::Tool {
            name: "Grep".into(),
            detail: None,
            id: Some("tc-sub".into()),
            tool_kind: None,
            subagent_id: Some("toolu_task".into()),
            at: None,
        });
        feed.apply(ActivityEvent::tool_update(
            "tc-sub",
            Some(crate::frames::ToolUpdateStatus::Completed),
            None,
        ));
        feed.apply(fragment("pull request now.", Some("msg_7"), None));
        assert_eq!(
            texts(&feed),
            vec!["Opening the pull request now.", "Grep"],
            "the fragment merged into its own lane's row; the subagent's call keeps its place"
        );
        assert_eq!(feed.len(), 2);

        // A subagent EDGE in between is just as invisible.
        let mut edged = SteerFeed::new();
        edged.apply(fragment("Spawning a ", Some("msg_8"), None));
        edged.apply(ActivityEvent::Subagent {
            id: "toolu_task".into(),
            agent_type: "explorer".into(),
            status: SubagentStatus::Started,
            detail: None,
            tool_calls: None,
            at: None,
            title: None,
            workflow_id: None,
        });
        edged.apply(fragment("helper.", Some("msg_8"), None));
        assert_eq!(texts(&edged), vec!["Spawning a helper.", "toolu_task"]);

        // A MAIN-lane row still breaks it — the look-back changes which rows
        // are in the way, never the rule.
        let mut broken = SteerFeed::new();
        broken.apply(fragment("Reading ", Some("msg_7"), None));
        broken.apply(ActivityEvent::tool("Read", None));
        broken.apply(fragment("the file.", Some("msg_7"), None));
        assert_eq!(texts(&broken), vec!["Reading ", "Read", "the file."]);

        // And a subagent's own fragments merge across MAIN-lane rows the same
        // way — the lanes are independent.
        let mut nested = SteerFeed::new();
        nested.apply(fragment("looking ", Some("msg_9"), Some("toolu_task")));
        nested.apply(ActivityEvent::narration("main line"));
        nested.apply(fragment("around.", Some("msg_9"), Some("toolu_task")));
        assert_eq!(texts(&nested), vec!["looking around.", "main line"]);
    }

    /// EXP-773: prose and user turns the mapper stamped with a subagent id
    /// belong to that subagent's group row, interleaved with its tool calls in
    /// feed order — never to the main line.
    #[test]
    fn a_subagents_prose_and_turns_fold_into_its_group() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("main line"));
        feed.apply(ActivityEvent::Subagent {
            id: "toolu_task".into(),
            agent_type: "explorer".into(),
            status: SubagentStatus::Started,
            detail: None,
            tool_calls: None,
            at: None,
            title: None,
            workflow_id: None,
        });
        feed.apply(fragment("looking around", Some("msg_9"), Some("toolu_task")));
        feed.apply(ActivityEvent::Tool {
            name: "Grep".into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("toolu_task".into()),
            at: None,
        });
        feed.apply(ActivityEvent::UserMessage {
            text: "keep going".into(),
            subagent_id: Some("toolu_task".into()),
            at: None,
        });
        feed.apply(ActivityEvent::narration("back on the main line"));

        let rows = feed.rows();
        assert_eq!(rows.len(), 3);
        assert!(matches!(rows[0], FeedRow::Single(_)));
        let FeedRow::Subagent { subagent_id, items, .. } = &rows[1] else {
            panic!("the subagent's events group into one row");
        };
        assert_eq!(subagent_id, "toolu_task");
        // The marker, then its prose, its call and its turn — in feed order.
        assert_eq!(
            items
                .iter()
                .map(|item| match &item.kind {
                    FeedKind::Subagent { .. } => "marker",
                    FeedKind::Narration { .. } => "narration",
                    FeedKind::Tool { .. } => "tool",
                    FeedKind::UserMessage { .. } => "user",
                    _ => "other",
                })
                .collect::<Vec<_>>(),
            vec!["marker", "narration", "tool", "user"]
        );
        assert!(matches!(rows[2], FeedRow::Single(_)));
    }

    /// EXP-787 — the gap ladder: the space ABOVE a row, chosen from the row
    /// before it. All nine (prev, cur) pairs plus the first-row rule. This is
    /// the ONE derivation, mirrored on web (`lib/agent-feed.ts`), iOS
    /// (`AgentFeed`) and Android (`domain/AgentFeed`) — a change here is a
    /// change in all four in the same PR.
    #[test]
    fn transcript_gap_ladder() {
        use RowClass::{Prose, Tool, Turn};

        // 1. Either side is a sent turn — the loudest seam wins outright,
        //    tool chatter on the other side included.
        assert_eq!(transcript_gap(Turn, Turn), Gap::Turn);
        assert_eq!(transcript_gap(Turn, Prose), Gap::Turn);
        assert_eq!(transcript_gap(Turn, Tool), Gap::Turn);
        assert_eq!(transcript_gap(Prose, Turn), Gap::Turn);
        assert_eq!(transcript_gap(Tool, Turn), Gap::Turn);
        // 2. Two tool rows sit tight against each other.
        assert_eq!(transcript_gap(Tool, Tool), Gap::Default);
        // 3. Exactly one side is tool chatter.
        assert_eq!(transcript_gap(Tool, Prose), Gap::Tool);
        assert_eq!(transcript_gap(Prose, Tool), Gap::Tool);
        // 4. Two prose blocks.
        assert_eq!(transcript_gap(Prose, Prose), Gap::Block);

        // The FIRST row has no row before it, so it takes no space at all.
        // That is the renderer's rule, asserted here so it never grows into a
        // fifth `Gap` variant.
        let classes = [Prose, Tool, Turn];
        let gaps: Vec<Option<Gap>> = classes
            .iter()
            .enumerate()
            .map(|(ix, cur)| (ix > 0).then(|| transcript_gap(classes[ix - 1], *cur)))
            .collect();
        assert_eq!(gaps, vec![None, Some(Gap::Tool), Some(Gap::Turn)]);
    }

    /// The ladder is only as good as the classes fed to it: every row shape a
    /// transcript can render classifies, and a spec classifies exactly like
    /// the row it resolves to.
    #[test]
    fn transcript_gap_ladder_classes_every_row_shape() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("thinking"));
        feed.apply(ActivityEvent::UserMessage {
            text: "do the thing".into(),
            subagent_id: None,
            at: None,
        });
        feed.apply(ActivityEvent::tool("Read", None));
        feed.apply(ActivityEvent::tool("Grep", None));
        feed.apply(ActivityEvent::Permission {
            tool: "Bash".into(),
            detail: None,
            at: None,
        });
        feed.apply(ActivityEvent::Subagent {
            id: "toolu_task".into(),
            agent_type: "explorer".into(),
            status: SubagentStatus::Started,
            detail: None,
            tool_calls: None,
            at: None,
            title: None,
            workflow_id: None,
        });
        feed.apply(ActivityEvent::compaction(CompactionPhase::Ended, None));
        feed.apply(ActivityEvent::Question {
            text: "Which one?".into(),
            options: vec![QuestionOption::new("Yes", "1")],
            multi_select: None,
            plan_mode: None,
            id: "q1".into(),
            ask_id: Some("ask1".into()),
            index: Some(1),
            total: Some(1),
            header: None,
            at: None,
        });
        feed.apply(question("q2", "And this?"));

        let rows = feed.rows();
        assert_eq!(
            rows.iter().map(FeedRow::class).collect::<Vec<_>>(),
            vec![
                RowClass::Prose, // narration
                RowClass::Turn,  // the sent message
                RowClass::Tool,  // Read + Grep collapsed into a run
                RowClass::Tool,  // the permission row
                RowClass::Tool,  // the subagent group
                RowClass::Prose, // the compaction divider
                RowClass::Prose, // the ask stepper
                RowClass::Prose, // a lone question card
            ]
        );
        // The owned specs a virtualised renderer keeps say the same thing
        // without resolving the row.
        let items = feed.items();
        assert_eq!(
            feed.row_specs()
                .iter()
                .map(|spec| spec.class(items))
                .collect::<Vec<_>>(),
            rows.iter().map(FeedRow::class).collect::<Vec<_>>()
        );
    }
}

#[cfg(test)]
mod exp850_tests {
    use super::*;
    use crate::frames::{BackgroundTask, BackgroundTaskKind, TurnState};
    use crate::workflow::{
        WorkflowAgent, WorkflowAgentState, WorkflowPhase, WorkflowState, WorkflowStatus,
    };

    fn card(id: &str, status: WorkflowStatus, agents: Vec<WorkflowAgent>) -> ActivityEvent {
        ActivityEvent::workflow(WorkflowState {
            id: id.to_string(),
            name: "wire-probe".to_string(),
            status,
            phases: vec![
                WorkflowPhase { index: 1, title: "Alpha".to_string() },
                WorkflowPhase { index: 2, title: "Beta".to_string() },
            ],
            agents,
            ..WorkflowState::default()
        })
    }

    fn agent(index: u32, phase: u32, state: WorkflowAgentState) -> WorkflowAgent {
        WorkflowAgent {
            index,
            label: format!("agent-{index}"),
            phase_index: Some(phase),
            agent_id: Some(format!("a{index}")),
            state,
            ..WorkflowAgent::default()
        }
    }

    /// EXP-850 §3: the card is a SIDE map keyed by id, never a feed item —
    /// so row grouping never has to know about it — and the newest frame for
    /// an id replaces its predecessor in place.
    #[test]
    fn a_workflow_card_is_state_beside_the_feed() {
        let mut feed = SteerFeed::new();
        feed.apply(ActivityEvent::narration("working"));
        feed.apply(card("wf-1", WorkflowStatus::Running, vec![]));
        feed.apply(card("wf-2", WorkflowStatus::Running, vec![]));
        assert_eq!(feed.len(), 1, "only the narration is a row");
        assert_eq!(
            feed.workflows().iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            vec!["wf-1", "wf-2"]
        );
        feed.apply(card(
            "wf-1",
            WorkflowStatus::Running,
            vec![agent(1, 1, WorkflowAgentState::Running)],
        ));
        assert_eq!(feed.workflows().len(), 2);
        assert_eq!(feed.workflow_for("wf-1").map(|w| w.agents.len()), Some(1));
        assert_eq!(feed.workflow_for("missing"), None);
        // An id-less frame says nothing.
        feed.apply(card("", WorkflowStatus::Running, vec![]));
        assert_eq!(feed.workflows().len(), 2);
    }

    /// EXP-850 §7/§8: `running_workflow` is the caption's subject — the
    /// NEWEST card still running, and nothing once they have all finished.
    #[test]
    fn the_running_workflow_is_the_newest_one_still_going() {
        let mut feed = SteerFeed::new();
        feed.apply(card(
            "wf-1",
            WorkflowStatus::Running,
            vec![agent(1, 1, WorkflowAgentState::Running)],
        ));
        feed.apply(card(
            "wf-2",
            WorkflowStatus::Running,
            vec![agent(1, 2, WorkflowAgentState::Done)],
        ));
        assert_eq!(feed.running_workflow().map(|w| w.id.as_str()), Some("wf-2"));
        assert_eq!(
            feed.running_workflow().map(crate::workflow_caption),
            Some("Workflow wire-probe \u{b7} 1/1 agents done \u{b7} Beta".to_string())
        );
        feed.apply(card(
            "wf-2",
            WorkflowStatus::Completed,
            vec![agent(1, 2, WorkflowAgentState::Done)],
        ));
        assert_eq!(feed.running_workflow().map(|w| w.id.as_str()), Some("wf-1"));
        feed.apply(card(
            "wf-1",
            WorkflowStatus::Stopped,
            vec![agent(1, 1, WorkflowAgentState::Running)],
        ));
        assert!(feed.running_workflow().is_none());
    }

    /// EXP-850 §2: the strip's slot — latest-wins WHOLE, and an empty list is
    /// the publisher closing it, not silence.
    #[test]
    fn the_background_task_strip_is_a_slot() {
        let mut feed = SteerFeed::new();
        assert!(feed.background_tasks().is_empty());
        feed.apply(ActivityEvent::background_tasks(vec![BackgroundTask {
            id: "b1".to_string(),
            kind: BackgroundTaskKind::Shell,
            description: "Sleep in the background".to_string(),
            tool_id: Some("toolu_1".to_string()),
            started_at: None,
        }]));
        assert_eq!(feed.len(), 0, "never a row");
        assert_eq!(feed.background_tasks().len(), 1);
        assert_eq!(feed.background_tasks()[0].description, "Sleep in the background");
        feed.apply(ActivityEvent::background_tasks(Vec::new()));
        assert!(feed.background_tasks().is_empty());
    }

    /// EXP-850 §5: the turn slot carries the caption's clock and counter; a
    /// republish that OMITS them (an older publisher) never blanks what the
    /// feed already learned, and a NEW turn resets the counter.
    #[test]
    fn the_turn_slot_keeps_the_caption_inputs() {
        let mut feed = SteerFeed::new();
        assert_eq!(feed.turn_started_at(), None);
        assert_eq!(feed.turn_tokens(), None);
        feed.apply(ActivityEvent::turn_at(TurnState::Started, Some(1_000), None));
        assert_eq!(feed.turn_started_at(), Some(1_000));
        feed.apply(ActivityEvent::turn_at(TurnState::Started, Some(1_000), Some(420)));
        assert_eq!(feed.turn_tokens(), Some(420));
        // An older publisher's bare edge keeps both.
        feed.apply(ActivityEvent::turn(TurnState::Ended));
        assert_eq!(feed.turn_state(), TurnState::Ended);
        assert_eq!(feed.turn_started_at(), Some(1_000));
        assert_eq!(feed.turn_tokens(), Some(420));
        // A NEW turn starts counting again.
        feed.apply(ActivityEvent::turn_at(TurnState::Started, Some(2_000), None));
        assert_eq!(feed.turn_started_at(), Some(2_000));
        assert_eq!(feed.turn_tokens(), None);
    }

    /// EXP-850 §3 review — a `Workflow` call renders as its CARD, so the
    /// grouping never folds it into a collapsed "N tool calls" run: it is
    /// neither a run's opener nor a member of one, and it SPLITS the run it
    /// sat in (web `groupFeedRows`, ×4).
    #[test]
    fn a_workflow_call_splits_a_tool_run() {
        let mut feed = SteerFeed::new();
        let call = |name: &str, id: &str| ActivityEvent::Tool {
            name: name.to_string(),
            detail: None,
            id: Some(id.to_string()),
            tool_kind: None,
            subagent_id: None,
            at: None,
        };
        feed.apply(call("Bash", "tc-1"));
        feed.apply(call("Workflow", "toolu_wf"));
        feed.apply(call("Bash", "tc-2"));

        // With no card for that id it is an ordinary call: one run of three.
        let rows = feed.row_specs();
        assert_eq!(rows.len(), 1);
        assert!(matches!(rows[0], FeedRowSpec::ToolRun { ref items, .. } if items.len() == 3));

        // The card arrives: three rows, the middle one the card's own.
        feed.apply(card("toolu_wf", WorkflowStatus::Running, vec![]));
        let rows = feed.row_specs();
        assert_eq!(rows.len(), 3);
        assert!(matches!(rows[0], FeedRowSpec::Single { .. }));
        assert!(matches!(rows[1], FeedRowSpec::Single { item: 1, .. }));
        assert!(matches!(rows[2], FeedRowSpec::Single { .. }));

        // …and a run either side of it still collapses.
        let mut feed = SteerFeed::new();
        feed.apply(call("Bash", "tc-1"));
        feed.apply(call("Read", "tc-2"));
        feed.apply(call("Workflow", "toolu_wf"));
        feed.apply(call("Bash", "tc-3"));
        feed.apply(call("Read", "tc-4"));
        feed.apply(card("toolu_wf", WorkflowStatus::Running, vec![]));
        let rows = feed.row_specs();
        assert_eq!(rows.len(), 3);
        assert!(matches!(rows[0], FeedRowSpec::ToolRun { ref items, .. } if items == &[0, 1]));
        assert!(matches!(rows[1], FeedRowSpec::Single { item: 2, .. }));
        assert!(matches!(rows[2], FeedRowSpec::ToolRun { ref items, .. } if items == &[3, 4]));
    }

    /// EXP-1279 — a code-mode call is its own Script card: never a run's
    /// opener nor a member, and it ENDS the run before it, in the main
    /// projection and inside a lane (web `isScriptCall`, ×4).
    #[test]
    fn a_script_call_splits_a_tool_run() {
        let call = |name: &str, id: &str, lane: Option<&str>| ActivityEvent::Tool {
            name: name.to_string(),
            detail: None,
            id: Some(id.to_string()),
            tool_kind: None,
            subagent_id: lane.map(str::to_string),
            at: None,
        };
        let mut feed = SteerFeed::new();
        feed.apply(call("Bash", "tc-1", None));
        feed.apply(call("Read", "tc-2", None));
        feed.apply(call("mcp__codemode__exec", "tc-3", None));
        feed.apply(call("mcp__codemode__exec", "tc-4", None));
        feed.apply(call("Bash", "tc-5", None));
        feed.apply(call("Read", "tc-6", None));
        assert!(feed.items()[2].is_script_call());
        assert!(!feed.items()[0].is_script_call());
        let rows = feed.row_specs();
        assert_eq!(rows.len(), 4);
        assert!(matches!(rows[0], FeedRowSpec::ToolRun { ref items, .. } if items == &[0, 1]));
        assert!(matches!(rows[1], FeedRowSpec::Single { item: 2, .. }));
        assert!(matches!(rows[2], FeedRowSpec::Single { item: 3, .. }));
        assert!(matches!(rows[3], FeedRowSpec::ToolRun { ref items, .. } if items == &[4, 5]));

        // The contract kind alone marks one too (a renamed server).
        let mut feed = SteerFeed::new();
        feed.apply(call("Bash", "tc-1", None));
        feed.apply(ActivityEvent::Tool {
            name: "exec".to_string(),
            detail: None,
            id: Some("tc-2".to_string()),
            tool_kind: Some(ToolKind::Script),
            subagent_id: None,
            at: None,
        });
        let rows = feed.row_specs();
        assert_eq!(rows.len(), 2);
        assert!(matches!(rows[1], FeedRowSpec::Single { item: 1, .. }));

        // Inside a lane: the same split.
        let mut feed = SteerFeed::new();
        feed.apply(call("Bash", "tc-1", Some("lane")));
        feed.apply(call("Read", "tc-2", Some("lane")));
        feed.apply(call("mcp__codemode__exec", "tc-3", Some("lane")));
        feed.apply(call("Bash", "tc-4", Some("lane")));
        let mut rows = Vec::new();
        group_subagent_row_specs_into(feed.items(), 0, "lane", &[], &mut rows);
        assert_eq!(rows.len(), 3);
        assert!(matches!(rows[0], FeedRowSpec::ToolRun { ref items, .. } if items == &[0, 1]));
        assert!(matches!(rows[1], FeedRowSpec::Single { item: 2, .. }));
        assert!(matches!(rows[2], FeedRowSpec::Single { item: 3, .. }));
    }

    /// EXP-856: the duplicate edge is a MARKER row that survives the card
    /// collapsing and it never becomes the row's caption; EXP-1225: the
    /// workflow agent is a tab by the ordinary running/selected rule.
    #[test]
    fn a_duplicate_edge_is_a_marker_under_its_card() {
        let mut feed = SteerFeed::new();
        let edge = |status: SubagentStatus, detail: Option<&str>| ActivityEvent::Subagent {
            id: "a55b7012793deae02".to_string(),
            agent_type: "general-purpose".to_string(),
            status,
            detail: detail.map(str::to_string),
            at: None,
            tool_calls: None,
            title: Some("slowpoke".to_string()),
            workflow_id: Some("wf-1".to_string()),
        };
        feed.apply(edge(SubagentStatus::Started, None));
        feed.apply(edge(
            SubagentStatus::Duplicate,
            Some("Second copy of slowpoke started while the first is still running (resumed by SendMessage)"),
        ));
        feed.apply(edge(SubagentStatus::Completed, Some("ok")));
        assert_eq!(feed.len(), 3, "the warning keeps its own row");

        let agents = collect_subagents(feed.items());
        assert_eq!(agents.len(), 1);
        assert!(agents[0].duplicate);
        assert_eq!(agents[0].workflow_id.as_deref(), Some("wf-1"));
        assert_eq!(agents[0].title.as_deref(), Some("slowpoke"));
        // The lifecycle detail wins over the warning's sentence.
        assert_eq!(agents[0].detail.as_deref(), Some("ok"));
        // EXP-1225: a workflow's agent is a tab like any subagent — done, it
        // leaves the strip unless it is the one being read.
        assert!(visible_subagent_tabs(&agents, None).is_empty());
        assert_eq!(visible_subagent_tabs(&agents, Some("a55b7012793deae02")).len(), 1);
    }
}

/// EXP-916 — the edited-files card, replayed through the REAL projection.
///
/// `packages/domain-contract/fixtures/feed/edit-cards.json` is the contract:
/// every client feeds it to ITS OWN `groupFeedRows` plus its `editCard` and
/// compares one list of row strings (web `agent-feed.test.ts`, iOS
/// `EditCardTests`, Android `EditCardTest`, and this). The reference
/// projection lives in `@exp/domain-contract`'s own test; here the rows come
/// out of [`group_feed_row_specs_from`] and [`group_subagent_row_specs_into`]
/// themselves, so the desktop's grouping cannot drift from the fixture.
#[cfg(test)]
mod edit_card_fixture_tests {
    use super::*;
    use domain::edit_card::{edit_card, render_edit_card, EditCardMember};
    use serde::Deserialize;

    const CASES: &str =
        include_str!("../../../../../packages/domain-contract/fixtures/feed/edit-cards.json");

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct FixtureItem {
        id: FeedItemId,
        kind: String,
        #[serde(default)]
        tool_kind: Option<String>,
        #[serde(default)]
        workflow_id: Option<String>,
        #[serde(default)]
        subagent_id: Option<String>,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        diff: Option<String>,
        #[serde(default)]
        settled: bool,
        #[serde(default)]
        failed: bool,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        message: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct FixtureCase {
        name: String,
        feed: Vec<FixtureItem>,
        #[serde(default)]
        start: usize,
        #[serde(default)]
        lane: Option<String>,
        #[serde(default)]
        live: Option<FeedItemId>,
        expected: Vec<String>,
    }

    fn cases() -> Vec<FixtureCase> {
        serde_json::from_str(CASES).expect("the edit-card fixture parses")
    }

    /// The fixture's `workflowId` rides the desktop's `call_id` — a row IS a
    /// workflow call when the feed holds a card for its id, which is exactly
    /// what the fixture's field means.
    fn item_of(raw: &FixtureItem) -> FeedItem {
        let kind = match raw.kind.as_str() {
            "tool" => FeedKind::Tool {
                name: "Edit".to_string(),
                detail: raw.detail.clone(),
                subagent_id: raw.subagent_id.clone(),
                call_id: raw.workflow_id.clone(),
                tool_kind: raw.tool_kind.as_deref().and_then(ToolKind::parse),
                settled: raw.settled,
                failed: raw.failed,
                diff: raw.diff.clone(),
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            },
            "user_message" => FeedKind::UserMessage {
                text: raw.text.clone().unwrap_or_default(),
                subagent_id: raw.subagent_id.clone(),
                at: None,
            },
            "api_error" => FeedKind::ApiError {
                message: raw.message.clone().unwrap_or_default(),
                error_type: None,
                subagent_id: raw.subagent_id.clone(),
            },
            other => {
                assert_eq!(other, "narration", "the fixture uses four kinds: this is the prose one");
                FeedKind::Narration {
                    text: raw.text.clone().unwrap_or_default(),
                    message_id: None,
                    subagent_id: raw.subagent_id.clone(),
                    at: None,
                }
            }
        };
        FeedItem {
            id: raw.id,
            kind,
            seq: None,
        }
    }

    fn row_string(spec: &FeedRowSpec, items: &[FeedItem], live: Option<FeedItemId>) -> String {
        let ids = |ixs: &[usize]| {
            ixs.iter()
                .map(|&ix| items[ix].id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        match spec {
            FeedRowSpec::Edits { id, items: ixs } => {
                let members: Vec<EditCardMember<'_>> = ixs
                    .iter()
                    .map(|&ix| match &items[ix].kind {
                        FeedKind::Tool {
                            detail,
                            diff,
                            settled,
                            failed,
                            ..
                        } => EditCardMember {
                            id: items[ix].id,
                            detail: detail.as_deref(),
                            diff: diff.as_deref(),
                            settled: *settled,
                            failed: *failed,
                        },
                        _ => panic!("an edits row holds tool calls only"),
                    })
                    .collect();
                format!(
                    "card@{id}[{}]: {}",
                    ids(ixs),
                    render_edit_card(&edit_card(&members, live))
                )
            }
            FeedRowSpec::ToolRun { id, items: ixs } => format!("run@{id}[{}]", ids(ixs)),
            // EXP-948: no case of this fixture calls one of OUR tools, so the
            // row kind is here for exhaustiveness alone.
            FeedRowSpec::ExpRun { id, items: ixs } => format!("expRun@{id}[{}]", ids(ixs)),
            FeedRowSpec::Subagent {
                id, subagent_id, ..
            } => format!("subagent@{id}({subagent_id})"),
            FeedRowSpec::Ask { id, .. } => format!("ask@{id}"),
            FeedRowSpec::Single { id, item } => match &items[*item].kind {
                FeedKind::Tool { .. } => format!("tool@{id}"),
                FeedKind::UserMessage { .. } => format!("user@{id}"),
                FeedKind::ApiError { .. } => format!("api_error@{id}"),
                _ => format!("narration@{id}"),
            },
        }
    }

    fn project(case: &FixtureCase) -> Vec<String> {
        let items: Vec<FeedItem> = case.feed.iter().map(item_of).collect();
        let workflow_ids: Vec<&str> = case
            .feed
            .iter()
            .filter_map(|raw| raw.workflow_id.as_deref())
            .collect();
        let mut rows = Vec::new();
        match case.lane.as_deref() {
            Some(lane) => {
                group_subagent_row_specs_into(&items, case.start, lane, &workflow_ids, &mut rows)
            }
            None => group_feed_row_specs_into(&items, case.start, &workflow_ids, &mut rows),
        }
        rows.iter()
            .map(|spec| row_string(spec, &items, case.live))
            .collect()
    }

    #[test]
    fn every_fixture_case_projects_byte_exact() {
        for case in cases() {
            assert_eq!(
                project(&case),
                case.expected,
                "fixture case: {}",
                case.name
            );
        }
    }

    #[test]
    fn the_fixture_covers_a_split_a_live_row_a_stub_a_lane_and_a_window() {
        let names = cases()
            .iter()
            .map(|case| case.name.clone())
            .collect::<Vec<_>>()
            .join("\n");
        for needle in ["splits", "live", "failed", "subagent", "window"] {
            assert!(names.contains(needle), "the fixture covers `{needle}`");
        }
    }

    /// The grouping rule reads kind, tool kind and the workflow id — never
    /// `settled`, `failed` or the patch, so a card exists before any diff
    /// lands and a later `tool_update` can never re-split it.
    #[test]
    fn the_rule_reads_only_kind_tool_kind_and_workflow_id() {
        let tool = |tool_kind: Option<ToolKind>, call_id: Option<&str>| FeedItem {
            id: 1,
            kind: FeedKind::Tool {
                name: "Edit".to_string(),
                detail: None,
                subagent_id: None,
                call_id: call_id.map(str::to_string),
                tool_kind,
                settled: false,
                failed: false,
                diff: None,
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            },
            seq: None,
        };
        assert!(tool(Some(ToolKind::Edit), None).is_edit_call(&[]));
        assert!(tool(Some(ToolKind::Delete), None).is_edit_call(&[]));
        assert!(tool(Some(ToolKind::Move), None).is_edit_call(&[]));
        assert!(!tool(Some(ToolKind::Read), None).is_edit_call(&[]));
        assert!(!tool(None, None).is_edit_call(&[]));
        assert!(!tool(Some(ToolKind::Edit), Some("wf-1")).is_edit_call(&["wf-1"]));
        let prose = FeedItem {
            id: 2,
            kind: FeedKind::Narration {
                text: "x".to_string(),
                message_id: None,
                subagent_id: None,
                at: None,
            },
            seq: None,
        };
        assert!(!prose.is_edit_call(&[]));
    }
}

/// EXP-948 — our own MCP calls never hide, replayed through the REAL
/// projection.
///
/// `packages/domain-contract/fixtures/feed/exp-tool-groups.json` is the
/// contract: every client feeds it to ITS OWN row projection plus its group
/// caption and compares one list of row strings (web `agent-feed.test.ts`,
/// iOS, Android, and this). The reference projection lives in
/// `@exp/domain-contract`'s own test; here the rows come out of
/// [`group_feed_row_specs_from`] and [`group_subagent_row_specs_into`]
/// themselves, so the desktop's grouping cannot drift from the fixture.
#[cfg(test)]
mod exp_tool_group_fixture_tests {
    use super::*;
    use crate::exp_tool_group::exp_tool_group_caption;
    use serde::Deserialize;

    const CASES: &str =
        include_str!("../../../../../packages/domain-contract/fixtures/feed/exp-tool-groups.json");

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct FixtureItem {
        id: FeedItemId,
        kind: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        tool_kind: Option<String>,
        #[serde(default)]
        workflow_id: Option<String>,
        #[serde(default)]
        subagent_id: Option<String>,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        settled: bool,
        #[serde(default)]
        failed: bool,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        message: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct FixtureCase {
        name: String,
        feed: Vec<FixtureItem>,
        #[serde(default)]
        start: usize,
        #[serde(default)]
        lane: Option<String>,
        expected: Vec<String>,
    }

    fn cases() -> Vec<FixtureCase> {
        serde_json::from_str(CASES).expect("the Exponential-group fixture parses")
    }

    /// The fixture's `workflowId` rides the desktop's `call_id`, like the
    /// edit-card replay: a row IS a workflow call when the feed holds a card
    /// for its id, which is exactly what the field means.
    fn item_of(raw: &FixtureItem) -> FeedItem {
        let kind = match raw.kind.as_str() {
            "tool" => FeedKind::Tool {
                name: raw.name.clone().unwrap_or_default(),
                detail: raw.detail.clone(),
                subagent_id: raw.subagent_id.clone(),
                call_id: raw.workflow_id.clone(),
                tool_kind: raw.tool_kind.as_deref().and_then(ToolKind::parse),
                settled: raw.settled,
                failed: raw.failed,
                diff: None,
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            },
            "user_message" => FeedKind::UserMessage {
                text: raw.text.clone().unwrap_or_default(),
                subagent_id: raw.subagent_id.clone(),
                at: None,
            },
            "subagent" => FeedKind::Subagent {
                subagent_id: raw.subagent_id.clone().unwrap_or_default(),
                agent_type: "general-purpose".to_string(),
                status: SubagentStatus::Started,
                detail: None,
                title: None,
                workflow_id: None,
                tool_calls: None,
                at: None,
            },
            "api_error" => FeedKind::ApiError {
                message: raw.message.clone().unwrap_or_default(),
                error_type: None,
                subagent_id: raw.subagent_id.clone(),
            },
            other => {
                assert_eq!(other, "narration", "the fixture uses five kinds: this is the prose one");
                FeedKind::Narration {
                    text: raw.text.clone().unwrap_or_default(),
                    message_id: None,
                    subagent_id: raw.subagent_id.clone(),
                    at: None,
                }
            }
        };
        FeedItem {
            id: raw.id,
            kind,
            seq: None,
        }
    }

    fn row_string(spec: &FeedRowSpec, items: &[FeedItem]) -> String {
        let ids = |ixs: &[usize]| {
            ixs.iter()
                .map(|&ix| items[ix].id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        match spec {
            FeedRowSpec::ExpRun { id, items: ixs } => {
                let calls: Vec<_> = ixs
                    .iter()
                    .map(|&ix| items[ix].exp_tool_group_call())
                    .collect();
                format!(
                    "expRun@{id}[{}]: {}",
                    ids(ixs),
                    exp_tool_group_caption(&calls)
                )
            }
            FeedRowSpec::ToolRun { id, items: ixs } => format!("run@{id}[{}]", ids(ixs)),
            FeedRowSpec::Edits { id, items: ixs } => format!("card@{id}[{}]", ids(ixs)),
            FeedRowSpec::Subagent {
                id, subagent_id, ..
            } => format!("subagent@{id}({subagent_id})"),
            FeedRowSpec::Ask { id, .. } => format!("ask@{id}"),
            FeedRowSpec::Single { id, item } => match &items[*item].kind {
                FeedKind::Tool { .. } => format!("tool@{id}"),
                FeedKind::UserMessage { .. } => format!("user@{id}"),
                FeedKind::Subagent { .. } => format!("subagent@{id}"),
                FeedKind::ApiError { .. } => format!("api_error@{id}"),
                _ => format!("narration@{id}"),
            },
        }
    }

    fn project(case: &FixtureCase) -> Vec<String> {
        let items: Vec<FeedItem> = case.feed.iter().map(item_of).collect();
        let workflow_ids: Vec<&str> = case
            .feed
            .iter()
            .filter_map(|raw| raw.workflow_id.as_deref())
            .collect();
        let mut rows = Vec::new();
        match case.lane.as_deref() {
            Some(lane) => {
                group_subagent_row_specs_into(&items, case.start, lane, &workflow_ids, &mut rows)
            }
            None => group_feed_row_specs_into(&items, case.start, &workflow_ids, &mut rows),
        }
        rows.iter().map(|spec| row_string(spec, &items)).collect()
    }

    #[test]
    fn every_fixture_case_projects_byte_exact() {
        for case in cases() {
            assert_eq!(project(&case), case.expected, "fixture case: {}", case.name);
        }
    }

    #[test]
    fn the_fixture_covers_a_split_a_run_break_a_failure_a_lane_and_a_window() {
        let names = cases()
            .iter()
            .map(|case| case.name.clone())
            .collect::<Vec<_>>()
            .join("\n");
        for needle in ["splits", "single", "running", "failed", "subagent", "window"] {
            assert!(names.contains(needle), "the fixture covers `{needle}`");
        }
    }
    /// #EXP-1864 NOTICES: a quiet call (`Ended turn quietly`) is a row of
    /// its own, never joined into a tool run or an Exponential run, in the
    /// main feed and inside a lane; it classifies as prose (THE marker).
    #[test]
    fn a_notice_is_its_own_row_and_breaks_every_run() {
        let quiet = "mcp__exponential__exponential_session_self_quiet";
        let call = |id: FeedItemId, name: &str, lane: Option<&str>| {
            item_of(&FixtureItem {
                id,
                kind: "tool".into(),
                name: Some(name.into()),
                tool_kind: None,
                workflow_id: None,
                subagent_id: lane.map(str::to_string),
                detail: None,
                settled: true,
                failed: false,
                text: None,
                message: None,
            })
        };
        let items = vec![
            call(1, "Bash", None),
            call(2, quiet, None),
            call(3, "Read", None),
            call(4, quiet, None),
            call(5, quiet, None),
            call(6, "Grep", None),
        ];
        assert_eq!(items[1].notice(), Some("Ended turn quietly"));
        assert_eq!(items[1].class(), RowClass::Prose);
        assert!(!items[0].is_notice());
        let mut rows = Vec::new();
        group_feed_row_specs_into(&items, 0, &[], &mut rows);
        assert!(rows.iter().all(|row| matches!(row, FeedRowSpec::Single { .. })), "{rows:?}");
        assert_eq!(rows.len(), 6);
        let lane: Vec<FeedItem> = [(1, "Bash"), (2, quiet), (3, quiet), (4, "Read")]
            .into_iter()
            .map(|(id, name)| call(id, name, Some("sa")))
            .collect();
        group_subagent_row_specs_into(&lane, 0, "sa", &[], &mut rows);
        assert!(rows.iter().all(|row| matches!(row, FeedRowSpec::Single { .. })), "{rows:?}");
        assert_eq!(rows.len(), 4);
    }
}
