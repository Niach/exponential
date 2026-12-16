//! The phone runner (#ARC-9): an agent that runs entirely on a phone.
//! Product-neutral: ARC's apps link it through `arc-mobile-ffi`, and
//! Exponential's phones link the same crate (#EXP-2746).
//!
//! It is the **no-spawn subset** of the generic runner (#EXP-2748): a phone
//! cannot spawn an agent CLI, so a run starts through eagent's
//! `AgentProvider` seam with the in-process `LocalModel` provider (and,
//! later, `RemoteSession` to forward to a computer), never `AcpAgent`. How it
//! maps onto the runner core's `Backend` facets:
//!
//! | `Backend` facet | here |
//! |---|---|
//! | WorkSource | the host's input: [`PhoneRunner::send`] (typed text, speech, an ARC's `talk.*`) |
//! | RunSink | [`TurnListener`]: the turn's events, the reply to speak |
//! | Tools | the run's [`eagent::provider::HubGrant`], answered by the in-process [`LocalHub`] ([`ToolHub`] for another hub) |
//! | Identity, Presence, Peers | the host's (ARC's device registry #ARC-5; Exponential's device registration #EXP-2746) |
//! | Commands, GitCredentials | none on a phone |
//!
//! A phase-3 multi-backend host (#EXP-2751) gives each backend its own
//! [`RunnerConfig::session_id`] (`<backend>:<id>`) and data dir; the model
//! files are the phone's, shared.
//!
//! - [`chat`]: the one model interface ([`ChatModel`]): llama.cpp here, a
//!   platform model (Apple Foundation Models, Gemini Nano) through the FFI.
//! - [`prompt`]: the catalog models' prompt format and tool-call parsing.
//! - [`reuse`]: what a call before already read is not read again; [`cores`]:
//!   the model's threads.
//! - [`support`]: whether this phone can run the model at all.
//! - [`catalog`], [`store`]: pinned downloads behind a person's consent.
//! - [`tools`]: modules as local tools (#ARC-7's tasks plug in here).
//! - [`turn`]: the tool loop that fills eagent's `Generate`.
//! - [`runner`]: [`PhoneRunner`], what an app holds.
//! - [`speech`]: text to hand the system voice.

pub mod catalog;
pub mod chat;
pub mod cores;
#[cfg(feature = "llama")]
pub mod llama;
pub mod prompt;
pub mod reuse;
pub mod runner;
pub mod speech;
pub mod store;
pub mod support;
pub mod tools;
pub mod turn;

pub use catalog::ModelSpec;
pub use chat::{Chat, ChatModel, Message, ModelReply, Role, ToolCall};
pub use runner::{ModelInfo, PhoneRunner, RunnerConfig, RunnerEvent, TurnListener};
pub use store::{DownloadError, ModelState, ModelStore};
pub use tools::{LocalHub, LocalTool, ToolHub, ToolSpec};
