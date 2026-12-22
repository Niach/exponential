//! One error type for every trait: a contract refusal (the spec's
//! `{code, reason}`) or a failure of the I/O underneath.

use std::fmt;

use ecode_core::{Failure, ForgeReason};

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The op was refused by the spec (`forge.json`): nothing changed.
    Refused(Failure),
    /// A git command or a gix call failed. `detail` is already redacted.
    Git { op: String, detail: String },
    /// The Store failed (I/O) or a compare-and-swap lost.
    Store(StoreError),
    /// An HTTP provider failed (`status` 0 = no response). Redacted.
    Http { status: u16, detail: String },
    /// The provider does not offer this (its capability flag is off).
    Unsupported(&'static str),
    /// A caller-side mistake no fixture describes (a bad name, a bad path).
    Invalid(String),
}

impl Error {
    /// A refusal for `reason`.
    pub fn refused(reason: ForgeReason) -> Self {
        Self::Refused(Failure::new(reason))
    }

    /// The contract reason, when the op was refused.
    pub fn reason(&self) -> Option<ForgeReason> {
        match self {
            Self::Refused(failure) => Some(failure.reason),
            _ => None,
        }
    }

    /// #EXP-2830: the server, its storage or the network failed, not the
    /// request: worth another try, and never a verdict on the commit. A git
    /// remote helper's error arrives as its text (`fatal: http 503: …`).
    pub fn infrastructure(&self) -> bool {
        match self {
            Self::Http { status, .. } => *status == 0 || *status >= 500,
            Self::Git { detail, .. } => {
                let detail = detail.to_ascii_lowercase();
                let status = |after: &str| {
                    detail.match_indices(after).any(|(at, found)| {
                        let digits: String = detail[at + found.len()..].chars().take_while(char::is_ascii_digit).collect();
                        digits == "0" || (digits.len() == 3 && digits.starts_with('5'))
                    })
                };
                status("http ")
                    || status("returned error: ")
                    || ["could not resolve host", "connection timed out", "connection refused", "connection reset", "operation timed out", "failed to connect"]
                        .iter()
                        .any(|text| detail.contains(text))
            }
            _ => false,
        }
    }

    pub(crate) fn git(op: impl Into<String>, detail: impl fmt::Display) -> Self {
        Self::Git { op: op.into(), detail: detail.to_string() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(failure) => write!(f, "refused: {} ({})", failure.reason.as_str(), failure.code),
            Self::Git { op, detail } => write!(f, "{op}: {detail}"),
            Self::Store(error) => write!(f, "store: {error}"),
            Self::Http { status, detail } => write!(f, "http {status}: {detail}"),
            Self::Unsupported(what) => write!(f, "unsupported by this provider: {what}"),
            Self::Invalid(why) => write!(f, "invalid: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A Store failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// `update_ref` lost: the ref holds `actual`, not the expected value.
    Conflict { name: String, actual: Option<String> },
    /// A ref or object name the store refuses.
    InvalidName(String),
    /// The backing storage failed.
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict { name, actual } => {
                write!(f, "ref `{name}` moved (now {})", actual.as_deref().unwrap_or("absent"))
            }
            Self::InvalidName(name) => write!(f, "invalid name `{name}`"),
            Self::Io(detail) => f.write_str(detail),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Every trait's result.
pub type Result<T, E = Error> = std::result::Result<T, E>;
