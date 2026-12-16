//! An instance's health (app-wrappers.md 3.3): what consumers see.

use serde::Serialize;

/// The health of one wrapper instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Health {
    /// Launched, not recognised on its accessibility bus yet.
    Starting,
    Ready,
    /// A declared dialog that means `needs_login` is open: the person logs
    /// in (a to-do with Take over); the wrapper never clicks it.
    NeedsLogin,
    /// A declared dialog that means `update_available` is open.
    UpdateAvailable,
    /// The same locator failed twice running (`not_found` or `ambiguous`):
    /// the app changed under the wrapper; repair starts (section 7).
    Drifted { locator: String },
    Stopped,
}

impl Health {
    pub fn name(&self) -> &'static str {
        match self {
            Health::Starting => "starting",
            Health::Ready => "ready",
            Health::NeedsLogin => "needs_login",
            Health::UpdateAvailable => "update_available",
            Health::Drifted { .. } => "drifted",
            Health::Stopped => "stopped",
        }
    }
}
