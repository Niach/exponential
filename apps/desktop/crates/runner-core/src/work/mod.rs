//! The work a backend hands the host and the device's writes about it.
//!
//! A [`WorkItem`] is one session of the tree (a root chat, an agent's
//! conversation, a child) as the host plans over it: where it runs, how
//! (agent, login, model, options) and in which state. A [`WorkMessage`] is
//! one line of its conversation: a person's input, another session's
//! report, a card. `coding::pickup::plan` decides on these alone; whatever
//! it decides that must reach the backend goes through the [`WorkSink`]
//! (claim, consume, brief, report, reseal, …).
//!
//! The Exponential backend fills both from its synced `sessions` /
//! `messages` rows ([`WorkItem::from`] a `domain::rows::SessionRow`); the
//! field names are the rows' so one vocabulary reads everywhere. What only
//! a screen reads (the chat's digest, guide, watch list, voice call) stays
//! on the row.

pub mod wire;

use std::fmt;

use domain::contract::{MESSAGE_AUTHOR_KIND_USER, SESSION_STATUS_ENDED, SESSION_STATUS_QUEUED};
use domain::sealed::SealState;

pub use wire::*;

/// One session of the tree, as the host plans and runs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkItem {
    pub id: String,
    pub team_id: Option<String>,
    pub parent_id: Option<String>,
    pub root_id: Option<String>,
    pub depth: Option<i64>,
    /// An agent's conversation (and its tree's root): persistent.
    pub agent_id: Option<String>,
    /// An app's editor session.
    pub app_id: Option<String>,
    pub user_id: Option<String>,
    /// The device that runs it.
    pub device_id: Option<String>,
    /// The agent CLI.
    pub cli: Option<String>,
    /// The login (a profile id) it runs on; `""`/`None` = the device's pick.
    pub account: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub computer_use: bool,
    pub subagent_model: Option<String>,
    pub repository_id: Option<String>,
    pub branch: Option<String>,
    /// `queued` | `running` | `idle` | `ended` (contract `sessionStatus`).
    pub status: Option<String>,
    pub busy: bool,
    pub background: bool,
    pub needs_input: bool,
    /// The usage wall or interruption the device reported.
    pub blocked: Option<serde_json::Value>,
    pub started_at: Option<String>,
    pub last_turn_at: Option<String>,
    pub ended_at: Option<String>,
    pub shared: bool,
    pub title: Option<String>,
    /// The tree's current seal (roots).
    pub seal_public_key: Option<String>,
    pub seal_epoch: Option<i64>,
    pub seal_rotate_epoch: Option<i64>,
    pub sealed_title: Option<String>,
    /// A clear tree: plaintext is its wire.
    pub clear_tree: bool,
    pub scope_team_ids: Option<Vec<String>>,
    pub sandboxed: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub plan_mode: bool,
}

impl WorkItem {
    /// A tree root (no parent).
    pub fn is_root(&self) -> bool {
        self.parent_id.as_deref().is_none_or(str::is_empty)
    }

    /// A persistent session (an agent's conversation): it idles instead of
    /// ending and its device revives it (`domain::session_kind`).
    pub fn is_persistent(&self) -> bool {
        domain::session_kind::is_persistent(self.agent_id.as_deref())
    }

    /// An agent's conversation session (`agent_id` set).
    pub fn is_agent(&self) -> bool {
        domain::session_kind::session_kind_of(self.agent_id.as_deref()) == domain::contract::SESSION_KIND_AGENT
    }

    pub fn is_ended(&self) -> bool {
        self.status_is(SESSION_STATUS_ENDED)
    }

    pub fn is_queued(&self) -> bool {
        self.status_is(SESSION_STATUS_QUEUED)
    }

    /// `status` equals the contract `sessionStatus` value.
    pub fn status_is(&self, status: &str) -> bool {
        self.status.as_deref() == Some(status)
    }

    /// EXP-1374: an INTERRUPTION its device continues by itself — `blocked`
    /// names `device_offline` | `restarted` with `resume: true` (the run
    /// was mid-turn). The kind, else `None`.
    pub fn continue_interruption(&self) -> Option<&str> {
        let blocked = self.blocked.as_ref()?;
        let kind = blocked.get("kind")?.as_str()?;
        let resume = blocked.get("resume").and_then(serde_json::Value::as_bool) == Some(true);
        (resume && matches!(kind, "device_offline" | "restarted")).then_some(kind)
    }

    /// Hosted by this device.
    pub fn on_device(&self, device_id: &str) -> bool {
        self.device_id.as_deref() == Some(device_id)
    }

    /// The tree's root id: `root_id`, else the item itself.
    pub fn root_id_or_self(&self) -> &str {
        self.root_id.as_deref().filter(|root| !root.is_empty()).unwrap_or(&self.id)
    }
}

impl From<&domain::rows::SessionRow> for WorkItem {
    fn from(row: &domain::rows::SessionRow) -> Self {
        Self {
            id: row.id.clone(),
            team_id: row.team_id.clone(),
            parent_id: row.parent_id.clone(),
            root_id: row.root_id.clone(),
            depth: row.depth,
            agent_id: row.agent_id.clone(),
            app_id: row.app_id.clone(),
            user_id: row.user_id.clone(),
            device_id: row.device_id.clone(),
            cli: row.cli.clone(),
            account: row.account.clone(),
            model: row.model.clone(),
            effort: row.effort.clone(),
            computer_use: row.computer_use,
            subagent_model: row.subagent_model.clone(),
            repository_id: row.repository_id.clone(),
            branch: row.branch.clone(),
            status: row.status.clone(),
            busy: row.busy,
            background: row.background,
            needs_input: row.needs_input,
            blocked: row.blocked.clone(),
            started_at: row.started_at.clone(),
            last_turn_at: row.last_turn_at.clone(),
            ended_at: row.ended_at.clone(),
            shared: row.shared,
            title: row.title.clone(),
            seal_public_key: row.seal_public_key.clone(),
            seal_epoch: row.seal_epoch,
            seal_rotate_epoch: row.seal_rotate_epoch,
            sealed_title: row.sealed_title.clone(),
            clear_tree: row.clear_tree,
            scope_team_ids: row.scope_team_ids.clone(),
            sandboxed: row.sandboxed,
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
            plan_mode: row.plan_mode,
        }
    }
}

impl From<domain::rows::SessionRow> for WorkItem {
    fn from(row: domain::rows::SessionRow) -> Self {
        Self::from(&row)
    }
}

/// One line of a session's conversation, as the host plans over it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkMessage {
    pub id: String,
    /// The session it lives in.
    pub session_id: String,
    pub root_id: Option<String>,
    pub team_id: Option<String>,
    /// `user` | `agent` | `system` (contract `messageAuthorKind`).
    pub author_kind: Option<String>,
    pub author_id: Option<String>,
    /// Another session's line (a child's report, a forward).
    pub author_session_id: Option<String>,
    pub body: Option<String>,
    /// `{kind, …}` (contract `messageCardKind`).
    pub card: Option<serde_json::Value>,
    pub attachment_ids: Vec<String>,
    pub issue_brief: Option<String>,
    /// How many issues the message forwards (the backend composes their
    /// section when asked: [`WorkSink::forwarded_issues`]).
    pub forwarded_issue_count: Option<i64>,
    /// Set by the host's pickup: that section is not here yet, so the
    /// message and what came after it wait.
    pub awaits_issues: bool,
    /// #ARC-66: where a person's message was spoken (`arc`).
    pub via: Option<String>,
    pub answered_at: Option<String>,
    /// Set once the device handed it to its agent.
    pub consumed_at: Option<String>,
    pub delivered_at: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    /// Sealed content as the host's store opened it (`None` = plaintext).
    pub seal: Option<SealState>,
}

impl WorkMessage {
    /// The card's `kind`; `None` for a plain message.
    pub fn card_kind(&self) -> Option<&str> {
        self.card.as_ref()?.get("kind")?.as_str()
    }

    pub fn body_text(&self) -> &str {
        self.body.as_deref().unwrap_or_default()
    }

    pub fn is_from_user(&self) -> bool {
        self.author_kind.as_deref() == Some(MESSAGE_AUTHOR_KIND_USER)
    }

    /// A person's message the device has not consumed yet.
    pub fn is_queued(&self) -> bool {
        self.is_from_user() && self.consumed_at.as_deref().is_none_or(str::is_empty)
    }
}

impl From<&domain::rows::MessageRow> for WorkMessage {
    fn from(row: &domain::rows::MessageRow) -> Self {
        // One with files goes on as it came: the host opens it with them.
        let sealed = row.sealed_files.as_deref();
        Self {
            id: row.id.clone(),
            session_id: row.session_id.clone(),
            root_id: row.root_id.clone(),
            team_id: row.team_id.clone(),
            author_kind: row.author_kind.clone(),
            author_id: row.author_id.clone(),
            author_session_id: row.author_session_id.clone(),
            body: sealed.map_or_else(|| row.body.clone(), |sealed| sealed.body.clone()),
            card: sealed.map_or_else(|| row.card.clone(), |sealed| sealed.card.clone()),
            attachment_ids: sealed.map_or(&row.attachment_ids, |sealed| &sealed.attachment_ids).clone(),
            issue_brief: row.issue_brief.clone(),
            forwarded_issue_count: row.forwarded_issue_count,
            awaits_issues: false,
            via: row.via.clone(),
            answered_at: row.answered_at.clone(),
            consumed_at: row.consumed_at.clone(),
            delivered_at: row.delivered_at.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
            seal: row.seal.filter(|_| sealed.is_none()),
        }
    }
}

impl From<domain::rows::MessageRow> for WorkMessage {
    fn from(row: domain::rows::MessageRow) -> Self {
        Self::from(&row)
    }
}

/// Items of `rows`, in order.
pub fn items<'a, R: 'a>(rows: impl IntoIterator<Item = &'a R>) -> Vec<WorkItem>
where
    WorkItem: From<&'a R>,
{
    rows.into_iter().map(WorkItem::from).collect()
}

/// Messages of `rows`, in order.
pub fn messages<'a, R: 'a>(rows: impl IntoIterator<Item = &'a R>) -> Vec<WorkMessage>
where
    WorkMessage: From<&'a R>,
{
    rows.into_iter().map(WorkMessage::from).collect()
}

/// Why a backend write failed, in the terms the host branches on (retry,
/// give up, stop).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkError {
    /// The backend refused this device's credential: sign in again.
    Unauthorized,
    /// The backend refused this build as too old.
    UpgradeRequired,
    /// The backend answered with an error status.
    Http { status: u16, message: String },
    /// The backend was not reached (network, DNS, timeout); `offline` = this
    /// machine reaches nothing at all.
    Transport { message: String, offline: bool },
    /// Anything else (an answer of the wrong shape, a local fault).
    Other(String),
}

impl WorkError {
    /// A failure worth another attempt: the network, a server error, a
    /// timeout or a rate limit.
    pub fn transient(&self) -> bool {
        match self {
            WorkError::Transport { .. } => true,
            WorkError::Http { status, .. } => *status >= 500 || *status == 408 || *status == 429,
            _ => false,
        }
    }

    /// The HTTP status of a refusal, when the backend answered with one.
    pub fn status(&self) -> Option<u16> {
        match self {
            WorkError::Http { status, .. } => Some(*status),
            _ => None,
        }
    }
}

impl fmt::Display for WorkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkError::Unauthorized => write!(f, "unauthorized (sign in again)"),
            WorkError::UpgradeRequired => write!(f, "this build is too old (update required)"),
            WorkError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            WorkError::Transport { message, .. } => write!(f, "network error: {message}"),
            WorkError::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for WorkError {}

/// The device's writes about the work it picked up: everything
/// `coding::pickup` tells the backend. Every method BLOCKS on the network:
/// hosts call them off their UI thread.
pub trait WorkSink: crate::run::RunSink {
    /// Takes a queued item for `device_id` (idempotent for that device),
    /// BEFORE anything is prepared.
    fn claim(&self, session_id: &str, device_id: Option<&str>, branch: Option<&str>) -> Result<(), WorkError>;
    /// The item's first prompt and its system layers (with the run's
    /// memories), for `device_id`, the device that runs it.
    fn brief(&self, session_id: &str, device_id: &str) -> Result<SessionBrief, WorkError>;
    /// The forwarded issues' section of those of `message_ids` that forward
    /// any, as the issues are now.
    fn forwarded_issues(
        &self,
        session_id: &str,
        device_id: &str,
        message_ids: &[String],
    ) -> Result<Vec<ForwardedIssues>, WorkError>;
    /// These messages went into the agent.
    fn consume(&self, session_id: &str, message_ids: &[String]) -> Result<(), WorkError>;
    /// The plaintext first message a sealed tree should re-seal, if any.
    fn reseal_target(&self, session_id: &str, device_id: &str) -> Result<Option<ResealTarget>, WorkError>;
    /// Replaces that message's body with its sealed form.
    fn reseal(&self, session_id: &str, device_id: &str, message_id: &str, body: &str) -> Result<(), WorkError>;
    /// The item's MCP server pick (sorted, deduplicated).
    fn mcp_picks(&self, session_id: &str) -> Result<Vec<String>, WorkError>;
    /// The item's skill pick (sorted, deduplicated).
    fn skill_picks(&self, session_id: &str) -> Result<Vec<String>, WorkError>;
    /// The item's move away from a device, if it moved.
    fn move_state(&self, session_id: &str) -> Result<Option<SessionMove>, WorkError>;
    /// The source device carried a move's work on (`outcome`, the branch
    /// left behind).
    fn handed_off(&self, move_id: &str, outcome: &str, leftover: Option<&str>) -> Result<(), WorkError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row with files reaches the host sealed, as it came: the host opens
    /// it with them.
    #[test]
    fn a_row_with_files_goes_on_sealed() {
        let sealed = domain::sealed::SealedWithFiles {
            body: Some("exp-sealed:v2:1:AAAA".into()),
            card: Some(serde_json::json!({"kind": "question", "sealed": "v2:1:AAAA"})),
            attachment_ids: vec!["a-1".into()],
        };
        let row = domain::rows::MessageRow {
            body: Some(String::new()),
            seal: Some(SealState::Unreadable),
            sealed_files: Some(Box::new(sealed.clone())),
            ..Default::default()
        };
        let work = WorkMessage::from(&row);
        assert_eq!((work.body, work.card, work.seal, work.attachment_ids), (sealed.body, sealed.card, None, sealed.attachment_ids));
    }

    /// The Exponential backend's synced rows read the same as work: every
    /// column the host plans or runs on carries over, and the helpers agree
    /// with the row's own.
    #[test]
    fn a_synced_row_reads_the_same_as_work() {
        let row: domain::rows::SessionRow = serde_json::from_value(serde_json::json!({
            "id": "s-1", "root_id": "r-1", "parent_id": "r-1", "agent_id": "a-1", "device_id": "d-1",
            "status": "idle", "account": "p-1", "model": "fable", "plan_mode": "true", "busy": true,
            "blocked": {"kind": "restarted", "resume": true}, "seal_epoch": 3, "clear_tree": false,
            "updated_at": "t1",
        }))
        .unwrap();
        let item = WorkItem::from(&row);
        assert_eq!((item.id.as_str(), item.root_id_or_self()), ("s-1", "r-1"));
        assert_eq!(item.is_root(), row.is_root());
        assert_eq!(item.is_persistent(), row.is_persistent());
        assert_eq!(item.is_agent(), row.is_agent());
        assert_eq!(item.on_device("d-1"), row.on_device("d-1"));
        assert_eq!(item.continue_interruption(), Some("restarted"));
        assert_eq!(item.continue_interruption(), row.continue_interruption());
        assert!(item.plan_mode && item.busy && item.status_is("idle"));
        assert_eq!((item.account.as_deref(), item.model.as_deref(), item.seal_epoch), (Some("p-1"), Some("fable"), Some(3)));

        let message: domain::rows::MessageRow = serde_json::from_value(serde_json::json!({
            "id": "m-1", "session_id": "s-1", "author_kind": "user", "body": "hi", "card": {"kind": "plan"},
        }))
        .unwrap();
        let line = WorkMessage::from(&message);
        assert_eq!(line.is_queued(), message.is_queued());
        assert_eq!(line.card_kind(), Some("plan"));
        assert_eq!(line.body_text(), "hi");
    }

    /// The host retries the network, a server error, a timeout and a rate
    /// limit; a refusal is final.
    #[test]
    fn only_transient_failures_retry() {
        assert!(WorkError::Transport { message: "down".into(), offline: true }.transient());
        for status in [500, 503, 408, 429] {
            assert!(WorkError::Http { status, message: String::new() }.transient(), "{status}");
        }
        for status in [400, 404, 409] {
            assert!(!WorkError::Http { status, message: String::new() }.transient(), "{status}");
        }
        assert!(!WorkError::Unauthorized.transient());
        assert_eq!(WorkError::Http { status: 409, message: String::new() }.status(), Some(409));
    }
}
