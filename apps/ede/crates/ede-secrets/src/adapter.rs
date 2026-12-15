//! The neutral adapter interface (design v2 §3, §4.3): every backend answers
//! the broker through an [`Adapter`], whether the adapter speaks the app's
//! own protocol, runs a CLI or drives a GUI-wrapper script (#EXP-2784).
//! Nothing here names a socket, a process or a file: an adapter declares
//! what it can do ([`Capability`]) and how a value leaves it
//! ([`ValueChannel`]); the broker's policy, prompt and log sit above and do
//! not care which kind answers.
//!
//! A value never comes back from an adapter: [`Adapter::use_item`] hands it
//! to a [`Sink`] the broker supplies (the sealed prompt's field, an agent's
//! one-shot pipe) and returns nothing readable. [`Secret`] zeroes its bytes
//! on drop and prints nothing.
//!
//! Neither [`Adapter::use_item`] nor [`Adapter::sign`] can be called without
//! a [`Cleared`]: the one value only [`crate::policy::Policy::confirm_use`]
//! returns, after the use passed the policy a second time and its log line
//! was written. It names the item and the operation, so an adapter serves
//! what was cleared and nothing else.

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::policy::{Cleared, ClearedAction};

/// One backend the person connected: a KeePass file, a gpg-agent, an SSH
/// agent, the keyring. Several adapters may serve the same backend.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BackendId(pub String);

impl fmt::Display for BackendId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BackendKind {
    Keepass,
    Gnupg,
    Ssh,
    Keyring,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keepass => "keepass",
            Self::Gnupg => "gnupg",
            Self::Ssh => "ssh",
            Self::Keyring => "keyring",
        }
    }
}

/// Who an adapter is: the backend it serves, the backend's kind and the name
/// the Keys window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    pub backend: BackendId,
    pub kind: BackendKind,
    pub name: String,
}

/// What an adapter can do (design v2 §4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    List,
    UseLogin,
    UseTotp,
    UsePasskey,
    Sign,
    Put,
    Edit,
    Merge,
    Unlock,
}

impl Capability {
    pub const ALL: [Capability; 9] = [Self::List, Self::UseLogin, Self::UseTotp, Self::UsePasskey, Self::Sign, Self::Put, Self::Edit, Self::Merge, Self::Unlock];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::UseLogin => "use:login",
            Self::UseTotp => "use:totp",
            Self::UsePasskey => "use:passkey",
            Self::Sign => "sign",
            Self::Put => "put",
            Self::Edit => "edit",
            Self::Merge => "merge",
            Self::Unlock => "unlock",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

pub type Capabilities = BTreeSet<Capability>;

/// How a value leaves the adapter, safest first: the derived order is the
/// broker's preference ([`Registry::pick`]). `Sealed` = over a private
/// channel to the broker only (an encrypted socket, a pipe); `Screen` = it is
/// shown on a display (a wrapper reading a revealed field, on a private
/// display); `Clipboard` = it crosses the clipboard, which any client of the
/// session may read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueChannel {
    Sealed,
    Screen,
    Clipboard,
}

impl ValueChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sealed => "sealed",
            Self::Screen => "screen",
            Self::Clipboard => "clipboard",
        }
    }
}

/// The backend as the adapter sees it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendState {
    /// Not installed, or its file is gone.
    Missing,
    NotRunning,
    Locked,
    Open,
    /// Present but something needs the person (a setting, an association).
    NeedsAttention { reason: String },
}

/// An item's id inside its backend (a KeePass UUID, a key fingerprint, a
/// keyring object path). Not a secret.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Login,
    Totp,
    Passkey,
    SshKey,
    GpgKey,
    Note,
}

/// What [`Adapter::list`] returns: metadata only, never a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemMeta {
    pub id: ItemId,
    pub name: String,
    pub kind: ItemKind,
    /// The folder (KeePass group) path, outermost first; empty at the root.
    pub folder: Vec<String>,
    pub hosts: Vec<String>,
    pub user: Option<String>,
}

/// One `use` of one item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UseOp {
    /// The login's password.
    Login,
    /// The current TOTP code.
    Totp,
    /// A passkey assertion over the request the relying party sent (its
    /// bytes as the browser protocol carries them; not a secret).
    Passkey { request: Vec<u8> },
}

impl UseOp {
    pub fn capability(&self) -> Capability {
        match self {
            Self::Login => Capability::UseLogin,
            Self::Totp => Capability::UseTotp,
            Self::Passkey { .. } => Capability::UsePasskey,
        }
    }
}

/// Which part of an item a [`Secret`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Password,
    TotpCode,
    PasskeyAssertion,
}

/// A value: its bytes are zeroed when it drops, it cannot be cloned, and its
/// `Debug` prints only the type's name.
pub struct Secret(Zeroizing<Vec<u8>>);

impl Secret {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The bytes, for the sink that delivers them; never log them.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<u8>> for Secret {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new(bytes)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// Where a value goes: supplied by the broker, which decided and logged the
/// use before the adapter is called (no log line, no use).
pub trait Sink {
    fn accept(&mut self, field: Field, value: Secret) -> Result<(), SinkError>;
}

/// The sink refused or could not deliver (the pipe closed, the prompt went
/// away). Carries no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinkError(pub String);

impl fmt::Display for SinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the sink refused the value: {}", self.0)
    }
}

/// A signature (SSH, GPG): public, returned as is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature(pub Vec<u8>);

/// Why an adapter could not answer. Never carries a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterError {
    Unsupported(Capability),
    Unavailable(BackendState),
    NotFound(ItemId),
    Sink(SinkError),
    /// The backend said no or failed; the text is the backend's, without values.
    Backend(String),
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(c) => write!(f, "the adapter cannot {}", c.as_str()),
            Self::Unavailable(s) => write!(f, "the backend is not open ({s:?})"),
            Self::NotFound(id) => write!(f, "no item {}", id.0),
            Self::Sink(e) => e.fmt(f),
            Self::Backend(e) => write!(f, "the backend failed: {e}"),
        }
    }
}

impl std::error::Error for AdapterError {}

impl From<SinkError> for AdapterError {
    fn from(e: SinkError) -> Self {
        Self::Sink(e)
    }
}

/// One way to reach one backend.
pub trait Adapter: Send + Sync {
    fn info(&self) -> AdapterInfo;
    fn capabilities(&self) -> Capabilities;
    fn value_channel(&self) -> ValueChannel;
    fn state(&self) -> BackendState;
    /// Item metadata (needs [`Capability::List`]).
    fn list(&self) -> Result<Vec<ItemMeta>, AdapterError>;
    /// The one operation on the one item `cleared` names
    /// ([`Cleared::item`], [`ClearedAction::Use`]); the value goes to
    /// `sink`, nothing readable comes back. An adapter serves only a
    /// `cleared` whose [`Cleared::backend`] is its own.
    fn use_item(&self, cleared: Cleared, sink: &mut dyn Sink) -> Result<(), AdapterError>;
    /// Signs [`ClearedAction::Sign`]'s data with the key `cleared` names
    /// (needs [`Capability::Sign`]); the key never leaves the backend.
    fn sign(&self, cleared: Cleared) -> Result<Signature, AdapterError>;
}

/// Every adapter the broker holds; several per backend are allowed.
#[derive(Default)]
pub struct Registry {
    adapters: Vec<Box<dyn Adapter>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, adapter: Box<dyn Adapter>) {
        self.adapters.push(adapter);
    }

    pub fn adapters(&self) -> impl Iterator<Item = &dyn Adapter> {
        self.adapters.iter().map(|a| a.as_ref())
    }

    /// The backends, each once, in the order their first adapter was added.
    pub fn backends(&self) -> Vec<BackendId> {
        let mut out: Vec<BackendId> = Vec::new();
        for a in &self.adapters {
            let id = a.info().backend;
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    pub fn for_backend<'a>(&'a self, backend: &'a BackendId) -> impl Iterator<Item = &'a dyn Adapter> + 'a {
        self.adapters().filter(move |a| a.info().backend == *backend)
    }

    /// The adapter for `capability` on `backend`: of those that have it, the
    /// one with the safest [`ValueChannel`]; on a tie the one added first.
    pub fn pick(&self, backend: &BackendId, capability: Capability) -> Option<&dyn Adapter> {
        let mut best: Option<&dyn Adapter> = None;
        for a in self.adapters().filter(|a| a.info().backend == *backend && a.capabilities().contains(&capability)) {
            if best.is_none_or(|b| a.value_channel() < b.value_channel()) {
                best = Some(a);
            }
        }
        best
    }
    /// Hands a cleared use to the adapter [`Registry::pick`] chooses for its
    /// backend and capability.
    pub fn use_item(&self, cleared: Cleared, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        let ClearedAction::Use(op) = cleared.action() else {
            return Err(AdapterError::Unsupported(Capability::Sign));
        };
        let capability = op.capability();
        let adapter = self.pick(cleared.backend(), capability).ok_or(AdapterError::Unsupported(capability))?;
        adapter.use_item(cleared, sink)
    }

    /// Hands a cleared signature to the adapter [`Registry::pick`] chooses.
    pub fn sign(&self, cleared: Cleared) -> Result<Signature, AdapterError> {
        if !matches!(cleared.action(), ClearedAction::Sign(_)) {
            return Err(AdapterError::Unsupported(Capability::Sign));
        }
        let adapter = self.pick(cleared.backend(), Capability::Sign).ok_or(AdapterError::Unsupported(Capability::Sign))?;
        adapter.sign(cleared)
    }
}
