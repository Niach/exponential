//! #EXP-2746: the phone runner (crates/phone-runner) for Exponential's iOS
//! and Android apps. A phone registers as a device (kind `phone`, cap
//! `local-model`) and runs the sessions targeted at it with the on-device
//! model (agent `local`). This facade holds what both apps share:
//!
//! - [`runner`]: [`LocalRunner`], the model's consent, pinned download and
//!   load, and one local conversation per session.
//! - [`pickup`]: which session the phone takes next, planned on the runner
//!   core's [`runner_core::WorkItem`] / [`runner_core::WorkMessage`].
//! - [`limits`]: when the phone holds its work (battery, charging, heat).
//! - [`report`]: the `devices.models` block the phone registers with.
//!
//! The apps do the I/O (tRPC, sealing, the sync store); every call that
//! loads or downloads BLOCKS: call it off the main thread.

pub mod limits;
pub mod pickup;
pub mod report;
pub mod runner;

uniffi::setup_scaffolding!();

/// The agent (`sessions.cli`, contract `codingAgent`) a phone runs.
pub const LOCAL_AGENT: &str = "local";
/// The device cap a phone that runs it advertises.
pub const LOCAL_MODEL_CAP: &str = "local-model";

#[derive(Debug, uniffi::Error)]
pub enum RunnerError {
    Failed { reason: String },
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunnerError::Failed { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for RunnerError {}

impl From<String> for RunnerError {
    fn from(message: String) -> Self {
        RunnerError::Failed { reason: message }
    }
}

impl From<uniffi::UnexpectedUniFFICallbackError> for RunnerError {
    fn from(err: uniffi::UnexpectedUniFFICallbackError) -> Self {
        RunnerError::Failed { reason: err.reason }
    }
}

/// The system prompt of a phone's sessions: short, the small model's
/// context is 4096 tokens (a desktop's brief layers would fill it).
pub const PHONE_SYSTEM: &str = "You are Exponential's assistant, running entirely on the person's phone with a small on-device model. You cannot see their code, issues or files. Answer the person's message helpfully and concisely in plain Markdown.";

#[uniffi::export]
pub fn phone_system() -> String {
    PHONE_SYSTEM.to_string()
}

/// The agent id a phone advertises (`devices.agents`) and its sessions run.
#[uniffi::export]
pub fn local_agent() -> String {
    LOCAL_AGENT.to_string()
}

/// The device cap of a phone that runs sessions.
#[uniffi::export]
pub fn local_model_cap() -> String {
    LOCAL_MODEL_CAP.to_string()
}
