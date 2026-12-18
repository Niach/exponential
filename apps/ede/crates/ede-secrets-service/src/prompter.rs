//! The sealed prompt's seam (#EDE-316): the database password a merge
//! needs and the person's answer to a policy change come ONLY from the
//! sealed prompt (`exponential-sealed`, built in another slice), never from
//! the channel, argv or the environment. Until it is wired the process runs
//! with [`NoPrompter`]: those actions answer "prompt not available".

use std::path::Path;

use std::sync::Arc;

use ede_secrets::{
    adapter::Secret,
    policy::{Prompt, Proof, SealedSeat},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptError {
    /// No sealed prompt in this build or session.
    NotAvailable,
    /// The person cancelled.
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for PromptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAvailable => f.write_str("prompt not available"),
            Self::Cancelled => f.write_str("the person cancelled"),
            Self::Failed(e) => write!(f, "the prompt failed: {e}"),
        }
    }
}

/// Makes the prompter from the policy's [`SealedSeat`], the one thing that
/// can approve for it: the seat goes to the sealed prompt's integration and
/// nowhere else.
pub type Seat = Box<dyn FnOnce(SealedSeat) -> Arc<dyn Prompter> + Send>;

/// Asks the person on the sealed prompt. Both calls block until the person
/// answers (the service calls them on a thread of their own).
pub trait Prompter: Send + Sync {
    /// Whether a sealed prompt can be raised at all.
    fn available(&self) -> bool;
    /// The password of the KeePass file `file` (the sealed password prompt:
    /// its name, one field, Cancel / Merge). Never stored.
    fn password(&self, file: &Path) -> Result<Secret, PromptError>;
    /// The person's answer to `prompt` (a change of the policy): confirm or
    /// not, and the proof the policy checks (made with the seat). A prompt
    /// the compositor ended (`ede_protocol::prompt::ended`: the display
    /// changed) is an `Err`, never the person's "not".
    fn confirm(&self, prompt: &Prompt) -> Result<(bool, Proof), PromptError>;
}

/// No sealed prompt: everything that needs the person's hand is refused.
pub struct NoPrompter;

impl NoPrompter {
    /// The seat is dropped: nothing in this process can approve.
    pub fn seat() -> Seat {
        Box::new(|seat: SealedSeat| {
            drop(seat);
            Arc::new(NoPrompter) as Arc<dyn Prompter>
        })
    }
}

impl Prompter for NoPrompter {
    fn available(&self) -> bool {
        false
    }
    fn password(&self, _: &Path) -> Result<Secret, PromptError> {
        Err(PromptError::NotAvailable)
    }
    fn confirm(&self, _: &Prompt) -> Result<(bool, Proof), PromptError> {
        Err(PromptError::NotAvailable)
    }
}
