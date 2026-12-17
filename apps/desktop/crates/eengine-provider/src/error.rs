//! Errors a script sees (host errors) and how a call fails.

use serde::{Deserialize, Serialize};

/// The kind of a host or helper error as the script sees it (`e.kind`); the
/// names are `host-api.json`'s `errors.kinds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The package does not declare it, or the op's class forbids it.
    PermissionDenied,
    /// Declared and granted, but the slot is not bound.
    NotBound,
    /// A parameter is missing, of the wrong type or malformed.
    InvalidArgument,
    /// No such file or directory.
    NotFound,
    /// The request failed before a status arrived.
    Net,
    /// Larger than the host allows.
    TooLarge,
    /// A helper could not read its input.
    Parse,
    /// The host failed.
    Host,
}

impl ErrorKind {
    /// Every kind.
    pub const ALL: &[ErrorKind] = &[
        ErrorKind::PermissionDenied,
        ErrorKind::NotBound,
        ErrorKind::InvalidArgument,
        ErrorKind::NotFound,
        ErrorKind::Net,
        ErrorKind::TooLarge,
        ErrorKind::Parse,
        ErrorKind::Host,
    ];

    /// The name the script sees.
    pub fn name(self) -> &'static str {
        match self {
            ErrorKind::PermissionDenied => "permission_denied",
            ErrorKind::NotBound => "not_bound",
            ErrorKind::InvalidArgument => "invalid_argument",
            ErrorKind::NotFound => "not_found",
            ErrorKind::Net => "net",
            ErrorKind::TooLarge => "too_large",
            ErrorKind::Parse => "parse",
            ErrorKind::Host => "host",
        }
    }

    /// The kind of a name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == name)
    }
}

/// An error thrown into the script as `#{kind, message}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostError {
    pub kind: ErrorKind,
    /// For the person reading the trace; never a secret's value.
    pub message: String,
}

impl HostError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidArgument, message)
    }
    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Parse, message)
    }
    pub fn denied(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::PermissionDenied, message)
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind.name(), self.message)
    }
}

impl std::error::Error for HostError {}

/// How a call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// No op of that name.
    UnknownOp,
    /// The arguments do not fit the op's params.
    InvalidArgs,
    /// The script does not compile or lacks the op's fn.
    Compile,
    /// An uncaught error in the script (`error` = a host error's kind).
    Script,
    /// A limit ended the call (`limit` names it).
    Limit,
    /// The worker died or could not start.
    Crashed,
    /// The worker spoke something other than the protocol.
    Protocol,
    /// A read op returned a value that is not its declared result.
    BadResult,
    /// An effect op failed after its effect may have happened: nobody knows
    /// whether it took place. Never retried automatically.
    UnknownOutcome,
    /// An effect op whose port said no: nothing happened.
    EffectFailed,
    /// The ui port failed the call (`ui` = the typed failure: a locator
    /// not found or ambiguous, an unexpected dialog, ...). Not catchable by
    /// the script: a wrapper never hides drift from its caller.
    Ui,
}

impl FailureKind {
    pub fn name(self) -> &'static str {
        match self {
            FailureKind::UnknownOp => "unknown_op",
            FailureKind::InvalidArgs => "invalid_args",
            FailureKind::Compile => "compile",
            FailureKind::Script => "script",
            FailureKind::Limit => "limit",
            FailureKind::Crashed => "crashed",
            FailureKind::Protocol => "protocol",
            FailureKind::BadResult => "bad_result",
            FailureKind::UnknownOutcome => "unknown_outcome",
            FailureKind::EffectFailed => "effect_failed",
            FailureKind::Ui => "ui",
        }
    }
}

/// A failed call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub kind: FailureKind,
    /// The limit that ended the call (`operations`, `call_depth`,
    /// `expr_depth`, `data_size`, `timeout`, `memory`, `host_calls`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    /// The kind of an uncaught host error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorKind>,
    pub message: String,
    /// A ui port's typed failure (kind [`FailureKind::Ui`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiFailure>,
}

impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self { kind, limit: None, error: None, message: message.into(), ui: None }
    }
    pub fn limit(which: &str, message: impl Into<String>) -> Self {
        Self { kind: FailureKind::Limit, limit: Some(which.into()), error: None, message: message.into(), ui: None }
    }
    /// The ui port's failure.
    pub fn ui(f: UiFailure) -> Self {
        Self { kind: FailureKind::Ui, limit: None, error: None, message: f.to_string(), ui: Some(f) }
    }
}

/// The code of a ui port's failure (`express-provider.json` `ui.failures`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiCode {
    NotFound,
    Ambiguous,
    UnexpectedDialog,
    NeedsLogin,
    UpdateAvailable,
    Timeout,
    Mismatch,
    Truncated,
    Unavailable,
    Protected,
}

impl UiCode {
    pub const ALL: &[UiCode] = &[
        UiCode::NotFound,
        UiCode::Ambiguous,
        UiCode::UnexpectedDialog,
        UiCode::NeedsLogin,
        UiCode::UpdateAvailable,
        UiCode::Timeout,
        UiCode::Mismatch,
        UiCode::Truncated,
        UiCode::Unavailable,
        UiCode::Protected,
    ];

    pub fn name(self) -> &'static str {
        match self {
            UiCode::NotFound => "not_found",
            UiCode::Ambiguous => "ambiguous",
            UiCode::UnexpectedDialog => "unexpected_dialog",
            UiCode::NeedsLogin => "needs_login",
            UiCode::UpdateAvailable => "update_available",
            UiCode::Timeout => "timeout",
            UiCode::Mismatch => "mismatch",
            UiCode::Truncated => "truncated",
            UiCode::Unavailable => "unavailable",
            UiCode::Protected => "protected",
        }
    }
}

/// A node a ui failure lists: what the search saw (sanitised by the port).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenNode {
    pub role: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// A ui port's typed failure: the evidence a later repair uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFailure {
    pub code: UiCode,
    /// The locator that failed (a `within` parent when that failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    /// Up to six nodes of its role the search saw (`not_found`), or the
    /// matches (`ambiguous`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<SeenNode>,
    /// The dialog's name (`unexpected_dialog`, `needs_login`, `update_available`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl std::fmt::Display for UiFailure {
    /// One line: app text only inside `{:?}` quotes (escaped).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code.name())?;
        if let Some(l) = &self.locator {
            write!(f, ": locator {l}")?;
        }
        if let Some(d) = &self.dialog {
            write!(f, ": dialog {d:?}")?;
        }
        if let Some(d) = &self.detail {
            write!(f, " ({d:?})")?;
        }
        if !self.seen.is_empty() {
            let seen: Vec<String> = self.seen.iter().map(|s| format!("{} {:?}", s.role, s.name)).collect();
            write!(f, "; seen: {}", seen.join(", "))?;
        }
        Ok(())
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.kind.name())?;
        if let Some(l) = &self.limit {
            write!(f, " ({l})")?;
        }
        if let Some(e) = self.error {
            write!(f, " [{}]", e.name())?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for Failure {}
