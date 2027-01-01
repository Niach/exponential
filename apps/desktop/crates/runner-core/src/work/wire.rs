//! The device protocol of one work item: what the host reads about a
//! session it runs (its [`SessionBrief`]) and what it writes back (a
//! [`SessionReport`], a reply's [`ReplyExtras`], …). Moved here from
//! `api::session_device` (#EXP-2750), which re-exports them: the
//! Exponential backend sends them as they serialize (camelCase, every
//! `None` off the wire).

use serde::{Deserialize, Serialize};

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

/// One message of `sessions.forwardedIssues`: its forwarded issues' section.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ForwardedIssues {
    pub message_id: String,
    pub issue_brief: String,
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

/// One entry's outcome: created | updated | unchanged | stale | skipped |
/// refused | archived | missing.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryResult {
    pub name: String,
    pub outcome: String,
}

/// #EDE-97 (`sealed-content.json` `clearTree`): the session's first message
/// while it is still plaintext and the server would take its re-sealing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResealTarget {
    pub message_id: String,
    pub body: String,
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

/// #EXP-2058: what `sessions.report` answered: the row's status once the
/// report landed. An `ended` report the server kept alive (a chat's root,
/// an agent, a lost run) reads idle; an older server says nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReportReply {
    /// The row reads `ended` now: this report ended it, or it already was.
    pub ended: bool,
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

/// `sessions.answer` input: a question card takes `answer` (EXP-1280: or
/// `answers`, its picked labels), a plan card `decision` (`approved` |
/// `rejected`) + optional `feedback` and `answers` (`{questionId: labels}`);
/// either may carry `surfaceData`, the inline surface's data model at
/// answer time (`fixtures/plan-card.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerInput {
    pub message_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    /// An approval that starts in a fresh context (ask-dock.json
    /// `planOptions`); only with `decision: approved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fresh: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
    /// EXP-1280: a plan card's `{questionId: labels[]}`, a question card's
    /// `labels[]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<serde_json::Value>,
    /// EXP-1280: the inline surface's data model at answer time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_data: Option<serde_json::Value>,
    /// EXP-1458: the FULL card re-sealed with the answer in it
    /// (`{...clear, sealed}`); with it go only the clear `decision` /
    /// `fresh`, never `answer` / `answers` / `feedback` / `surfaceData`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sealed_card: Option<serde_json::Value>,
    /// #EXP-1561 (waiting-cards.json DISMISS): dismiss the card instead of
    /// answering it; sent ALONE (with `message_id`), nothing else rides
    /// along.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dismissed: Option<bool>,
    /// #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): the answer's uploaded
    /// pictures and files, strip order; clear beside a sealed card too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_ids: Option<Vec<String>>,
    /// #EXP-2740 (annotation.json WIRE): the answer's drawings, one per
    /// annotated picture (`{attachmentId, source, width, height, marks}`,
    /// `attachmentId` = one of `attachment_ids`); inside the envelope on a
    /// sealed card (`answerAnnotations`), never clear beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Vec<serde_json::Value>>,
}
