//! The ACP engine core (EXP-1426 part 4, moving out of Exponential's
//! `engine` crate, which re-exports every module here under its old path).
//!
//! So far: the child-process line transport and the child's exit link, the
//! event seam ([`sink::EventSink`]), the local feed vocabulary, the pure
//! policies the run ticker drives (stall watchdog, API-error retry, the
//! compaction ask), and (part 4b) the ONE `SessionUpdate` → wire mapper with
//! its reply cards and the [`host_tools::HostTools`] seam, the
//! `context_layout` arithmetic and the result refs, and (part 4c) the ACP adapters themselves: a host starts the
//! user's own `claude` / `codex` from a core [`LaunchSpec`] ([`adapters`],
//! [`launch`]), and (part 4d) the ACP host and the session: [`start`] drives
//! that adapter into an [`EventSink`] behind a [`RunBackend`] ([`NoBackend`]
//! = no server at all) and hands back the [`EngineSession`] a host answers,
//! queues, stops and resumes through.

pub mod adapters;
pub mod api_retry;
pub mod aside;
pub mod child_exit;
pub mod compaction;
pub mod context_layout;
pub mod elicitation_card;
pub mod exp_tool_refs;
pub mod external;
pub mod host;
pub mod host_tools;
pub mod launch;
pub mod local;
pub mod mapper;
pub mod reply;
/// Compatibility transforms for Responses API backends with a narrower tool
/// vocabulary than Codex's namespace extension.
pub mod responses_tools;
/// Local HTTP/SSE proxy applying the Responses tool compatibility transform.
pub mod responses_proxy;
pub mod runtime;
pub mod session;
pub mod sink;
pub mod stall;
pub mod stall_diag;
pub mod starved;
pub mod transport;
pub mod wall_resume;

pub use adapters::{Adapter, AdapterKind, LaunchSpec};
pub use child_exit::ChildExitLink;
pub use host::{
    client_capabilities, person_words, EngineCommand, EngineExit, PromptAuthor, EngineHost, KillFeed, KillReason, LocalSink,
    NoBackend, PromptLocalizer, RunBackend, RunFacts, SessionCtx, SessionIds,
};
pub use session::{start, start_with, ConfigValue, EngineSession, SessionSpec};
pub use launch::{EngineError, ResumeHandle, RunOptions};
pub use host_tools::{HostTools, NoHostTools, ScriptCall, ScriptChange, ScriptReport};
pub use mapper::{Mapper, MapperConfig};
pub use reply::{ReplyCard, ReplyOption, SubagentRow, SubagentRowStatus};
pub use sink::{EventSink, RecordingSink};
pub use transport::{spawn_lines, ChildLines, LineWriter, StderrPolicy};
