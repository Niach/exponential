//! #EXP-2750: the runner core's [`WorkSink`] / [`RunSink`] over this
//! client: every write the pickup and a run make about a session is the
//! `sessions.*` device procedure of the same name ([`crate::session_device`],
//! [`crate::sessions`]). The Exponential backend hands this client to the
//! hosts as their sink.

use runner_core::run::RunSink;
use runner_core::work::{
    AnswerInput, ForwardedIssues, ListenerTree, MemoryArchive, MemoryResult, MemoryWrite, ReplyExtras, ReplyResult, ReportReply,
    ResealTarget, SessionBrief, SessionMove, SessionReport, WorkError, WorkSink,
};

use crate::error::ApiError;
use crate::trpc::TrpcClient;
use crate::{session_device, sessions};

impl From<ApiError> for WorkError {
    fn from(err: ApiError) -> Self {
        match err {
            ApiError::Unauthorized => WorkError::Unauthorized,
            ApiError::UpgradeRequired => WorkError::UpgradeRequired,
            ApiError::Http { status, message } => WorkError::Http { status, message },
            ApiError::Transport { message, offline } => WorkError::Transport { message, offline },
            other => WorkError::Other(other.to_string()),
        }
    }
}

/// The way back, for the callers that still read an [`ApiError`] (the
/// heartbeat's health log): every variant keeps its meaning; a local fault
/// reads as a decode error.
impl From<WorkError> for ApiError {
    fn from(err: WorkError) -> Self {
        match err {
            WorkError::Unauthorized => ApiError::Unauthorized,
            WorkError::UpgradeRequired => ApiError::UpgradeRequired,
            WorkError::Http { status, message } => ApiError::Http { status, message },
            WorkError::Transport { message, offline } => ApiError::Transport { message, offline },
            WorkError::Other(message) => ApiError::Decode(message),
        }
    }
}

impl RunSink for TrpcClient {
    fn report_reply(&self, session_id: &str, report: &SessionReport) -> Result<ReportReply, WorkError> {
        Ok(session_device::report_reply(self, session_id, report)?)
    }

    fn reply(
        &self,
        session_id: &str,
        body: &str,
        card: Option<&eagent::engine::reply::ReplyCard>,
    ) -> Result<String, WorkError> {
        Ok(session_device::reply(self, session_id, body, card)?)
    }

    fn reply_sealed(
        &self,
        session_id: &str,
        body: &str,
        card: Option<&serde_json::Value>,
        extras: &ReplyExtras,
    ) -> Result<ReplyResult, WorkError> {
        Ok(session_device::reply_sealed(self, session_id, body, card, extras)?)
    }

    fn listeners(&self, session_id: &str) -> Result<Vec<ListenerTree>, WorkError> {
        Ok(session_device::listeners(self, session_id)?)
    }

    fn resolve_card(&self, input: &AnswerInput) -> Result<(), WorkError> {
        sessions::resolve_card(self, input)?;
        Ok(())
    }

    fn delivered(&self, session_id: &str, message_ids: &[String]) -> Result<(), WorkError> {
        Ok(sessions::delivered(self, session_id, message_ids)?)
    }

    fn subagent(&self, session_id: &str, row: &eagent::engine::reply::SubagentRow) -> Result<Option<String>, WorkError> {
        Ok(session_device::subagent(self, session_id, row)?)
    }

    fn leftover(&self, session_id: &str, branch: &str) -> Result<(), WorkError> {
        Ok(session_device::leftover(self, session_id, branch)?)
    }

    fn no_key_holder(&self, session_id: &str, reason: &str) -> Result<(), WorkError> {
        Ok(session_device::no_key_holder(self, session_id, reason)?)
    }

    fn memories_upsert(
        &self,
        session_id: &str,
        mode: &str,
        writes: &[MemoryWrite],
        archives: &[MemoryArchive],
    ) -> Result<Vec<MemoryResult>, WorkError> {
        Ok(session_device::memories_upsert(self, session_id, mode, writes, archives)?)
    }

    fn post_message(&self, session_id: &str, text: &str) -> Result<String, WorkError> {
        Ok(session_device::post_message(self, session_id, text)?)
    }
}

impl WorkSink for TrpcClient {
    fn claim(&self, session_id: &str, device_id: Option<&str>, branch: Option<&str>) -> Result<(), WorkError> {
        Ok(session_device::claim(self, session_id, device_id, branch)?)
    }

    fn brief(&self, session_id: &str, device_id: &str) -> Result<SessionBrief, WorkError> {
        Ok(session_device::brief(self, session_id, device_id)?)
    }

    fn forwarded_issues(
        &self,
        session_id: &str,
        device_id: &str,
        message_ids: &[String],
    ) -> Result<Vec<ForwardedIssues>, WorkError> {
        Ok(session_device::forwarded_issues(self, session_id, device_id, message_ids)?)
    }

    fn consume(&self, session_id: &str, message_ids: &[String]) -> Result<(), WorkError> {
        Ok(session_device::consume(self, session_id, message_ids)?)
    }

    fn reseal_target(&self, session_id: &str, device_id: &str) -> Result<Option<ResealTarget>, WorkError> {
        Ok(session_device::reseal_target(self, session_id, device_id)?)
    }

    fn reseal(&self, session_id: &str, device_id: &str, message_id: &str, body: &str) -> Result<(), WorkError> {
        Ok(session_device::reseal(self, session_id, device_id, message_id, body)?)
    }

    fn mcp_picks(&self, session_id: &str) -> Result<Vec<String>, WorkError> {
        Ok(session_device::mcp_picks(self, session_id)?)
    }

    fn skill_picks(&self, session_id: &str) -> Result<Vec<String>, WorkError> {
        Ok(session_device::skill_picks(self, session_id)?)
    }

    fn move_state(&self, session_id: &str) -> Result<Option<SessionMove>, WorkError> {
        Ok(session_device::move_state(self, session_id)?)
    }

    fn handed_off(&self, move_id: &str, outcome: &str, leftover: Option<&str>) -> Result<(), WorkError> {
        Ok(session_device::handed_off(self, move_id, outcome, leftover)?)
    }
}
