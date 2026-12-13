//! What a running session writes back to its backend: its state, its
//! agent's replies and cards, its subagents, its memories, its end.

use eagent::engine::reply::{ReplyCard, SubagentRow};

use crate::work::{
    AnswerInput, ListenerTree, MemoryArchive, MemoryResult, MemoryWrite, ReplyExtras, ReplyResult, ReportReply,
    SessionReport, WorkError,
};

/// A run's writes (the engine's lifecycle and outbox, the pickup's own
/// notices). Every method BLOCKS on the network: call off the UI thread.
pub trait RunSink: Send + Sync {
    /// The device-written state (running ⇄ idle, busy, the usage wall, the
    /// branch, the title, `ended`), with the backend's answer.
    fn report_reply(&self, session_id: &str, report: &SessionReport) -> Result<ReportReply, WorkError>;
    /// [`Self::report_reply`] without the answer.
    fn report(&self, session_id: &str, report: &SessionReport) -> Result<(), WorkError> {
        self.report_reply(session_id, report).map(drop)
    }
    /// The agent's reply (a turn's final text, may be empty beside a card):
    /// the new message's id.
    fn reply(&self, session_id: &str, body: &str, card: Option<&ReplyCard>) -> Result<String, WorkError>;
    /// A reply as written (a sealed body, a card as JSON) with its
    /// companions.
    fn reply_sealed(
        &self,
        session_id: &str,
        body: &str,
        card: Option<&serde_json::Value>,
        extras: &ReplyExtras,
    ) -> Result<ReplyResult, WorkError>;
    /// The trees outside the session's own its lines reach.
    fn listeners(&self, session_id: &str) -> Result<Vec<ListenerTree>, WorkError>;
    /// A card the engine resolved itself, written back.
    fn resolve_card(&self, input: &AnswerInput) -> Result<(), WorkError>;
    /// These messages reached the agent (a read receipt, before consumed).
    fn delivered(&self, session_id: &str, message_ids: &[String]) -> Result<(), WorkError>;
    /// One of the agent's own subagents (its row's session id, if any).
    fn subagent(&self, session_id: &str, row: &SubagentRow) -> Result<Option<String>, WorkError>;
    /// Work left on `branch` when the run ended.
    fn leftover(&self, session_id: &str, branch: &str) -> Result<(), WorkError>;
    /// No key holder can seal this session's lines here (`reason`).
    fn no_key_holder(&self, session_id: &str, reason: &str) -> Result<(), WorkError>;
    /// The run's memory changes (`mode` `sync` | `import`), outcomes in
    /// input order.
    fn memories_upsert(
        &self,
        session_id: &str,
        mode: &str,
        writes: &[MemoryWrite],
        archives: &[MemoryArchive],
    ) -> Result<Vec<MemoryResult>, WorkError>;
    /// The device's own line into a session's conversation (a trigger
    /// firing): the message's id.
    fn post_message(&self, session_id: &str, text: &str) -> Result<String, WorkError>;
}
