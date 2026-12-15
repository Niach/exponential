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

/// [`crate::Request::SecretFillTarget`]'s reply: agent space `space` as the
/// compositor knows it, raw (the prompt runs every text through the display
/// rule).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FillTarget {
    pub space: String,
    /// The agent session that owns the space.
    pub session: String,
    /// The window holding the space's keyboard, `None` when none does.
    pub window: Option<FillWindow>,
}

/// A window a fill would type into.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FillWindow {
    /// The compositor's id ([`crate::WindowId`], `w<n>`, never reused): the
    /// prompt binds its answer to it (#EDE-316 review W2), and the fill
    /// refuses when another window holds the space's keyboard.
    pub id: String,
    /// The title its app set: the app's own claim.
    pub title: Option<String>,
    /// Its app id (Wayland) or class (X11).
    pub app_id: Option<String>,
}
