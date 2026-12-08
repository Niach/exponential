//! #EXP-2444 (P4a of #EXP-2408, the shared domain core): `crates/domain` for
//! the phones, behind UniFFI, linked into their one library
//! (`exponential-mobile-ffi`). The desktop keeps calling `domain` directly.
//!
//! This step exports the CI page group: [`ci_page`] (the CI page: runs,
//! overview, merge queue, runners), [`ci_run`] (a run's page and the runner
//! settings), [`code_view`] (the repository's Code and Commits tabs) and
//! [`diff`] (the unified-diff model and its file tree). The hand ports
//! (`ExpCore/Sources/Domain/{CiPage,CiRun,CodeView,Diff}*.swift`,
//! `app/domain/{CiPage,CiRun,CodeView,Diff}*.kt`) stay until P4b (Android) and
//! P4c (iOS) swap their call sites onto this.
//!
//! The shape:
//! * PURE functions over value records, one call per screen recompute (a whole
//!   list in, a whole list out), never per row; `now` is always an argument.
//! * Every type is `Dc…` (domain core): the Swift binding compiles into ExpCore
//!   beside the hand ports' `CiRun`, `Diff`, `RunnerSettings`…
//! * Every function is prefixed by its module (`ci_page_`, `ci_run_`,
//!   `runner_`, `code_`, `diff_`) and mirrors the ports' public function of
//!   the same name.
//! * Server JSON the ports hold as Codable/serializable values (the Code tab's
//!   refs, trees, blobs, logs; a job's `steps` jsonb; a device's `runner`)
//!   crosses as a JSON string; genUI trees come back as JSON strings.
//! * Every function returns `Result<_, DcError>`: a core panic is caught here
//!   and comes back as [`DcError::Panic`] (the platform keeps its last good
//!   view), a malformed JSON argument as [`DcError::Json`].
//!
//! #EXP-2493 (P5a) adds the settings group: [`agent_settings`] (Team
//! settings › Agents, the Assistant, every agent's voice and wake phrase),
//! [`dock`] (the cards over the composer) and [`prompts`] (every confirm's
//! words). Their row lists cross as small typed records and orders come
//! back as indices into the caller's list; no JSON crosses.
//!
//! #EXP-2547 (P6a) adds the session tree's Chats list: [`session_index`]
//! holds the synced rows the list reads and answers a recompute in one call
//! with only the rows that changed crossing (both ways).
//!
//! #EXP-2562 (P7) adds the issue search's pool: [`issue_index`] holds every
//! synced issue prepared once and ranks a keystroke in one call.
//!
//! `exports.json` lists every export; the platforms' smoke suites fail when
//! one is not exercised (`tests.rs` keeps the list in step with this crate).

uniffi::setup_scaffolding!();

pub mod agent_settings;
pub mod ci_page;
pub mod ci_run;
pub mod code_view;
pub mod diff;
pub mod dock;
pub mod fast;
mod fast_gen;
pub mod issue_index;
pub mod prompts;
pub mod session_index;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_issue;
#[cfg(test)]
mod tests_session;
#[cfg(test)]
mod tests_settings;

/// What a call can fail with.
#[derive(Debug, PartialEq, Eq, uniffi::Error)]
pub enum DcError {
    /// A JSON argument did not parse.
    Json { reason: String },
    /// The core panicked (a bug): the caller keeps its last good result.
    Panic { reason: String },
    /// #EXP-2452: a patch named a row the index does not hold: the caller
    /// sends the whole table.
    Stale { reason: String },
}

impl std::fmt::Display for DcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DcError::Json { reason } => write!(f, "domain core json: {reason}"),
            DcError::Panic { reason } => write!(f, "domain core panic: {reason}"),
            DcError::Stale { reason } => write!(f, "domain core stale: {reason}"),
        }
    }
}

impl std::error::Error for DcError {}

pub type DcResult<T> = Result<T, DcError>;

/// The boundary every export runs behind: a panic becomes [`DcError::Panic`].
/// Generic (one copy per export), so it stays a thin `catch_unwind`: the
/// payload handling is the one shared, non-generic [`panic_error`].
pub(crate) fn guard<T>(f: impl FnOnce() -> DcResult<T>) -> DcResult<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result,
        Err(payload) => Err(panic_error(payload)),
    }
}

#[inline(never)]
fn panic_error(payload: Box<dyn std::any::Any + Send>) -> DcError {
    let reason = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string());
    DcError::Panic { reason }
}

/// A JSON argument.
pub(crate) fn parse_json(text: &str) -> DcResult<serde_json::Value> {
    serde_json::from_str(text).map_err(|err| DcError::Json { reason: err.to_string() })
}

/// An optional JSON argument (`None` stays `None`).
pub(crate) fn parse_opt_json(text: Option<String>) -> DcResult<Option<serde_json::Value>> {
    text.as_deref().map(parse_json).transpose()
}

/// A value back as JSON text.
pub(crate) fn to_json(value: &serde_json::Value) -> String {
    value.to_string()
}

/// A list/count index as a binding integer.
pub(crate) fn int(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// A pick: `label` shown, `value` sent (filters, runner options, file modes).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcOption {
    pub label: String,
    pub value: String,
}
