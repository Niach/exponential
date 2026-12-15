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
//! a [`Handover`], and only the [`Registry`] makes one, inside
//! [`crate::policy::Policy::hand_over`]: from a [`Cleared`] that
//! [`crate::policy::Policy::confirm_use`] returned, checked once more by the
//! policy, after the registry checked the adapter's value channel and the
//! sink's destination. It names the item
//! and the operation, so an adapter serves what was cleared and nothing
//! else. Outside the registry an adapter is seen only through an
//! [`AdapterView`], which cannot use or sign.

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::policy::{ClearedAction, Consumer, Destination, Redeemed};
#[allow(unused_imports)]
use crate::policy::Cleared;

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
    /// Present but something needs the person.
    NeedsAttention { reason: Attention },
}

/// What a backend needs from the person. A closed list (no text a backend
/// could put a value into).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    /// It must be paired with the broker (KeePassXC's association).
    Association,
    /// A setting of the backend must be turned on.
    Setting,
    /// Its version is not supported.
    Version,
    /// It reported something else.
    Other,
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
    /// Where this sink delivers: the sink's OWN claim, which the registry
    /// compares with the cleared use's destination. The service builds each
    /// sink from [`Cleared::destination`]; a sink that claims one place and
    /// delivers to another is the service's bug, not a check this crate can
    /// make.
    fn destination(&self) -> Destination;
    fn accept(&mut self, field: Field, value: Secret) -> Result<(), SinkError>;
}

/// The sink refused or could not deliver. A closed list: no text, so no
/// value can be formatted into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinkError {
    /// The pipe closed, the prompt or the window went away.
    Closed,
    /// It would not take this field or value.
    Refused,
    /// Delivering failed.
    Failed,
}

impl fmt::Display for SinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Closed => "the sink is closed",
            Self::Refused => "the sink refused the value",
            Self::Failed => "the sink could not deliver the value",
        })
    }
}

/// Why a backend said no. A closed list, for the same reason as [`SinkError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendFailure {
    /// The backend refused (access denied, the person said no in its own dialog).
    Refused,
    /// It answered something the adapter does not understand.
    Protocol,
    /// It did not answer in time.
    TimedOut,
    /// It failed otherwise.
    Failed,
}

impl fmt::Display for BackendFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Refused => "refused",
            Self::Protocol => "answered outside the protocol",
            Self::TimedOut => "timed out",
            Self::Failed => "failed",
        })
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
    /// The backend said no or failed.
    Backend(BackendFailure),
    /// The sink delivers somewhere else than the use names.
    WrongSink,
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(c) => write!(f, "the adapter cannot {}", c.as_str()),
            Self::Unavailable(s) => write!(f, "the backend is not open ({s:?})"),
            Self::NotFound(id) => write!(f, "no item {}", id.0),
            Self::Sink(e) => e.fmt(f),
            Self::Backend(e) => write!(f, "the backend {e}"),
            Self::WrongSink => f.write_str("the sink delivers elsewhere than the cleared use names"),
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
    /// The one operation on the one item the handover names
    /// ([`Handover::item`], [`ClearedAction::Use`]); the value goes to
    /// `sink`, nothing readable comes back. The registry hands over only
    /// uses of this adapter's backend.
    fn use_item(&self, handover: Handover, sink: &mut dyn Sink) -> Result<(), AdapterError>;
    /// Signs [`ClearedAction::Sign`]'s data with the key the handover names
    /// (needs [`Capability::Sign`]); the key never leaves the backend.
    fn sign(&self, handover: Handover) -> Result<Signature, AdapterError>;
}

/// A redeemed use on its way into an adapter. Only the [`Registry`] makes
/// one (after its checks); not `Clone`.
#[derive(Debug)]
pub struct Handover(Redeemed);

impl Handover {
    pub(crate) fn new(redeemed: Redeemed) -> Self {
        Self(redeemed)
    }
    pub fn consumer(&self) -> &Consumer {
        self.0.consumer()
    }
    pub fn backend(&self) -> &BackendId {
        self.0.backend()
    }
    pub fn item(&self) -> &ItemId {
        self.0.item()
    }
    pub fn action(&self) -> &ClearedAction {
        self.0.action()
    }
    pub fn destination(&self) -> &Destination {
        self.0.destination()
    }
}

/// An adapter as the registry shows it: what it is and holds, never a use.
#[derive(Clone, Copy)]
pub struct AdapterView<'a>(&'a dyn Adapter);

impl AdapterView<'_> {
    pub fn info(&self) -> AdapterInfo {
        self.0.info()
    }
    pub fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    pub fn value_channel(&self) -> ValueChannel {
        self.0.value_channel()
    }
    pub fn state(&self) -> BackendState {
        self.0.state()
    }
    pub fn list(&self) -> Result<Vec<ItemMeta>, AdapterError> {
        self.0.list()
    }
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

    /// What the registry holds, read-only.
    pub fn adapters(&self) -> impl Iterator<Item = AdapterView<'_>> {
        self.adapters.iter().map(|a| AdapterView(a.as_ref()))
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

    pub fn for_backend<'a>(&'a self, backend: &'a BackendId) -> impl Iterator<Item = AdapterView<'a>> + 'a {
        self.adapters().filter(move |a| a.info().backend == *backend)
    }

    /// The adapter for `capability` on `backend`: of those that have it, the
    /// one with the safest [`ValueChannel`]; on a tie the one added first.
    pub fn pick(&self, backend: &BackendId, capability: Capability) -> Option<AdapterView<'_>> {
        self.pick_where(backend, capability, false).map(AdapterView)
    }

    /// [`Registry::pick`] among `Sealed` adapters only when `sealed_only`.
    fn pick_where(&self, backend: &BackendId, capability: Capability, sealed_only: bool) -> Option<&dyn Adapter> {
        let mut best: Option<&dyn Adapter> = None;
        for a in self.adapters.iter().map(|a| a.as_ref()).filter(|a| a.info().backend == *backend && a.capabilities().contains(&capability) && (!sealed_only || a.value_channel() == ValueChannel::Sealed)) {
            if best.is_none_or(|b| a.value_channel() < b.value_channel()) {
                best = Some(a);
            }
        }
        best
    }

    /// Hands a redeemed use to the adapter [`Registry::pick`] chooses for its
    /// backend and capability, to a sink that claims the redeemed
    /// destination. For anyone but the person only a `Sealed` adapter
    /// serves: a value that crosses a screen or the clipboard never goes to
    /// an agent or a wrapper. Called only by `Policy::hand_over`.
    pub(crate) fn use_item(&self, redeemed: Redeemed, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        let ClearedAction::Use(op) = redeemed.action() else {
            return Err(AdapterError::Unsupported(Capability::Sign));
        };
        if sink.destination() != *redeemed.destination() {
            return Err(AdapterError::WrongSink);
        }
        let capability = op.capability();
        let adapter = self.pick_where(redeemed.backend(), capability, !redeemed.consumer().is_person()).ok_or(AdapterError::Unsupported(capability))?;
        adapter.use_item(Handover(redeemed), sink)
    }

    /// Hands a redeemed signature to the adapter [`Registry::pick`] chooses,
    /// on the same terms as `use_item`. Called only by `Policy::hand_over_sign`.
    pub(crate) fn sign(&self, redeemed: Redeemed) -> Result<Signature, AdapterError> {
        if !matches!(redeemed.action(), ClearedAction::Sign(_)) {
            return Err(AdapterError::Unsupported(Capability::Sign));
        }
        let adapter = self.pick_where(redeemed.backend(), Capability::Sign, !redeemed.consumer().is_person()).ok_or(AdapterError::Unsupported(Capability::Sign))?;
        adapter.sign(Handover(redeemed))
    }
}
