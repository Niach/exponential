//! #EDE-316: the secret manager's sealed prompts, the compositor's part of
//! their wire: who may ask (the `exponential-secrets` service, a helper the
//! compositor starts) and which prompt ([`crate::Request::OpenSecretPrompt`]).
//!
//! Nothing of a request travels through argv, the environment, stdout or a
//! file, nor through the compositor: it makes one socket pair per prompt,
//! the asker's end comes with the `open_secret_prompt` reply, the prompt's
//! end with the `take_secret_request` reply on the prompt's own channel.
//! What goes over it (the frames, the policy's prompt, the answer, the
//! password) is defined once, by the policy: `ede_secrets::sealed`
//! (#EDE-316 review S4).

use serde::{Deserialize, Serialize};

/// The helper name of the service allowed to ask: the compositor answers
/// `open_secret_prompt` only on the channel it started a helper of this
/// name with.
pub const ASKER: &str = "exponential-secrets";

/// The session name of the channel the compositor starts a prompt with.
pub const PROMPT_SESSION: &str = "exponential-sealed-secret";

/// Which prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptKind {
    /// A use of a secret, or a change of the policy.
    Approve,
    /// The sync keeper's merge: a KeePass file's password.
    Password,
}
