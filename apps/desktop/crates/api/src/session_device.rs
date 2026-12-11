//! Typed `sessions.*` DEVICE procedures (EXP-1292) — the half of
//! the session router the machine that RUNS a session calls. Shapes verified
//! against `apps/web/src/lib/trpc/sessions.ts`:
//!
//! - `sessions.brief({sessionId})` → `{brief, teamPrompt, agentInstructions,
//!   parentBranch, rootAgentId?}` — **query**: the server-composed first prompt plus the
//!   system-append layers (runbook + team prompt + agent instructions).
//! - `sessions.claim({sessionId, branch?})` — **mutation**, queued → running
//!   (idempotent for the claiming device). Called BEFORE the launcher
//!   prepares anything.
//! - `sessions.report({sessionId, status?, busy?, needsInput?, blocked?,
//!   branch?, title?})` — **mutation**, the device-written state: running ⇄
//!   idle, busy, needs_input, the usage wall, the branch the launcher chose,
//!   the CLI's auto-title; `ended` when the agent process is gone.
//! - `sessions.reply({sessionId, body, card?})` → `{messageId}` — the agent's
//!   side of the Conversation: a turn's final reply text and/or a card.
//! - `sessions.consume({sessionId, messageIds})` — the device delivered these
//!   person messages into the agent (≤100 ids per call).
//! - `sessions.send({sessionId, text})` → `{sessionId, messageId}` — here ONLY
//!   as [`post_message`], the device posting a trigger firing into its own
//!   agent's channel (the people-side `sessions.*` wrappers live elsewhere).
//!
//! The database is the bus: a start is a `queued` sessions row naming this
//! device and a message is a `messages` row, both picked up off the Electric
//! shapes — there is no relay start path and no heartbeat anymore. Every
//! mutation returns a `txid` the device never awaits (it reads its own writes
//! back off the shape), so the outputs are decoded tolerantly.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::trpc::TrpcClient;

/// The server's `consume` cap (`messageIds` `.max(100)`).
pub const CONSUME_CHUNK: usize = 100;

/// `sessions.brief` output.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionBrief {
    /// The seed prompt (fixtures/session-brief.json): the subject, the
    /// action's rendered prompt, the starting message.
    #[serde(default)]
    pub brief: String,
    /// The team's agent prompt (owner-edited, EXP-1025); `None` = none set.
    #[serde(default)]
    pub team_prompt: Option<String>,
    /// A team agent's instructions (kind `agent` roots and their trees).
    #[serde(default)]
    pub agent_instructions: Option<String>,
    /// A child's parent branch: its worktree bases on `origin/<parent>`.
    #[serde(default)]
    pub parent_branch: Option<String>,
    /// #EXP-1383: the tree ROOT's `agent_id` (the agent whose conversation
    /// the session belongs to, a child's too); `None` = a chat's tree, or
    /// a server that does not send it yet.
    #[serde(default)]
    pub root_agent_id: Option<String>,
    /// The member's conversation with their voice agent (the precondition of
    /// `screen_memory`); `false` from a server that does not send it. It
    /// runs with permissions bypassed like every other session.
    #[serde(default)]
    pub voice_policy: bool,
    /// NEW-58 (`fixtures/screen-memory.json` TOOL): the voice conversation is
    /// private to its member (the agent on their own machine shared with no
    /// team, the conversation not `shared`), so it may get screen memory;
    /// `false` from a server that does not send it (fails closed).
    #[serde(default)]
    pub screen_memory: bool,
    /// #EXP-1961 (etalk voice-call.json `callSession`): this session is a
    /// voice CALL (a child of the chat): its launch adds the voice section;
    /// `false` from a server that does not send it.
    #[serde(default)]
    pub call: bool,
    /// #EXP-2119 (session-brief.json AWAITS): a team agent's group chat has
    /// nothing to say at its launch: the engine starts with NO first prompt
    /// and the pending message is its first turn; `false` from a server that
    /// does not send it.
    #[serde(default)]
    pub awaits_message: bool,
    /// #EXP-2631 (`chat-express.json`): nobody reads this session in
    /// person (a child, or a root another live session watches; never a
    /// team agent's conversation): its launch carries no Express layer;
    /// `false` from a server that does not send it.
    #[serde(default)]
    pub unattended: bool,
    /// EXP-1458 (FEED-178): the first person message when it is SEALED
    /// (its envelope, untouched): `brief` was composed WITHOUT its text,
    /// and the device opens it and puts it in as the Request itself.
    #[serde(default)]
    pub sealed_text: Option<String>,
    /// FEED-180: `sealed_text`'s attachments as the lines a plaintext body
    /// gets appended (`![name](/api/attachments/<id>)` for an image, a plain
    /// link otherwise); the device appends them to the opened text.
    #[serde(default)]
    pub sealed_attachments: Vec<String>,
    /// EXP-1542 (#FEED-169): the move this session continues (its old
    /// device hands the branch on); `None` = it never moved, or an older
    /// server.
    #[serde(default)]
    pub moved: Option<SessionMove>,
    /// Team-shared agent memory (part of #EXP-2584, agent-memory.json
    /// LAUNCH): the run's memories, newest first, one per name; `None` from
    /// a server that does not have them yet.
    #[serde(default)]
    pub memories: Option<Vec<LaunchMemory>>,
}

/// One memory of `sessions.brief` `memories`: the launcher writes it as
/// `<name>.md` into the run's memory dir.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchMemory {
    pub name: String,
    pub description: String,
    /// Contract `agentMemoryType`.
    #[serde(rename = "type")]
    pub kind: String,
    pub body: String,
    #[serde(default)]
    pub updated_at: String,
}

/// EXP-1542: a move's record (`sessions.brief` `moved`,
/// `sessions.moveState`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionMove {
    pub move_id: String,
    /// The row that moved (a relocation's ended row, or the revived root).
    pub session_id: String,
    #[serde(default)]
    pub continuation_id: String,
    pub from_device_id: String,
    #[serde(default)]
    pub to_device_id: String,
    /// When the server recorded the move (ISO 8601).
    #[serde(default)]
    pub moved_at: Option<String>,
    /// `None` = the source device has not handed off yet.
    #[serde(default)]
    pub handed_off: Option<HandedOff>,
}

/// EXP-1542: what the source device did with the moved session's work.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandedOff {
    /// `pushed` (origin's branch is current) | `parked` (on `leftover`) |
    /// `none` (nothing to hand on).
    pub outcome: String,
    #[serde(default)]
    pub leftover: Option<String>,
}

impl SessionBrief {
    /// #EXP-1383: the brief says the session runs in an agent's
    /// conversation tree — the root names its agent, or the server
    /// composed agent instructions (only an agent tree has any).
    pub fn in_agent_tree(&self) -> bool {
        let set = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
        set(&self.root_agent_id) || set(&self.agent_instructions)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionIdInput<'a> {
    session_id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BriefInput<'a> {
    session_id: &'a str,
    /// Asks for the run's team memories (an older server ignores it).
    with_memories: bool,
}

/// `sessions.brief` — query, with the run's memories.
pub fn brief(trpc: &TrpcClient, session_id: &str) -> Result<SessionBrief, ApiError> {
    trpc.query_with_input("sessions.brief", &BriefInput { session_id, with_memories: true })
}

/// One new or changed memory file of `memories.upsert`.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryWrite {
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub body: String,
    /// The file's time, ISO 8601 UTC.
    pub written_at: String,
}

/// A memory file the launcher wrote that is gone.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryArchive {
    pub name: String,
    pub written_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoryUpsertInput<'a> {
    session_id: &'a str,
    mode: &'a str,
    writes: &'a [MemoryWrite],
    archives: &'a [MemoryArchive],
}

/// One entry's outcome: created | updated | unchanged | stale | skipped |
/// refused | archived | missing.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryResult {
    pub name: String,
    pub outcome: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct MemoryUpsertOutput {
    #[serde(default)]
    results: Vec<MemoryResult>,
}

/// `memories.upsert` — mutation (part of #EXP-2584): the run's memory dir
/// changes since the launcher last synced it (`mode` `sync`), or the
/// one-time `import`. Results in input order, writes then archives.
pub fn memories_upsert(
    trpc: &TrpcClient,
    session_id: &str,
    mode: &str,
    writes: &[MemoryWrite],
    archives: &[MemoryArchive],
) -> Result<Vec<MemoryResult>, ApiError> {
    let out: MemoryUpsertOutput =
        trpc.mutation("memories.upsert", &MemoryUpsertInput { session_id, mode, writes, archives })?;
    Ok(out.results)
}

/// EXP-1542 `sessions.moveState` — query: the move a continuation came
/// from (re-read while it waits for the hand-off).
pub fn move_state(trpc: &TrpcClient, session_id: &str) -> Result<Option<SessionMove>, ApiError> {
    trpc.query_with_input("sessions.moveState", &SessionIdInput { session_id })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HandedOffInput<'a> {
    move_id: &'a str,
    outcome: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    leftover: Option<&'a str>,
}

/// EXP-1542 `sessions.handedOff` — mutation: the SOURCE device of a move
/// reports its hand-off (`pushed` | `parked` + `leftover` | `none`). Once
/// per move server-side; a repeat is harmless.
pub fn handed_off(trpc: &TrpcClient, move_id: &str, outcome: &str, leftover: Option<&str>) -> Result<(), ApiError> {
    let _: serde::de::IgnoredAny =
        trpc.mutation("sessions.handedOff", &HandedOffInput { move_id, outcome, leftover })?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpPicksOutput {
    #[serde(default)]
    mcp_server_ids: Vec<String>,
}

/// EXP-1334: `sessions.mcpPicks` — query, the session's server-only team MCP
/// pick (sorted ids, empty = none). The device compares it, between turns,
/// with the pick its run launched with (`sessions.configure` may move it).
pub fn mcp_picks(trpc: &TrpcClient, session_id: &str) -> Result<Vec<String>, ApiError> {
    let output: McpPicksOutput = trpc.query_with_input("sessions.mcpPicks", &SessionIdInput { session_id })?;
    let mut ids = output.mcp_server_ids;
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkillPicksOutput {
    #[serde(default)]
    skill_ids: Vec<String>,
}

/// #EXP-1658: `sessions.skillPicks` — query, the session's server-only skill
/// pick (sorted ids, empty = none), compared between turns like
/// [`mcp_picks`].
pub fn skill_picks(trpc: &TrpcClient, session_id: &str) -> Result<Vec<String>, ApiError> {
    let output: SkillPicksOutput = trpc.query_with_input("sessions.skillPicks", &SessionIdInput { session_id })?;
    let mut ids = output.skill_ids;
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaimInput<'a> {
    session_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<&'a str>,
}

/// `sessions.claim` — mutation, queued → running for THIS device. The host
/// calls it before preparing the launch (normally `branch: None`; the
/// launcher reports the branch it chose via [`report`] once the worktree
/// exists). A refusal (another device claimed it, the row ended) is an
/// error the host turns into "skip this row".
///
/// EXP-1252: `device_id` names the claiming device — the server refuses
/// (FORBIDDEN) a claim from a device the row no longer names (a moved
/// session), so one row never runs in two places.
pub fn claim(
    trpc: &TrpcClient,
    session_id: &str,
    device_id: Option<&str>,
    branch: Option<&str>,
) -> Result<(), ApiError> {
    let device_id = device_id.filter(|id| !id.is_empty());
    let _: serde::de::IgnoredAny =
        trpc.mutation("sessions.claim", &ClaimInput { session_id, device_id, branch })?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResealTargetInput<'a> {
    session_id: &'a str,
    device_id: &'a str,
}

/// #EDE-97 (`sealed-content.json` `clearTree`): the session's first message
/// while it is still plaintext and the server would take its re-sealing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResealTarget {
    pub message_id: String,
    pub body: String,
}

/// #EDE-97 `sessions.resealTarget` — query (the claiming device only):
/// `None` = nothing to re-seal.
pub fn reseal_target(trpc: &TrpcClient, session_id: &str, device_id: &str) -> Result<Option<ResealTarget>, ApiError> {
    trpc.query_with_input("sessions.resealTarget", &ResealTargetInput { session_id, device_id })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResealInput<'a> {
    session_id: &'a str,
    device_id: &'a str,
    message_id: &'a str,
    body: &'a str,
}

/// #EDE-97 `sessions.reseal` — mutation: replaces the first message's
/// plaintext body with `body`, the same text sealed to the tree's current
/// key (a body envelope). Refused unless the server's `resealCases` hold.
pub fn reseal(trpc: &TrpcClient, session_id: &str, device_id: &str, message_id: &str, body: &str) -> Result<(), ApiError> {
    let _: serde::de::IgnoredAny =
        trpc.mutation("sessions.reseal", &ResealInput { session_id, device_id, message_id, body })?;
    Ok(())
}

/// The status a device may report (`sessionStatusSchema` minus `queued`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportStatus {
    Running,
    Idle,
    Ended,
}

/// NEW-17: why a run's PROCESS went away without the agent finishing
/// (`sessions.report {lost}`): the server never ends the session on it and,
/// when it was mid-turn, flags the `restarted` interruption (its device
/// continues it). An older server strips the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LostReason {
    /// Killed, OOM-killed or crashed under a live host.
    ProcessLost,
    /// The host itself stopped (a daemon restart, an app quit) mid-turn.
    DaemonRestart,
}

/// #FEED-253: why a device ENDED a run itself (`sessions.report {status:
/// ended, endReason}`): the server's end report says it instead of "Ended
/// without a summary.". An older server strips the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    /// The engine's stall watchdog: no output mid-turn, an interrupt
    /// changed nothing (`eagent::engine::stall`).
    Stalled,
}

/// The usage wall a device saw (EXP-804) — the server's
/// `codingSessionBlockedSchema` wire shape. EXP-1292: owned (it now rides
/// [`SessionReport`], which hosts keep across ticks).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedInput {
    pub kind: String,
    pub agent: String,
    pub window: String,
    pub resets_at: Option<String>,
    pub since: String,
    /// EXP-1005: `true` = this device handles the wall itself (rotates the
    /// run to another account, or waits the reset out), so the server sends
    /// the owner no rate-limit notification. Absent = the server notifies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handled: Option<bool>,
}

/// `sessions.report` input. Every `None` stays off the wire (unchanged);
/// `blocked: Some(None)` sends an explicit `null` (the wall cleared).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<ReportStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_input: Option<bool>,
    /// EXP-1374: busy ONLY because background tasks (shell, workflow,
    /// subagent) still run after the turn ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Option<BlockedInput>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// #FEED-348: the branch the worktree was cut from (`origin/<base>`),
    /// sent with `branch`; the merge train holds an ancestor's PR only for
    /// a busy session feeding its head. An older server strips the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// EXP-1458: the title sealed to the tree (a body envelope), sent
    /// INSTEAD of `title` once the root has a key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sealed_title: Option<String>,
    /// EXP-849: the login (profile id) the run ACTUALLY runs on — a start
    /// pick or a rotation may move it off the row's `account`. An older
    /// server strips the key (its zod object is not strict).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// EXP-1334: the agent's model as the run is on it (a `/model` switch
    /// mid-session), so a resume launches on it. The server ignores one
    /// outside the agent's vocabulary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// EXP-1252: the reporting device. A report from a device the row no
    /// longer names (a moved session's late write) is a no-op server-side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// EXP-1418: on a turn-end report (`status: idle` / `busy: false`),
    /// whether an interrupt (a person's Stop) cut that turn; `false` = it
    /// finished by itself, so a Stop that raced it holds nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<bool>,
    /// NEW-17: the run's process went away without the agent finishing it
    /// ([`LostReason`]); sent with the run's last status, and the ONLY
    /// report of that death (any later report clears the interruption).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lost: Option<LostReason>,
    /// NEW-17: with `lost`, whether a turn was still open when the process
    /// went away (the row may already read idle off a late tick).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mid_turn: Option<bool>,
    /// #FEED-253: with `status: ended`, why the device ended the run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_reason: Option<EndReason>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportInput<'a> {
    session_id: &'a str,
    #[serde(flatten)]
    report: &'a SessionReport,
}

/// `sessions.report` — mutation. One write for every device-owned field
/// (replaces the old per-field `codingSessions.set*` setters and the
/// heartbeat). Fire-and-forget for the tickers: they retry an unlanded
/// write on their next edge.
pub fn report(trpc: &TrpcClient, session_id: &str, report: &SessionReport) -> Result<(), ApiError> {
    report_reply(trpc, session_id, report).map(drop)
}

/// #EXP-2058: what `sessions.report` answered: the row's status once the
/// report landed. An `ended` report the server kept alive (a chat's root,
/// an agent, a lost run) reads idle; an older server says nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReportReply {
    /// The row reads `ended` now: this report ended it, or it already was.
    pub ended: bool,
}

/// [`report`], with the server's answer.
pub fn report_reply(trpc: &TrpcClient, session_id: &str, report: &SessionReport) -> Result<ReportReply, ApiError> {
    let reply: serde_json::Value = trpc.mutation("sessions.report", &ReportInput { session_id, report })?;
    Ok(ReportReply { ended: reply.get("status").and_then(serde_json::Value::as_str) == Some("ended") })
}

// EXP-1426: the reply cards are the agent core's vocabulary (its mapper
// produces them); `sessions.reply` posts them as they serialize.
pub use eagent::engine::reply::{option_descriptions, ReplyCard, ReplyOption};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReplyInput<'a, C: Serialize> {
    session_id: &'a str,
    body: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<&'a C>,
    #[serde(flatten)]
    extras: &'a ReplyExtras,
}

/// EXP-1458: a sealed reply's companions (`sessions.reply`): every `None`
/// stays off the wire.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyExtras {
    /// The members a sealed body mentions (user ids), in clear.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention_user_ids: Option<Vec<String>>,
    /// A sealed question/plan card's ask text (what a listener's agent
    /// reads), a body envelope for the session's OWN tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_text: Option<String>,
    /// The body (or ask text) re-sealed for each listening tree outside
    /// the session's own ([`listeners`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listener_copies: Option<Vec<ListenerCopy>>,
    /// #FEED-370: the device's own notice about the session (not its
    /// agent's turn): only its parent hears it, never a watcher.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<bool>,
}

/// One `listenerCopies` entry: `body` sealed to `root_id`'s tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenerCopy {
    pub root_id: String,
    pub body: String,
}

/// EXP-1458: a tree outside the session's own that its sealed lines reach
/// (`sessions.listeners`, `sessions.reply`'s `listeners`), with its current
/// key; a keyless tree has neither (its listeners get the neutral line).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenerTree {
    pub root_id: String,
    #[serde(default)]
    pub epoch: Option<u32>,
    #[serde(default)]
    pub public_key: Option<String>,
}

/// `sessions.reply`'s result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyResult {
    #[serde(default)]
    pub message_id: String,
    /// Only for a sealed reply, and only when it reaches another tree.
    #[serde(default)]
    pub listeners: Vec<ListenerTree>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageIdOutput {
    message_id: String,
}

/// `sessions.reply` — mutation: the agent's reply text (a turn's FINAL
/// message; may be empty beside a card) and/or a card. Returns the new
/// `messages` row id.
pub fn reply(
    trpc: &TrpcClient,
    session_id: &str,
    body: &str,
    card: Option<&ReplyCard>,
) -> Result<String, ApiError> {
    let extras = ReplyExtras::default();
    let output: MessageIdOutput =
        trpc.mutation("sessions.reply", &ReplyInput { session_id, body, card, extras: &extras })?;
    Ok(output.message_id)
}

pub use eagent::engine::reply::{SubagentRow, SubagentRowStatus};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubagentInput<'a> {
    session_id: &'a str,
    key: &'a str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    failed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentOutput {
    #[serde(default)]
    session_id: Option<String>,
}

/// #EXP-1731: `sessions.subagent` — mutation: one CLI subagent edge under
/// `session_id` (its parent) as its child `sessions` row. The first edge of
/// `row.key` writes the row, a later `running` is progress, `ended` ends it
/// with its summary; the server never wakes the parent for it. Returns the
/// child row id (`None` = the server ignored the edge).
pub fn subagent(trpc: &TrpcClient, session_id: &str, row: &SubagentRow) -> Result<Option<String>, ApiError> {
    let output: SubagentOutput = trpc.mutation(
        "sessions.subagent",
        &SubagentInput {
            session_id,
            key: &row.key,
            status: row.status.as_str(),
            title: row.title.as_deref(),
            summary: row.summary.as_deref(),
            failed: row.failed,
        },
    )?;
    Ok(output.session_id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LeftoverInput<'a> {
    session_id: &'a str,
    branch: &'a str,
}

/// #EXP-1618: `sessions.leftover` — mutation: the session's unpushed work
/// was parked on `branch` (`exp/leftover-<id8>`). The server posts the
/// conversation's line and tells the starter in the inbox.
pub fn leftover(trpc: &TrpcClient, session_id: &str, branch: &str) -> Result<(), ApiError> {
    let _: serde::de::IgnoredAny = trpc.mutation("sessions.leftover", &LeftoverInput { session_id, branch })?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NoKeyHolderInput<'a> {
    session_id: &'a str,
    reason: &'a str,
}

/// #EXP-1959: `sessions.noKeyHolder` — mutation: this device holds no key
/// holder (eNet off for `reason`, a `sealing::HolderOff` code), so its
/// agent's replies into the session's encrypted tree cannot be sealed. The
/// server posts the conversation's ONE line (its own words, in clear).
pub fn no_key_holder(trpc: &TrpcClient, session_id: &str, reason: &str) -> Result<(), ApiError> {
    let _: serde::de::IgnoredAny = trpc.mutation("sessions.noKeyHolder", &NoKeyHolderInput { session_id, reason })?;
    Ok(())
}

/// EXP-1458: [`reply`] as the engine posts it: the card as JSON (a SEALED
/// card, `{...clear, sealed}`, is no [`ReplyCard`]), `body` possibly a body
/// envelope, and the sealed reply's [`ReplyExtras`]. Returns the row id and
/// the listening trees.
pub fn reply_sealed(
    trpc: &TrpcClient,
    session_id: &str,
    body: &str,
    card: Option<&serde_json::Value>,
    extras: &ReplyExtras,
) -> Result<ReplyResult, ApiError> {
    trpc.mutation("sessions.reply", &ReplyInput { session_id, body, card, extras })
}

/// EXP-1458: `sessions.listeners` — query, the trees outside the session's
/// own its sealed lines reach, with their current keys.
pub fn listeners(trpc: &TrpcClient, session_id: &str) -> Result<Vec<ListenerTree>, ApiError> {
    trpc.query_with_input("sessions.listeners", &SessionIdInput { session_id })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConsumeInput<'a> {
    session_id: &'a str,
    message_ids: &'a [String],
}

/// `sessions.consume` — mutation: these person messages reached the agent.
/// Chunked to [`CONSUME_CHUNK`] ids per call; an empty slice is a no-op (the
/// server refuses `[]`). Stops at the first failing chunk.
pub fn consume(trpc: &TrpcClient, session_id: &str, message_ids: &[String]) -> Result<(), ApiError> {
    for chunk in message_ids.chunks(CONSUME_CHUNK) {
        let _: serde::de::IgnoredAny = trpc.mutation(
            "sessions.consume",
            &ConsumeInput {
                session_id,
                message_ids: chunk,
            },
        )?;
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PostMessageInput<'a> {
    session_id: &'a str,
    text: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendOutput {
    #[serde(default)]
    message_id: Option<String>,
}

/// `sessions.send({sessionId, text})` — a trigger firing posted into the
/// agent's own channel (the agent wakes on it like on any message). Returns
/// the `messages` row id.
pub fn post_message(trpc: &TrpcClient, session_id: &str, text: &str) -> Result<String, ApiError> {
    let output: SendOutput =
        trpc.mutation("sessions.send", &PostMessageInput { session_id, text })?;
    output
        .message_id
        .ok_or_else(|| ApiError::Decode("sessions.send: no messageId".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trpc::tests::one_shot_server;
    use crate::StaticToken;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::time::Duration;

    const SESSION: &str = "11111111-1111-4111-8111-111111111111";

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(StaticToken("tok".to_string())))
    }

    fn body_of(request: &str) -> &str {
        request.split("\r\n\r\n").nth(1).unwrap_or_default()
    }

    /// #EXP-1383: `rootAgentId` decodes, and either it or composed agent
    /// instructions mark the session as one of an agent's tree.
    #[test]
    fn brief_marks_an_agent_tree() {
        let decoded: SessionBrief =
            serde_json::from_str(r#"{"brief":"","rootAgentId":"ag-1"}"#).unwrap();
        assert_eq!(decoded.root_agent_id.as_deref(), Some("ag-1"));
        assert!(decoded.in_agent_tree());
        let instructed = SessionBrief {
            agent_instructions: Some("Triage.".to_string()),
            ..SessionBrief::default()
        };
        assert!(instructed.in_agent_tree());
        let blank = SessionBrief {
            root_agent_id: Some(" ".to_string()),
            agent_instructions: Some(String::new()),
            ..SessionBrief::default()
        };
        assert!(!blank.in_agent_tree());
        assert!(!SessionBrief::default().in_agent_tree());
    }

    /// #EXP-2631: an older server sends no `unattended`: read as attended
    /// (the launch keeps the Express layer).
    #[test]
    fn brief_reads_unattended_and_defaults_to_attended() {
        let brief: SessionBrief = serde_json::from_str(r#"{"brief":"Hi.","unattended":true}"#).unwrap();
        assert!(brief.unattended);
        let brief: SessionBrief = serde_json::from_str(r#"{"brief":"Hi."}"#).unwrap();
        assert!(!brief.unattended);
    }

    #[test]
    fn brief_without_screen_memory_fails_closed() {
        let brief: SessionBrief = serde_json::from_str(r#"{"brief":"Hi.","voicePolicy":true}"#).unwrap();
        assert!(brief.voice_policy);
        assert!(!brief.screen_memory, "an older server never grants screen memory");
    }

    #[test]
    fn brief_queries_with_the_session_id_and_decodes_the_layers() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"brief":"Work on EXP-1.","teamPrompt":"Be terse.","agentInstructions":null,"parentBranch":"exp/EXP-0","voicePolicy":true,"screenMemory":true,"sealedText":"exp-sealed:v1:1:AAAA","sealedAttachments":["![a.png](/api/attachments/a-1)"],"moved":{"moveId":"mv-1","sessionId":"s-old","continuationId":"s-new","fromDeviceId":"dev-a","toDeviceId":"dev-b","movedAt":"2026-11-01T00:00:00.000Z","handedOff":{"outcome":"parked","leftover":"exp/leftover-1a2b3c4d","at":"2026-11-01T00:00:01.000Z"}},"memories":[{"name":"ci","description":"CI rules","type":"project","body":"Run the gate.","updatedAt":"2026-12-08T10:00:00.000Z"}]}}}"#,
        );
        let brief = brief(&client(&base), SESSION).unwrap();
        assert_eq!(
            brief,
            SessionBrief {
                brief: "Work on EXP-1.".to_string(),
                team_prompt: Some("Be terse.".to_string()),
                agent_instructions: None,
                parent_branch: Some("exp/EXP-0".to_string()),
                root_agent_id: None,
                voice_policy: true,
                screen_memory: true,
                call: false,
                awaits_message: false,
                unattended: false,
                sealed_text: Some("exp-sealed:v1:1:AAAA".to_string()),
                sealed_attachments: vec!["![a.png](/api/attachments/a-1)".to_string()],
                // EXP-1542: the move it continues, handed off.
                moved: Some(SessionMove {
                    move_id: "mv-1".to_string(),
                    session_id: "s-old".to_string(),
                    continuation_id: "s-new".to_string(),
                    from_device_id: "dev-a".to_string(),
                    to_device_id: "dev-b".to_string(),
                    moved_at: Some("2026-11-01T00:00:00.000Z".to_string()),
                    handed_off: Some(HandedOff {
                        outcome: "parked".to_string(),
                        leftover: Some("exp/leftover-1a2b3c4d".to_string()),
                    }),
                }),
                // Part of #EXP-2584: the run's team memories.
                memories: Some(vec![LaunchMemory {
                    name: "ci".to_string(),
                    description: "CI rules".to_string(),
                    kind: "project".to_string(),
                    body: "Run the gate.".to_string(),
                    updated_at: "2026-12-08T10:00:00.000Z".to_string(),
                }]),
            }
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // `{"sessionId":"…","withMemories":true}` percent-encoded into the query string.
        assert!(
            request.starts_with(&format!(
                "GET /api/trpc/sessions.brief?input=%7B%22sessionId%22%3A%22{SESSION}%22%2C%22withMemories%22%3Atrue%7D HTTP/1.1"
            )),
            "{request}"
        );
    }

    /// Part of #EXP-2584: `memories.upsert` posts the run's changes and
    /// decodes one outcome per entry.
    #[test]
    fn memories_upsert_posts_the_changes() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"results":[{"name":"ci","outcome":"updated"},{"name":"old","outcome":"archived"}]}}}"#,
        );
        let writes = [MemoryWrite {
            name: "ci".to_string(),
            description: "CI rules".to_string(),
            kind: "project".to_string(),
            body: "Run the gate.".to_string(),
            written_at: "2026-12-08T10:00:00.000Z".to_string(),
        }];
        let archives = [MemoryArchive { name: "old".to_string(), written_at: "2026-12-08T10:00:01.000Z".to_string() }];
        let results = memories_upsert(&client(&base), SESSION, "sync", &writes, &archives).unwrap();
        assert_eq!(results.iter().map(|r| r.outcome.as_str()).collect::<Vec<_>>(), ["updated", "archived"]);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/memories.upsert HTTP/1.1"), "{request}");
        assert_eq!(
            body_of(&request),
            format!(
                r#"{{"sessionId":"{SESSION}","mode":"sync","writes":[{{"name":"ci","description":"CI rules","type":"project","body":"Run the gate.","writtenAt":"2026-12-08T10:00:00.000Z"}}],"archives":[{{"name":"old","writtenAt":"2026-12-08T10:00:01.000Z"}}]}}"#
            )
        );
    }

    /// #EXP-1731: a subagent edge posts its key and status, the absent
    /// title/summary and a false `failed` stay off the wire.
    #[test]
    fn subagent_posts_the_edge_and_decodes_the_child_row() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"sessionId":"child-1"}}}"#);
        let row = SubagentRow {
            key: "task-1".to_string(),
            status: SubagentRowStatus::Running,
            title: None,
            summary: None,
            failed: false,
        };
        assert_eq!(subagent(&client(&base), SESSION, &row).unwrap().as_deref(), Some("child-1"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/sessions.subagent HTTP/1.1"), "{request}");
        assert_eq!(body_of(&request), format!(r#"{{"sessionId":"{SESSION}","key":"task-1","status":"running"}}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"sessionId":null}}}"#);
        let ended = SubagentRow {
            status: SubagentRowStatus::Ended,
            title: Some("Find the callers".to_string()),
            summary: Some("Found 3".to_string()),
            failed: true,
            ..row
        };
        assert_eq!(subagent(&client(&base), SESSION, &ended).unwrap(), None);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            body_of(&request),
            format!(r#"{{"sessionId":"{SESSION}","key":"task-1","status":"ended","title":"Find the callers","summary":"Found 3","failed":true}}"#)
        );
    }

    #[test]
    fn claim_posts_the_session_and_omits_an_absent_branch() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txid":12}}}"#);
        claim(&client(&base), SESSION, None, None).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/sessions.claim HTTP/1.1"));
        assert_eq!(body_of(&request), format!(r#"{{"sessionId":"{SESSION}"}}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txid":13}}}"#);
        claim(&client(&base), SESSION, Some("dev-1"), Some("exp/EXP-1")).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            body_of(&request),
            format!(r#"{{"sessionId":"{SESSION}","deviceId":"dev-1","branch":"exp/EXP-1"}}"#)
        );
    }

    /// EXP-1542: the source device's hand-off report (a parked one names
    /// its leftover; the rest omit it) and the continuation's re-read.
    #[test]
    fn hand_off_reports_and_move_state_reads() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"outcome":"parked","leftover":"exp/leftover-1"}}}"#);
        handed_off(&client(&base), "mv-1", "parked", Some("exp/leftover-1")).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/sessions.handedOff HTTP/1.1"), "{request}");
        assert_eq!(body_of(&request), r#"{"moveId":"mv-1","outcome":"parked","leftover":"exp/leftover-1"}"#);
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"outcome":"pushed","leftover":null}}}"#);
        handed_off(&client(&base), "mv-1", "pushed", None).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(body_of(&request), r#"{"moveId":"mv-1","outcome":"pushed"}"#);

        let (base, _captured) = one_shot_server(200, r#"{"result":{"data":null}}"#);
        assert_eq!(move_state(&client(&base), SESSION).unwrap(), None);
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"moveId":"mv-1","sessionId":"s-old","continuationId":"s-new","fromDeviceId":"dev-a","toDeviceId":"dev-b","movedAt":"t","handedOff":null}}}"#,
        );
        let state = move_state(&client(&base), SESSION).unwrap().unwrap();
        assert_eq!((state.from_device_id.as_str(), state.handed_off), ("dev-a", None));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/sessions.moveState?input="), "{request}");
    }

    /// NEW-5: a brief from a server that still names a `handoff` decodes
    /// (the field is ignored; no device restores a package any more).
    #[test]
    fn a_legacy_brief_handoff_is_ignored() {
        let brief: SessionBrief = serde_json::from_str(
            r#"{"brief":"x","handoff":{"sizeBytes":12,"fromDeviceId":"dev-a","fromDeviceName":"Laptop"}}"#,
        )
        .unwrap();
        assert_eq!(brief.brief, "x");
    }

    #[test]
    fn a_refused_claim_is_an_error() {
        let (base, _captured) = one_shot_server(
            409,
            r#"{"error":{"message":"Session already claimed","code":-32009,"data":{"code":"CONFLICT","httpStatus":409}}}"#,
        );
        assert!(claim(&client(&base), SESSION, None, None).is_err());
    }

    #[test]
    fn report_sends_only_the_set_fields() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txid":1}}}"#);
        report(
            &client(&base),
            SESSION,
            &SessionReport {
                status: Some(ReportStatus::Idle),
                busy: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/sessions.report HTTP/1.1"));
        assert_eq!(
            body_of(&request),
            format!(r#"{{"sessionId":"{SESSION}","status":"idle","busy":false}}"#)
        );
    }

    /// EXP-1458: a sealed title rides `sealedTitle` and no plaintext
    /// `title`; a sealed card posts as JSON.
    #[test]
    fn a_notice_reply_says_so_on_the_wire() {
        // #FEED-370: the server relays a notice to the parent only.
        let extras = ReplyExtras { notice: Some(true), ..ReplyExtras::default() };
        assert_eq!(serde_json::to_string(&extras).unwrap(), r#"{"notice":true}"#);
        assert_eq!(serde_json::to_string(&ReplyExtras::default()).unwrap(), "{}");
    }

    #[test]
    fn report_sends_a_sealed_title_and_reply_a_sealed_card() {
        let sealed = SessionReport { sealed_title: Some("exp-sealed:v1:1:AAAA".to_string()), ..Default::default() };
        assert_eq!(
            serde_json::to_string(&ReportInput { session_id: "s1", report: &sealed }).unwrap(),
            r#"{"sessionId":"s1","sealedTitle":"exp-sealed:v1:1:AAAA"}"#
        );
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"messageId":"m-9"}}}"#);
        let card = serde_json::json!({"kind": "question", "sealed": "v1:1:BBBB"});
        let extras = ReplyExtras {
            ask_text: Some("exp-sealed:v1:1:DDDD".to_string()),
            listener_copies: Some(vec![ListenerCopy { root_id: "r2".to_string(), body: "exp-sealed:v1:3:EEEE".to_string() }]),
            ..ReplyExtras::default()
        };
        let out = reply_sealed(&client(&base), SESSION, "exp-sealed:v1:1:CCCC", Some(&card), &extras).unwrap();
        assert_eq!(out, ReplyResult { message_id: "m-9".to_string(), listeners: Vec::new() });
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            body_of(&request).ends_with(&format!(
                r#"{{"sessionId":"{SESSION}","body":"exp-sealed:v1:1:CCCC","card":{{"kind":"question","sealed":"v1:1:BBBB"}},"askText":"exp-sealed:v1:1:DDDD","listenerCopies":[{{"rootId":"r2","body":"exp-sealed:v1:3:EEEE"}}]}}"#
            )),
            "{request}"
        );
        let decoded: ReplyResult = serde_json::from_str(
            r#"{"messageId":"m","txid":3,"listeners":[{"rootId":"r2","epoch":3,"publicKey":"k"},{"rootId":"r3","epoch":null,"publicKey":null}]}"#,
        )
        .unwrap();
        assert_eq!(decoded.listeners[0], ListenerTree { root_id: "r2".into(), epoch: Some(3), public_key: Some("k".into()) });
        assert_eq!(decoded.listeners[1], ListenerTree { root_id: "r3".into(), epoch: None, public_key: None });
    }

    #[test]
    fn report_serializes_every_field_and_the_blocked_tristate() {
        let wall = SessionReport {
            status: Some(ReportStatus::Running),
            busy: None,
            needs_input: Some(true),
            background: Some(true),
            blocked: Some(Some(BlockedInput {
                kind: "rate_limit".to_string(),
                agent: "claude".to_string(),
                window: "session".to_string(),
                resets_at: Some("2026-10-13T12:00:00Z".to_string()),
                since: "2026-10-13T10:00:00Z".to_string(),
                handled: Some(true),
            })),
            branch: Some("exp/EXP-1".to_string()),
            base_branch: Some("exp/session-1a2b3c4d".to_string()),
            title: Some("Fix the login".to_string()),
            sealed_title: None,
            account: Some("0a1b2c3d".to_string()),
            model: Some("opus".to_string()),
            device_id: Some("dev-1".to_string()),
            interrupted: Some(false),
            lost: Some(LostReason::ProcessLost),
            mid_turn: Some(true),
            end_reason: Some(EndReason::Stalled),
        };
        let input = ReportInput {
            session_id: "s1",
            report: &wall,
        };
        assert_eq!(
            serde_json::to_string(&input).unwrap(),
            r#"{"sessionId":"s1","status":"running","needsInput":true,"background":true,"blocked":{"kind":"rate_limit","agent":"claude","window":"session","resetsAt":"2026-10-13T12:00:00Z","since":"2026-10-13T10:00:00Z","handled":true},"branch":"exp/EXP-1","baseBranch":"exp/session-1a2b3c4d","title":"Fix the login","account":"0a1b2c3d","model":"opus","deviceId":"dev-1","interrupted":false,"lost":"process_lost","midTurn":true,"endReason":"stalled"}"#
        );

        // Some(None) = an explicit null (the wall cleared); a no-reset wall
        // keeps `resetsAt: null` and drops an unknown `handled`.
        let cleared = SessionReport {
            blocked: Some(None),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&ReportInput { session_id: "s1", report: &cleared }).unwrap(),
            r#"{"sessionId":"s1","blocked":null}"#
        );
        let open_ended = BlockedInput {
            kind: "rate_limit".to_string(),
            agent: "codex".to_string(),
            window: "weekly".to_string(),
            resets_at: None,
            since: "t".to_string(),
            handled: None,
        };
        assert_eq!(
            serde_json::to_string(&open_ended).unwrap(),
            r#"{"kind":"rate_limit","agent":"codex","window":"weekly","resetsAt":null,"since":"t"}"#
        );
        assert_eq!(
            serde_json::to_string(&ReportStatus::Ended).unwrap(),
            r#""ended""#
        );
    }

    #[test]
    fn reply_posts_body_and_card_and_returns_the_message_id() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"messageId":"m-1","txid":4}}}"#,
        );
        let card = ReplyCard::Question {
            question: "Which DB?".to_string(),
            options: vec![
                ReplyOption::new("Postgres", Some("Managed, shared")),
                ReplyOption::new("SQLite", None),
            ],
            question_id: "q-1".to_string(),
        };
        let id = reply(&client(&base), SESSION, "", Some(&card)).unwrap();
        assert_eq!(id, "m-1");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/sessions.reply HTTP/1.1"));
        assert_eq!(
            body_of(&request),
            format!(
                r#"{{"sessionId":"{SESSION}","body":"","card":{{"kind":"question","question":"Which DB?","options":["Postgres","SQLite"],"optionDescriptions":["Managed, shared",null],"questionId":"q-1"}}}}"#
            )
        );

        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"messageId":"m-2","txid":5}}}"#,
        );
        assert_eq!(reply(&client(&base), SESSION, "Done.", None).unwrap(), "m-2");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            body_of(&request),
            format!(r#"{{"sessionId":"{SESSION}","body":"Done."}}"#)
        );
    }

    #[test]
    fn reply_cards_match_the_message_card_wire() {
        let json = |card: &ReplyCard| serde_json::to_string(card).unwrap();
        // EXP-1322 sidecar: options post as labels; descriptions ride the
        // parallel `optionDescriptions` (null = none), omitted when no option
        // carries one.
        assert_eq!(
            json(&ReplyCard::Question {
                question: "Ship?".to_string(),
                options: vec![
                    ReplyOption::new("Now", Some("Behind a flag")),
                    ReplyOption::new("Later", Some("  ")),
                    ReplyOption::new("Never", None),
                ],
                question_id: "q-3".to_string(),
            }),
            r#"{"kind":"question","question":"Ship?","options":["Now","Later","Never"],"optionDescriptions":["Behind a flag",null,null],"questionId":"q-3"}"#
        );
        assert_eq!(
            json(&ReplyCard::Question {
                question: "Ship?".to_string(),
                options: vec!["Now".into(), ReplyOption::new("Never", Some(" "))],
                question_id: "q-4".to_string(),
            }),
            r#"{"kind":"question","question":"Ship?","options":["Now","Never"],"questionId":"q-4"}"#
        );
        assert_eq!(
            json(&ReplyCard::Question {
                question: "Anything?".to_string(),
                options: vec![],
                question_id: "q-5".to_string(),
            }),
            r#"{"kind":"question","question":"Anything?","options":[],"questionId":"q-5"}"#
        );
        assert_eq!(ReplyOption::new("Now", Some("x")).label(), "Now");
        assert_eq!(ReplyOption::new("Now", Some("x")).description(), Some("x"));
        assert_eq!(ReplyOption::new("Now", None).description(), None);
        assert_eq!(option_descriptions(&["A".into(), "B".into()]), None);
        assert_eq!(
            json(&ReplyCard::Subagent {
                title: "Review".to_string(),
                status: "completed".to_string(),
                summary: None,
            }),
            r#"{"kind":"subagent","title":"Review","status":"completed"}"#
        );
        assert_eq!(
            json(&ReplyCard::Subagent {
                title: "Review".to_string(),
                status: "failed".to_string(),
                summary: Some("No access".to_string()),
            }),
            r#"{"kind":"subagent","title":"Review","status":"failed","summary":"No access"}"#
        );
        for card in [
            ReplyCard::Question { question: String::new(), options: vec![], question_id: String::new() },
            ReplyCard::Subagent { title: String::new(), status: String::new(), summary: None },
        ] {
            let value = serde_json::to_value(&card).unwrap();
            let kind = value["kind"].as_str().unwrap();
            assert!(domain::contract::MESSAGE_CARD_KIND_VALUES.contains(&kind), "{kind}");
        }
    }

    /// A server answering `n` sequential requests (`Connection: close`, so
    /// every call dials anew), capturing each request.
    fn serve_n(n: usize, body: &'static str) -> (String, flume::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = flume::unbounded::<String>();
        std::thread::spawn(move || {
            for _ in 0..n {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut captured = Vec::new();
                let mut buf = [0u8; 8192];
                while let Ok(read) = stream.read(&mut buf) {
                    if read == 0 {
                        break;
                    }
                    captured.extend_from_slice(&buf[..read]);
                    let text = String::from_utf8_lossy(&captured);
                    if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if rest.len() >= length {
                            break;
                        }
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
                let _ = tx.send(String::from_utf8_lossy(&captured).into_owned());
            }
        });
        (format!("http://127.0.0.1:{port}"), rx)
    }

    #[test]
    fn consume_chunks_at_one_hundred_ids() {
        let ids: Vec<String> = (0..150).map(|i| format!("m-{i}")).collect();
        let (base, captured) = serve_n(2, r#"{"result":{"data":{"txid":9}}}"#);
        consume(&client(&base), SESSION, &ids).unwrap();
        let mut sizes = Vec::new();
        for _ in 0..2 {
            let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(request.starts_with("POST /api/trpc/sessions.consume HTTP/1.1"));
            let body: serde_json::Value = serde_json::from_str(body_of(&request)).unwrap();
            assert_eq!(body["sessionId"], SESSION);
            sizes.push(body["messageIds"].as_array().unwrap().len());
        }
        assert_eq!(sizes, vec![100, 50]);
        // An empty slice never reaches the server (it refuses `[]`).
        consume(&client("http://127.0.0.1:9"), SESSION, &[]).unwrap();
    }

    #[test]
    fn consume_posts_the_ids_in_order() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txid":9}}}"#);
        consume(
            &client(&base),
            SESSION,
            &["m-1".to_string(), "m-2".to_string()],
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            body_of(&request),
            format!(r#"{{"sessionId":"{SESSION}","messageIds":["m-1","m-2"]}}"#)
        );
    }

    #[test]
    fn post_message_sends_the_firing_into_the_agent() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"sessionId":"agent-1","messageId":"m-7","txid":3}}}"#,
        );
        let id = post_message(&client(&base), "agent-1", "## Trigger\nEvery hour").unwrap();
        assert_eq!(id, "m-7");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/sessions.send HTTP/1.1"));
        assert_eq!(
            body_of(&request),
            r###"{"sessionId":"agent-1","text":"## Trigger\nEvery hour"}"###
        );

        // A send that made no message (never expected for a text send) is a
        // decode error, not a silent empty id.
        let (base, _captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"sessionId":"agent-1","messageId":null,"txid":3}}}"#,
        );
        assert!(matches!(
            post_message(&client(&base), "agent-1", "x"),
            Err(ApiError::Decode(_))
        ));
    }
}
