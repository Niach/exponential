//! EXP-746 — the ONE `SessionUpdate` → `ActivityEvent` path.
//!
//! Pure: no channels, no sockets, no clock beyond what the caller passes in,
//! so every adapter lane can test its frames against it with a fixture and a
//! `Vec`. Three rules the fillers must not soften:
//!
//! 1. **Everything on the wire is derived, redacted and capped.** ACP hands
//!    us `raw_input`, `raw_output` and `ToolCallContent::Diff` — real command
//!    strings and patch bodies. Forwarding any of them verbatim would leak
//!    strictly more to the relay (and thus web/iOS/Android) than the PTY path
//!    ever did. `Tool { detail }` is a derivation (path / pattern / first
//!    token / `input.description`), then `Redactor::redact`, then
//!    `truncate`/`truncate_marked` at the existing caps in UTF-8 BYTES.
//!    EXP-785/786 revised the "content stays local" half: a call's SETTLE
//!    (`completed`/`failed`) and an `edit` call's per-file diff now ALSO ride
//!    the wire as a `tool_update` log row — a unified diff BUILT here from
//!    old/new text, redacted, then cut on line boundaries to the contract's
//!    `toolDiffMaxLines`/`toolDiffMaxBytes`. Clients fold it into the tool
//!    row by id; the local ACP content (whole patches, command output)
//!    remains richer than the wire ever is.
//! 2. **Chunks coalesce.** ACP streams are ~100x denser than the 1 s
//!    transcript poll and the journal evicts at 2000 events / 4 MiB; narration
//!    and thought chunks coalesce by `message_id` and flush on idle or turn
//!    end, `ToolCallUpdate` publishes only on a SETTLE (never the pending →
//!    in-progress churn), and `config_state`/`usage`/`rate_limit` are
//!    latest-wins slots.
//! 3. **Question ids are ACP ids** (D3): `id` = the tool-call id for a
//!    permission, `<ask>#<n>` / `<ask>#submit` for an elicitation stepper, and
//!    `QuestionOption::key` is the ACP option id — never a keystroke.
//!
//! Every emit goes through [`emit`], which puts the SAME event on the wire
//! list and on the local list (as [`LocalFeedEvent::Activity`]) — the desktop
//! feed and the relay room are then the same stream by construction, and a
//! transcript replay (which has no relay room at all) renders identically.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    AvailableCommand, ContentBlock, ContentChunk, CreateElicitationRequest, ElicitationMode,
    ElicitationPropertySchema, PermissionOption, PermissionOptionKind, RequestPermissionRequest,
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOptions,
    SessionModeState, SessionNotification, SessionUpdate, StopReason, ToolCall, ToolCallContent,
    ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use serde_json::{Map, Value};
use wire::activity::{
    AGENT_TYPE_MAX, ANSWERS_MAX, ANSWER_MAX, ID_MAX, NARRATION_MAX, OPTION_DESCRIPTION_MAX,
    OPTION_LABEL_MAX, QUESTION_HEADER_MAX, QUESTION_TEXT_MAX, TOOL_DETAIL_MAX, TOOL_NAME_MAX,
};
use wire::frames::CompactionPhase;
use wire::frames::{ActivityEvent, QuestionOption, ToolKind as WireToolKind, ToolUpdateStatus};

use crate::command_head::command_head;
use crate::wire;

use super::host_tools::{HostTools, CODEMODE_SERVER_NAME};
use super::reply::{ReplyCard, ReplyOption, SubagentRow, SubagentRowStatus};
use super::local::{
    EnginePhase, LocalFeedEvent, PlanEntryPriorityView, PlanEntryStatusView, PlanEntryView,
    SubagentEdge, SubagentEdgeStatus, ToolCardKind, ToolCardStatus,
};

/// How long a coalescer holds a partial message before [`Mapper::flush`]
/// publishes it. A turn end flushes unconditionally, so this only bounds the
/// gap INSIDE a turn (rule 2).
/// The server's cap on one Conversation message body (contract
/// `sessionsSend.messageBodyMax`); a turn's reply is cut to it.
pub const REPLY_BODY_MAX: usize = 65536;

/// How often a live turn's working token count republishes, at most
/// (contract `steerWorking.tokenTickMs`).
pub const WORKING_TOKEN_TICK_MS: u64 = 2000;

/// The cap on a workflow's free text (contract `steerWorking.previewMax`).
pub const WORKING_PREVIEW_MAX: usize = 160;

/// The neutral line an empty turn leaves (contract `session-chat.json`
/// `copy.emptyTurn`; `{reason}` = the ACP stop reason).
pub const EMPTY_TURN_NOTICE: &str = "The agent ended its turn without a reply (stop: {reason})";

pub const FLUSH_IDLE: Duration = Duration::from_millis(250);

/// How long a started compaction may stay open before the mapper closes it
/// itself. EXP-969: mirrors the clients' own backstop — `steer::feed::
/// COMPACTION_TIMEOUT` and web `COMPACTION_TIMEOUT_MS` (180s, moved in
/// lockstep) — so the device never holds the queue gate shut longer than the
/// strip a viewer is looking at.
pub const COMPACTION_MAX: Duration = Duration::from_secs(180);

/// How many ANSWERED asks the mapper keeps for re-ack (EXP-766). A long
/// unattended run answers thousands of permissions; each one held its options
/// and, for a form, its whole field map for the rest of the session.
pub const ANSWERED_ASKS_MAX: usize = 64;

/// How many SETTLED tool calls keep their title/kind row. A settled call still
/// gets trailing content-only updates (codex's `outputDelta` lands after the
/// call reports completed), and those inherit their title and kind from this
/// table, so the row outlives the settle and is evicted oldest-first instead.
pub const SETTLED_TOOLS_MAX: usize = 256;

/// The `_meta` key an adapter stamps a subagent edge under (see
/// [`SubagentEdge`]).
pub use super::local::{
    BACKGROUND_TASKS_META_KEY, COMPACTION_TRIGGER_META_KEY, INJECTED_PROMPT_META_KEY,
    SUBAGENT_ID_META_KEY, SUBAGENT_META_KEY, TOOL_DETAIL_META_KEY, TOOL_KIND_META_KEY,
    TURN_META_KEY, TURN_TOKENS_META_KEY, TURN_WRITING_META_KEY, WORKFLOW_META_KEY,
};

/// Everything the mapper needs that is constant for a session.
pub struct MapperConfig {
    /// Session secrets (installation token, the `expu_` personal key) plus the
    /// static patterns — every wire string passes through it. Shared
    /// (`SessionCtx.redactor`) so the lifecycle's `diff` ticker masks with the
    /// SAME secret set as the mapper (REV2-17).
    pub redactor: Arc<wire::activity::Redactor>,
    /// The worktree, for relativizing tool-call paths.
    pub cwd: std::path::PathBuf,
    /// Keys the command catalog and the codex sigil guard.
    pub agent: wire::activity::SessionAgent,
    /// Seed for `wire::activity::synthetic_question_id` when the agent stamps no id.
    pub session_seed: String,
    /// EXP-1426: the host's own tools (Exponential: its MCP surface and the
    /// code-mode server), [`super::host_tools::NoHostTools`] for none.
    pub host_tools: Arc<dyn HostTools>,
}

/// One mapping step's output. Wire events go to the relay through the
/// [`super::sink::EventSink`]; local events go to the host's `LocalSink`;
/// the two flags drive `sessions.needs_input` (EXP-214) and
/// `steer::TurnSignal`.
#[derive(Default)]
pub struct MapOut {
    pub wire: Vec<wire::frames::ActivityEvent>,
    /// EXP-873: the ids of the `queue` entries this step saw the agent take
    /// in (its replay of a message the host sent mid-turn) — the host drops
    /// them from its queue and republishes the slot BEFORE these events go
    /// out, so no client shows a message in the bar and as a row at once.
    pub consumed: Vec<String>,
    pub local: Vec<LocalFeedEvent>,
    pub needs_input: Option<bool>,
    pub idle: Option<bool>,
    /// EXP-804: a CHANGE to the agent's usage wall — `Some(Some(..))` hit
    /// one, `Some(None)` cleared it, `None` said nothing about it. Nested
    /// exactly like `needs_input`'s `Option<bool>`: the outer layer is "did
    /// this step speak", the inner one is the value.
    pub blocked: Option<Option<wire::activity::SessionBlocked>>,
    /// EXP-905: the agent's conversation name CHANGED to this (already
    /// normalised). Never a clear: a `null` title says nothing here.
    pub agent_title: Option<String>,
    /// EXP-1051: a `context_layout` frame with a MEASURED `base` just went
    /// out — `(tokens, model)`. The host records it on `runs.json`
    /// (Exponential: `engine::lifecycle::record_context_base`) so the NEXT resume of this
    /// conversation can draw its bar before its first request lands. A
    /// carried base is recorded again too: re-writing the same number is
    /// free, and the record is the only place it survives a restart.
    pub context_base: Option<(u64, String)>,
    /// EXP-1292: what this step adds to the Conversation (`messages` rows
    /// with `author_kind = agent`), in order — a turn's final reply text at
    /// its close, a question/plan card when the agent asks, a subagent card
    /// when one completes, a picture the agent showed. The host posts them
    /// through ONE ordered worker (`sessions.reply`); the wire events above
    /// stay the live layer.
    pub replies: Vec<Reply>,
    /// EXP-1731: the CLI subagent edges this step saw, as their child
    /// session rows (`sessions.subagent`), in order — one per
    /// started/completed/duplicate edge of a LIVE session (never a history
    /// replay's), never per attributed tool call. The host posts them on
    /// the same ordered worker as [`MapOut::replies`].
    pub subagents: Vec<SubagentRow>,
    /// #EXP-2069 (`chat-express.json` `failureNoteCases`): set on a live
    /// turn's close: the turn's MAIN-lane narration texts in order, one per
    /// message (its pieces joined, subagent lanes never). The host reads its
    /// failed Express blocks off them ([`super::host::RunBackend::turn_note`]).
    pub turn_texts: Option<Vec<String>>,
}

/// #EXP-2069: the most messages one turn's failure note reads.
const TURN_TEXTS_MAX: usize = 256;

/// EXP-1731: the server's cap on a subagent row's summary
/// (`sessions.subagent{summary}`, ≤ 4000).
pub const SUBAGENT_SUMMARY_MAX: usize = 4000;

/// EXP-1292: one agent row for the Conversation — `sessions.reply`'s input.
/// `body` is the turn's final message (empty beside a card).
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub body: String,
    pub card: Option<ReplyCard>,
}

impl Reply {
    fn text(body: String) -> Reply {
        Reply { body, card: None }
    }

    fn card(card: ReplyCard) -> Reply {
        Reply {
            body: String::new(),
            card: Some(card),
        }
    }
}

/// EXP-1292: an answered question card mapped back onto the engine's open
/// ask — the same [`wire::activity::RemoteAnswer`] a relay `answer` frame carries.
/// (EXP-1280: plan cards are tool-posted now and answered by the device as
/// the next turn, never through an open ask.)
#[derive(Clone, Debug, PartialEq)]
pub struct CardAnswer {
    pub answer: wire::activity::RemoteAnswer,
}

/// Identifies one parked ask so an inbound `answer` frame can find the ACP
/// `Responder` it must resolve. `question_id` is what every client echoes
/// back; `ask_id` is set only for an elicitation stepper's steps.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PendingAskKey {
    pub question_id: String,
    pub ask_id: Option<String>,
}

impl PendingAskKey {
    /// The key the HOST parks the ACP `Responder` under: one responder per
    /// ELICITATION (all its steps resolve the same request), one per
    /// permission.
    pub fn responder_key(&self) -> &str {
        self.ask_id.as_deref().unwrap_or(&self.question_id)
    }
}

/// What the host should do with the parked `Responder` for an answer.
#[derive(Clone, Debug, PartialEq)]
pub enum AnswerDecision {
    /// Resolve a `session/request_permission` with this ACP option id.
    Permission { option_id: String },
    /// Record one elicitation step. `submit` = this was the final step, so
    /// the form goes back as `ElicitationAction::Accept`.
    Elicitation {
        fields: serde_json::Value,
        submit: bool,
    },
    /// #NEW-146: THE elicitation card answered whole (accept with its
    /// content, decline, cancel).
    ElicitationCard(super::elicitation_card::ElicitationReply),
    /// Already answered — re-ack only, never re-resolve (EXP-374).
    ReAck,
    /// Nothing is parked under that key; the answer is dropped.
    Unknown,
}

/// The stateful half: chunk coalescers, the tool table, the subagent table,
/// compaction state and the pending-ask registry.
pub struct Mapper {
    config: MapperConfig,
    /// Agent message chunks, coalesced by `message_id`.
    message: Coalescer,
    /// Agent THOUGHT chunks — a separate buffer so a thought never merges
    /// into the visible answer.
    thought: Coalescer,
    /// User message chunks (an agent replaying what it was sent).
    user: Coalescer,
    /// Prompts the HOST already published as `user_message` (it sends them,
    /// so it need not wait for an echo): an agent that replays the user's
    /// message (claude's `--replay-user-messages`) is deduped against this.
    /// EXP-1098: ONE entry per prompt, holding every spelling its replay may
    /// carry — the announced text and, for a prompt with images, the
    /// localized `Image #N: <path>` text the agent actually received. Any
    /// one of them matching retires the whole entry.
    pending_echoes: std::collections::VecDeque<Vec<String>>,
    /// EXP-873: prompts the host sent MID-TURN and has NOT published yet —
    /// the `queue` bar's `sent` lines. The agent's replay of one is the
    /// moment it took the message in (claude inserts it at its next tool
    /// boundary), so the replay itself becomes the `user_message` row and
    /// the host is told to drop the bar entry (`MapOut::consumed`).
    pending_deliveries: std::collections::VecDeque<PendingDelivery>,
    /// EXP-1342: the mid-turn messages of the CURRENT turn whose replay
    /// already became their row. A Stop moves them (with the still-awaited
    /// ones) into `cancelled_deliveries`; the turn's end forgets them.
    delivered_this_turn: Vec<PendingDelivery>,
    /// EXP-1342: mid-turn messages a Stop settled — either already a row
    /// (`delivered_this_turn`) or handed back to the composer by every
    /// client (the queue frame emptied). The CLI may still replay one around
    /// its `interrupt{cancel_queued}` — on receipt, and again when the next
    /// turn dequeues it — and each such replay used to paint a second,
    /// identical row. A replay matching one is swallowed until the next
    /// turn that completes without a Stop. Bounded at `QUEUE_MAX`.
    cancelled_deliveries: std::collections::VecDeque<PendingDelivery>,
    /// EXP-1342: every spelling of the last main-lane user row, cleared by
    /// any agent output (narration, a thought, a tool call). A replay that
    /// matches it with nothing from the agent in between is the same message
    /// played back twice — never a second row.
    last_user_row: Option<Vec<String>>,
    tools: HashMap<String, ToolState>,
    /// Settled tool calls in settle order, evicted past [`SETTLED_TOOLS_MAX`].
    settled_tools: std::collections::VecDeque<String>,
    subagents: HashMap<String, String>,
    /// EXP-748: attributed tool calls per live subagent. The completed edge
    /// reports the total, so a viewer whose replay lost the individual rows
    /// (the journal drops them first) still captions "N tool calls".
    subagent_tool_calls: HashMap<String, u32>,
    /// EXP-773: subagents whose STARTING prompt has already been seen. A
    /// subagent's first user turn IS the prompt the Task tool call already
    /// says, so it is dropped instead of published twice.
    subagent_prompts_seen: std::collections::HashSet<String>,
    /// EXP-927: the task list last put on the wire — the `task_list` slot's
    /// dedupe (`None` = never published).
    task_list: Option<Vec<wire::frames::TaskListEntry>>,
    permissions: HashMap<String, PermissionAsk>,
    elicitations: HashMap<String, ElicitationAsk>,
    /// question id → which ask owns it (a stepper registers one per step).
    questions: HashMap<String, AskRef>,
    /// EXP-766: answered asks in answer order. An answered ask is kept only
    /// so a re-tap can re-ack it (EXP-374), so the oldest are evicted past
    /// [`ANSWERED_ASKS_MAX`]; unanswered asks are NEVER evicted.
    answered_asks: std::collections::VecDeque<RetiredAsk>,
    /// The live `config_state` snapshot — always published WHOLE (D4).
    config_state: ConfigSnapshot,
    /// EXP-758: the last snapshot of each latest-wins slot that actually went
    /// out. One `set_config` used to publish two identical `config_state`
    /// frames and one `set_mode` three (the request's answer, the engine's
    /// own mirror, the agent's echo of it), which every client then re-rendered
    /// and the journal stored. An identical re-emit says nothing.
    last_config_state: Option<ActivityEvent>,
    last_usage: Option<ActivityEvent>,
    /// EXP-1051: the `context_layout` slot's last published frame. The
    /// adapters publish it once per conversation, but a resume and a
    /// `/clear` both re-arm them — an identical re-emit is not news.
    last_context_layout: Option<ActivityEvent>,
    /// EXP-784: the rate-limit slot's last published snapshot.
    last_rate_limit: Option<ActivityEvent>,
    /// EXP-905: the agent's conversation name as last reported (normalised),
    /// so an identical re-report is not a change.
    agent_title: Option<String>,
    /// EXP-848: the turn slot as last published. Deduped like the others — a
    /// second `ended` for the same turn says nothing.
    turn_state: wire::frames::TurnState,
    /// EXP-1224: who holds the turn slot open. The HOST's prompt (opened by
    /// [`Mapper::set_turn`] when it sends one, closed by [`Mapper::on_stop`])
    /// and the AGENT's own continuation (claude runs a turn nobody prompted
    /// after a background task's notification: [`TURN_META_KEY`], or the
    /// output-while-ended fallback) each hold it; the slot reads `ended` only
    /// once neither does. Before this, a prompt's completion ended the turn
    /// while the continuation it raced kept streaming, and every client read
    /// the working run as "Done".
    prompt_turn_open: bool,
    continuation_open: bool,
    /// EXP-1224: the session is LIVE — the host seeded the slot. Before the
    /// seed every update is history (a `session/load` replay), and history
    /// must never move the turn slot.
    turn_live: bool,
    /// EXP-850 §5: the current turn's start (unix ms) and the tokens it has
    /// produced, plus when the growing count was last republished — the ONE
    /// exception to the slot's identical-edge dedupe.
    turn_started_at: Option<i64>,
    turn_tokens: u64,
    turn_tokens_published_at: Option<Instant>,
    /// EXP-1501: the tool call whose input is streaming (`turn.writing`).
    turn_writing: Option<wire::frames::TurnWriting>,
    /// Its adapter id, so a re-send keeps the stream's own clock.
    turn_writing_id: Option<String>,
    /// EXP-850 §2/§3: the last snapshot of each new latest-wins slot that
    /// actually went out — an identical re-emit says nothing, exactly like
    /// `config_state`.
    last_background_tasks: Option<ActivityEvent>,
    /// EXP-1324: when the engine first saw each LISTED background task (unix
    /// ms), by task id — the wire's `startedAt`. Pruned to the current list.
    background_seen: HashMap<String, i64>,
    /// EXP-1324: the thoughts open right now, one per lane (main = `None`
    /// subagent). `started` went out; `ended` goes when the lane moves on.
    open_thoughts: Vec<OpenThought>,
    /// Keyed by workflow id and kept in first-appearance order, capped at
    /// [`wire::frames::JOURNAL_WORKFLOW_CAP`] like every other fold of this
    /// slot (the journal, the relay room, the local feed) — a mapper lives
    /// for the whole run and a map that only grows is a leak.
    last_workflows: Vec<(String, ActivityEvent)>,
    compacting_since: Option<Instant>,
    /// Disambiguates two synthetic ids whose text is identical.
    ordinal: u32,
    /// EXP-1292: the turn's LAST top-level assistant message so far (raw;
    /// redacted and capped once, at the close) — the Conversation's reply.
    /// A new `message_id`, a main-lane tool call, question or user message
    /// starts it over; a turn start clears it.
    turn_reply: String,
    turn_reply_id: Option<String>,
    /// #EXP-2069: every main-lane message of the turn so far, `(message id,
    /// text)`, in order ([`MapOut::turn_texts`] at the close).
    turn_texts: Vec<(Option<String>, String)>,
    /// #FEED-277: the main lane's last tool call was
    /// `exponential_session_self {op: "quiet"}` (nothing to say): prose
    /// after it is filler ("No text."), never the turn's reply.
    quiet_answered: bool,
    /// What the turn's tool calls returned (their text content, the newest
    /// [`TOOL_OUTPUTS_MAX`]): a reply that only repeats one (`{"ok": true}`
    /// echoed back) is no reply.
    tool_outputs: std::collections::VecDeque<String>,
    /// FEED-153: the turn's `session/prompt` failed ([`Mapper::on_turn_error`]):
    /// a turn that ends with nothing said replies the error instead.
    turn_error: Option<String>,
    /// S-3: the turn produced something of its own (prose, a thought, a tool
    /// call, a plan, an ask). A turn that closes with none of it and no error
    /// leaves the empty-turn notice instead of nothing.
    turn_output: bool,
    /// S-3: the ACP `stopReason` of the prompt that closed the turn (logged
    /// and named in the empty-turn notice).
    turn_stop: Option<StopReason>,
    /// EXP-1418: the last turn to close was cut by an interrupt (a Stop,
    /// the stall watchdog): its turn-end report says `interrupted`.
    last_turn_interrupted: bool,
    /// EXP-1292: the subagent/picture cards already posted (`subagent:<id>`,
    /// `picture:<tool id>`), so a history reload re-streaming the same
    /// edges never posts one twice.
    carded: std::collections::HashSet<String>,
}

#[derive(Default)]
struct ConfigSnapshot {
    /// EXP-877: the live option list. EXP-772 emptied it (the mid-session
    /// model/effort/fast pickers went), and EXP-877 brought back exactly ONE
    /// entry — the `model` VALUE, so a viewer can say which model the run is
    /// on. Nothing here is a menu: the adapters publish a value with no
    /// `values`, switching is the `/model <alias>` prompt.
    options: Vec<wire::frames::ConfigOption>,
    current_mode: Option<String>,
    modes: Option<Vec<wire::frames::ConfigMode>>,
    commands: Option<Vec<wire::frames::ConfigCommand>>,
}

struct ToolState {
    title: String,
    kind: ToolKind,
    /// EXP-895: what an `execute` call has printed so far, accumulated from
    /// its `ToolCallContent::Content` blocks and published ONCE on the settle.
    /// Bounded as it grows ([`Mapper::note_tool_output`]) — a `bun install`
    /// writes megabytes and only its tail is ever sent.
    output: String,
    /// Lines [`Mapper::note_tool_output`] already dropped off the FRONT of
    /// `output`, so the settle's marker counts them too.
    output_dropped: usize,
    /// EXP-920: the call's ACP `raw_input`, kept ONLY for an Exponential MCP
    /// call — the settle's preview reads the `$`-rooted spec terms off it
    /// (`pr_open` answers with a url, the input named the issue) — and
    /// (EXP-1279) a code-mode `exec`, whose settle publishes the script and
    /// finds its call log by it. `None` for every other tool, so a `Read` of
    /// a megabyte file costs nothing here.
    raw_input: Option<Value>,
}

struct PermissionAsk {
    /// (option key, label) in published order — the answer's labels come
    /// from here so `question_resolved` reads like the card did.
    options: Vec<(String, String)>,
    /// #EXP-1561: the option a DISMISSED card picks (the first
    /// `reject_once`, else `reject_always`); `None` = the ask has no reject.
    reject: Option<String>,
    answered: bool,
}

struct ElicitationAsk {
    /// #NEW-146: THE elicitation card's request (`elicitation_card::
    /// card_request`): a third-party MCP server's ask, ONE card (no steps)
    /// answered whole with accept / decline / cancel.
    card: Option<Value>,
    steps: Vec<ElicitStep>,
    /// The step a fresh answer applies to; `steps.len()` = the submit step.
    current: usize,
    fields: Map<String, Value>,
    answered: bool,
    message: String,
}

struct ElicitStep {
    property: String,
    text: String,
    /// The property's title when it is not already the card text.
    header: Option<String>,
    options: Vec<QuestionOption>,
    multi_select: bool,
    kind: StepKind,
    /// A free-text sibling folded into this step (claude's
    /// `question_<n>_custom`): the card grows a "Type something." row and a
    /// typed answer lands on THIS property instead of the choice.
    custom_property: Option<String>,
}

/// How a step's answer is folded back into the elicitation's `content` map.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Text,
    Bool,
    Integer,
    Number,
    Strings,
}

enum AskRef {
    Permission(String),
    Elicitation(String),
}

/// EXP-873: one message the host handed to the agent mid-turn, awaiting the
/// agent's replay of it. `agent_text` is what the agent received (EXP-825:
/// image embeds localized into an `Image #N:` manifest), `announce` the text
/// the row shows — the person's own words.
struct PendingDelivery {
    id: String,
    agent_text: String,
    announce: String,
    /// EXP-1342 rfix: a cancelled entry whose text the person sent AGAIN
    /// (`on_prompt` armed its echo): spent by the first replay it swallows,
    /// never kept alive past it.
    resent: bool,
}

impl PendingDelivery {
    /// Whether a replay's text is this message under either spelling.
    fn matches(&self, text: &str) -> bool {
        self.agent_text == text || self.announce.trim() == text
    }

    /// Every spelling a replay of this message may carry.
    fn spellings(&self) -> Vec<String> {
        let mut spellings = vec![self.announce.trim().to_string()];
        if self.agent_text != spellings[0] {
            spellings.push(self.agent_text.clone());
        }
        spellings
    }
}

/// An ask that has been answered (or cancelled), queued for eviction.
enum RetiredAsk {
    Permission(String),
    Elicitation(String),
}

/// The chunk coalescer of rule 2: one buffer per `message_id`, flushed when
/// the id changes, when the turn ends, or after [`FLUSH_IDLE`].
#[derive(Default)]
struct Coalescer {
    message_id: Option<String>,
    /// EXP-773: the subagent every chunk of the buffered message belongs to.
    /// A change of owner is a message boundary like a new id.
    subagent_id: Option<String>,
    buf: String,
    since: Option<Instant>,
}

/// EXP-1324: one thought in flight — the id its `started` edge carried, the
/// agent message it belongs to (a new message id is a new thought), its lane
/// and when it opened (the `ended` edge's `durationMs`).
struct OpenThought {
    id: String,
    message_id: Option<String>,
    subagent_id: Option<String>,
    since: Instant,
}

/// One coalesced message, with the identity every event it produces carries:
/// the agent's `messageId` (EXP-772, the clients' merge key) and the subagent
/// it belongs to (EXP-773).
struct Flushed {
    text: String,
    message_id: Option<String>,
    subagent_id: Option<String>,
}

impl Coalescer {
    /// Returns the text of a buffer that has to flush BEFORE this chunk (a
    /// new `message_id` starts a new message).
    ///
    /// EXP-758: an ID-LESS chunk is a WHOLE message everywhere the adapters
    /// produce one (an agent's error narration and notices, codex's
    /// `codex error:` lines, claude's usage markdown): every streamed delta
    /// carries an id. Two of them
    /// in one flush window used to glue into
    /// `error: …error: …`, so they are SEPARATED by a
    /// newline instead. Deliberately not a hard boundary: an agent that
    /// streams id-less deltas would then publish one feed row per delta,
    /// which is the far worse failure.
    fn push(
        &mut self,
        message_id: Option<String>,
        subagent_id: Option<String>,
        text: &str,
    ) -> Option<Flushed> {
        let boundary = (self.message_id != message_id || self.subagent_id != subagent_id)
            && !self.buf.is_empty();
        let flushed = boundary.then(|| Flushed {
            text: std::mem::take(&mut self.buf),
            message_id: self.message_id.clone(),
            subagent_id: self.subagent_id.clone(),
        });
        let separate = message_id.is_none()
            && self.message_id.is_none()
            && !self.buf.is_empty()
            && !self.buf.ends_with('\n')
            && !text.starts_with('\n');
        self.message_id = message_id;
        self.subagent_id = subagent_id;
        if separate {
            self.buf.push('\n');
        }
        self.buf.push_str(text);
        self.since = Some(Instant::now());
        flushed
    }

    /// EXP-846: does this buffer belong to `subagent_id`'s lane? An EMPTY
    /// buffer belongs to every lane (flushing it emits nothing), so callers
    /// can ask without a second is-empty check.
    fn is_scope(&self, subagent_id: Option<&str>) -> bool {
        self.buf.is_empty() || self.subagent_id.as_deref() == subagent_id
    }

    fn take(&mut self) -> Option<Flushed> {
        self.since = None;
        let message_id = self.message_id.take();
        let subagent_id = self.subagent_id.take();
        (!self.buf.is_empty()).then(|| Flushed {
            text: std::mem::take(&mut self.buf),
            message_id,
            subagent_id,
        })
    }

    /// Take only if the buffer has been quiet for [`FLUSH_IDLE`].
    fn take_if_idle(&mut self) -> Option<Flushed> {
        match self.since {
            Some(since) if since.elapsed() >= FLUSH_IDLE => self.take(),
            _ => None,
        }
    }
}

/// Put one event on BOTH streams: the relay's and the host's local feed.
/// `tool_call_id` names the ACP tool call the event belongs to so the desktop
/// can hang a diff/output card off the feed row this appends.
/// S-3: an ACP `stopReason` as its wire spelling (`end_turn`, `refusal`, …).
fn stop_reason_name(stop: StopReason) -> String {
    serde_json::to_value(stop)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{stop:?}"))
}

fn emit(out: &mut MapOut, event: ActivityEvent, tool_call_id: Option<String>) {
    out.local.push(LocalFeedEvent::Activity {
        event: event.clone(),
        tool_call_id,
    });
    out.wire.push(event);
}

impl Mapper {
    pub fn new(config: impl Into<MapperConfig>) -> Self {
        Self {
            config: config.into(),
            message: Coalescer::default(),
            thought: Coalescer::default(),
            user: Coalescer::default(),
            pending_echoes: std::collections::VecDeque::new(),
            pending_deliveries: std::collections::VecDeque::new(),
            delivered_this_turn: Vec::new(),
            cancelled_deliveries: std::collections::VecDeque::new(),
            last_user_row: None,
            tools: HashMap::new(),
            settled_tools: std::collections::VecDeque::new(),
            subagents: HashMap::new(),
            subagent_tool_calls: HashMap::new(),
            subagent_prompts_seen: std::collections::HashSet::new(),
            task_list: None,
            permissions: HashMap::new(),
            elicitations: HashMap::new(),
            questions: HashMap::new(),
            answered_asks: std::collections::VecDeque::new(),
            config_state: ConfigSnapshot::default(),
            last_config_state: None,
            last_usage: None,
            last_context_layout: None,
            last_rate_limit: None,
            agent_title: None,
            turn_state: wire::frames::TurnState::default(),
            prompt_turn_open: false,
            continuation_open: false,
            turn_live: false,
            turn_started_at: None,
            turn_tokens: 0,
            turn_tokens_published_at: None,
            turn_writing: None,
            turn_writing_id: None,
            last_background_tasks: None,
            background_seen: HashMap::new(),
            open_thoughts: Vec::new(),
            last_workflows: Vec::new(),
            compacting_since: None,
            ordinal: 0,
            turn_reply: String::new(),
            turn_reply_id: None,
            turn_texts: Vec::new(),
            quiet_answered: false,
            tool_outputs: std::collections::VecDeque::new(),
            turn_error: None,
            turn_output: false,
            turn_stop: None,
            last_turn_interrupted: false,
            carded: std::collections::HashSet::new(),
        }
    }

    /// The session's constants (redactor, cwd, agent, seed).
    pub fn config(&self) -> &MapperConfig {
        &self.config
    }

    /// Whether the call `id`'s `raw_input` is retained (only a host tool's
    /// and a code-mode exec's are, for their settle); `None` = no such call.
    pub fn retains_input(&self, id: &str) -> Option<bool> {
        self.tools.get(id).map(|state| state.raw_input.is_some())
    }

    /// Redact, then truncate at `max` UTF-8 bytes — the order rule 1 fixes
    /// (a truncation that cut a secret in half would leave the head of it on
    /// the wire).
    fn clean(&self, text: &str, max: usize) -> String {
        wire::activity::truncate(&self.config.redactor.redact(text), max)
    }

    /// Same, but marks the cut (`[truncated]`) for text a human reads whole:
    /// a plan body, a question.
    fn clean_marked(&self, text: &str, max: usize) -> String {
        wire::activity::truncate_marked(&self.config.redactor.redact(text), max)
    }

    /// The main path: one `session/update` notification.
    pub fn on_update(&mut self, notification: &SessionNotification, out: &mut MapOut) {
        // An adapter stamps its `_meta` on whichever carrier is natural to it:
        // the notification (claude, whose edges ride no-op patches) or the
        // update itself (codex, whose edges ride the subagent's own card).
        if let Some(edge) = notification
            .meta
            .as_ref()
            .and_then(SubagentEdge::from_meta)
            .or_else(|| update_meta(&notification.update).and_then(SubagentEdge::from_meta))
        {
            self.on_subagent(&edge, out);
        }
        // EXP-850 §2/§3: the two new latest-wins slots ride `_meta` on
        // whichever notification the adapter had to hand (claude uses a no-op
        // `session_info_update`, like the rate-limit slot). Read HERE rather
        // than in one update arm so an adapter may hang them off any carrier.
        if let Some(tasks) = notification
            .meta
            .as_ref()
            .and_then(|meta| meta.get(BACKGROUND_TASKS_META_KEY))
            .cloned()
        {
            self.emit_background_tasks(tasks, out);
        }
        if let Some(workflow) = notification
            .meta
            .as_ref()
            .and_then(|meta| meta.get(WORKFLOW_META_KEY))
            .cloned()
        {
            self.emit_workflow(workflow, out);
        }
        // EXP-1224: the agent's own turn edge (claude's continuation), read
        // BEFORE the token count it may ride beside, so a count for the new
        // turn lands on the new turn.
        if let Some(state) = notification
            .meta
            .as_ref()
            .and_then(|meta| meta.get(TURN_META_KEY))
            .and_then(|turn| turn.get("state"))
            .and_then(Value::as_str)
        {
            match state {
                "started" => self.on_agent_turn(wire::frames::TurnState::Started, out),
                "ended" => self.on_agent_turn(wire::frames::TurnState::Ended, out),
                _ => {}
            }
        }
        if let Some(tokens) = notification
            .meta
            .as_ref()
            .and_then(|meta| meta.get(TURN_TOKENS_META_KEY))
            .and_then(Value::as_u64)
        {
            // EXP-1224 (C): thinking tokens are model output.
            if tokens > 0 {
                self.reopen_on_output(out);
            }
            self.note_turn_tokens(tokens, out);
        }
        // EXP-1501: a tool call's input streaming (or done streaming).
        if let Some(writing) = notification
            .meta
            .as_ref()
            .and_then(|meta| meta.get(TURN_WRITING_META_KEY))
        {
            self.note_turn_writing(writing, out);
        }
        // EXP-1051: the context-layout slot, on the same carrier as the
        // rate-limit one (a no-op `session_info_update`) and read here for
        // the same reason — the adapter picks whichever notification it has.
        if let Some(slot) = notification
            .meta
            .as_ref()
            .and_then(|meta| meta.get(super::context_layout::CONTEXT_LAYOUT_META_KEY))
            .cloned()
        {
            self.emit_context_layout(slot, out);
        }
        // EXP-773: prose and human turns are scoped to their subagent the same
        // way tool calls are — off the chunk's own `_meta`, else the carrying
        // notification's.
        let chunk_subagent = notification
            .meta
            .as_ref()
            .and_then(subagent_id_from_meta)
            .or_else(|| update_meta(&notification.update).and_then(subagent_id_from_meta))
            .map(|id| wire::activity::truncate(&id, ID_MAX));
        // EXP-772: a prompt the ADAPTER typed for the user (`/clear`, the plan
        // hand-off). It is not a human turn, so it publishes nothing — it only
        // arms the echo dedupe the CLI's replay of it will hit.
        if let SessionUpdate::UserMessageChunk(chunk) = &notification.update {
            if notification
                .meta
                .as_ref()
                .and_then(|meta| meta.get(INJECTED_PROMPT_META_KEY))
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                self.arm_echo(&chunk_text(chunk));
                return;
            }
        }
        // The three coalescers join chunks of ONE message each; a chunk of
        // another kind ends whatever the other two hold, so a replay (or any
        // burst inside one flush window) keeps its user → thought → message
        // interleaving instead of grouping by kind at the next flush.
        if matches!(
            &notification.update,
            SessionUpdate::AgentMessageChunk(_)
                | SessionUpdate::AgentThoughtChunk(_)
                | SessionUpdate::ToolCall(_)
                | SessionUpdate::ToolCallUpdate(_)
                | SessionUpdate::Plan(_)
        ) {
            self.turn_output = true;
        }
        match &notification.update {
            SessionUpdate::UserMessageChunk(chunk) => {
                self.flush_message(out);
                self.flush_thought(out);
                self.close_thought(chunk_subagent.as_deref(), out);
                // EXP-873: an id-less USER chunk is a whole message (the
                // adapters never stream a user message as deltas — claude
                // replays each one as one entry, and its interrupt marker is
                // an entry of its own), so it never joins the one before it:
                // two replays inside one flush window used to glue into a
                // single row that matched neither their echoes nor the
                // interrupt filter.
                if message_id(chunk).is_none() {
                    self.flush_user(out);
                }
                if let Some(flushed) =
                    self.user.push(message_id(chunk), chunk_subagent, &chunk_text(chunk))
                {
                    self.emit_user(&flushed, out);
                }
            }
            SessionUpdate::AgentMessageChunk(chunk) => {
                // EXP-1224 (C): narration is model output, main lane or a
                // subagent's.
                if !chunk_text(chunk).trim().is_empty() {
                    self.reopen_on_output(out);
                }
                self.flush_user(out);
                if !chunk_text(chunk).trim().is_empty() {
                    self.last_user_row = None;
                }
                self.flush_thought(out);
                self.close_thought(chunk_subagent.as_deref(), out);
                if let Some(flushed) =
                    self.message.push(message_id(chunk), chunk_subagent, &chunk_text(chunk))
                {
                    self.emit_narration(&flushed, out);
                }
            }
            SessionUpdate::AgentThoughtChunk(chunk) => {
                let text = chunk_text(chunk);
                // Recent models stream signature-only thinking blocks: an
                // empty thought is not a thought.
                if text.trim().is_empty() {
                    return;
                }
                self.reopen_on_output(out);
                self.flush_user(out);
                self.last_user_row = None;
                self.flush_message(out);
                let source_id = message_id(chunk);
                if let Some(flushed) =
                    self.thought.push(source_id.clone(), chunk_subagent.clone(), &text)
                {
                    self.emit_thought(&flushed, out);
                }
                self.open_thought(source_id, chunk_subagent, &text, out);
            }
            SessionUpdate::ToolCall(call) => {
                // EXP-1224 (C): so is a tool call.
                self.reopen_on_output(out);
                // EXP-1324: the lane's thought ends where its work starts.
                self.flush_scope(chunk_subagent.as_deref(), out);
                self.last_user_row = None;
                self.close_thought(chunk_subagent.as_deref(), out);
                self.on_tool_call(call, notification.meta.as_ref(), out)
            }
            SessionUpdate::ToolCallUpdate(update) => self.on_tool_call_update(update, out),
            SessionUpdate::Plan(plan) => {
                let entries: Vec<PlanEntryView> = plan
                    .entries
                    .iter()
                    .map(|entry| PlanEntryView {
                        content: entry.content.clone(),
                        priority: match entry.priority {
                            agent_client_protocol::v1::schema::PlanEntryPriority::High => {
                                PlanEntryPriorityView::High
                            }
                            agent_client_protocol::v1::schema::PlanEntryPriority::Low => {
                                PlanEntryPriorityView::Low
                            }
                            _ => PlanEntryPriorityView::Medium,
                        },
                        status: match entry.status {
                            agent_client_protocol::v1::schema::PlanEntryStatus::InProgress => {
                                PlanEntryStatusView::InProgress
                            }
                            agent_client_protocol::v1::schema::PlanEntryStatus::Completed => {
                                PlanEntryStatusView::Completed
                            }
                            _ => PlanEntryStatusView::Pending,
                        },
                    })
                    .collect();
                // EXP-927: the same list rides the wire as the `task_list`
                // slot — the bottom strip's first block on every client. The
                // slot is latest-wins, so an unchanged list is not restated.
                let wire_entries: Vec<wire::frames::TaskListEntry> = entries
                    .iter()
                    .map(|entry| wire::frames::TaskListEntry {
                        content: self.clean(entry.content.trim(), WORKFLOW_TEXT_MAX),
                        status: match entry.status {
                            PlanEntryStatusView::InProgress => wire::frames::TaskListStatus::InProgress,
                            PlanEntryStatusView::Completed => wire::frames::TaskListStatus::Completed,
                            PlanEntryStatusView::Pending => wire::frames::TaskListStatus::Pending,
                        },
                    })
                    .filter(|entry| !entry.content.is_empty())
                    .take(wire::frames::TASK_LIST_MAX)
                    .collect();
                out.local.push(LocalFeedEvent::Plan { entries });
                if self.task_list.as_ref() != Some(&wire_entries) {
                    self.task_list = Some(wire_entries.clone());
                    emit(out, ActivityEvent::task_list(wire_entries), None);
                }
            }
            SessionUpdate::AvailableCommandsUpdate(update) => {
                self.config_state.commands = self.map_commands(&update.available_commands);
                self.emit_config_state(out);
            }
            SessionUpdate::CurrentModeUpdate(update) => {
                self.config_state.current_mode =
                    Some(wire::activity::truncate(&update.current_mode_id.0, ID_MAX));
                self.emit_config_state(out);
            }
            // EXP-877: the adapter republishes its options whenever the model
            // moves (`/model`, a refusal fallback), and that is the ONLY way a
            // viewer learns the current one — the snapshot is latest-wins, so
            // an unchanged republish dedupes to nothing in `emit_config_state`.
            SessionUpdate::ConfigOptionUpdate(update) => {
                self.config_state.options = self.map_options(&update.config_options);
                self.emit_config_state(out);
            }
            // A session-row fact, not a feed row — unless its `_meta` carries
            // the EXP-784 rate-limit slot (claude's `rate_limit_event` and its
            // synthetic "You've hit your…" notices ride a no-op one) or an
            // inline API-error ROW (claude's synthetic `API Error: …`).
            SessionUpdate::SessionInfoUpdate(update) => {
                // EXP-905: a TITLE is the agent naming its conversation
                // (claude's transcript `ai-title`, codex's
                // `thread/name/updated`) — the synced `agent_title` column's
                // one input. The no-op carriers leave it undefined; a `null`
                // never clears (the name outlives whatever cleared it).
                //
                // REV2-17: a title is outbound text like any other, so it goes
                // through the redactor FIRST and is normalised (collapse, cap)
                // after — the launcher's secrets reach this column otherwise,
                // and a title is synced, not merely relayed.
                if let Some(title) = defined(&update.title)
                    .map(|raw| self.config.redactor.redact(raw))
                    .and_then(|raw| wire::activity::normalize_agent_title(&raw))
                {
                    if self.agent_title.as_deref() != Some(title.as_str()) {
                        self.agent_title = Some(title.clone());
                        out.agent_title = Some(title);
                    }
                }
                if let Some(slot) = notification
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.get(RATE_LIMIT_META_KEY))
                    .and_then(Value::as_object)
                {
                    self.emit_rate_limit(
                        slot.get("status").and_then(Value::as_str).unwrap_or(""),
                        slot.get("resetsAt").and_then(Value::as_i64),
                        slot.get("message").and_then(Value::as_str),
                        slot.get("window").and_then(Value::as_str),
                        out,
                    );
                }
                if let Some(slot) = notification
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.get(API_ERROR_META_KEY))
                    .and_then(Value::as_object)
                {
                    self.emit_api_error(
                        slot.get("message").and_then(Value::as_str).unwrap_or(""),
                        slot.get("errorType").and_then(Value::as_str),
                        chunk_subagent.clone(),
                        out,
                    );
                }
            }
            SessionUpdate::UsageUpdate(usage) => {
                let cost = usage
                    .cost
                    .as_ref()
                    // The wire field is `costUsd`; a cost quoted in anything
                    // else is not one this client can label.
                    .filter(|cost| cost.currency.eq_ignore_ascii_case("usd"))
                    .map(|cost| cost.amount);
                self.emit_usage(usage.used, usage.size, cost, out);
            }
            SessionUpdate::CompactionUpdate(update) => {
                use agent_client_protocol::v1::schema::CompactionStatus;
                let trigger = notification
                    .meta
                    .as_ref()
                    .or(defined(&update.meta))
                    .and_then(|meta| meta.get(COMPACTION_TRIGGER_META_KEY))
                    .and_then(Value::as_str);
                match update.status {
                    CompactionStatus::InProgress => self.start_compaction(trigger, out),
                    _ => self.end_compaction(trigger, out),
                }
            }
            SessionUpdate::CompactionSummaryChunk(_) => {}
            // `SessionUpdate` is `#[non_exhaustive]`: an agent speaking a
            // newer schema must never break this session.
            _ => {}
        }
        self.close_stale_compaction(out);
    }

    /// A `session/request_permission`. Returns the key the host parks the
    /// `Responder` under. EXP-1280: never a plan card — plan mode is
    /// Exponential's (`exponential_plan_propose` posts the card), so no
    /// `SwitchMode` permission arrives any more; one that does is a plain
    /// question.
    pub fn on_permission(
        &mut self,
        request: &RequestPermissionRequest,
        out: &mut MapOut,
    ) -> PendingAskKey {
        self.turn_output = true;
        // Whatever the agent was narrating belongs ABOVE the card it is now
        // blocked on.
        self.flush_all(out);
        let fields = &request.tool_call.fields;
        let title = fields.title.clone().unwrap_or_default();
        let body = content_text(fields.content.as_deref().unwrap_or_default());
        let raw_id = request.tool_call.tool_call_id.0.to_string();
        let question_id = if raw_id.is_empty() {
            self.synthetic_id("perm", &title)
        } else {
            wire::activity::truncate(&raw_id, ID_MAX)
        };

        let options = permission_options(&request.options)
            .into_iter()
            .map(|(key, label, description)| QuestionOption {
                label: self.clean(&label, OPTION_LABEL_MAX),
                key: wire::activity::truncate(&key, ID_MAX),
                description: description.map(|d| self.clean(&d, OPTION_DESCRIPTION_MAX)),
                free_text: false,
            })
            .collect::<Vec<_>>();

        let text = if body.is_empty() {
            self.clean_marked(&title, QUESTION_TEXT_MAX)
        } else {
            self.clean_marked(&body, QUESTION_TEXT_MAX)
        };
        let header = (!title.is_empty()).then(|| self.clean(&title, QUESTION_HEADER_MAX));

        self.permissions.insert(
            question_id.clone(),
            PermissionAsk {
                options: options
                    .iter()
                    .map(|option| (option.key.clone(), option.label.clone()))
                    .collect(),
                reject: reject_option(&request.options),
                answered: false,
            },
        );
        self.questions
            .insert(question_id.clone(), AskRef::Permission(question_id.clone()));
        // EXP-1292: the ask is a Conversation card too, answered IN the card
        // (`answer_card`); the narration before it is no longer the reply.
        self.reset_turn_reply();
        out.replies.push(Reply::card(ReplyCard::Question {
            question: text.clone(),
            options: card_options(&options),
            question_id: question_id.clone(),
        }));

        emit(
            out,
            ActivityEvent::Question {
                text,
                options,
                multi_select: None,
                plan_mode: None,
                id: question_id.clone(),
                ask_id: None,
                index: None,
                total: None,
                header,
                at: None,
            },
            Some(question_id.clone()),
        );
        out.needs_input = Some(true);
        PendingAskKey {
            question_id,
            ask_id: None,
        }
    }

    /// An `elicitation/create` form, published as a `<ask>#<n>` … `<ask>#submit`
    /// stepper.
    pub fn on_elicitation(
        &mut self,
        ask_id: &str,
        request: &CreateElicitationRequest,
        out: &mut MapOut,
    ) -> PendingAskKey {
        self.turn_output = true;
        self.flush_all(out);
        let ask_id = if ask_id.is_empty() {
            self.synthetic_id("ask", &request.message)
        } else {
            wire::activity::truncate(ask_id, ID_MAX)
        };
        // #NEW-146: a third-party MCP server's ask (or any url) is THE
        // elicitation card, never the stepper.
        if let Some(card_request) = super::elicitation_card::card_request(request) {
            return self.publish_elicitation_card(ask_id, card_request, out);
        }
        let steps = match &request.mode {
            ElicitationMode::Form(form) => {
                self.elicit_steps(&request.message, &form.requested_schema)
            }
            // A URL (or any newer) elicitation has nothing to step through:
            // one confirm card, then the form goes back accepted.
            _ => Vec::new(),
        };
        let ask = ElicitationAsk {
            card: None,
            steps,
            current: 0,
            fields: Map::new(),
            answered: false,
            message: request.message.clone(),
        };
        self.elicitations.insert(ask_id.clone(), ask);
        let question_id = self.publish_elicit_step(&ask_id, out);
        out.needs_input = Some(true);
        PendingAskKey {
            question_id,
            ask_id: Some(ask_id),
        }
    }

    /// #NEW-146: publish THE elicitation card (elicitation-card.json): ONE
    /// question card with its genUI surface and `elicitation` sidecar,
    /// posted like every engine ask (sealed, Needs you, push). Its question
    /// id is the ask's submit id (no steps), so a withdraw, a cancel and the
    /// eviction close it like any elicitation. An undrawable request (see
    /// [`super::elicitation_card::undrawable`]) never gets here.
    fn publish_elicitation_card(&mut self, ask_id: String, card_request: Value, out: &mut MapOut) -> PendingAskKey {
        let card = super::elicitation_card::elicitation_card(&card_request).unwrap_or(Value::Null);
        let question_id = elicit_step_id(&ask_id, 0, 0);
        let text = self.clean_marked(card.get("question").and_then(Value::as_str).unwrap_or_default(), QUESTION_TEXT_MAX);
        let labels: Vec<String> = card
            .get("options")
            .and_then(Value::as_array)
            .map(|options| options.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let header = card.pointer("/elicitation/server").and_then(Value::as_str).map(str::to_string);
        self.elicitations.insert(
            ask_id.clone(),
            ElicitationAsk {
                card: Some(card_request),
                steps: Vec::new(),
                current: 0,
                fields: Map::new(),
                answered: false,
                message: text.clone(),
            },
        );
        self.questions.insert(question_id.clone(), AskRef::Elicitation(ask_id.clone()));
        self.reset_turn_reply();
        out.replies.push(Reply::card(ReplyCard::Elicitation { question_id: question_id.clone(), card }));
        emit(
            out,
            ActivityEvent::Question {
                text,
                options: labels.iter().map(|label| QuestionOption::new(label.clone(), elicitation_card_key(label))).collect(),
                multi_select: None,
                plan_mode: None,
                id: question_id.clone(),
                ask_id: Some(ask_id.clone()),
                index: Some(1),
                total: Some(1),
                header,
                at: None,
            },
            None,
        );
        out.needs_input = Some(true);
        PendingAskKey { question_id, ask_id: Some(ask_id) }
    }

    /// #NEW-146: an answered (or dismissed) Conversation card of THE
    /// elicitation card `question_id` (`messages.card` with `answers` and
    /// `surfaceData`): the reply it carries back and the responder key it
    /// resolves. `None` = no waiting elicitation card under that id, or an
    /// accepted form whose content is not valid (the card stays waiting:
    /// never a guessed accept).
    pub fn answer_elicitation_card(
        &mut self,
        question_id: &str,
        card: &Value,
        out: &mut MapOut,
    ) -> Option<(String, super::elicitation_card::ElicitationReply)> {
        let AskRef::Elicitation(ask_id) = self.questions.get(question_id)? else {
            return None;
        };
        let ask_id = ask_id.clone();
        let ask = self.elicitations.get_mut(&ask_id).filter(|ask| !ask.answered)?;
        let request = ask.card.as_ref()?;
        let reply = super::elicitation_card::elicitation_reply(request, card)?;
        ask.answered = true;
        let dismissed = card.get("dismissed").and_then(Value::as_bool) == Some(true);
        emit(
            out,
            ActivityEvent::AnswerAck { id: question_id.to_string(), ask_id: Some(ask_id.clone()), at: None },
            None,
        );
        if dismissed {
            emit(
                out,
                ActivityEvent::QuestionResolved {
                    id: Some(question_id.to_string()),
                    ask_id: Some(ask_id.clone()),
                    answers: None,
                    dismissed: Some(true),
                    at: None,
                },
                None,
            );
        } else {
            emit_step_resolved(out, &ask_id, question_id, vec![elicitation_reply_label(&reply, request).to_string()]);
        }
        self.retire_ask(RetiredAsk::Elicitation(ask_id.clone()));
        if self.pending_asks() == 0 {
            out.needs_input = Some(false);
        }
        Some((ask_id, reply))
    }

    /// An inbound `answer` frame (relay or local composer). Publishes
    /// `answer_ack` then `question_resolved` and tells the host what to do
    /// with the parked responder.
    pub fn on_answer(
        &mut self,
        key: &PendingAskKey,
        answer: &wire::activity::RemoteAnswer,
        out: &mut MapOut,
    ) -> AnswerDecision {
        match self.questions.get(&key.question_id) {
            Some(AskRef::Permission(id)) => {
                let id = id.clone();
                self.answer_permission(&id, answer, out)
            }
            Some(AskRef::Elicitation(ask_id)) => {
                let ask_id = ask_id.clone();
                self.answer_elicitation(&ask_id, key, answer, out)
            }
            None => AnswerDecision::Unknown,
        }
    }

    /// #NEW-79: the agent WITHDREW the elicitation `ask_id` (a voice proposal
    /// card that expired or was replaced): the card is dismissed like a
    /// cancel's. Returns the responder key to answer `Cancelled`, `None` when
    /// no such card is waiting.
    pub fn withdraw_ask(&mut self, ask_id: &str, out: &mut MapOut) -> Option<String> {
        let ask = self.elicitations.get_mut(ask_id).filter(|ask| !ask.answered)?;
        ask.answered = true;
        let id = elicit_step_id(ask_id, ask.current, ask.steps.len());
        self.retire_ask(RetiredAsk::Elicitation(ask_id.to_string()));
        emit(
            out,
            ActivityEvent::QuestionResolved {
                id: Some(id),
                ask_id: Some(ask_id.to_string()),
                answers: None,
                dismissed: Some(true),
                at: None,
            },
            None,
        );
        if self.pending_asks() == 0 {
            out.needs_input = Some(false);
        }
        Some(ask_id.to_string())
    }

    /// `session/cancel`: the ACP contract REQUIRES answering every pending
    /// permission with `Cancelled`, and every open card is dismissed.
    pub fn on_cancel(&mut self, out: &mut MapOut) {
        let mut dismissed: Vec<(String, Option<String>)> = Vec::new();
        let mut retired: Vec<RetiredAsk> = Vec::new();
        for (id, ask) in self.permissions.iter_mut() {
            if !ask.answered {
                ask.answered = true;
                dismissed.push((id.clone(), None));
                retired.push(RetiredAsk::Permission(id.clone()));
            }
        }
        for (ask_id, ask) in self.elicitations.iter_mut() {
            if !ask.answered {
                ask.answered = true;
                let id = elicit_step_id(ask_id, ask.current, ask.steps.len());
                dismissed.push((id, Some(ask_id.clone())));
                retired.push(RetiredAsk::Elicitation(ask_id.clone()));
            }
        }
        for ask in retired {
            self.retire_ask(ask);
        }
        for (id, ask_id) in dismissed {
            emit(
                out,
                ActivityEvent::QuestionResolved {
                    id: Some(id),
                    ask_id,
                    answers: None,
                    dismissed: Some(true),
                    at: None,
                },
                None,
            );
        }
        self.flush_all(out);
        self.end_compaction(None, out);
        out.needs_input = Some(false);
        // NOT idle: the agent is still finishing the prompt it was asked to
        // interrupt. `on_stop` flips the turn signal when that prompt
        // actually answers (`StopReason::Cancelled` routes back through
        // here), so an `AfterTurn` kill cannot tear the run down while the
        // interrupt is still settling.
    }

    /// A turn ended. EXP-848: publishes the `turn` slot's `ended` edge (the
    /// spinner's one source of truth) beside moving `out.idle`; the stop
    /// reason itself never reaches the wire.
    pub fn on_stop(&mut self, stop: StopReason, out: &mut MapOut) {
        self.flush_all(out);
        let cancelled = matches!(stop, StopReason::Cancelled);
        if cancelled {
            self.on_cancel(out);
        }
        self.last_turn_interrupted = cancelled;
        self.prompt_turn_open = false;
        self.turn_stop = Some(stop);
        if !cancelled {
            // EXP-1342: a turn ran to its end after the Stop — any replay
            // of what that Stop settled has landed by now.
            self.cancelled_deliveries.clear();
        }
        // EXP-1224 (B): the agent already opened a turn of its own after this
        // prompt's `result` (claude's continuation on a background task's
        // notification, which races the prompt's answer). The prompt is
        // done; the agent is NOT — the slot stays `started` until the
        // continuation's own end. A Stop ends both: the interrupt kills the
        // continuation with the prompt.
        if self.continuation_open && !cancelled {
            if out.needs_input.is_none() && self.pending_asks() == 0 {
                out.needs_input = Some(false);
            }
            return;
        }
        self.continuation_open = false;
        self.close_turn(out);
    }

    /// The turn slot's closing half, shared by a prompt's completion and the
    /// end of the agent's own continuation (EXP-1224).
    fn close_turn(&mut self, out: &mut MapOut) {
        // EXP-969: an agent cannot be compacting BETWEEN turns, so the turn
        // end closes a fold whose own `ended` edge never came (a manual
        // `/compact` that lands no `compact_boundary`). The host's queue gate
        // reads this edge: without it the held messages wait forever.
        self.end_compaction(None, out);
        // EXP-873: every prompt of the turn has answered, so a mid-turn
        // message whose replay never came was still read (the CLI folded it
        // without echoing) — it becomes its row now rather than sitting in
        // the bar forever. A Stop cleared these first (`forget_deliveries`):
        // a dropped message never renders as read.
        while let Some(delivered) = self.pending_deliveries.pop_front() {
            out.consumed.push(delivered.id.clone());
            let text = self.clean(&delivered.announce, NARRATION_MAX);
            self.last_user_row = Some(delivered.spellings());
            emit(out, ActivityEvent::user_message(text), None);
        }
        self.delivered_this_turn.clear();
        out.idle = Some(true);
        // EXP-1292: the turn's last top-level message is its reply in the
        // Conversation — redacted whole (a secret split across two chunks
        // is still one secret) and capped at the server's body limit.
        // #FEED-256 / #FEED-254: a blank one (a lone U+200B after quiet) is
        // none: nothing stored, nothing relayed to a person or a parent.
        let reply = std::mem::take(&mut self.turn_reply);
        self.turn_reply_id = None;
        let texts = std::mem::take(&mut self.turn_texts);
        if self.turn_live {
            out.turn_texts = Some(texts.into_iter().map(|(_, text)| text).collect());
        }
        let error = self.turn_error.take();
        // #FEED-277: a turn that ended on `quiet` posts no text, whatever
        // filler the model wrote after it ("No text.", measured): it reached
        // the parent as the child's reply and woke it on every quiet turn.
        let quiet = std::mem::take(&mut self.quiet_answered);
        let tool_outputs = std::mem::take(&mut self.tool_outputs);
        let echo = tool_outputs.iter().any(|output| echoes_tool_output(&reply, output));
        if echo {
            log::info!("engine: the turn's reply only echoes a tool result; no chat message");
        }
        if self.turn_live && !quiet && !echo && !is_empty_reply(&reply) {
            out.replies.push(Reply::text(self.clean_marked(
                reply.trim(),
                REPLY_BODY_MAX,
            )));
        } else if let Some(error) = error.filter(|_| self.turn_live) {
            out.replies.push(Reply::text(self.clean_marked(
                &format!("Agent error: {}", error.trim()),
                REPLY_BODY_MAX,
            )));
        } else if self.turn_live
            && !self.turn_output
            && !self.last_turn_interrupted
            && self.turn_stop != Some(StopReason::EndTurn)
        {
            // S-3: a turn that said, thought and did nothing ("the agent
            // doesn't answer") leaves one neutral line naming its stopReason,
            // so the silence is diagnosable from the transcript and the log.
            // #EXP-2631: a plain `end_turn` with nothing in it is the agent's
            // quiet answer (session-chat.json): no line, like `quiet`.
            let reason = self.turn_stop.map_or_else(|| "unknown".to_string(), stop_reason_name);
            log::warn!("engine: turn ended empty (stopReason {reason})");
            self.on_notice(
                &EMPTY_TURN_NOTICE.replace("{reason}", &reason),
                out,
            );
        }
        self.turn_stop = None;
        self.move_turn(wire::frames::TurnState::Ended, false, out);
        if out.needs_input.is_none() && self.pending_asks() == 0 {
            out.needs_input = Some(false);
        }
    }

    /// EXP-848: move the latest-wins `turn` slot. Deduped (a repeat edge says
    /// nothing), except for `seed`, which publishes unconditionally — the
    /// session start plants `ended` so a viewer that joins before the first
    /// prompt reads the slot instead of assuming.
    ///
    /// EXP-1224: this is the HOST's lever. `started` = a prompt went out (the
    /// slot is held for it until [`Mapper::on_stop`]); `ended` = a hard close
    /// (the seed, the session loop ending) that also drops the agent's own
    /// continuation. The seed is also the moment the session turns live:
    /// only from here on may agent output re-open an ended slot.
    pub fn set_turn(&mut self, state: wire::frames::TurnState, seed: bool, out: &mut MapOut) {
        match state {
            wire::frames::TurnState::Started => self.prompt_turn_open = true,
            wire::frames::TurnState::Ended => {
                self.prompt_turn_open = false;
                self.continuation_open = false;
            }
        }
        if seed {
            // #EXP-2100: whatever the coalescers still hold is HISTORY (the
            // tail of a `session/load` replay: nothing follows a
            // conversation's last message to flush it), so it goes out
            // BEFORE the seed, on the history side of it. Flushed after, it
            // was a live row: a resumed run's publisher drops the replay up
            // to this edge (its journal file already holds it), so the last
            // reply was recorded a second time under its own message id and
            // every client merged the two into one doubled bubble.
            self.flush_all(out);
            self.turn_live = true;
        }
        self.move_turn(state, seed, out);
    }

    /// EXP-1224: the agent opened (`started`) or closed (`ended`) a turn of
    /// its own — the adapter's [`TURN_META_KEY`].
    fn on_agent_turn(&mut self, state: wire::frames::TurnState, out: &mut MapOut) {
        match state {
            wire::frames::TurnState::Started => {
                self.continuation_open = true;
                if self.turn_state == wire::frames::TurnState::Ended {
                    out.idle = Some(false);
                    self.move_turn(wire::frames::TurnState::Started, false, out);
                }
            }
            wire::frames::TurnState::Ended => {
                if !self.continuation_open {
                    return;
                }
                self.continuation_open = false;
                // A prompt the host sent meanwhile still holds the slot;
                // its own completion closes it.
                if !self.prompt_turn_open && self.turn_state == wire::frames::TurnState::Started {
                    self.flush_all(out);
                    self.close_turn(out);
                }
            }
        }
    }

    /// EXP-1224 (C): the backstop for a continuation the adapter never
    /// announced — the agent PRODUCED something (a thought, narration, a tool
    /// call, a thinking-token count) while the slot reads `ended`, so it is
    /// working: the slot re-opens as an agent-held turn, closed by the
    /// adapter's next turn end. Claude only: it is the agent that continues
    /// on its own and whose adapter closes such a turn at its next `result`;
    /// a codex turn ends at `turn/completed` and nothing would ever close a
    /// re-opened one. Never before the session is live: a `session/load`
    /// replay streams history through here.
    fn reopen_on_output(&mut self, out: &mut MapOut) {
        if !self.turn_live
            || self.turn_state != wire::frames::TurnState::Ended
            || self.config.agent != wire::activity::SessionAgent::Claude
        {
            return;
        }
        self.on_agent_turn(wire::frames::TurnState::Started, out);
    }

    /// Move the slot itself, deduped (see [`Mapper::set_turn`]).
    fn move_turn(&mut self, state: wire::frames::TurnState, seed: bool, out: &mut MapOut) {
        if !seed && self.turn_state == state {
            return;
        }
        self.turn_state = state;
        // EXP-1501: a turn edge either way ends whatever input was streaming.
        self.turn_writing = None;
        self.turn_writing_id = None;
        // EXP-850 §5: a turn START is the caption's clock zero and resets the
        // token counter; the END keeps both so the final caption reads
        // "worked 2m 04s · 1.2k tokens" instead of blanking.
        if state == wire::frames::TurnState::Started {
            self.turn_started_at = Some(wire::activity::now_unix_millis());
            self.turn_tokens = 0;
            self.turn_tokens_published_at = None;
            // EXP-1292: a new turn, a new reply.
            self.reset_turn_reply();
            self.turn_texts.clear();
            self.turn_error = None;
            self.turn_output = false;
        }
        emit(out, self.turn_event(), None);
    }

    /// The `turn` slot as it stands — the state plus EXP-850's working-caption
    /// inputs. `tokens` is omitted while zero: a caption with no number yet
    /// draws no token group at all.
    fn turn_event(&self) -> ActivityEvent {
        ActivityEvent::turn_writing(
            self.turn_state,
            self.turn_started_at,
            Some(self.turn_tokens),
            self.turn_writing.clone(),
        )
    }

    /// EXP-1501: the adapter's [`TURN_WRITING_META_KEY`] — `{"id", "tool"}`
    /// while a tool call's input streams, `null` once it is complete. Every
    /// object re-emits the slot (the adapter already rate-limits them to the
    /// token tick): that frame IS the session's sign of life while nothing
    /// else reaches the wire, so it is never deduped. A NEW id restarts the
    /// clock; the same id keeps the stream's own start.
    pub fn note_turn_writing(&mut self, writing: &Value, out: &mut MapOut) {
        let id = writing.get("id").and_then(Value::as_str);
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            if self.turn_writing.take().is_some() {
                self.turn_writing_id = None;
                if self.turn_state == wire::frames::TurnState::Started {
                    emit(out, self.turn_event(), None);
                }
            }
            return;
        };
        self.reopen_on_output(out);
        if self.turn_state != wire::frames::TurnState::Started {
            return;
        }
        let tool = writing.get("tool").and_then(Value::as_str).unwrap_or_default();
        let started_at = match (&self.turn_writing, &self.turn_writing_id) {
            (Some(current), Some(current_id)) if current_id == id => current.started_at,
            _ => wire::activity::now_unix_millis(),
        };
        self.turn_writing = Some(wire::frames::TurnWriting {
            tool: self.clean(tool, 200),
            started_at,
        });
        self.turn_writing_id = Some(id.to_string());
        emit(out, self.turn_event(), None);
    }

    /// EXP-850 §5: the output tokens this turn has produced so far, as an
    /// adapter measured them. Monotone (a lower number is a re-count, never
    /// news) and republished at most every `steerWorking.tokenTickMs` — the
    /// slot is latest-wins, so a tick costs no feed growth, but one frame per
    /// thinking-token report would be a hundred frames a turn.
    pub fn note_turn_tokens(&mut self, tokens: u64, out: &mut MapOut) {
        if self.turn_state != wire::frames::TurnState::Started || tokens <= self.turn_tokens {
            return;
        }
        self.turn_tokens = tokens;
        let tick = Duration::from_millis(
            WORKING_TOKEN_TICK_MS,
        );
        if self
            .turn_tokens_published_at
            .is_some_and(|at| at.elapsed() < tick)
        {
            return;
        }
        self.turn_tokens_published_at = Some(Instant::now());
        emit(out, self.turn_event(), None);
    }

    /// EXP-850 §2: the background-task slot, as the adapter's `_meta` carried
    /// it. Clamped to the relay's caps and deduped: the CLI re-lists on every
    /// change, and an identical list says nothing.
    fn emit_background_tasks(&mut self, tasks: Value, out: &mut MapOut) {
        let Ok(mut tasks) = serde_json::from_value::<Vec<wire::frames::BackgroundTask>>(tasks) else {
            return;
        };
        tasks.truncate(wire::frames::BACKGROUND_TASKS_MAX);
        for task in tasks.iter_mut() {
            task.id = wire::activity::truncate(&task.id, ID_MAX);
            task.description = self.clean(&task.description, WORKFLOW_TEXT_MAX);
            task.tool_id = task
                .tool_id
                .as_deref()
                .map(|id| wire::activity::truncate(id, ID_MAX))
                .filter(|id| !id.is_empty());
        }
        // EXP-1324: the Queue's elapsed time counts from the engine's FIRST
        // sight of a task id, kept across re-listings.
        let now = wire::activity::now_unix_millis();
        self.background_seen
            .retain(|id, _| tasks.iter().any(|task| task.id == *id));
        for task in tasks.iter_mut() {
            let seen = *self.background_seen.entry(task.id.clone()).or_insert(now);
            task.started_at = Some(seen);
        }
        let event = ActivityEvent::background_tasks(tasks);
        if self.last_background_tasks.as_ref() == Some(&event) {
            return;
        }
        self.last_background_tasks = Some(event.clone());
        emit(out, event, None);
    }

    /// EXP-850 §3: one workflow card, as the adapter's `_meta` carried it.
    /// Latest-wins per id, clamped, and deduped per id.
    fn emit_workflow(&mut self, workflow: Value, out: &mut MapOut) {
        let Ok(mut workflow) = serde_json::from_value::<wire::workflow::WorkflowState>(workflow) else {
            return;
        };
        if workflow.id.is_empty() {
            return;
        }
        workflow.id = wire::activity::truncate(&workflow.id, ID_MAX);
        workflow.name = self.clean(&workflow.name, WORKFLOW_TEXT_MAX);
        workflow.description = workflow
            .description
            .as_deref()
            .map(|text| self.clean(text, WORKFLOW_TEXT_MAX))
            .filter(|text| !text.is_empty());
        workflow.summary = workflow
            .summary
            .as_deref()
            .map(|text| self.clean(text, WORKFLOW_TEXT_MAX))
            .filter(|text| !text.is_empty());
        workflow.phases.truncate(wire::workflow::WORKFLOW_PHASES_MAX);
        for phase in workflow.phases.iter_mut() {
            phase.title = self.clean(&phase.title, WORKFLOW_TEXT_MAX);
        }
        workflow.agents.truncate(wire::workflow::WORKFLOW_AGENTS_MAX);
        for agent in workflow.agents.iter_mut() {
            agent.label = self.clean(&agent.label, WORKFLOW_TEXT_MAX);
            agent.agent_id = agent
                .agent_id
                .as_deref()
                .map(|id| wire::activity::truncate(id, ID_MAX))
                .filter(|id| !id.is_empty());
            agent.model = agent
                .model
                .as_deref()
                .map(|model| self.clean(model, WORKFLOW_TEXT_MAX));
            for field in [
                &mut agent.last_tool,
                &mut agent.last_tool_summary,
                &mut agent.result_preview,
                &mut agent.error,
            ] {
                *field = field
                    .as_deref()
                    .map(|text| self.clean(text, WORKFLOW_TEXT_MAX))
                    .filter(|text| !text.is_empty());
            }
        }
        let id = workflow.id.clone();
        let event = ActivityEvent::workflow(workflow);
        match self.last_workflows.iter_mut().find(|(held, _)| *held == id) {
            Some((_, last)) => {
                if *last == event {
                    return;
                }
                *last = event.clone();
            }
            None => {
                self.last_workflows.push((id.clone(), event.clone()));
                while self.last_workflows.len() > wire::frames::JOURNAL_WORKFLOW_CAP {
                    self.last_workflows.remove(0);
                }
            }
        }
        // The card patches the `tool` row with the SAME id, so the local feed
        // hangs it off that row exactly like a diff.
        emit(out, event, Some(id));
    }

    /// The full config snapshot from `session/new`, `session/load`,
    /// `session/set_config_option` or a `ConfigOptionUpdate` — always emitted
    /// WHOLE and clamped (`wire::activity::clamp_config_state`), because
    /// `config_state` is latest-wins state, not a delta.
    ///
    /// EXP-877: `options` folds again — the adapters publish exactly one
    /// entry, the `model` VALUE (no `values`, so no client draws a menu off
    /// it). An EMPTY list is not a clearing edge: `session/set_mode` answers
    /// with modes alone, and dropping the model on it would blank the
    /// composer's picker for the rest of the run.
    pub fn on_session_state(
        &mut self,
        modes: Option<&SessionModeState>,
        options: &[SessionConfigOption],
        commands: &[AvailableCommand],
        out: &mut MapOut,
    ) {
        if let Some(modes) = modes {
            // EXP-927: a session start or resume forgets the `task_list`
            // dedupe — the next list the agent publishes is restated whole,
            // never swallowed as "unchanged" against a run that is gone.
            self.task_list = None;
            self.config_state.current_mode =
                Some(wire::activity::truncate(&modes.current_mode_id.0, ID_MAX));
            self.config_state.modes = Some(
                modes
                    .available_modes
                    .iter()
                    .map(|mode| wire::frames::ConfigMode {
                        id: wire::activity::truncate(&mode.id.0, ID_MAX),
                        label: self.clean(&mode.name, OPTION_LABEL_MAX),
                        description: mode
                            .description
                            .as_ref()
                            .map(|text| self.clean(text, OPTION_DESCRIPTION_MAX)),
                    })
                    .collect(),
            );
        }
        if !options.is_empty() {
            self.config_state.options = self.map_options(options);
        }
        if !commands.is_empty() {
            self.config_state.commands = self.map_commands(commands);
        }
        self.emit_config_state(out);
    }

    /// `session/set_mode` answered with nothing, so the engine mirrors the
    /// mode it just set: the re-emitted `config_state` is the ONLY
    /// confirmation the wire has (D4). An agent that also pushes
    /// `CurrentModeUpdate` then re-emits an identical snapshot, which is
    /// latest-wins and therefore free.
    /// EXP-1334: the mode the run is in (its last `config_state`), `None`
    /// before the agent announced one.
    pub fn current_mode(&self) -> Option<&str> {
        self.config_state.current_mode.as_deref()
    }

    /// EXP-1334: the model the run is on (the `model` option's value, EXP-877),
    /// `None` before the agent announced one or when it is blank.
    pub fn current_model(&self) -> Option<&str> {
        self.config_state
            .options
            .iter()
            .find(|option| option.id == "model")
            .and_then(|option| option.value.as_deref())
            .map(str::trim)
            .filter(|model| !model.is_empty())
    }

    pub fn set_current_mode(&mut self, mode_id: &str, out: &mut MapOut) {
        self.config_state.current_mode = Some(wire::activity::truncate(mode_id, ID_MAX));
        self.emit_config_state(out);
    }

    /// Debounce tick: emits whatever the coalescers have been holding.
    pub fn flush(&mut self, out: &mut MapOut) {
        if let Some(flushed) = self.message.take_if_idle() {
            self.emit_narration(&flushed, out);
        }
        if let Some(flushed) = self.thought.take_if_idle() {
            self.emit_thought(&flushed, out);
        }
        if let Some(flushed) = self.user.take_if_idle() {
            self.emit_user(&flushed, out);
        }
        self.close_stale_compaction(out);
    }

    /// An adapter's subagent edge (`_meta`, see [`SubagentEdge`]).
    pub fn on_subagent(&mut self, edge: &SubagentEdge, out: &mut MapOut) {
        let id = wire::activity::truncate(&edge.id, ID_MAX);
        // EXP-1225: a lane's last words go out BEFORE the edge that closes
        // it (a workflow agent's result preview arrives one frame ahead of
        // its completed edge, and a coalesced paragraph would otherwise trail
        // the end of its own lane).
        if edge.status == SubagentEdgeStatus::Completed {
            self.flush_scope(Some(&id), out);
        }
        let agent_type = match edge.status {
            SubagentEdgeStatus::Started => {
                let agent_type = self.clean(&edge.agent_type, AGENT_TYPE_MAX);
                self.subagents.insert(id.clone(), agent_type.clone());
                agent_type
            }
            SubagentEdgeStatus::Completed => self
                .subagents
                .remove(&id)
                .unwrap_or_else(|| self.clean(&edge.agent_type, AGENT_TYPE_MAX)),
            // EXP-856: a WARNING about an id that is already live — it neither
            // opens nor closes the run, so the table is left exactly as it is
            // and the copy's own `started` still registers it.
            SubagentEdgeStatus::Duplicate => self
                .subagents
                .get(&id)
                .cloned()
                .unwrap_or_else(|| self.clean(&edge.agent_type, AGENT_TYPE_MAX)),
        };
        // EXP-748: the completed edge carries the run's tool-call total — what
        // this mapper attributed, or the adapter's own number when it counted
        // more (it sees calls that never reached a `session/update`).
        let tool_calls = match edge.status {
            SubagentEdgeStatus::Started | SubagentEdgeStatus::Duplicate => None,
            SubagentEdgeStatus::Completed => {
                self.subagent_prompts_seen.remove(&id);
                let counted = self.subagent_tool_calls.remove(&id).unwrap_or(0);
                Some(counted.max(edge.tool_calls.unwrap_or(0))).filter(|total| *total > 0)
            }
        };
        // EXP-1731: every edge of a LIVE session is its child row's edge:
        // started = the row, duplicate = progress, completed = its end. A
        // history replay (before the seed) writes nothing — it re-streams
        // long-ended subagents as started.
        if self.turn_live {
            let ended = edge.status == SubagentEdgeStatus::Completed;
            let title = edge
                .title
                .as_ref()
                .map(|title| self.clean(title, TOOL_NAME_MAX))
                .filter(|title| !title.trim().is_empty())
                .or_else(|| Some(agent_type.clone()).filter(|kind| !kind.trim().is_empty()));
            let summary = edge
                .detail
                .as_ref()
                .filter(|_| ended)
                .map(|detail| self.clean_marked(detail, SUBAGENT_SUMMARY_MAX))
                .filter(|detail| !detail.trim().is_empty());
            out.subagents.push(SubagentRow {
                key: id.clone(),
                status: if ended { SubagentRowStatus::Ended } else { SubagentRowStatus::Running },
                title,
                summary,
                failed: ended && edge.failed,
            });
        }
        // EXP-1292: a finished subagent is ONE Conversation card, posted at
        // its completion (never at its start).
        if edge.status == SubagentEdgeStatus::Completed && self.carded.insert(format!("subagent:{id}")) {
            let title = edge
                .title
                .as_ref()
                .map(|title| self.clean(title, TOOL_NAME_MAX))
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| agent_type.clone());
            out.replies.push(Reply::card(ReplyCard::Subagent {
                title,
                status: wire::frames::SubagentStatus::Completed.as_str().to_string(),
                summary: edge
                    .detail
                    .as_ref()
                    .map(|detail| self.clean(detail, TOOL_DETAIL_MAX))
                    .filter(|detail| !detail.trim().is_empty()),
            }));
        }
        emit(
            out,
            ActivityEvent::Subagent {
                id,
                agent_type,
                status: match edge.status {
                    SubagentEdgeStatus::Started => wire::frames::SubagentStatus::Started,
                    SubagentEdgeStatus::Completed => wire::frames::SubagentStatus::Completed,
                    SubagentEdgeStatus::Duplicate => wire::frames::SubagentStatus::Duplicate,
                },
                detail: edge
                    .detail
                    .as_ref()
                    .map(|detail| self.clean(detail, TOOL_DETAIL_MAX)),
                at: None,
                tool_calls,
                // EXP-847: passed through, not remembered — the claude adapter
                // stamps it on EVERY edge of a task (it is held on the task
                // entry), so a completed edge names itself too.
                title: edge
                    .title
                    .as_ref()
                    .map(|title| self.clean(title, TOOL_NAME_MAX))
                    .filter(|title| !title.is_empty()),
                // EXP-850 §4: passed through like `title` — the adapter holds
                // the workflow membership and stamps it on every edge of the
                // agent, so a completed edge names its card too.
                workflow_id: edge
                    .workflow_id
                    .as_ref()
                    .map(|id| wire::activity::truncate(id, ID_MAX))
                    .filter(|id| !id.is_empty()),
            },
            None,
        );
    }

    /// EXP-1292: fold one flushed main-lane narration piece into the turn's
    /// reply. Pieces of the SAME message append (the clients' fragment
    /// merge, EXP-772); a piece of another message — or one with no id —
    /// starts the reply over, so it ends up as the turn's LAST message.
    fn note_turn_reply(&mut self, text: &str, message_id: Option<&str>) {
        if !self.turn_live || text.trim().is_empty() {
            return;
        }
        let continues = message_id.is_some_and(|id| !id.is_empty())
            && self.turn_reply_id.as_deref() == message_id
            && !self.turn_reply.is_empty();
        if !continues {
            self.turn_reply.clear();
        }
        // Bounded however long the message runs: the close caps it at the
        // body limit anyway, and the tail past twice that is never sent.
        if self.turn_reply.len() < REPLY_BODY_MAX * 2 {
            self.turn_reply.push_str(text);
        }
        self.turn_reply_id = message_id.map(str::to_string);
    }

    /// #EXP-2069: fold one flushed main-lane narration piece into the turn's
    /// texts: a piece of a message already held appends to it (the clients'
    /// same-id merge), an anonymous piece to an anonymous last message, any
    /// other starts a new text. Bounded like the reply.
    fn note_turn_text(&mut self, text: &str, message_id: Option<&str>) {
        if !self.turn_live {
            return;
        }
        let message_id = message_id.filter(|id| !id.is_empty());
        let held = match message_id {
            Some(id) => self.turn_texts.iter_mut().rev().find(|(held, _)| held.as_deref() == Some(id)),
            None => self.turn_texts.last_mut().filter(|(held, _)| held.is_none()),
        };
        match held {
            Some((_, held)) => {
                if held.len() < REPLY_BODY_MAX * 2 {
                    held.push_str(text);
                }
            }
            None => {
                if self.turn_texts.len() < TURN_TEXTS_MAX {
                    self.turn_texts.push((message_id.map(str::to_string), text.to_string()));
                }
            }
        }
    }

    /// EXP-1292: the reply so far is not the turn's last message any more.
    fn reset_turn_reply(&mut self) {
        self.turn_reply.clear();
        self.turn_reply_id = None;
        self.quiet_answered = false;
    }

    /// EXP-1292: the turn's reply as it stands (raw) — tests and hosts.
    pub fn turn_reply(&self) -> &str {
        &self.turn_reply
    }

    /// EXP-1292: an answered Conversation card (`messages.card` with
    /// `answers`, or the joined legacy `answer`) as the answer the open ask
    /// takes. A question's answer matches an option by label (or key),
    /// case-insensitively; several picked labels (or a comma-separated
    /// legacy answer) to a multi-select step pick every option they name;
    /// anything else is the step's typed answer. `None` when nothing is open under `question_id` or the card
    /// says nothing the ask can take.
    pub fn card_answer(&self, question_id: &str, card: &Value) -> Option<CardAnswer> {
        // #EXP-1561: a person DISMISSED the card (waiting-cards.json): the
        // ask is declined so the agent never waits on it — a permission
        // picks its reject option, an elicitation step takes the dismissed
        // line as its typed answer (one with no free text is declined
        // whole: [`Self::card_declines`]).
        let dismissed = card_dismissed(card);
        let text = |key: &str| {
            card.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        };
        // Release train 2026-10-23 (compat cleanup round 37, C1): read `answers` first; the joined `answer` is the pre-EXP-1322 form the server stops writing once CLIENT_MIN_VERSION_DESKTOP/CLI pass 0.14.76.
        // `answers` also keeps a label with a comma in it whole, which the
        // joined form cannot.
        let answers = card
            .get("answers")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|label| !label.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .filter(|labels| !labels.is_empty());
        let remote = |ask_id: Option<String>, keys: Vec<String>, typed: Option<String>| {
            wire::activity::RemoteAnswer {
                question_id: question_id.to_string(),
                ask_id,
                keys,
                text: typed,
            }
        };
        match self.questions.get(question_id)? {
            AskRef::Permission(id) => {
                let ask = self.permissions.get(id)?;
                if dismissed {
                    let key = ask.reject.clone()?;
                    return Some(CardAnswer { answer: remote(None, vec![key], None) });
                }
                let answer = match &answers {
                    Some(labels) => labels[0].clone(),
                    None => text("answer")?,
                };
                let key = ask
                    .options
                    .iter()
                    .find(|(key, label)| {
                        label.trim().eq_ignore_ascii_case(&answer) || key == &answer
                    })?
                    .0
                    .clone();
                Some(CardAnswer { answer: remote(None, vec![key], None) })
            }
            AskRef::Elicitation(ask_id) => {
                let ask = self.elicitations.get(ask_id)?;
                let step = elicit_step_index(ask_id, question_id)
                    .and_then(|index| ask.steps.get(index))?;
                if dismissed {
                    if !step.options.iter().any(|option| option.free_text) {
                        return None;
                    }
                    let typed = dismissed_question_answer(card);
                    return Some(CardAnswer {
                        answer: remote(Some(ask_id.clone()), vec![FREE_TEXT_KEY.to_string()], Some(typed)),
                    });
                }
                let (answer, labels) = match answers {
                    Some(labels) => (labels.join(", "), Some(labels)),
                    None => (text("answer")?, None),
                };
                let find = |part: &str| {
                    step.options
                        .iter()
                        .filter(|option| !option.free_text)
                        .find(|option| {
                            option.label.trim().eq_ignore_ascii_case(part.trim())
                                || option.key == part.trim()
                        })
                        .map(|option| option.key.clone())
                };
                let keys = match labels.as_deref() {
                    Some([label]) => find(label).map(|key| vec![key]),
                    Some(labels) if step.multi_select => labels
                        .iter()
                        .map(|label| find(label))
                        .collect::<Option<Vec<String>>>(),
                    Some(_) => None,
                    None => match find(&answer) {
                        Some(key) => Some(vec![key]),
                        None if step.multi_select => answer
                            .split(',')
                            .map(find)
                            .collect::<Option<Vec<String>>>()
                            .filter(|keys| !keys.is_empty()),
                        None => None,
                    },
                };
                let (keys, typed) = match keys {
                    Some(keys) => (keys, None),
                    None if step.options.iter().any(|option| option.free_text) => {
                        (vec![FREE_TEXT_KEY.to_string()], Some(answer))
                    }
                    None => (Vec::new(), Some(answer)),
                };
                Some(CardAnswer { answer: remote(Some(ask_id.clone()), keys, typed) })
            }
        }
    }

    /// #EXP-1561: the elicitation a DISMISSED card declines whole (its step
    /// takes no free text, so the dismissed line cannot be typed): the ask
    /// id to withdraw ([`Self::withdraw_ask`]) and answer `Cancelled`.
    /// `None` for any other card ([`Self::card_answer`] answers those).
    pub fn card_declines(&self, question_id: &str, card: &Value) -> Option<String> {
        if !card_dismissed(card) {
            return None;
        }
        let AskRef::Elicitation(ask_id) = self.questions.get(question_id)? else {
            return None;
        };
        let ask = self.elicitations.get(ask_id).filter(|ask| !ask.answered)?;
        let step = elicit_step_index(ask_id, question_id).and_then(|index| ask.steps.get(index))?;
        (!step.options.iter().any(|option| option.free_text)).then(|| ask_id.clone())
    }

    /// EXP-1292: the stepper `question_id` belongs to now waits only for its
    /// submit marker (the card answered its last step) — the answer that
    /// submits the form. The Conversation never shows the marker, so an
    /// answered last step submits by itself.
    pub fn pending_submit(&self, question_id: &str) -> Option<wire::activity::RemoteAnswer> {
        let AskRef::Elicitation(ask_id) = self.questions.get(question_id)? else {
            return None;
        };
        let ask = self.elicitations.get(ask_id).filter(|ask| ask.card.is_none())?;
        (!ask.answered && ask.current >= ask.steps.len()).then(|| wire::activity::RemoteAnswer {
            question_id: elicit_step_id(ask_id, ask.current, ask.steps.len()),
            ask_id: Some(ask_id.clone()),
            keys: vec!["submit".to_string()],
            text: None,
        })
    }

    /// An adapter or transport error worth showing: one capped narration,
    /// prefixed so it reads as the session speaking, not the agent.
    pub fn on_error(&mut self, message: &str, out: &mut MapOut) {
        self.on_notice(&format!("Agent error: {message}"), out);
    }

    /// FEED-153: the turn's own `session/prompt` failed. Narrated like any
    /// error, and remembered: a turn that closes with no reply of its own
    /// replies the error, so the Conversation (and the parent, through the
    /// bus) hears why the run went idle instead of reading a silent one.
    /// EXP-1418: did an interrupt cut the last turn that closed?
    pub fn last_turn_interrupted(&self) -> bool {
        self.last_turn_interrupted
    }

    pub fn on_turn_error(&mut self, message: &str, out: &mut MapOut) {
        self.on_error(message, out);
        self.turn_error = Some(message.to_string());
    }

    /// The ENGINE itself speaking into the transcript (FEED-25: the stall
    /// watchdog announcing the turn it just cancelled). The same row
    /// [`Mapper::on_error`] uses — one capped narration, because narration is
    /// the only notice kind the relay's activity schema has — flushed first
    /// so the notice lands AFTER whatever text it is explaining.
    pub fn on_notice(&mut self, message: &str, out: &mut MapOut) {
        self.flush_all(out);
        let text = self.clean(message, NARRATION_MAX);
        emit(out, ActivityEvent::narration(text), None);
    }

    /// A compaction edge an adapter synthesized (claude hooks, codex
    /// `context_compacted`) rather than sending as a
    /// `CompactionUpdate`.
    pub fn on_compaction(&mut self, phase: CompactionPhase, trigger: Option<&str>, out: &mut MapOut) {
        match phase {
            CompactionPhase::Started => self.start_compaction(trigger, out),
            CompactionPhase::Ended => self.end_compaction(trigger, out),
        }
    }

    /// The key an inbound answer resolves — `ask_id` filled in from the
    /// mapper's own table, because a client only has to echo the card id.
    pub fn ask_key(&self, answer: &wire::activity::RemoteAnswer) -> PendingAskKey {
        match self.questions.get(&answer.question_id) {
            Some(AskRef::Elicitation(ask_id)) => PendingAskKey {
                question_id: answer.question_id.clone(),
                ask_id: Some(ask_id.clone()),
            },
            _ => PendingAskKey {
                question_id: answer.question_id.clone(),
                ask_id: answer.ask_id.clone(),
            },
        }
    }

    /// How many cards are still open — the `needs_input` source of truth.
    pub fn pending_asks(&self) -> usize {
        self.permissions.values().filter(|ask| !ask.answered).count()
            + self.elicitations.values().filter(|ask| !ask.answered).count()
    }

    /// Queue an answered ask for eviction and drop everything past
    /// [`ANSWERED_ASKS_MAX`] (EXP-766). An evicted card answers as
    /// `AnswerDecision::Unknown` on a re-tap instead of re-acking, which is
    /// the same thing a client that reconnected past the journal sees.
    fn retire_ask(&mut self, retired: RetiredAsk) {
        self.answered_asks.push_back(retired);
        while self.answered_asks.len() > ANSWERED_ASKS_MAX {
            match self.answered_asks.pop_front() {
                // An agent may REUSE an id for a new card. Evicting by id
                // alone then deleted a live ask nobody had answered yet, so
                // an entry that is unanswered is left alone: it owns the id
                // now and gets retired by its own answer.
                Some(RetiredAsk::Permission(id)) => {
                    if self.permissions.get(&id).is_some_and(|ask| ask.answered) {
                        self.permissions.remove(&id);
                        self.questions.remove(&id);
                    }
                }
                Some(RetiredAsk::Elicitation(ask_id)) => {
                    if !self.elicitations.get(&ask_id).is_some_and(|ask| ask.answered) {
                        continue;
                    }
                    if let Some(ask) = self.elicitations.remove(&ask_id) {
                        let total = ask.steps.len();
                        for step in 0..=total {
                            self.questions.remove(&elicit_step_id(&ask_id, step, total));
                        }
                    }
                }
                None => break,
            }
        }
    }

    /// The live `config_state`, for a caller that has to re-publish it (a
    /// reconnect replays the journal, so this is only the local mirror).
    pub fn config_state(&self) -> ActivityEvent {
        self.build_config_state()
    }

    // -- internals ---------------------------------------------------------

    fn flush_all(&mut self, out: &mut MapOut) {
        self.flush_message(out);
        self.flush_thought(out);
        self.flush_user(out);
        // EXP-1324: every caller is a hard boundary (a card, a prompt, a
        // stop, a compaction): no thought outlives it.
        self.close_all_thoughts(out);
    }

    /// EXP-1324: the `started` edge of a thought — once per thought. A chunk
    /// of a NEW agent message in the same lane closes the old one first.
    fn open_thought(
        &mut self,
        message_id: Option<String>,
        subagent_id: Option<String>,
        text: &str,
        out: &mut MapOut,
    ) {
        if let Some(index) = self
            .open_thoughts
            .iter()
            .position(|open| open.subagent_id == subagent_id)
        {
            let open = &self.open_thoughts[index];
            if open.message_id == message_id || message_id.is_none() {
                return;
            }
            // The push above already flushed the old message's text (a new
            // id is a coalescer boundary); the buffer now holds the new one.
            let open = self.open_thoughts.remove(index);
            emit_thought_ended(open, out);
        }
        let id = match &message_id {
            Some(id) => thought_message_id(id),
            None => self.synthetic_id("thought", text),
        };
        emit(
            out,
            ActivityEvent::Thought {
                id: id.clone(),
                state: wire::frames::ThoughtState::Started,
                duration_ms: None,
                subagent_id: subagent_id.clone(),
                at: None,
            },
            None,
        );
        self.open_thoughts.push(OpenThought {
            id,
            message_id,
            subagent_id,
            since: Instant::now(),
        });
    }

    /// EXP-1324: the `ended` edge of `subagent_id`'s lane thought, if one is
    /// open. Its text (the local half) flushes first.
    fn close_thought(&mut self, subagent_id: Option<&str>, out: &mut MapOut) {
        let Some(index) = self
            .open_thoughts
            .iter()
            .position(|open| open.subagent_id.as_deref() == subagent_id)
        else {
            return;
        };
        if self.thought.subagent_id.as_deref() == subagent_id {
            self.flush_thought(out);
        }
        let open = self.open_thoughts.remove(index);
        emit_thought_ended(open, out);
    }

    fn close_all_thoughts(&mut self, out: &mut MapOut) {
        for open in std::mem::take(&mut self.open_thoughts) {
            emit_thought_ended(open, out);
        }
    }

    /// EXP-846 — flush only the buffers in `subagent_id`'s OWN lane.
    ///
    /// The bug this fixes: a tool call flushes the coalescers so its row lands
    /// after the prose that introduced it. But a SUBAGENT's tool row never
    /// renders in the main transcript (it nests inside that subagent's card),
    /// so flushing the MAIN message for it cannot fix any ordering — and it
    /// shredded a streaming paragraph mid-word ("…so the new issues car" /
    /// "ry the same labels"), because the client's same-id merge
    /// (`steer::SteerFeed`, EXP-772) only joins a fragment to the row right
    /// behind it and the subagent's rows sat in between.
    fn flush_scope(&mut self, subagent_id: Option<&str>, out: &mut MapOut) {
        if self.message.is_scope(subagent_id) {
            self.flush_message(out);
        }
        if self.thought.is_scope(subagent_id) {
            self.flush_thought(out);
        }
        if self.user.is_scope(subagent_id) {
            self.flush_user(out);
        }
    }

    fn flush_message(&mut self, out: &mut MapOut) {
        if let Some(flushed) = self.message.take() {
            self.emit_narration(&flushed, out);
        }
    }

    fn flush_thought(&mut self, out: &mut MapOut) {
        if let Some(flushed) = self.thought.take() {
            self.emit_thought(&flushed, out);
        }
    }

    fn flush_user(&mut self, out: &mut MapOut) {
        if let Some(flushed) = self.user.take() {
            self.emit_user(&flushed, out);
        }
    }

    /// EXP-772: every piece of ONE message carries the agent's own message id,
    /// so a client merges the pieces back into a single row instead of
    /// painting one bubble per flush.
    fn emit_narration(&mut self, flushed: &Flushed, out: &mut MapOut) {
        if flushed.text.trim().is_empty() {
            return;
        }
        if flushed.subagent_id.is_none() {
            self.note_turn_reply(&flushed.text, flushed.message_id.as_deref());
        }
        let text = self.clean(&flushed.text, NARRATION_MAX);
        if flushed.subagent_id.is_none() {
            self.note_turn_text(&text, flushed.message_id.as_deref());
        }
        emit(
            out,
            ActivityEvent::Narration {
                text,
                before_question_id: None,
                message_id: flushed.message_id.clone(),
                subagent_id: flushed.subagent_id.clone(),
                at: None,
            },
            None,
        );
    }

    /// The host is about to send `text` as a prompt (a seed, a steer, a
    /// command): publish it as the user's message NOW, the way the PTY path
    /// echoed typed input, and remember it so the agent's own replay of the
    /// same message (claude) does not land twice. An agent that never echoes
    /// (codex) gets its `user_message` from here alone.
    pub fn on_prompt(&mut self, text: &str, out: &mut MapOut) {
        if text.trim().is_empty() {
            return;
        }
        self.flush_all(out);
        self.arm_echo(text);
        // EXP-1342 rfix: the person resends a text a Stop settled. Its echo
        // is armed now, so the cancelled entry has one swallow left — the
        // replay that lands after the echo expired under a burst of prompts
        // — and goes with it, never persisting (a turn that ends in another
        // Stop keeps the table) to swallow a later genuine message.
        for cancelled in
            self.cancelled_deliveries.iter_mut().filter(|cancelled| cancelled.matches(text.trim()))
        {
            cancelled.resent = true;
        }
        self.last_user_row = Some(vec![text.trim().to_string()]);
        let text = self.clean(text, NARRATION_MAX);
        emit(out, ActivityEvent::user_message(text), None);
    }

    /// A prompt the HOST hands the agent (a device note): published as
    /// nothing, the agent's replay of it swallowed. Never a `user_message`
    /// row, which every client draws as the member's own bubble.
    pub fn on_host_prompt(&mut self, agent_text: &str, out: &mut MapOut) {
        self.flush_all(out);
        self.arm_echo(agent_text);
    }

    /// EXP-1098: [`Mapper::on_prompt`] for a prompt whose AGENT text differs
    /// from the announced one (image embeds localized into an
    /// `Image #N: <path>` manifest). The row is the announce — the person's
    /// own words, with the `![image](/api/attachments/…)` token every viewer
    /// renders — and the agent's replay of EITHER text is swallowed. Without
    /// the agent spelling armed, claude's replay of the localized text used
    /// to land as a SECOND row showing a raw local path.
    pub fn on_prompt_with_agent_text(&mut self, announce: &str, agent_text: &str, out: &mut MapOut) {
        if announce.trim().is_empty() {
            return;
        }
        self.on_prompt(announce, out);
        self.also_echo(announce, agent_text);
    }

    /// EXP-1098: the prompt announced as `announce` reached the agent as
    /// `agent_text` (a localization that finished AFTER the row went out):
    /// its replay under that spelling is the same echo. A no-op when the
    /// echo already retired or the two texts agree.
    pub fn also_echo(&mut self, announce: &str, agent_text: &str) {
        let announce = announce.trim();
        let agent_text = agent_text.trim();
        if agent_text.is_empty() || agent_text == announce {
            return;
        }
        if let Some(row) = self.last_user_row.as_mut() {
            if row.first().map(String::as_str) == Some(announce)
                && !row.iter().any(|text| text == agent_text)
            {
                row.push(agent_text.to_string());
            }
        }
        // The NEWEST entry for this announce: an older identical prompt's
        // echo may still be outstanding, and it received its own text.
        if let Some(entry) = self
            .pending_echoes
            .iter_mut()
            .rev()
            .find(|entry| entry.first().map(String::as_str) == Some(announce))
        {
            if !entry.iter().any(|text| text == agent_text) {
                entry.push(agent_text.to_string());
            }
        }
    }

    /// EXP-873: the host is sending `agent_text` to the agent MID-TURN as
    /// queue entry `id` — publish nothing now. The agent's replay of it (the
    /// moment it took the message in) becomes the `user_message` row, with
    /// `announce` as its text, and names `id` in [`MapOut::consumed`].
    pub fn on_prompt_sent(&mut self, agent_text: &str, announce: &str, id: &str) {
        self.pending_deliveries.push_back(PendingDelivery {
            id: id.to_string(),
            agent_text: agent_text.trim().to_string(),
            announce: announce.to_string(),
            resent: false,
        });
        while self.pending_deliveries.len() > wire::frames::QUEUE_MAX {
            self.pending_deliveries.pop_front();
        }
    }

    /// EXP-873: a Stop — the agent drops what it held behind the turn
    /// (claude `cancel_queued`), so nothing sent mid-turn is awaited any
    /// more. The host drops the same entries from its queue and every client
    /// hands their text back to the composer.
    ///
    /// EXP-1342: the CLI can still replay such a message around the
    /// interrupt (it took it in on the very edge, or replays it again when
    /// the next turn dequeues it). Those replays used to land as plain rows —
    /// a second copy of a message already rendered, or a row for one the
    /// composer now holds. Both kinds (awaited, and rendered this turn) are
    /// remembered as cancelled so any later replay of them is swallowed.
    pub fn forget_deliveries(&mut self) {
        let settled = self
            .delivered_this_turn
            .drain(..)
            .chain(self.pending_deliveries.drain(..))
            .collect::<Vec<_>>();
        for delivered in settled {
            self.cancelled_deliveries.push_back(delivered);
        }
        while self.cancelled_deliveries.len() > wire::frames::QUEUE_MAX {
            self.cancelled_deliveries.pop_front();
        }
    }

    /// EXP-873: the ids of the mid-turn messages still awaiting a replay.
    pub fn pending_delivery_ids(&self) -> Vec<String> {
        self.pending_deliveries.iter().map(|sent| sent.id.clone()).collect()
    }

    /// Remember `text` so the agent's own replay of it is swallowed. Used by
    /// [`Mapper::on_prompt`] and by the adapters' injected prompts (EXP-772).
    fn arm_echo(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.pending_echoes.push_back(vec![text.trim().to_string()]);
        if self.pending_echoes.len() > PENDING_ECHOES_MAX {
            self.pending_echoes.pop_front();
        }
    }

    fn emit_user(&mut self, flushed: &Flushed, out: &mut MapOut) {
        // EXP-873: a Stop right behind a message lands the CLI's replay of it
        // and its `[Request interrupted by user]` entry inside one flush
        // window, glued into one id-less user message — which matched
        // neither the echo nor the interrupt filter and painted the message
        // a second time with the marker under it. The marker lines are
        // stripped BEFORE any matching; what remains is the message.
        let text = strip_synthetic_interrupts(&flushed.text);
        let text = text.as_str();
        if text.trim().is_empty() {
            return;
        }
        // EXP-1292: a main-lane user message (a person's message the agent
        // took in mid-turn) — the reply is what comes after it.
        if flushed.subagent_id.is_none() {
            self.reset_turn_reply();
        }
        if let Some(at) = self
            .pending_deliveries
            .iter()
            .position(|sent| sent.agent_text == text.trim() || sent.announce == text.trim())
        {
            // EXP-873: the agent took in a message the host sent mid-turn —
            // THIS is the row (the person's own words, never the localized
            // manifest), and the bar entry goes.
            let delivered = self.pending_deliveries.remove(at).expect("a matched delivery");
            out.consumed.push(delivered.id.clone());
            let text = self.clean(&delivered.announce, NARRATION_MAX);
            self.last_user_row = Some(delivered.spellings());
            self.delivered_this_turn.push(delivered);
            emit(out, ActivityEvent::user_message(text), None);
            return;
        }
        if let Some(at) = self
            .pending_echoes
            .iter()
            .position(|sent| sent.iter().any(|spelling| spelling == text.trim()))
        {
            // The agent replayed what the host already published.
            self.pending_echoes.remove(at);
            return;
        }
        if flushed.subagent_id.is_none() {
            // EXP-1342: a replay of a message a Stop settled — already a
            // row, or handed back to the composer — never renders (again).
            // Not retired on a match: the CLI may replay it once more when
            // the next turn dequeues it; the next completed turn forgets.
            // Unless the person resent it (`resent`): then the first
            // match spends the entry.
            if let Some(at) =
                self.cancelled_deliveries.iter().position(|sent| sent.matches(text.trim()))
            {
                if self.cancelled_deliveries[at].resent {
                    self.cancelled_deliveries.remove(at);
                }
                return;
            }
            // EXP-1342: the same message played back twice in a row, with
            // nothing from the agent between, is one message.
            if self
                .last_user_row
                .as_ref()
                .is_some_and(|row| row.iter().any(|spelling| spelling == text.trim()))
            {
                return;
            }
        }
        // EXP-773: a subagent's FIRST turn is the prompt its Task tool call
        // already names — publishing it would print the whole prompt twice.
        if let Some(subagent_id) = &flushed.subagent_id {
            if self.subagent_prompts_seen.insert(subagent_id.clone()) {
                return;
            }
        }
        if flushed.subagent_id.is_none() {
            self.last_user_row = Some(vec![text.trim().to_string()]);
        }
        let text = self.clean(text, NARRATION_MAX);
        emit(
            out,
            ActivityEvent::UserMessage {
                text,
                subagent_id: flushed.subagent_id.clone(),
                at: None,
            },
            None,
        );
    }

    /// A thought is BOTH a capped narration on the wire (viewers have always
    /// seen the agent think) and a richer local item the desktop styles.
    ///
    /// The narration carries a DERIVED id, never the assistant message's own:
    /// a thought and the answer that follows it share one `messageId`, and the
    /// clients merge narration rows by that key, so the chain of thought
    /// landed inside the answer bubble. Thoughts of one message still merge
    /// with each other (same derived id) and never with the answer.
    fn emit_thought(&mut self, flushed: &Flushed, out: &mut MapOut) {
        if flushed.text.trim().is_empty() {
            return;
        }
        let clean = self.clean(&flushed.text, NARRATION_MAX);
        // The id of the thought this text belongs to — the open one in its
        // lane (its `started` edge already went out), else the derived id.
        let message_id = self
            .open_thoughts
            .iter()
            .find(|open| open.subagent_id == flushed.subagent_id)
            .map(|open| open.id.clone())
            .or_else(|| flushed.message_id.as_ref().map(|id| thought_message_id(id)));
        out.local.push(LocalFeedEvent::Thought {
            message_id,
            text: clean,
        });
    }

    fn synthetic_id(&mut self, kind: &str, text: &str) -> String {
        self.ordinal = self.ordinal.wrapping_add(1);
        wire::activity::synthetic_question_id(&self.config.session_seed, kind, text, self.ordinal)
    }

    /// `notification_meta`: the carrying notification's `_meta`, the other
    /// place an adapter may name the owning subagent.
    fn on_tool_call(
        &mut self,
        call: &ToolCall,
        notification_meta: Option<&BTreeMapLike>,
        out: &mut MapOut,
    ) {
        // NEW-4: a noun tool's `op` composes the display name once, here.
        let mut composed = call.clone();
        composed.title = exp_tool_title(&*self.config.host_tools, &call.title, call.raw_input.as_ref());
        let call = &composed;
        let id = wire::activity::truncate(&call.tool_call_id.0, ID_MAX);
        let subagent_id = call
            .meta
            .as_ref()
            .and_then(subagent_id_from_meta)
            .or_else(|| notification_meta.and_then(subagent_id_from_meta))
            .map(|id| wire::activity::truncate(&id, ID_MAX));
        // EXP-846: only this call's OWN lane — a subagent's tool row must not
        // cut the main thread's streaming paragraph in half.
        self.flush_scope(subagent_id.as_deref(), out);
        // EXP-1292: a main-lane tool call ends the message before it — the
        // reply is what the agent says AFTER its last tool.
        if subagent_id.is_none() {
            self.reset_turn_reply();
            // #FEED-277: `quiet` is the agent's whole answer.
            self.quiet_answered = is_quiet_call(&call.title, call.raw_input.as_ref());
        }
        // EXP-748: count it for the subagent's completed edge — the rows
        // themselves are the first thing a replay drops.
        if let Some(subagent_id) = subagent_id.clone() {
            *self.subagent_tool_calls.entry(subagent_id).or_insert(0) += 1;
        }
        // EXP-850 §1: ACP v1 has no `wait` kind, so an adapter names one in
        // `_meta` and hands over the human label with it (a `TaskOutput`'s is
        // resolved against the background-task list, which the mapper cannot
        // see). Both fall back to the ACP derivation.
        let meta_kind = call
            .meta
            .as_ref()
            .and_then(|meta| meta.get(TOOL_KIND_META_KEY))
            .or_else(|| notification_meta.and_then(|meta| meta.get(TOOL_KIND_META_KEY)))
            .and_then(Value::as_str)
            .and_then(WireToolKind::parse);
        let meta_detail = call
            .meta
            .as_ref()
            .and_then(|meta| meta.get(TOOL_DETAIL_META_KEY))
            .or_else(|| notification_meta.and_then(|meta| meta.get(TOOL_DETAIL_META_KEY)))
            .and_then(Value::as_str)
            .map(|detail| self.clean(detail, TOOL_DETAIL_MAX))
            .filter(|detail| !detail.is_empty());
        let detail = meta_detail.or_else(|| {
            self.tool_detail(call.kind, &call.title, &call.locations, call.raw_input.as_ref())
        });
        let name = self.wire_tool_name(call.kind, &call.title, detail.as_deref());
        emit(
            out,
            ActivityEvent::Tool {
                name: self.clean(&name, TOOL_NAME_MAX),
                detail,
                id: Some(id.clone()),
                // EXP-1279: a code-mode `exec` is its own kind, `script`;
                // ACP has no word for it.
                tool_kind: Some(meta_kind.unwrap_or_else(|| {
                    if is_script_tool(&call.title) {
                        WireToolKind::Script
                    } else {
                        wire_tool_kind(call.kind)
                    }
                })),
                subagent_id,
                at: None,
            },
            Some(id.clone()),
        );
        out.local.push(LocalFeedEvent::ToolCall {
            id: id.clone(),
            title: call.title.clone(),
            kind: meta_kind.map_or_else(|| card_kind(call.kind), wire_card_kind),
            status: card_status(call.status),
            locations: call
                .locations
                .iter()
                .map(|location| location.path.clone())
                .collect(),
        });
        // The id is LIVE again: an eviction queued by an earlier call under
        // the same id would otherwise drop this one's row mid-flight.
        self.settled_tools.retain(|settled| settled != &id);
        self.tools.insert(
            id.clone(),
            ToolState {
                title: call.title.clone(),
                kind: call.kind,
                output: String::new(),
                output_dropped: 0,
                raw_input: exp_tool_input(&*self.config.host_tools, &call.title, call.raw_input.as_ref()),
            },
        );
        let diff = self.tool_content(&id, call.kind, &call.content, call.raw_output.as_ref(), out);
        // A call that arrives already settled (an adapter that reports the
        // whole call at once) never gets an update: settle it from here.
        self.emit_tool_update(
            &id,
            settle_status(call.status),
            diff,
            call.raw_output.as_ref(),
            out,
        );
    }

    fn on_tool_call_update(&mut self, update: &ToolCallUpdate, out: &mut MapOut) {
        let id = wire::activity::truncate(&update.tool_call_id.0, ID_MAX);
        let ToolCallUpdateFields {
            kind,
            status,
            title,
            content,
            locations,
            raw_input,
            raw_output,
            ..
        } = &update.fields;
        let known = self.tools.get(&id);
        let known_before = known.is_some();
        let kind = kind.or_else(|| known.map(|state| state.kind)).unwrap_or(ToolKind::Other);
        let title = title
            .clone()
            .or_else(|| known.map(|state| state.title.clone()))
            .unwrap_or_default();
        // NEW-4: the `op` may arrive with the input on a later update.
        let title = exp_tool_title(
            &*self.config.host_tools,
            &title,
            raw_input
                .as_ref()
                .or_else(|| known.and_then(|state| state.raw_input.as_ref())),
        );
        if let Some(state) = self.tools.get_mut(&id) {
            state.kind = kind;
            state.title.clone_from(&title);
            // EXP-920: an adapter that names the input only on a later update
            // (or titles the call only then) still gets it retained. EXP-1279:
            // a script's input streams in, so a later one naming the script
            // replaces an earlier one that did not.
            let script_missing = || {
                state.raw_input.as_ref().and_then(script_source).is_none() && is_script_tool(&title)
            };
            if state.raw_input.is_none() || script_missing() {
                if let Some(input) = exp_tool_input(&*self.config.host_tools, &title, raw_input.as_ref()) {
                    state.raw_input = Some(input);
                }
            }
        }
        // Rule 2: the pending → in-progress churn is a local card patch; only
        // a SETTLE (and an edit's diff) becomes a wire row, below.
        out.local.push(LocalFeedEvent::ToolCall {
            id: id.clone(),
            title,
            kind: card_kind(kind),
            status: card_status(status.unwrap_or(ToolCallStatus::InProgress)),
            locations: locations
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|location| location.path.clone())
                .collect(),
        });
        // A command's or a file's output the person may well ask to see
        // verbatim; a tool's own answer (`{"ok": true}`) they never do.
        if let Some(content) = content.as_ref().filter(|_| !matches!(kind, ToolKind::Execute | ToolKind::Read)) {
            let text = content_text(content);
            if !text.trim().is_empty() && text.len() <= TOOL_OUTPUT_ECHO_MAX {
                self.tool_outputs.push_back(text);
                while self.tool_outputs.len() > TOOL_OUTPUTS_MAX {
                    self.tool_outputs.pop_front();
                }
            }
        }
        let diff = match content {
            Some(content) => self.tool_content(&id, kind, content, raw_output.as_ref(), out),
            None => None,
        };
        // EXP-785/786: one `tool_update` per settle/diff — only for a call
        // this mapper announced (the clients hold exactly the rows it did,
        // so an update for a call they never saw would only be dropped).
        if known_before {
            self.emit_tool_update(
                &id,
                status.and_then(settle_status),
                diff,
                raw_output.as_ref(),
                out,
            );
        }
        // A settled call still gets trailing content-only updates (codex
        // streams `outputDelta` past the completed status), and dropping the
        // row right here published those under an empty title and
        // `ToolKind::Other`. It is retired instead: kept for the next updates
        // and evicted oldest-first past [`SETTLED_TOOLS_MAX`] (EXP-766).
        if matches!(status, Some(ToolCallStatus::Completed) | Some(ToolCallStatus::Failed)) {
            self.retire_tool(id);
        }
    }

    /// EXP-785/786: the `tool_update` row for `id`, when there is anything
    /// to say — a settle, a diff, or both in ONE event.
    ///
    /// EXP-846: plus the SUBJECT an Exponential MCP call settled on, read off
    /// its own JSON answer. Only our tools have a result shape we know, so
    /// `preview` is `None` for everything else — including a settle with no
    /// output at all.
    ///
    /// EXP-895: plus what an `execute` call PRINTED ([`Self::wire_tool_output`]),
    /// on the settle and nowhere else — a viewer's row shows the verdict, the
    /// live tail stays the runner's own card.
    fn emit_tool_update(
        &mut self,
        id: &str,
        status: Option<ToolUpdateStatus>,
        diff: Option<String>,
        result: Option<&Value>,
        out: &mut MapOut,
    ) {
        // Only a SETTLE has a final answer to preview.
        let preview = match (status, result) {
            (Some(_), Some(result)) => self.exp_tool_preview(id, result),
            _ => None,
        };
        let output = match status {
            Some(_) => self.wire_tool_output(id),
            None => None,
        };
        let (script, script_diff) = match status {
            Some(_) => self.script_log(id),
            None => (None, None),
        };
        // #EXP-2297: a script's own file changes are its settle's patch.
        let diff = diff.or(script_diff);
        if status.is_none() && diff.is_none() && preview.is_none() && output.is_none() {
            return;
        }
        let event = match ActivityEvent::tool_update(id, status, diff) {
            ActivityEvent::ToolUpdate { id, status, diff, at, .. } => {
                ActivityEvent::ToolUpdate { id, status, diff, output, at, preview, script }
            }
            other => other,
        };
        emit(out, event, Some(id.to_string()));
    }

    /// EXP-895 — the settle's command output for `id`, when there is any: the
    /// accumulated stdout of an `execute` call, redacted like every other free
    /// text and TAIL-cut to the contract's caps (a command's verdict is its
    /// last line). A cut output OPENS with `\ N more lines truncated`, the
    /// marker a cut patch closes with, because the dropped lines were at the
    /// front. `None` for every other kind and for a call that printed nothing.
    fn wire_tool_output(&self, id: &str) -> Option<String> {
        let state = self.tools.get(id)?;
        if state.kind != ToolKind::Execute {
            return None;
        }
        // Blank is nothing to say: every client's fold drops a blank `output`,
        // so publishing one is pure wire.
        if state.output.trim().is_empty() && state.output_dropped == 0 {
            return None;
        }
        let redacted = self.config.redactor.redact(&state.output);
        let (kept, omitted) = wire::tool_output::truncate_output(
            &redacted,
            wire::tool_output::TOOL_OUTPUT_MAX_LINES,
            wire::tool_output::TOOL_OUTPUT_MAX_BYTES,
        );
        let omitted = omitted + state.output_dropped;
        Some(if omitted > 0 {
            format!("\\ {omitted} more lines truncated\n{kept}")
        } else {
            kept
        })
    }

    /// Fold one output chunk of `id` into its accumulator, keeping the buffer
    /// bounded: past twice the wire cap it is tail-cut in place and the
    /// dropped lines are counted, so a command that prints for ten minutes
    /// costs the same as one that prints once. Unknown ids (a chunk for a call
    /// this mapper never announced) are dropped like every other update.
    fn note_tool_output(&mut self, id: &str, chunk: &str) {
        let Some(state) = self.tools.get_mut(id) else { return };
        if state.kind != ToolKind::Execute {
            return;
        }
        state.output.push_str(chunk);
        if state.output.len() > wire::tool_output::TOOL_OUTPUT_MAX_BYTES.saturating_mul(2) {
            let (kept, dropped) =
                wire::tool_output::truncate_output(&state.output, usize::MAX, wire::tool_output::TOOL_OUTPUT_MAX_BYTES);
            state.output = kept;
            state.output_dropped += dropped;
        }
    }

    /// EXP-846: the preview for a SETTLED call, when it is one of ours and its
    /// answer names a subject. The tool's name is its ACP title (every adapter
    /// titles an MCP call with the raw `mcp__exponential__exponential_*`), and
    /// the strings are redacted-on-publish like any other free text, clamped
    /// here to the wire cap.
    ///
    /// EXP-920: plus the entity `refs` the answer named
    /// ([`super::exp_tool_refs::exp_tool_refs`], read off the answer and the
    /// retained input) — the chips every client renders. The subject fields
    /// stay beside them: they are no pre-EXP-920 relic, the web transcript's
    /// SETTLED caption reads `title`/`identifier` even when refs are present
    /// (`agent-session.tsx` `ExpToolRow`), and a preview with no refs renders
    /// off them on every client. A preview with ONLY refs is still published.
    fn exp_tool_preview(&self, id: &str, result: &Value) -> Option<wire::frames::ToolPreview> {
        let state = self.tools.get(id)?;
        let title = state.title.as_str();
        let row = self.config.host_tools.row(title)?;
        let mut preview = exp_tool_preview(result).unwrap_or_default();
        // #FEED-231 (ask-dock.json `anchorCases`): a show call names the card
        // it posted or edited, so every transcript draws THAT card after it
        // (the row's `result` is `none`: nothing renders the preview).
        if row == SHOW_ROW {
            preview.id = shown_card_id(result);
        }
        let no_input = Value::Object(Map::new());
        let input = state.raw_input.as_ref().unwrap_or(&no_input);
        preview.refs = super::exp_tool_refs::exp_tool_refs(
            self.config.host_tools.preview_spec(title),
            result,
            input,
        );
        (!preview.is_empty()).then(|| preview.clamp())
    }

    /// EXP-1279 — the settle's log for a code-mode `exec` (`script` kind):
    /// the script (its own `script` input) and what it did. The log is not
    /// read off the call's result: the code-mode server runs in this very
    /// process and files each finished exec's log under the run and the
    /// script ([`HostTools::take_script_report`]), because an agent CLI does
    /// not forward an MCP result's `_meta` whole. Every string is redacted,
    /// then cut to the relay's caps. A script without a log (an older code
    /// mode, a refused script, a replay) still publishes its source. `None`
    /// for every other tool.
    ///
    /// #EXP-2297: plus the script's PATCH — its file changes folded by path
    /// ([`script_patch`]), redacted and cut like an edit call's
    /// ([`Self::wire_patch`]) — for the settle's `diff`.
    fn script_log(&self, id: &str) -> (Option<wire::frames::ScriptLog>, Option<String>) {
        let Some(state) = self.tools.get(id) else { return (None, None) };
        if !is_script_tool(&state.title) {
            return (None, None);
        }
        let Some(source) = state.raw_input.as_ref().and_then(script_source) else { return (None, None) };
        let redact = |text: &str| self.config.redactor.redact(text);
        let mut log = wire::frames::ScriptLog { source: Some(redact(source)), ..Default::default() };
        let mut patch = None;
        if let Some(report) = self.config.host_tools.take_script_report(&self.config.session_seed, source) {
            let joined = script_patch(&report.changes);
            if !joined.is_empty() {
                patch = Some(self.wire_patch(&joined));
            }
            log.count = Some(u32::try_from(report.count).unwrap_or(u32::MAX));
            log.elapsed_ms = Some(report.elapsed_ms);
            log.calls = report
                .calls
                .iter()
                .map(|call| wire::frames::ScriptLogCall {
                    tool: redact(&call.tool),
                    subject: call.subject.as_deref().map(redact),
                    ok: call.ok,
                    ms: call.ms,
                })
                .collect();
        }
        (Some(log.clamp()), patch)
    }

    /// Queue a settled tool call for eviction. Re-settling one (a `failed`
    /// after a `completed`) does not queue it twice.
    fn retire_tool(&mut self, id: String) {
        if !self.settled_tools.contains(&id) {
            self.settled_tools.push_back(id);
        }
        while self.settled_tools.len() > SETTLED_TOOLS_MAX {
            if let Some(evicted) = self.settled_tools.pop_front() {
                self.tools.remove(&evicted);
            }
        }
    }

    /// Tool-call content is LOCAL first: a `Diff` carries a whole patch body
    /// and `Content` on an `Execute` call carries command output, and the
    /// local cards get both whole. EXP-786 sends ONE derived piece onward —
    /// an `edit` call's diff, as a unified patch built from old/new text,
    /// redacted, then cut to the contract's caps on line boundaries — and
    /// returns it for the caller's `tool_update`; the wire `diff` stays the
    /// debounced whole-worktree snapshot.
    ///
    /// EXP-895: an `execute` call's output goes on too, but not from here —
    /// the chunks only ACCUMULATE ([`Self::note_tool_output`]) and the settle
    /// publishes the tail once ([`Self::wire_tool_output`]). A chunk per event
    /// would be a live stream on the wire, which is the local card's job.
    /// (Both adapters report command output as `Content` blocks; the client
    /// advertises no terminals, so a `Terminal` item has nothing behind it.)
    fn tool_content(
        &mut self,
        id: &str,
        kind: ToolKind,
        content: &[ToolCallContent],
        raw_output: Option<&Value>,
        out: &mut MapOut,
    ) -> Option<String> {
        let exit_code = raw_output
            .and_then(|raw| raw.get("exit_code").or_else(|| raw.get("exitCode")))
            .and_then(Value::as_i64)
            .map(|code| code as i32);
        // EXP-916: EVERY `Diff` of one update goes on the wire as one
        // multi-section patch — codex's `apply_patch` reports a whole file set
        // under a single `Edit` call (`file_change_updates`), and keeping only
        // the last section made the transcript's edited-files card count one
        // file where five changed. The sections are joined first and cut ONCE,
        // so the contract caps bound the whole call, not each file.
        let mut sections: Vec<String> = Vec::new();
        for item in content {
            match item {
                ToolCallContent::Diff(diff) => {
                    out.local.push(LocalFeedEvent::EditDiff {
                        tool_call_id: id.to_string(),
                        path: diff.path.clone(),
                        old_text: diff.old_text.clone(),
                        new_text: diff.new_text.clone(),
                    });
                    if kind == ToolKind::Edit {
                        if let Some(section) = self.edit_patch(diff) {
                            sections.push(section);
                        }
                    }
                }
                ToolCallContent::Content(block) if kind == ToolKind::Execute => {
                    let chunk = block_text(&block.content);
                    if !chunk.is_empty() {
                        // EXP-895: the same bytes twice over — whole to the
                        // local card, accumulated for the settle's wire tail.
                        self.note_tool_output(id, &chunk);
                        out.local.push(LocalFeedEvent::Output {
                            tool_call_id: id.to_string(),
                            chunk,
                            exit_code,
                        });
                    }
                }
                // Everything else is a card detail the local renderer
                // already has (a `Terminal` item included: EXP-1991, the
                // client runs none).
                _ => {}
            }
        }
        if sections.is_empty() {
            return None;
        }
        Some(self.wire_patch(&sections.concat()))
    }

    /// One file's section of the wire patch: the unified diff of its old and
    /// new text, or `None` when the edit changed nothing.
    fn edit_patch(&self, diff: &agent_client_protocol::v1::schema::Diff) -> Option<String> {
        let path = self.display_path(&diff.path);
        let patch = wire::tool_diff::unified_diff(&path, diff.old_text.as_deref(), &diff.new_text);
        if patch.is_empty() {
            return None;
        }
        Some(patch)
    }

    /// EXP-786: the per-call patch for the wire — redacted, then cut to the
    /// contract caps. A cut patch ends in a `\ N more lines truncated` marker
    /// line (a `\` line is unified-diff metadata, so a renderer shows it as a
    /// note and never as a hunk).
    fn wire_patch(&self, patch: &str) -> String {
        let redacted = self.config.redactor.redact(patch);
        let (mut kept, omitted) = wire::tool_diff::truncate_unified_diff(
            &redacted,
            wire::tool_diff::TOOL_DIFF_MAX_LINES,
            wire::tool_diff::TOOL_DIFF_MAX_BYTES,
        );
        if omitted > 0 {
            kept.push_str(&format!("\\ {omitted} more lines truncated\n"));
        }
        kept
    }

    /// The `Tool { detail }` DERIVATION (rule 1). Never `raw_input`'s command
    /// string, never a patch body: a path, a pattern, the command's first
    /// token, or the agent's own one-line description.
    /// The wire `tool.name`: the PTY path's bare vocabulary, never a title
    /// that quotes the command. An `Execute` card's title IS the command on
    /// every adapter (claude `Bash`, codex `commandExecution`), so
    /// it maps to the name the PTY path published for that agent; any other
    /// title drops the detail it embeds (`Write smoke.txt` → `Write`).
    fn wire_tool_name(&self, kind: ToolKind, title: &str, detail: Option<&str>) -> String {
        if kind == ToolKind::Execute {
            return match self.config.agent {
                wire::activity::SessionAgent::Claude => "Bash",
                wire::activity::SessionAgent::Codex => "exec_command",
                _ => "Execute",
            }
            .to_string();
        }
        let title = title.trim();
        if let Some(detail) = detail.filter(|detail| !detail.is_empty()) {
            if let Some(at) = title.find(detail) {
                let head = title[..at].trim();
                if !head.is_empty() {
                    return head.to_string();
                }
            }
        }
        title.to_string()
    }

    fn tool_detail(
        &self,
        kind: ToolKind,
        title: &str,
        locations: &[agent_client_protocol::v1::schema::ToolCallLocation],
        raw_input: Option<&Value>,
    ) -> Option<String> {
        if let Some(location) = locations.first() {
            return Some(self.clean(&self.display_path(&location.path), TOOL_DETAIL_MAX));
        }
        let Some(input) = raw_input.and_then(Value::as_object) else {
            // No structured input (codex's commandExecution card): an Execute
            // title IS the command, and its head is the detail.
            return (kind == ToolKind::Execute)
                .then(|| command_head(title))
                .filter(|head| !head.is_empty())
                .map(|head| self.clean(&head, TOOL_DETAIL_MAX));
        };
        let string = |key: &str| input.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
        if kind == ToolKind::Execute {
            // The PTY path publishes the model's own description of a command
            // (never the command); the command's head is the fallback below.
            if let Some(description) = string("description") {
                return Some(self.clean(description, TOOL_DETAIL_MAX));
            }
        }
        // EXP-846: one of OUR MCP calls names its subject in a field the
        // contract knows (`expToolSubjectKeys`: an issue's `title`, a comment's
        // `issueId`), which is the only thing worth showing beside "Creating
        // issue". Ahead of the generic keys below — `exponential_issues_update`
        // carries an `id`, not a path or a pattern, and the generic pass would
        // have found nothing at all.
        if let Some(subject) = self.config.host_tools.subject_key(title).and_then(string) {
            return Some(self.clean(subject, TOOL_DETAIL_MAX));
        }
        if let Some(path) = string("file_path").or_else(|| string("path")).or_else(|| string("filePath")) {
            return Some(self.clean(&self.display_path(&PathBuf::from(path)), TOOL_DETAIL_MAX));
        }
        if let Some(pattern) = string("pattern").or_else(|| string("query")).or_else(|| string("url")) {
            return Some(self.clean(pattern, TOOL_DETAIL_MAX));
        }
        if kind == ToolKind::Execute {
            if let Some(command) = string("command") {
                // EXP-1206: the HEAD only (`cd x && git status` reads as
                // `git status`, `rm -rf …` as `rm`): no argument (a URL with a
                // token in it, a heredoc) reaches the relay. codex wraps a
                // command as `/bin/zsh -lc <command>`, which names the shell.
                let head = command_head(command);
                if !head.is_empty() {
                    return Some(self.clean(&head, TOOL_DETAIL_MAX));
                }
            }
        }
        if let Some(description) = string("description") {
            return Some(self.clean(description, TOOL_DETAIL_MAX));
        }
        None
    }

    /// Paths render relative to the worktree, like every other surface.
    fn display_path(&self, path: &std::path::Path) -> String {
        path.strip_prefix(&self.config.cwd)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// EXP-877: the agent's option list, wire-shaped. An EMPTY select list
    /// maps to `values: None` — the wire's "read-only on this run" (a menu of
    /// nothing is not a menu), which is exactly what the adapters publish for
    /// `model` now that switching is a `/model <alias>` prompt.
    fn map_options(&self, options: &[SessionConfigOption]) -> Vec<wire::frames::ConfigOption> {
        options
            .iter()
            .map(|option| {
                let (value, values) = match &option.kind {
                    SessionConfigKind::Select(select) => {
                        let values: Vec<wire::frames::ConfigValue> = match &select.options {
                            SessionConfigSelectOptions::Ungrouped(list) => list
                                .iter()
                                .map(|value| wire::frames::ConfigValue {
                                    id: wire::activity::truncate(&value.value.0, ID_MAX),
                                    label: self.clean(&value.name, OPTION_LABEL_MAX),
                                })
                                .collect(),
                            SessionConfigSelectOptions::Grouped(groups) => groups
                                .iter()
                                .flat_map(|group| group.options.iter())
                                .map(|value| wire::frames::ConfigValue {
                                    id: wire::activity::truncate(&value.value.0, ID_MAX),
                                    label: self.clean(&value.name, OPTION_LABEL_MAX),
                                })
                                .collect(),
                            // `#[non_exhaustive]`: an unknown grouping still
                            // renders as a read-only chip.
                            _ => Vec::new(),
                        };
                        (
                            Some(wire::activity::truncate(&select.current_value.0, ID_MAX)),
                            (!values.is_empty()).then_some(values),
                        )
                    }
                    SessionConfigKind::Boolean(boolean) => (
                        Some(boolean.current_value.to_string()),
                        Some(vec![
                            wire::frames::ConfigValue {
                                id: "true".to_string(),
                                label: "On".to_string(),
                            },
                            wire::frames::ConfigValue {
                                id: "false".to_string(),
                                label: "Off".to_string(),
                            },
                        ]),
                    ),
                    _ => (None, None),
                };
                wire::frames::ConfigOption {
                    id: wire::activity::truncate(&option.id.0, ID_MAX),
                    label: self.clean(&option.name, OPTION_LABEL_MAX),
                    category: option.category.as_ref().map(category_id),
                    value,
                    values,
                }
            })
            .collect()
    }

    /// The agent's own `/` commands (Claude Code skills, plugins, repo
    /// `.claude/commands`). NEW-2 (owner 2026-10-21): they are HIDDEN on
    /// every platform: the composer's `/` menu = the team's prompts plus
    /// the contract's `steerCommands`, so the catalog is parsed off the ACP
    /// update and never published (`config_state.commands` stays `None`).
    fn map_commands(&self, _commands: &[AvailableCommand]) -> Option<Vec<wire::frames::ConfigCommand>> {
        None
    }

    fn build_config_state(&self) -> ActivityEvent {
        let mut event = ActivityEvent::ConfigState {
            // EXP-877: the `model` VALUE and nothing else (EXP-772 emptied
            // this and EXP-790 keeps every option launch-time). NEW-2: the
            // agent's `/` catalog is never published (always `None`).
            options: self.config_state.options.clone(),
            current_mode: self.config_state.current_mode.clone(),
            modes: self.config_state.modes.clone(),
            commands: self.config_state.commands.clone(),
            at: None,
        };
        // An over-cap frame does not degrade: the relay drops the WHOLE frame
        // and no client ever paints a chip. Clamp before anyone sees it, so
        // the local feed and the relay agree on what was published.
        wire::activity::clamp_config_state(&mut event);
        event
    }

    fn emit_config_state(&mut self, out: &mut MapOut) {
        let event = self.build_config_state();
        // EXP-758: latest-wins state that did not change is not news.
        if self.last_config_state.as_ref() == Some(&event) {
            return;
        }
        self.last_config_state = Some(event.clone());
        emit(out, event, None);
    }

    /// The context/spend meter, clamped to the relay's bounds and deduped
    /// like the `config_state` slot above (EXP-758).
    fn emit_usage(&mut self, used: u64, size: u64, cost: Option<f64>, out: &mut MapOut) {
        let mut event = ActivityEvent::usage(
            // SATURATING: a `u64` that does not fit an `i64` used to wrap to
            // a NEGATIVE token count, which the relay's zod bounds reject,
            // dropping the frame WHOLE and freezing every viewer's meter on
            // the last good one.
            i64::try_from(used).unwrap_or(i64::MAX),
            i64::try_from(size).unwrap_or(i64::MAX),
            cost,
        );
        clamp_usage(&mut event);
        if self.last_usage.as_ref() == Some(&event) {
            return;
        }
        self.last_usage = Some(event.clone());
        emit(out, event, None);
    }

    /// EXP-1051: the context-layout slot, clamped and deduped like `usage`
    /// above. The payload comes off an adapter's `_meta`, so it is treated as
    /// UNTRUSTED input: a segment whose key the wire does not know is
    /// dropped (never the whole frame), a repeated key keeps its first
    /// occurrence, the rest are sorted into contract order, and a payload
    /// that does not parse at all publishes nothing.
    fn emit_context_layout(&mut self, slot: Value, out: &mut MapOut) {
        let Some(raw) = slot.get("segments").and_then(Value::as_array) else {
            return;
        };
        let mut segments: Vec<wire::frames::ContextSegment> = Vec::new();
        for entry in raw {
            // Per ENTRY rather than the array as a whole: an agent (or a
            // future engine) naming one segment we have no key for must not
            // cost the frame its other five.
            let Ok(mut segment) = serde_json::from_value::<wire::frames::ContextSegment>(entry.clone())
            else {
                continue;
            };
            if segments.iter().any(|kept| kept.key == segment.key) {
                continue;
            }
            segment.detail = segment
                .detail
                .map(|detail| self.clean(detail.trim(), wire::frames::CONTEXT_SEGMENT_DETAIL_MAX))
                .filter(|detail| !detail.is_empty());
            segments.push(segment);
        }
        if segments.is_empty() {
            return;
        }
        segments.sort_by_key(|segment| {
            wire::frames::ContextSegmentKey::ALL
                .iter()
                .position(|key| *key == segment.key)
                .unwrap_or(usize::MAX)
        });
        let mut event = ActivityEvent::context_layout(segments);
        clamp_context_layout(&mut event);
        if self.last_context_layout.as_ref() == Some(&event) {
            return;
        }
        self.last_context_layout = Some(event.clone());
        // EXP-1051 resume carry: only a MEASURED base is worth recording —
        // an estimate would be re-derived on the next launch anyway.
        if let ActivityEvent::ContextLayout { segments, .. } = &event {
            let base = segments.iter().find(|segment| {
                segment.key == wire::frames::ContextSegmentKey::Base
                    && segment.source == wire::frames::ContextSegmentSource::Measured
            });
            if let Some(base) = base {
                let model = slot
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if !model.is_empty() {
                    out.context_base = Some((base.tokens.max(0) as u64, model));
                }
            }
        }
        emit(out, event, None);
    }

    /// EXP-784: the rate-limit slot, deduped like `usage` above. `status` is
    /// the agent's own word for the window; an empty/`ok` status is the
    /// CLEAR frame (`wire::frames::rate_limit_clears`), published once. Fed by the
    /// [`RATE_LIMIT_META_KEY`] `_meta` the claude adapter stamps on a no-op
    /// `session_info_update`.
    pub(crate) fn emit_rate_limit(
        &mut self,
        status: &str,
        resets_at: Option<i64>,
        message: Option<&str>,
        window: Option<&str>,
        out: &mut MapOut,
    ) {
        let status = self.clean(status.trim(), wire::activity::CONFIG_ID_MAX);
        let message = message
            .map(|message| self.clean(message.trim(), RATE_LIMIT_MESSAGE_MAX))
            .filter(|message| !message.is_empty());
        let clears = wire::frames::rate_limit_clears(&status);
        let event = if clears {
            ActivityEvent::rate_limit("", None, None)
        } else {
            ActivityEvent::rate_limit(status, resets_at.filter(|at| *at >= 0), message)
        };
        // EXP-804: the ROW's durable `blocked` rides the same edge as the
        // viewer's banner. The banner only exists while somebody watches
        // the stream; the row is what a teammate's list and a parent agent's
        // `sessions_get` read, and it is the only place a walled run is
        // distinguishable from a healthy one.
        //
        // FEED-35/37: only a WALL sets it (`wire::frames::rate_limit_is_wall` — the
        // banner's own rule). Claude files `allowed_warning` on every turn
        // past ~75% of a window while it keeps working; writing that as
        // `blocked` marked healthy runs "rate limited" seconds after start
        // and had parent agents kill them. Any non-wall report (the clear,
        // a warning after a wall) lifts the row.
        let wall = !clears
            && wire::frames::rate_limit_is_wall(
                match &event {
                    ActivityEvent::RateLimit { status, .. } => status,
                    _ => "",
                },
                match &event {
                    ActivityEvent::RateLimit { message, .. } => message.as_deref(),
                    _ => None,
                },
            );
        // #FEED-289: a turn the usage wall answered (a start or a resume on
        // a spent login: the CLI says only its synthetic "You've hit your
        // weekly limit") HAS its answer: the wall, never the empty-turn line.
        // Also a repeat of the wall the run already shows.
        if wall {
            self.turn_output = true;
        }
        if self.last_rate_limit.as_ref() == Some(&event) {
            return;
        }
        self.last_rate_limit = Some(event.clone());
        out.blocked = Some(wall.then(|| {
            wire::activity::SessionBlocked {
                kind: wire::activity::BLOCKED_KIND_RATE_LIMIT.to_string(),
                agent: self.config.agent.id().to_string(),
                // FEED-34: the window the producer named for this reset (claude:
                // its `rateLimitType`), so `window` and `resetsAt` describe the
                // same window. `session` stays the fallback for a producer that
                // names none — claude's 5h credit frame is the wall a run
                // actually hits.
                window: window
                    .map(str::trim)
                    .filter(|window| !window.is_empty())
                    .unwrap_or(wire::activity::BLOCKED_WINDOW_SESSION)
                    .to_string(),
                resets_at: resets_at.and_then(wire::activity::iso_from_unix_millis),
                since: wire::activity::now_iso(),
            }
        }));
        emit(out, event, None);
    }

    /// A transient API failure the agent reported inline: a transcript ROW
    /// in its lane, after the prose that preceded it. NEVER a wall (no
    /// `blocked`, no `rate_limit` slot) and never deduped — two failures
    /// are two rows.
    fn emit_api_error(
        &mut self,
        message: &str,
        error_type: Option<&str>,
        subagent_id: Option<String>,
        out: &mut MapOut,
    ) {
        let message = self.clean(message.trim(), API_ERROR_MESSAGE_MAX);
        if message.is_empty() {
            return;
        }
        let error_type = error_type
            .map(|error_type| self.clean(error_type.trim(), API_ERROR_TYPE_MAX))
            .filter(|error_type| !error_type.is_empty());
        self.flush_scope(subagent_id.as_deref(), out);
        emit(
            out,
            ActivityEvent::ApiError { message, error_type, subagent_id, at: None },
            None,
        );
    }

    /// EXP-861: is a compaction open right now? The host's queue gate reads
    /// it beside the turn signal — a message sent mid-compaction is held
    /// exactly like one sent mid-turn.
    pub fn compacting(&self) -> bool {
        self.compacting_since.is_some()
    }

    /// EXP-861: publish the queue slot — the messages the agent has not
    /// read yet (held on the host, or sent mid-turn and awaiting its replay,
    /// EXP-873), in FULL (an empty list closes every client's bar). The
    /// texts are the person's own words: redacted like a `user_message` and
    /// cut to the relay's per-message cap.
    pub fn publish_queue(&mut self, messages: &[wire::frames::QueuedMessage], out: &mut MapOut) {
        let messages = messages
            .iter()
            .take(wire::frames::QUEUE_MAX)
            .map(|message| wire::frames::QueuedMessage {
                id: message.id.clone(),
                text: self.clean(&message.text, wire::frames::QUEUE_TEXT_MAX),
                sent: message.sent,
            })
            .collect();
        emit(out, ActivityEvent::queue(messages), None);
    }

    fn start_compaction(&mut self, trigger: Option<&str>, out: &mut MapOut) {
        if self.compacting_since.is_some() {
            return;
        }
        self.flush_all(out);
        self.compacting_since = Some(Instant::now());
        emit(
            out,
            ActivityEvent::compaction(
                CompactionPhase::Started,
                wire::activity::normalize_compaction_trigger(trigger),
            ),
            None,
        );
    }

    fn end_compaction(&mut self, trigger: Option<&str>, out: &mut MapOut) {
        if self.compacting_since.take().is_none() {
            return;
        }
        emit(
            out,
            ActivityEvent::compaction(
                CompactionPhase::Ended,
                wire::activity::normalize_compaction_trigger(trigger),
            ),
            None,
        );
    }

    /// A compaction whose end never arrived (the agent died mid-compaction)
    /// must not strand the clients' strip.
    fn close_stale_compaction(&mut self, out: &mut MapOut) {
        if self
            .compacting_since
            .is_some_and(|since| since.elapsed() >= COMPACTION_MAX)
        {
            self.end_compaction(None, out);
        }
    }

    fn answer_permission(
        &mut self,
        id: &str,
        answer: &wire::activity::RemoteAnswer,
        out: &mut MapOut,
    ) -> AnswerDecision {
        let Some(ask) = self.permissions.get_mut(id) else {
            return AnswerDecision::Unknown;
        };
        // EXP-374: a re-tap of an answered card re-acks and stops there —
        // the ACP responder is long resolved.
        if ask.answered {
            emit(
                out,
                ActivityEvent::AnswerAck {
                    id: id.to_string(),
                    ask_id: None,
                    at: None,
                },
                None,
            );
            return AnswerDecision::ReAck;
        }
        let Some(key) = answer.keys.first().cloned() else {
            return AnswerDecision::Unknown;
        };
        let Some((option_id, label)) = ask
            .options
            .iter()
            .find(|(option, _)| option == &key)
            .cloned()
        else {
            // An option the card never offered cannot be forwarded to the
            // agent: dropping it keeps the card answerable.
            return AnswerDecision::Unknown;
        };
        ask.answered = true;
        emit(
            out,
            ActivityEvent::AnswerAck {
                id: id.to_string(),
                ask_id: None,
                at: None,
            },
            None,
        );
        emit(
            out,
            ActivityEvent::QuestionResolved {
                id: Some(id.to_string()),
                ask_id: None,
                answers: Some(vec![wire::activity::truncate(&label, ANSWER_MAX)]),
                dismissed: None,
                at: None,
            },
            None,
        );
        if self.pending_asks() == 0 {
            out.needs_input = Some(false);
        }
        self.retire_ask(RetiredAsk::Permission(id.to_string()));
        AnswerDecision::Permission { option_id }
    }

    fn answer_elicitation(
        &mut self,
        ask_id: &str,
        key: &PendingAskKey,
        answer: &wire::activity::RemoteAnswer,
        out: &mut MapOut,
    ) -> AnswerDecision {
        let Some(ask) = self.elicitations.get_mut(ask_id) else {
            return AnswerDecision::Unknown;
        };
        if ask.answered {
            emit(
                out,
                ActivityEvent::AnswerAck {
                    id: key.question_id.clone(),
                    ask_id: Some(ask_id.to_string()),
                    at: None,
                },
                None,
            );
            return AnswerDecision::ReAck;
        }
        if ask.card.is_some() {
            // #NEW-146: a relay / TUI answer names an option by its key (or
            // label); it carries no surface data, so a form accepts only
            // when its content is valid without any.
            let pick = answer.keys.first().map(String::as_str).unwrap_or_default();
            let label = elicitation_card_label(pick);
            let card = serde_json::json!({ "answers": [label] });
            return match self.answer_elicitation_card(&key.question_id, &card, out) {
                Some((_, reply)) => AnswerDecision::ElicitationCard(reply),
                None => AnswerDecision::ReAck,
            };
        }
        let expected = elicit_step_id(ask_id, ask.current, ask.steps.len());
        if expected != key.question_id {
            // EXP-820: an EARLIER step answered again — the stepper's
            // back-and-forth. Its value is re-recorded and the card
            // re-resolved with the new answer; the stepper stays where it is
            // (the current step is still the one being asked).
            let revisited = elicit_step_index(ask_id, &key.question_id)
                .filter(|step| *step < ask.current && *step < ask.steps.len());
            if let Some(step) = revisited {
                emit(
                    out,
                    ActivityEvent::AnswerAck {
                        id: key.question_id.clone(),
                        ask_id: Some(ask_id.to_string()),
                        at: None,
                    },
                    None,
                );
                let answers = record_step_answer(ask, step, answer);
                emit_step_resolved(out, ask_id, &key.question_id, answers);
                return AnswerDecision::Elicitation {
                    fields: Value::Object(ask.fields.clone()),
                    submit: false,
                };
            }
            // A stale step (the submit marker of a finished ask, an id the
            // ask never published) re-acks only.
            emit(
                out,
                ActivityEvent::AnswerAck {
                    id: key.question_id.clone(),
                    ask_id: Some(ask_id.to_string()),
                    at: None,
                },
                None,
            );
            return AnswerDecision::ReAck;
        }
        emit(
            out,
            ActivityEvent::AnswerAck {
                id: key.question_id.clone(),
                ask_id: Some(ask_id.to_string()),
                at: None,
            },
            None,
        );

        let submit = ask.current >= ask.steps.len();
        let answers: Vec<String> = if submit {
            vec!["Submit".to_string()]
        } else {
            record_step_answer(ask, ask.current, answer)
        };
        emit_step_resolved(out, ask_id, &key.question_id, answers);

        // A one-step form has nothing to review: its answer IS the submit,
        // exactly the one tap the PTY card took.
        let lone_step = ask.steps.len() == 1 && !submit;
        if submit || lone_step {
            ask.answered = true;
            let fields = Value::Object(ask.fields.clone());
            if self.pending_asks() == 0 {
                out.needs_input = Some(false);
            }
            self.retire_ask(RetiredAsk::Elicitation(ask_id.to_string()));
            return AnswerDecision::Elicitation {
                fields,
                submit: true,
            };
        }
        ask.current += 1;
        let fields = Value::Object(ask.fields.clone());
        self.publish_elicit_step(ask_id, out);
        AnswerDecision::Elicitation {
            fields,
            submit: false,
        }
    }

    /// Publish the step the stepper is on (or its submit marker) and register
    /// the question id. Returns that id.
    fn publish_elicit_step(&mut self, ask_id: &str, out: &mut MapOut) -> String {
        let Some(ask) = self.elicitations.get(ask_id) else {
            return String::new();
        };
        let total = ask.steps.len();
        let question_id = elicit_step_id(ask_id, ask.current, total);
        let event = if ask.current >= total {
            // The submit step: BOTH `index` and `total` absent — that is the
            // marker every client keys on (D3).
            ActivityEvent::Question {
                text: self.clean_marked(&ask.message, QUESTION_TEXT_MAX),
                options: vec![QuestionOption::new("Submit", "submit")],
                multi_select: None,
                plan_mode: None,
                id: question_id.clone(),
                ask_id: Some(ask_id.to_string()),
                index: None,
                total: None,
                header: None,
                at: None,
            }
        } else {
            let step = &ask.steps[ask.current];
            ActivityEvent::Question {
                text: step.text.clone(),
                options: step.options.clone(),
                multi_select: step.multi_select.then_some(true),
                plan_mode: None,
                id: question_id.clone(),
                ask_id: Some(ask_id.to_string()),
                index: Some(ask.current as u32 + 1),
                total: Some(total as u32),
                header: step.header.clone(),
                at: None,
            }
        };
        self.questions
            .insert(question_id.clone(), AskRef::Elicitation(ask_id.to_string()));
        // EXP-1292: every real step is a Conversation card; the submit
        // marker is not (an answered last step submits the form itself,
        // `pending_submit`).
        if let ActivityEvent::Question {
            text,
            options,
            index: Some(_),
            ..
        } = &event
        {
            self.reset_turn_reply();
            out.replies.push(Reply::card(ReplyCard::Question {
                question: text.clone(),
                options: card_options(&options),
                question_id: question_id.clone(),
            }));
        }
        emit(out, event, None);
        question_id
    }

    /// One step per property, except that a plain-string property named
    /// `<name>_custom` beside a choice `<name>` is FOLDED into that choice's
    /// step as its free-text row (the shape claude's AskUserQuestion form
    /// takes), so the card reads like the PTY path's: options plus "Type
    /// something.", one tap. A single-step form reads the request message
    /// as its text (the message IS the question) and the property title as
    /// its header.
    fn elicit_steps(
        &self,
        message: &str,
        schema: &agent_client_protocol::v1::schema::ElicitationSchema,
    ) -> Vec<ElicitStep> {
        let is_plain_string = |property: &ElicitationPropertySchema| {
            matches!(
                property,
                ElicitationPropertySchema::String(schema)
                    if schema.one_of.as_ref().is_none_or(Vec::is_empty)
                        && schema.enum_values.as_ref().is_none_or(Vec::is_empty)
            )
        };
        let folded: std::collections::HashSet<String> = schema
            .properties
            .iter()
            .filter_map(|(name, property)| {
                let choice = name.strip_suffix("_custom")?;
                let sibling = schema.properties.get(choice)?;
                (is_plain_string(property) && !is_plain_string(sibling)).then(|| name.clone())
            })
            .collect();
        let mut steps: Vec<ElicitStep> = schema
            .properties
            .iter()
            .filter(|(name, _)| !folded.contains(*name))
            .map(|(name, property)| {
                let mut step = self.elicit_step(name, property);
                let custom = format!("{name}_custom");
                if folded.contains(&custom) {
                    if !step.options.iter().any(|option| option.free_text) {
                        step.options.push(QuestionOption {
                            label: "Type something.".to_string(),
                            key: FREE_TEXT_KEY.to_string(),
                            description: None,
                            free_text: true,
                        });
                    }
                    step.custom_property = Some(custom);
                }
                step
            })
            .collect();
        if steps.len() == 1 && !message.trim().is_empty() {
            let step = &mut steps[0];
            let text = self.clean_marked(message, QUESTION_TEXT_MAX);
            if step.text != text {
                let title = std::mem::replace(&mut step.text, text);
                step.header = Some(self.clean(&title, QUESTION_HEADER_MAX));
            }
        }
        steps
    }

    fn elicit_step(&self, name: &str, property: &ElicitationPropertySchema) -> ElicitStep {
        let free_text = |label: &str| QuestionOption {
            label: label.to_string(),
            key: FREE_TEXT_KEY.to_string(),
            description: None,
            free_text: true,
        };
        match property {
            ElicitationPropertySchema::String(schema) => {
                // The description is the QUESTION when a form carries several
                // (the title is its short header); a lone title is the text.
                let (text, header) = match (schema.description.as_deref(), schema.title.as_deref()) {
                    (Some(description), title) if !description.trim().is_empty() => (
                        self.clean_marked(description, QUESTION_TEXT_MAX),
                        title
                            .filter(|title| !title.trim().is_empty())
                            .map(|title| self.clean(title, QUESTION_HEADER_MAX)),
                    ),
                    (_, Some(title)) if !title.trim().is_empty() => {
                        (self.clean_marked(title, QUESTION_TEXT_MAX), None)
                    }
                    _ => (self.clean_marked(name, QUESTION_TEXT_MAX), None),
                };
                let options = match (&schema.one_of, &schema.enum_values) {
                    (Some(one_of), _) if !one_of.is_empty() => one_of
                        .iter()
                        .map(|option| QuestionOption {
                            label: self.clean(&option.title, OPTION_LABEL_MAX),
                            key: wire::activity::truncate(&option.value, ID_MAX),
                            description: option
                                .description
                                .as_ref()
                                .map(|text| self.clean(text, OPTION_DESCRIPTION_MAX)),
                            free_text: false,
                        })
                        .collect(),
                    (_, Some(values)) if !values.is_empty() => values
                        .iter()
                        .map(|value| QuestionOption {
                            label: self.clean(value, OPTION_LABEL_MAX),
                            key: wire::activity::truncate(value, ID_MAX),
                            description: None,
                            free_text: false,
                        })
                        .collect(),
                    _ => vec![free_text("Type something.")],
                };
                ElicitStep {
                    property: name.to_string(),
                    text,
                    header,
                    options,
                    multi_select: false,
                    kind: StepKind::Text,
                    custom_property: None,
                }
            }
            ElicitationPropertySchema::Boolean(schema) => ElicitStep {
                property: name.to_string(),
                text: self.clean_marked(
                    schema
                        .title
                        .as_deref()
                        .or(schema.description.as_deref())
                        .unwrap_or(name),
                    QUESTION_TEXT_MAX,
                ),
                header: None,
                options: vec![
                    QuestionOption::new("Yes", "true"),
                    QuestionOption::new("No", "false"),
                ],
                multi_select: false,
                kind: StepKind::Bool,
                custom_property: None,
            },
            ElicitationPropertySchema::Integer(_) => ElicitStep {
                property: name.to_string(),
                text: self.clean_marked(name, QUESTION_TEXT_MAX),
                header: None,
                options: vec![free_text("Type a number.")],
                multi_select: false,
                kind: StepKind::Integer,
                custom_property: None,
            },
            ElicitationPropertySchema::Number(_) => ElicitStep {
                property: name.to_string(),
                text: self.clean_marked(name, QUESTION_TEXT_MAX),
                header: None,
                options: vec![free_text("Type a number.")],
                multi_select: false,
                kind: StepKind::Number,
                custom_property: None,
            },
            ElicitationPropertySchema::Array(schema) => ElicitStep {
                property: name.to_string(),
                text: self.clean_marked(
                    schema
                        .title
                        .as_deref()
                        .or(schema.description.as_deref())
                        .unwrap_or(name),
                    QUESTION_TEXT_MAX,
                ),
                header: None,
                options: multi_select_options(&schema.items)
                    .into_iter()
                    .map(|(value, label)| QuestionOption {
                        label: self.clean(&label, OPTION_LABEL_MAX),
                        key: wire::activity::truncate(&value, ID_MAX),
                        description: None,
                        free_text: false,
                    })
                    .collect(),
                multi_select: true,
                kind: StepKind::Strings,
                custom_property: None,
            },
            // `#[non_exhaustive]`: an unknown property kind still gets a
            // free-text step rather than silently dropping the question.
            _ => ElicitStep {
                property: name.to_string(),
                text: self.clean_marked(name, QUESTION_TEXT_MAX),
                header: None,
                options: vec![free_text("Type something.")],
                multi_select: false,
                kind: StepKind::Text,
                custom_property: None,
            },
        }
    }
}

/// The CLI SYNTHESISES an interrupt marker into the conversation as a USER
/// turn and `--replay-user-messages` plays it back at us. Nobody typed it, so
/// no echo was ever armed for it and the echo FIFO ([`Mapper::arm_echo`])
/// cannot swallow it — it surfaced as the user's own message, once per
/// interrupt and again per replay (EXP-780). The clients already render the
/// cancellation from the turn's stop reason.
/// EXP-873: `text` without its synthetic interrupt lines — a replayed user
/// message the CLI glued its `[Request interrupted by user]` entry onto
/// (same flush window, both id-less) is the message alone again; a text
/// that was only markers is empty.
fn strip_synthetic_interrupts(text: &str) -> String {
    if !text.contains('[') {
        return text.to_string();
    }
    text.lines()
        .filter(|line| !is_synthetic_interrupt(line))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_synthetic_interrupt(text: &str) -> bool {
    let Some(inner) = text
        .trim()
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
    else {
        return false;
    };
    inner.trim().to_ascii_lowercase().starts_with("request interrupted")
}

/// How many host-sent prompts wait for their echo at once (a mid-turn steer
/// queue is short; claude replays each message before the next turn).
const PENDING_ECHOES_MAX: usize = 8;

/// The option key of a free-text row. Never a VALUE: a typed answer rides
/// `answer.text`, and picking the row with nothing typed means "no answer".
const FREE_TEXT_KEY: &str = "text";

/// EXP-1322: a question card's options = the feed options minus the
/// free-text row, each carrying its description when it has one (the chat
/// card shows it like the session view's card). `ReplyCard`'s serializer
/// splits them into the wire pair: `options` (labels) + the
/// `optionDescriptions` sidecar.
fn card_options(options: &[QuestionOption]) -> Vec<ReplyOption> {
    options
        .iter()
        .filter(|option| !option.free_text)
        .map(|option| {
            ReplyOption::new(option.label.clone(), option.description.as_deref())
        })
        .collect()
}

fn multi_select_options(
    items: &agent_client_protocol::v1::schema::MultiSelectItems,
) -> Vec<(String, String)> {
    use agent_client_protocol::v1::schema::MultiSelectItems;
    match items {
        MultiSelectItems::String(items) => {
            items.values.iter().map(|value| (value.clone(), value.clone())).collect()
        }
        MultiSelectItems::Titled(items) => items
            .options
            .iter()
            .map(|option| (option.value.clone(), option.title.clone()))
            .collect(),
        // `#[non_exhaustive]`: an unknown item shape renders no options, so
        // the step degrades to an unanswerable card rather than a wrong one.
        _ => Vec::new(),
    }
}

/// `<ask>#<n>` for a step, `<ask>#submit` for the final marker (D3).
/// #NEW-146: THE elicitation card's option keys on the wire `Question`
/// (`submit`, `decline`, `cancel`, `done`).
fn elicitation_card_key(label: &str) -> &'static str {
    use super::elicitation_card as card;
    match label {
        card::COPY_SUBMIT => "submit",
        card::COPY_DECLINE => "decline",
        card::COPY_DONE => "done",
        _ => "cancel",
    }
}

/// The label an option key (or the label itself) names; anything else is
/// Cancel (never an accept).
fn elicitation_card_label(pick: &str) -> &'static str {
    use super::elicitation_card as card;
    match pick.trim() {
        "submit" | card::COPY_SUBMIT => card::COPY_SUBMIT,
        "decline" | card::COPY_DECLINE => card::COPY_DECLINE,
        "done" | card::COPY_DONE => card::COPY_DONE,
        _ => card::COPY_CANCEL,
    }
}

/// The answered line of THE elicitation card: the label that answered.
fn elicitation_reply_label(reply: &super::elicitation_card::ElicitationReply, request: &Value) -> &'static str {
    use super::elicitation_card::{self as card, ElicitationReply};
    match reply {
        ElicitationReply::Accept(_) if request.get("mode").and_then(Value::as_str) == Some("url") => card::COPY_DONE,
        ElicitationReply::Accept(_) => card::COPY_SUBMIT,
        ElicitationReply::Decline => card::COPY_DECLINE,
        ElicitationReply::Cancel => card::COPY_CANCEL,
    }
}

fn elicit_step_id(ask_id: &str, step: usize, total: usize) -> String {
    if step >= total {
        format!("{ask_id}#submit")
    } else {
        format!("{ask_id}#{step}")
    }
}

/// The step an `<ask>#<n>` id names, or `None` for the submit marker and for
/// ids of another shape.
fn elicit_step_index(ask_id: &str, question_id: &str) -> Option<usize> {
    question_id
        .strip_prefix(ask_id)?
        .strip_prefix('#')?
        .parse::<usize>()
        .ok()
}

/// Fold one step's answer into the ask's `content` map and return the
/// labels its resolution shows. A re-answer (EXP-820) REPLACES the step's
/// previous value — both the choice and its folded custom text — so a step
/// first answered by typing and then by picking never keeps the typed text.
fn record_step_answer(
    ask: &mut ElicitationAsk,
    step_index: usize,
    answer: &wire::activity::RemoteAnswer,
) -> Vec<String> {
    let step = &ask.steps[step_index];
    ask.fields.remove(&step.property);
    if let Some(custom) = &step.custom_property {
        ask.fields.remove(custom);
    }
    let labels: Vec<String> = answer
        .keys
        .iter()
        .map(|key| {
            step.options
                .iter()
                .find(|option| &option.key == key)
                .map(|option| option.label.clone())
                .unwrap_or_else(|| key.clone())
        })
        .collect();
    let typed = answer.text.clone().filter(|text| !text.trim().is_empty());
    let choice_keys: Vec<String> =
        answer.keys.iter().filter(|key| *key != FREE_TEXT_KEY).cloned().collect();
    match (&step.custom_property, &typed) {
        // The folded free-text row: the typed answer is the custom field and
        // the choice stays unanswered (claude's `applyAskElicitationResponse`
        // lets the custom text win).
        (Some(custom), Some(text)) => {
            ask.fields.insert(custom.clone(), Value::String(text.clone()));
        }
        _ => {
            let value = step_value(step, &choice_keys, typed.as_deref());
            if !value.is_null() && value != Value::String(String::new()) {
                ask.fields.insert(step.property.clone(), value);
            }
        }
    }
    match typed {
        Some(text) => vec![text],
        None => labels
            .into_iter()
            .filter(|label| {
                answer.keys.iter().all(|key| key != FREE_TEXT_KEY) || label != "Type something."
            })
            .collect(),
    }
}

/// The `question_resolved` a step's answer publishes (capped like every
/// other answer text).
fn emit_step_resolved(out: &mut MapOut, ask_id: &str, question_id: &str, answers: Vec<String>) {
    emit(
        out,
        ActivityEvent::QuestionResolved {
            id: Some(question_id.to_string()),
            ask_id: Some(ask_id.to_string()),
            answers: Some(
                answers
                    .into_iter()
                    .take(ANSWERS_MAX)
                    .map(|answer| wire::activity::truncate(&answer, ANSWER_MAX))
                    .collect(),
            ),
            dismissed: None,
            at: None,
        },
        None,
    );
}

/// One step's answer, in the shape `elicitation/create`'s `content` map wants.
fn step_value(step: &ElicitStep, keys: &[String], typed: Option<&str>) -> Value {
    match step.kind {
        StepKind::Bool => Value::Bool(keys.first().map(|key| key == "true").unwrap_or(false)),
        StepKind::Integer => typed
            .and_then(|text| text.trim().parse::<i64>().ok())
            .map(Value::from)
            .unwrap_or(Value::Null),
        StepKind::Number => typed
            .and_then(|text| text.trim().parse::<f64>().ok())
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        StepKind::Strings => Value::Array(keys.iter().cloned().map(Value::String).collect()),
        StepKind::Text => match typed {
            Some(text) if !text.is_empty() => Value::String(text.to_string()),
            _ => Value::String(keys.first().cloned().unwrap_or_default()),
        },
    }
}

/// The `_meta` key an adapter puts a permission option's second line under
/// (ACP's `PermissionOption` has no description field); the mapper publishes
/// it as `QuestionOption.description`, which every client renders.
pub const PERMISSION_OPTION_DESCRIPTION_META: &str = "description";

/// EXP-788: a `session/request_permission` is a PERMISSION — an allow/reject
/// card, ranked allow-first — when EVERY option carries an allow/reject kind.
/// Duplicate kinds are legal (codex sends two `allow_always` options per exec
/// approval, claude two for a plan); only an option of some OTHER kind makes
/// the request the agent's own question, whose options keep the agent's
/// order.
fn is_user_question(options: &[PermissionOption]) -> bool {
    options.iter().any(|option| {
        !matches!(
            option.kind,
            PermissionOptionKind::AllowOnce
                | PermissionOptionKind::AllowAlways
                | PermissionOptionKind::RejectOnce
                | PermissionOptionKind::RejectAlways
        )
    })
}

/// #EXP-1561: the option a dismissed permission picks: the first
/// `reject_once`, else the first `reject_always` (its key as published).
fn reject_option(options: &[PermissionOption]) -> Option<String> {
    [PermissionOptionKind::RejectOnce, PermissionOptionKind::RejectAlways]
        .iter()
        .find_map(|kind| options.iter().find(|option| option.kind == *kind))
        .map(|option| wire::activity::truncate(&option.option_id.0, ID_MAX))
}

/// #EXP-1561: a person dismissed the card (`dismissed: true`, or a plan's
/// decision `dismissed`; waiting-cards.json).
fn card_dismissed(card: &Value) -> bool {
    card.get("dismissed").and_then(Value::as_bool) == Some(true)
        || card.get("decision").and_then(Value::as_str) == Some("dismissed")
}

/// #EXP-1561: `plan-card.json` `answerText.dismissedQuestion` (inlined:
/// eAgent depends on no app crate; pinned to the fixture in the tests).
const DISMISSED_QUESTION_ANSWER: &str =
    "Dismissed: \"{question}\" no longer needs an answer. Don't wait for it; carry on.";

/// The line a dismissed engine ask's step takes as its typed answer.
fn dismissed_question_answer(card: &Value) -> String {
    let question = card.get("question").and_then(Value::as_str).unwrap_or_default();
    DISMISSED_QUESTION_ANSWER.replace("{question}", question)
}

/// Permission options in the order the four clients read best: allow first,
/// reject last (`PermissionOptionKind` has no relay field of its own). The
/// sort is STABLE, so the agent's own order survives inside a rank — and a
/// user question (see [`is_user_question`]) is not ranked at all.
fn permission_options(options: &[PermissionOption]) -> Vec<(String, String, Option<String>)> {
    let mut ranked: Vec<(usize, &PermissionOption)> = options
        .iter()
        .map(|option| {
            let rank = match option.kind {
                PermissionOptionKind::AllowOnce => 0,
                PermissionOptionKind::AllowAlways => 1,
                PermissionOptionKind::RejectOnce | PermissionOptionKind::RejectAlways => 3,
                _ => 2,
            };
            (rank, option)
        })
        .collect();
    if !is_user_question(options) {
        ranked.sort_by_key(|(rank, _)| *rank);
    }
    ranked
        .into_iter()
        .take(wire::activity::QUESTION_OPTIONS_MAX)
        .map(|(_, option)| {
            let description = option
                .meta
                .as_ref()
                .and_then(|meta| meta.get(PERMISSION_OPTION_DESCRIPTION_META))
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string);
            (option.option_id.0.to_string(), option.name.clone(), description)
        })
        .collect()
}

/// The relay's zod bounds on `usage` (`apps/steer-relay/src/protocol.ts`):
/// `contextUsed`/`contextSize` are `int().min(0).max(1e9)` and `costUsd` is
/// `number().min(0).max(1e6)`.
const USAGE_TOKENS_MAX: i64 = 1_000_000_000;
const USAGE_COST_MAX: f64 = 1_000_000.0;

/// EXP-758: clamp an [`ActivityEvent::Usage`] to those bounds: the sibling
/// of `wire::activity::clamp_config_state`, and for the same reason. `activityEvent`
/// is a discriminated union, so an out-of-bounds meter is not clipped by the
/// relay, it is DROPPED: the viewer's context pill then freezes on the last
/// good frame for the rest of the run. An agent reporting a nonsense number
/// (a `u64` sentinel, a negative cost) is worth a pinned meter, not a dead
/// one. A no-op for every other kind.
pub fn clamp_usage(event: &mut ActivityEvent) {
    let ActivityEvent::Usage {
        context_used,
        context_size,
        cost_usd,
        ..
    } = event
    else {
        return;
    };
    *context_used = (*context_used).clamp(0, USAGE_TOKENS_MAX);
    *context_size = (*context_size).clamp(0, USAGE_TOKENS_MAX);
    // NaN and the infinities have no JSON spelling zod would accept either.
    *cost_usd = cost_usd
        .filter(|cost| cost.is_finite())
        .map(|cost| cost.clamp(0.0, USAGE_COST_MAX));
}


/// EXP-1051: clamp an [`ActivityEvent::ContextLayout`] to the relay's bounds,
/// the sibling of [`clamp_usage`] and for the same reason — `activityEvent`
/// is a discriminated union, so one out-of-range token count does not clip,
/// it DROPS the frame and leaves every viewer without a bar for the rest of
/// the run. The segment count is capped at the contract's key set (a payload
/// cannot be longer than the vocabulary) and each `detail` at
/// [`wire::frames::CONTEXT_SEGMENT_DETAIL_MAX`]. A no-op for every other kind.
pub fn clamp_context_layout(event: &mut ActivityEvent) {
    let ActivityEvent::ContextLayout { segments, .. } = event else {
        return;
    };
    segments.truncate(wire::frames::ContextSegmentKey::ALL.len());
    for segment in segments.iter_mut() {
        segment.tokens = segment.tokens.clamp(0, USAGE_TOKENS_MAX);
        segment.detail = segment
            .detail
            .take()
            .map(|detail| wire::activity::truncate(&detail, wire::frames::CONTEXT_SEGMENT_DETAIL_MAX))
            .filter(|detail| !detail.is_empty());
    }
}

/// The wire's grouping hint for an option's ACP category — a machine field,
/// so it is the id, never a label.
fn category_id(category: &SessionConfigOptionCategory) -> String {
    match category {
        SessionConfigOptionCategory::Model => "model".to_string(),
        SessionConfigOptionCategory::ThoughtLevel => "effort".to_string(),
        SessionConfigOptionCategory::ModelConfig => "model_config".to_string(),
        SessionConfigOptionCategory::Mode => "mode".to_string(),
        SessionConfigOptionCategory::Other(other) => other.clone(),
        _ => "other".to_string(),
    }
}

fn message_id(chunk: &ContentChunk) -> Option<String> {
    chunk.message_id.as_ref().map(|id| id.0.to_string())
}

/// EXP-1324: the `ended` edge of one thought.
fn emit_thought_ended(open: OpenThought, out: &mut MapOut) {
    let duration_ms = u64::try_from(open.since.elapsed().as_millis()).unwrap_or(u64::MAX);
    emit(
        out,
        ActivityEvent::Thought {
            id: open.id,
            state: wire::frames::ThoughtState::Ended,
            duration_ms: Some(duration_ms),
            subagent_id: open.subagent_id,
            at: None,
        },
        None,
    );
}

/// The suffix that separates a thought's narration id from its message's.
const THOUGHT_ID_SUFFIX: &str = "#thought";

/// The id a thought's narration publishes under. The agent gives a thought and
/// the answer that follows it the SAME `messageId`, and clients merge
/// narration rows by it, so the thought needs an id of its own.
fn thought_message_id(message_id: &str) -> String {
    let head = wire::activity::truncate(message_id, ID_MAX - THOUGHT_ID_SUFFIX.len());
    format!("{head}{THOUGHT_ID_SUFFIX}")
}

fn chunk_text(chunk: &ContentChunk) -> String {
    block_text(&chunk.content)
}

fn block_text(block: &ContentBlock) -> String {
    match block {
        ContentBlock::Text(text) => text.text.clone(),
        // An image/audio/resource chunk has no text the wire can carry; the
        // local card keeps its own copy where it matters.
        _ => String::new(),
    }
}

fn content_text(content: &[ToolCallContent]) -> String {
    content
        .iter()
        .filter_map(|item| match item {
            ToolCallContent::Content(block) => Some(block_text(&block.content)),
            _ => None,
        })
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn subagent_id_from_meta(meta: &BTreeMapLike) -> Option<String> {
    meta.get(SUBAGENT_ID_META_KEY)
        .or_else(|| meta.get("subagent_id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The `_meta` of the update a notification carries, for the variants an
/// adapter may stamp instead of the notification itself.
fn update_meta(update: &SessionUpdate) -> Option<&BTreeMapLike> {
    match update {
        SessionUpdate::ToolCall(call) => call.meta.as_ref(),
        SessionUpdate::ToolCallUpdate(update) => update.meta.as_ref(),
        SessionUpdate::CompactionUpdate(update) => defined(&update.meta),
        _ => None,
    }
}

/// A patch-shaped field (`MaybeUndefined`) read as plain presence.
fn defined<T>(value: &agent_client_protocol::schema::MaybeUndefined<T>) -> Option<&T> {
    match value {
        agent_client_protocol::schema::MaybeUndefined::Value(value) => Some(value),
        _ => None,
    }
}

/// ACP's `_meta` is a `serde_json::Map`; named so the helper above reads.
type BTreeMapLike = Map<String, Value>;

/// EXP-784: the relay's cap on `rate_limit.message` (protocol.ts).
const RATE_LIMIT_MESSAGE_MAX: usize = 1024;

/// EXP-850: every workflow / background-task string is cut to the contract's
/// `steerWorking.previewMax` — the relay's zod enforces the same number, so
/// the producer cuts first.
const WORKFLOW_TEXT_MAX: usize = WORKING_PREVIEW_MAX;

/// EXP-784: the `_meta` key an adapter publishes the rate-limit slot under,
/// on a no-op `session_info_update`: `{"status": <agent word>, "resetsAt":
/// <unix ms>?, "message": <text>?}`; status empty/`ok` clears.
pub const RATE_LIMIT_META_KEY: &str = "exponentialRateLimit";

/// The relay's caps for an inline `api_error` row.
const API_ERROR_MESSAGE_MAX: usize = 1024;
const API_ERROR_TYPE_MAX: usize = 64;

/// The `_meta` key an adapter publishes an inline API failure under, on a
/// no-op `session_info_update`: `{"message": <text>, "errorType": <word>?}`
/// (+ the subagent key for a subagent's). A ROW, never the rate-limit slot.
pub const API_ERROR_META_KEY: &str = "exponentialApiError";

/// EXP-785: the wire's kind bucket for an ACP kind — every ACP value has a
/// contract twin; a future ACP kind lands on `Other`.
fn wire_tool_kind(kind: ToolKind) -> WireToolKind {
    match kind {
        ToolKind::Read => WireToolKind::Read,
        ToolKind::Edit => WireToolKind::Edit,
        ToolKind::Delete => WireToolKind::Delete,
        ToolKind::Move => WireToolKind::Move,
        ToolKind::Search => WireToolKind::Search,
        ToolKind::Execute => WireToolKind::Execute,
        ToolKind::Think => WireToolKind::Think,
        ToolKind::Fetch => WireToolKind::Fetch,
        ToolKind::SwitchMode => WireToolKind::SwitchMode,
        _ => WireToolKind::Other,
    }
}

/// EXP-846: the JSON an MCP answer actually carries — ONE rule with the refs
/// ([`super::exp_tool_refs::tool_result_payload`]): the text behind the MCP
/// envelope, a bare value as itself, an `isError` envelope as nothing (EXP-920:
/// a failed call previews no subject either), anything unparseable as no
/// preview.
fn json_payload(result: &Value) -> Option<Value> {
    super::exp_tool_refs::tool_result_payload(result)
}

/// NEW-4: an Exponential MCP call's DISPLAY name. The server's 15 noun
/// tools take an `op` (`exponential_issues` + `{op: "get"}`); the contract's
/// display rows are keyed `<noun>_<op>` (`issues_get`), so the mapper composes
/// that name from the call's title and its input once, here, and every
/// client's lookup (Exponential: `steer::exp_tool`) stays keyed by the row. A title that
/// already names a row (a verb like `sessions_send`, or an older server's
/// per-operation tool) and any other tool pass through unchanged.
fn exp_tool_title(tools: &dyn HostTools, title: &str, raw_input: Option<&Value>) -> String {
    let trimmed = title.trim();
    if tools.row(trimmed).is_some() {
        return title.to_string();
    }
    let Some(op) = raw_input
        .and_then(Value::as_object)
        .and_then(|input| input.get("op"))
        .and_then(Value::as_str)
    else {
        return title.to_string();
    };
    // #VAPP-293: a noun's writes are its `_write` twin (`exponential_issues_write`
    // + `{op: "create"}`), whose row is still the noun's (`issues_create`).
    let noun = trimmed.strip_suffix("_write").unwrap_or(trimmed);
    let composed = format!("{noun}_{}", op.trim());
    if tools.row(&composed).is_some() {
        composed
    } else {
        title.to_string()
    }
}

/// #FEED-294: a reply that says nothing: blank text (#FEED-256), or only
/// `<br>` line breaks among blanks (measured: a quiet turn's "<br>" reached
/// the parent as the child's message, seven times in two hours).
/// The tool results a turn keeps for [`echoes_tool_output`].
const TOOL_OUTPUTS_MAX: usize = 8;
/// A longer tool result is no short echo worth comparing.
const TOOL_OUTPUT_ECHO_MAX: usize = 4096;

/// Is `reply` only `output` written back (the model echoing a tool result
/// as its final text, `{"ok": true}`)? Equal once trimmed and out of a code
/// fence, or the same JSON value.
fn echoes_tool_output(reply: &str, output: &str) -> bool {
    fn unfenced(text: &str) -> &str {
        let text = text.trim();
        let Some(body) = text.strip_prefix("```").and_then(|rest| rest.strip_suffix("```")) else {
            return text;
        };
        // The fence's language tag ends at its first newline.
        body.split_once('\n').map_or(body, |(tag, rest)| if tag.contains(char::is_whitespace) { body } else { rest }).trim()
    }
    let (reply, output) = (unfenced(reply), unfenced(output));
    if reply.is_empty() {
        return false;
    }
    if reply == output {
        return true;
    }
    match (serde_json::from_str::<Value>(reply), serde_json::from_str::<Value>(output)) {
        (Ok(reply), Ok(output)) => reply == output && (reply.is_object() || reply.is_array()),
        _ => false,
    }
}

fn is_empty_reply(reply: &str) -> bool {
    let mut rest = reply;
    let mut text = String::with_capacity(reply.len());
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        match br_tag_len(rest) {
            Some(len) => {
                text.push(' ');
                rest = &rest[len..];
            }
            None => return false,
        }
    }
    text.push_str(rest);
    wire::activity::is_blank_text(&text)
}

/// The byte length of a `<br>` tag (`<br>`, `<br/>`, `<br />`, any case) at
/// the start of `text`, else None.
fn br_tag_len(text: &str) -> Option<usize> {
    let head = text.get(..3)?;
    if !head.eq_ignore_ascii_case("<br") {
        return None;
    }
    let after = &text[3..];
    let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
    let after = &after[spaces..];
    let close = if after.starts_with("/>") { 2 } else if after.starts_with('>') { 1 } else { return None };
    Some(3 + spaces + close)
}

/// #FEED-277: `exponential_session_self {op: "quiet"}` as either adapter
/// titles it (claude `mcp__exponential__exponential_session_self`, codex
/// `mcp.exponential.exponential_session_self`).
fn is_quiet_call(title: &str, raw_input: Option<&Value>) -> bool {
    let title = title.trim();
    // The composed display name (`exp_tool_title`) already carries the op.
    if title.ends_with("exponential_session_self_quiet") {
        return true;
    }
    title.ends_with("exponential_session_self")
        && raw_input
            .and_then(|input| input.get("op"))
            .and_then(Value::as_str)
            .is_some_and(|op| op.trim() == "quiet")
}

/// EXP-920: the ACP `raw_input` worth RETAINING on a tool's state — only an
/// Exponential MCP call's, whose settle reads the `$`-rooted spec terms off
/// it, and (EXP-1279) a code-mode `exec`'s; every other tool's input is read
/// once for the row's detail and dropped.
fn exp_tool_input(tools: &dyn HostTools, title: &str, raw_input: Option<&Value>) -> Option<Value> {
    let raw_input = raw_input?;
    (tools.row(title).is_some() || is_script_tool(title)).then(|| raw_input.clone())
}

/// EXP-1279: the code-mode tool, `exec` on the `codemode` server, as either
/// adapter titles it: claude `mcp__codemode__exec` (contract
/// `script-card.json` `toolNameSuffix`), codex `mcp.codemode.exec`.
/// #EXP-2297 (`script-card.json` `settleCases`): a script's file changes as
/// ONE unified patch — folded by path (the first change's old text, the
/// last change's new text, first-change order), one section per file built
/// like an edit call's ([`wire::tool_diff::unified_diff`]); a file whose
/// text the host did not keep (over its cap) or that ends as it began has
/// no section. Empty = nothing to publish.
pub(crate) fn script_patch(changes: &[super::ScriptChange]) -> String {
    // (path, first old, last new, every change kept its text)
    let mut files: Vec<(&str, Option<&str>, Option<&str>, bool)> = Vec::new();
    for change in changes {
        match files.iter_mut().find(|(path, ..)| *path == change.path) {
            Some(file) => {
                file.2 = change.new.as_deref();
                file.3 &= change.new.is_some();
            }
            None => files.push((&change.path, change.old.as_deref(), change.new.as_deref(), change.new.is_some())),
        }
    }
    files
        .into_iter()
        .filter_map(|(path, old, new, whole)| Some(wire::tool_diff::unified_diff(path, old, new.filter(|_| whole)?)))
        .collect()
}

fn is_script_tool(title: &str) -> bool {
    let title = title.trim();
    let server = CODEMODE_SERVER_NAME;
    title.ends_with(&format!("{server}__exec")) || title.ends_with(&format!("mcp.{server}.exec"))
}

/// The script a code-mode `exec` input carries.
fn script_source(input: &Value) -> Option<&str> {
    input.get("script").and_then(Value::as_str)
}

/// EXP-846: `{id, identifier, title, url, count, status}` out of one of our
/// tools' answers. The fields are looked for on the payload itself and ONE
/// hop into a named wrapper (`{"issue": {...}}` is what most of our tools
/// answer with); `count` is a list answer's length, or its own `total`/`count`.
/// `None` when nothing was named — an empty preview is never published.
/// The contract row of `exponential_show` (`expToolDisplay`).
const SHOW_ROW: &str = "show";

/// #FEED-231: the message a show call posted or edited (its answer's
/// `messageId`).
fn shown_card_id(result: &Value) -> Option<String> {
    let payload = json_payload(result)?;
    let id = payload.get("messageId")?.as_str()?.trim();
    (!id.is_empty()).then(|| id.to_string())
}

fn exp_tool_preview(result: &Value) -> Option<wire::frames::ToolPreview> {
    let payload = json_payload(result)?;
    let count = list_count(&payload);
    let subject = subject_object(&payload);
    let string = |keys: &[&str]| -> Option<String> {
        let map = subject?;
        keys.iter()
            .filter_map(|key| map.get(*key).and_then(Value::as_str))
            .map(str::trim)
            .find(|value| !value.is_empty())
            .map(str::to_string)
    };
    let preview = wire::frames::ToolPreview {
        id: string(&["id"]),
        identifier: string(&["identifier"]),
        title: string(&["title", "name"]),
        url: string(&["prUrl", "url", "htmlUrl"]),
        count,
        status: string(&["status"]),
        refs: vec![],
    };
    (!preview.is_empty()).then_some(preview)
}

/// EXP-846: how many rows a LIST answer carried — the array itself, its own
/// `total`/`count`, or the single array a wrapper object holds.
fn list_count(payload: &Value) -> Option<u32> {
    let len = |len: usize| u32::try_from(len).ok();
    match payload {
        Value::Array(rows) => len(rows.len()),
        Value::Object(map) => {
            if let Some(total) = map
                .get("total")
                .or_else(|| map.get("count"))
                .and_then(Value::as_u64)
            {
                return u32::try_from(total).ok();
            }
            let mut arrays = map.values().filter_map(Value::as_array);
            let first = arrays.next()?;
            arrays.next().is_none().then(|| len(first.len()))?
        }
        _ => None,
    }
}

/// EXP-846: the object the preview's named fields live on — the payload, or
/// the single object a one-key wrapper holds (`{"issue": {...}}`). One hop
/// only: deeper guessing would put a nested row's id on the card.
fn subject_object(payload: &Value) -> Option<&Map<String, Value>> {
    let map = payload.as_object()?;
    const NAMED: [&str; 6] = ["id", "identifier", "title", "name", "prUrl", "url"];
    if NAMED.iter().any(|key| map.contains_key(*key)) {
        return Some(map);
    }
    let mut objects = map.values().filter_map(Value::as_object);
    let first = objects.next()?;
    objects.next().is_none().then_some(first)
}

/// EXP-785: the two ACP statuses that SETTLE a call; anything else is churn.
fn settle_status(status: ToolCallStatus) -> Option<ToolUpdateStatus> {
    match status {
        ToolCallStatus::Completed => Some(ToolUpdateStatus::Completed),
        ToolCallStatus::Failed => Some(ToolUpdateStatus::Failed),
        _ => None,
    }
}

/// EXP-850 §1: the local card bucket for a WIRE kind an adapter named in
/// `_meta` — the one path that can produce [`ToolCardKind::Wait`], which ACP
/// cannot express.
fn wire_card_kind(kind: WireToolKind) -> ToolCardKind {
    match kind {
        WireToolKind::Read => ToolCardKind::Read,
        WireToolKind::Edit => ToolCardKind::Edit,
        WireToolKind::Delete => ToolCardKind::Delete,
        WireToolKind::Move => ToolCardKind::Move,
        WireToolKind::Search => ToolCardKind::Search,
        WireToolKind::Execute => ToolCardKind::Execute,
        WireToolKind::Think => ToolCardKind::Think,
        WireToolKind::Fetch => ToolCardKind::Fetch,
        WireToolKind::SwitchMode => ToolCardKind::SwitchMode,
        WireToolKind::Wait => ToolCardKind::Wait,
        // EXP-1279: the local card has no script shape of its own.
        WireToolKind::Script | WireToolKind::Other => ToolCardKind::Other,
    }
}

fn card_kind(kind: ToolKind) -> ToolCardKind {
    match kind {
        ToolKind::Read => ToolCardKind::Read,
        ToolKind::Edit => ToolCardKind::Edit,
        ToolKind::Delete => ToolCardKind::Delete,
        ToolKind::Move => ToolCardKind::Move,
        ToolKind::Search => ToolCardKind::Search,
        ToolKind::Execute => ToolCardKind::Execute,
        ToolKind::Think => ToolCardKind::Think,
        ToolKind::Fetch => ToolCardKind::Fetch,
        ToolKind::SwitchMode => ToolCardKind::SwitchMode,
        _ => ToolCardKind::Other,
    }
}

fn card_status(status: ToolCallStatus) -> ToolCardStatus {
    match status {
        ToolCallStatus::Pending => ToolCardStatus::Pending,
        ToolCallStatus::Completed => ToolCardStatus::Completed,
        ToolCallStatus::Failed => ToolCardStatus::Failed,
        _ => ToolCardStatus::InProgress,
    }
}

/// The phase edge a host renders as a banner — re-exported here so the
/// lifecycle and the mapper agree on one vocabulary.
pub fn phase_event(phase: EnginePhase) -> LocalFeedEvent {
    LocalFeedEvent::Phase(phase)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod exp850_tests;

/// EXP-1224: the agent's own turns. Claude continues on its own after a
/// `result` whenever a background task's notification is pending — a turn no
/// prompt opened. The slot must read `started` for it, or every client shows
/// the working run as "Done".
#[cfg(test)]
mod exp1224_tests;

/// EXP-1292: the Conversation half of the mapper — a turn's reply, the
/// cards, and an answered card mapped back onto the open ask.
#[cfg(test)]
mod conversation_tests;

#[cfg(test)]
mod exp_tool_title_tests;
