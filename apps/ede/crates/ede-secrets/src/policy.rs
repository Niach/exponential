//! The policy (design v4 §8, #EDE-316): ONE permission system for agents'
//! session trees, packages (an app wrapper or app, at one content hash) and
//! the person. It decides whether a consumer may use an item, asks the
//! person on the sealed prompt when it may not yet, turns the person's
//! answer into a grant ([`crate::grants`]) and writes one log line
//! ([`crate::audit`]) for every attempt.
//!
//! One request, in order:
//!
//! 1. The service establishes the [`Consumer`] from the CHANNEL the request
//!    came in on (a session's socket, a package's space, the Keys window;
//!    [`Consumer::from_channel`] is its only constructor), and with it the
//!    spaces that belong to that consumer; nothing in a [`Request`] names
//!    its own consumer or vouches for a space.
//! 2. [`Policy::decide`] → [`Decision::Allow`] (an [`Allowance`]),
//!    [`Decision::Ask`] (the [`Prompt`] the sealed prompt shows) or
//!    [`Decision::Deny`] (a [`DenyReason`] from a closed list).
//! 3. On Ask, the person answers on the sealed prompt; its integration holds
//!    the [`SealedSeat`] that [`Policy::new`] returned with the policy, the
//!    only thing that can make a [`Proof`], and the service calls
//!    [`Policy::approve`], which hands back an [`Allowance`] for exactly the
//!    asked request. An `once` answer is that allowance and nothing else:
//!    it never covers a later request.
//! 4. [`Policy::confirm_use`] checks the allowance again at the moment of
//!    the handover (a grant revoked, a setting changed to `never`, a session
//!    ended or a space changed hands since step 2 stops it), writes and
//!    syncs the log line, and only then returns the [`Cleared`] that
//!    [`crate::adapter::Registry::use_item`] and
//!    [`crate::adapter::Registry::sign`] (and the [`crate::adapter::Adapter`]
//!    calls under them) require.
//!
//! 5. [`Policy::redeem`] turns the [`Cleared`] into a [`Redeemed`] at the
//!    moment of the handover (its deadline checked on the policy's clock);
//!    only [`crate::adapter::Registry::use_item`] and
//!    [`crate::adapter::Registry::sign`] take it, check the adapter's value
//!    channel and the sink's destination, and pass it on to the adapter.
//!
//! **Time.** No clock is read here: every call takes a [`Now`]. Its `tick`
//! (milliseconds of a monotonic clock that counts suspend and cannot be
//! set, the boot-time clock) is what every lifetime, a prompt's expiry and
//! a cleared use's deadline count on; a tick lower than the highest seen is
//! read as the highest. Its `wall` only goes into log lines and the log's
//! month files: a wall clock set ahead or back moves no limit. `once` and
//! `session` grants and prompts live in memory only, so a restart (a new
//! tick base) ends them.
//!
//! **What a caller holding `person` can do without the [`SealedSeat`].**
//! [`Consumer::from_channel`]`("person", ..)` is callable by any code in
//! the broker; that code can tighten ([`Policy::set_never`]), cancel any
//! prompt ([`Policy::cancel`]), revoke any grant ([`Policy::revoke`]) and
//! OPEN a change prompt ([`Policy::request_change`]), and ask for a
//! person's use (which always prompts). It cannot approve, weaken a
//! setting or create a grant: those need the seat's [`Proof`].
//!
//! **What the prompt must still do itself.** Names are checked for hidden,
//! blank and stacking characters ([`display_safe`]); look-alike letters from
//! other scripts and right-to-left text cannot be judged here, so the
//! prompt shows names in a font and direction that make them plain.
//!
//! The only I/O is the stores and the log sink behind their traits, and the
//! OS random source for ids, nonces and the seat's key.

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::{
    adapter::{BackendId, ItemId, ItemKind, UseOp},
    audit::{Audit, Entry, LogFolder, LogItem, Outcome},
    grants::{Grant, GrantId, GrantStore, Holder, Lifetime, SettingsStore},
};

/// How long a prompt waits for the person; unanswered = denied.
pub const TICKET_TTL: u64 = 5 * 60;
/// How long an approved `once` waits for its one use.
pub const ONCE_TTL: u64 = 5 * 60;
/// A `session` grant ends at the latest this long after it was made.
pub const SESSION_TTL: u64 = 8 * 60 * 60;
/// How long a [`Cleared`] may wait for its handover.
pub const CLEARED_TTL: u64 = 5;
/// Prompts one consumer may have open at once; more are denied.
pub const MAX_PENDING: usize = 8;
/// The longest id, field or name shown or accepted, in characters.
pub const MAX_TEXT: usize = 128;

/// Seconds since the Unix epoch, supplied by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixTime(pub u64);

impl UnixTime {
    pub fn plus(self, seconds: u64) -> Self {
        Self(self.0.saturating_add(seconds))
    }
}

/// The moment of a call: `wall` (Unix seconds, for the log only) and
/// `tick` (milliseconds of a monotonic clock that counts suspend and cannot
/// be set: every limit counts on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Now {
    pub wall: UnixTime,
    pub tick: u64,
}

impl Now {
    pub fn new(wall: UnixTime, tick: u64) -> Self {
        Self { wall, tick }
    }

    /// `seconds` later on both clocks.
    pub fn plus(self, seconds: u64) -> Self {
        Self { wall: self.wall.plus(seconds), tick: self.tick.saturating_add(seconds.saturating_mul(1000)) }
    }
}

/// `seconds` in ticks.
pub(crate) fn ticks(seconds: u64) -> u64 {
    seconds.saturating_mul(1000)
}

/// An agent's session tree (its root session's id).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(pub String);

/// Who asks (design v4 §8). Built only by [`Consumer::from_channel`], from
/// the channel a request came in on; it has no `Deserialize`, so it cannot
/// arrive inside a request.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Consumer(ConsumerKind);

/// What a [`Consumer`] is; readable, but a `Consumer` cannot be made from it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConsumerKind {
    Session { id: SessionId },
    /// An app wrapper or app: its package id and content hash. Another hash
    /// is another consumer.
    Package { id: String, hash: String },
    Person,
}

impl Consumer {
    /// From the channel's own record of who connected (`kind` = `session`,
    /// `package`, `person`), never from a field of a request. An unknown
    /// kind, or an id or hash that is not [`display_safe`], is refused.
    pub fn from_channel(kind: &str, id: Option<&str>, hash: Option<&str>) -> Result<Self, DenyReason> {
        let safe = |s: Option<&str>| s.filter(|s| display_safe(s)).map(str::to_owned).ok_or(DenyReason::Malformed);
        match kind {
            "session" if hash.is_none() => Ok(Self(ConsumerKind::Session { id: SessionId(safe(id)?) })),
            "package" => Ok(Self(ConsumerKind::Package { id: safe(id)?, hash: safe(hash)? })),
            "person" if id.is_none() && hash.is_none() => Ok(Self(ConsumerKind::Person)),
            "session" | "person" => Err(DenyReason::Malformed),
            _ => Err(DenyReason::UnknownConsumer),
        }
    }

    pub(crate) fn of(kind: ConsumerKind) -> Self {
        Self(kind)
    }

    pub(crate) fn person() -> Self {
        Self(ConsumerKind::Person)
    }

    pub fn kind(&self) -> &ConsumerKind {
        &self.0
    }

    pub fn is_person(&self) -> bool {
        matches!(self.0, ConsumerKind::Person)
    }

    pub fn session(&self) -> Option<&SessionId> {
        match &self.0 {
            ConsumerKind::Session { id } => Some(id),
            _ => None,
        }
    }

    pub fn is_package(&self) -> bool {
        matches!(self.0, ConsumerKind::Package { .. })
    }
}

/// True when `s` may be shown on the prompt and written to the log as is:
/// not empty, at most [`MAX_TEXT`] characters, spaces only as single
/// U+0020 between other characters, at most [`MAX_MARKS`] combining marks
/// in a row, and none of: controls (Cc), format characters (Cf), line and
/// paragraph separators (Zl, Zp), default-ignorable characters, private use
/// (Co), noncharacters, any space but U+0020 (Zs), the braille blank, the
/// combining overlays. Unassigned code points (Cn) other than the
/// noncharacters are not judged: that needs the Unicode tables.
pub fn display_safe(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= MAX_TEXT && unsafe_at(s).is_empty()
}

/// Combining marks allowed in a row.
pub const MAX_MARKS: usize = 2;

/// The positions (char indices) of the characters that make `s` unsafe.
fn unsafe_at(s: &str) -> Vec<usize> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut marks = 0;
    for (i, &c) in chars.iter().enumerate() {
        marks = if combining(c) { marks + 1 } else { 0 };
        let space_wrong = c == ' ' && (i == 0 || i + 1 == chars.len() || chars[i - 1] == ' ');
        if refused_char(c) || marks > MAX_MARKS || space_wrong {
            out.push(i);
        }
    }
    out
}

fn in_ranges(c: char, ranges: &[(u32, u32)]) -> bool {
    let u = c as u32;
    ranges.iter().any(|(a, b)| (*a..=*b).contains(&u))
}

/// A character never shown as is.
fn refused_char(c: char) -> bool {
    // Cf, Zl, Zp and Default_Ignorable_Code_Point (Unicode 15).
    const IGNORABLE_OR_FORMAT: &[(u32, u32)] = &[
        (0x00AD, 0x00AD),
        (0x034F, 0x034F),
        (0x0600, 0x0605),
        (0x061C, 0x061C),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x0890, 0x0891),
        (0x08E2, 0x08E2),
        (0x115F, 0x1160),
        (0x17B4, 0x17B5),
        (0x180B, 0x180F),
        (0x200B, 0x200F),
        (0x2028, 0x202E),
        (0x2060, 0x206F),
        (0x3164, 0x3164),
        (0xFE00, 0xFE0F),
        (0xFEFF, 0xFEFF),
        (0xFFA0, 0xFFA0),
        (0xFFF0, 0xFFFB),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0000, 0xE0FFF),
    ];
    // Co.
    const PRIVATE: &[(u32, u32)] = &[(0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x100000, 0x10FFFD)];
    // Zs but U+0020, and the braille blank.
    const BLANK: &[(u32, u32)] = &[(0x00A0, 0x00A0), (0x1680, 0x1680), (0x2000, 0x200A), (0x202F, 0x202F), (0x205F, 0x205F), (0x2800, 0x2800), (0x3000, 0x3000)];
    // Combining overlays (strike-through and the like).
    const OVERLAY: &[(u32, u32)] = &[(0x0334, 0x0338), (0x20D2, 0x20D3), (0x20D8, 0x20DA), (0x20E5, 0x20E6), (0x20EA, 0x20EB)];
    let u = c as u32;
    let nonchar = (0xFDD0..=0xFDEF).contains(&u) || (u & 0xFFFE) == 0xFFFE;
    c.is_control() || nonchar || in_ranges(c, IGNORABLE_OR_FORMAT) || in_ranges(c, PRIVATE) || in_ranges(c, BLANK) || in_ranges(c, OVERLAY)
}

/// A combining mark of the blocks text is stacked with.
fn combining(c: char) -> bool {
    const MARKS: &[(u32, u32)] = &[
        (0x0300, 0x036F),
        (0x0483, 0x0489),
        (0x0591, 0x05BD),
        (0x05BF, 0x05C7),
        (0x0610, 0x061A),
        (0x064B, 0x065F),
        (0x0670, 0x0670),
        (0x06D6, 0x06ED),
        (0x0E31, 0x0E3A),
        (0x0E47, 0x0E4E),
        (0x1AB0, 0x1AFF),
        (0x1DC0, 0x1DFF),
        (0x20D0, 0x20FF),
        (0xFE20, 0xFE2F),
    ];
    in_ranges(c, MARKS)
}

/// `s` as the prompt and the log may show it: every unsafe character as
/// `\u{…}`, cut at [`MAX_TEXT`] characters, an empty name as `(no name)`;
/// and whether it had to be changed (the prompt marks it).
pub fn shown_text(s: &str) -> (String, bool) {
    if display_safe(s) {
        return (s.to_owned(), false);
    }
    let bad = unsafe_at(s);
    let mut out = String::new();
    let mut n = 0;
    for (i, c) in s.chars().enumerate() {
        if n >= MAX_TEXT {
            out.push('…');
            break;
        }
        if bad.binary_search(&i).is_ok() {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
        n += 1;
    }
    if out.is_empty() {
        out = "(no name)".into();
    }
    (out, true)
}

/// What a consumer wants done (design v4 §8). The last three manage the
/// policy; they are never decided by [`Policy::decide`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Operation {
    #[serde(rename = "use:login")]
    UseLogin,
    #[serde(rename = "use:totp")]
    UseTotp,
    #[serde(rename = "use:passkey")]
    UsePasskey,
    #[serde(rename = "sign")]
    Sign,
    #[serde(rename = "reveal")]
    Reveal,
    #[serde(rename = "grant:create")]
    GrantCreate,
    #[serde(rename = "grant:revoke")]
    GrantRevoke,
    #[serde(rename = "setting:change")]
    SettingChange,
}

impl Operation {
    pub const ALL: [Operation; 8] = [Self::UseLogin, Self::UseTotp, Self::UsePasskey, Self::Sign, Self::Reveal, Self::GrantCreate, Self::GrantRevoke, Self::SettingChange];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::UseLogin => "use:login",
            Self::UseTotp => "use:totp",
            Self::UsePasskey => "use:passkey",
            Self::Sign => "sign",
            Self::Reveal => "reveal",
            Self::GrantCreate => "grant:create",
            Self::GrantRevoke => "grant:revoke",
            Self::SettingChange => "setting:change",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.as_str() == s)
    }

    pub fn is_managing(self) -> bool {
        matches!(self, Self::GrantCreate | Self::GrantRevoke | Self::SettingChange)
    }

    /// The operations an item of `kind` has. A note has none until an
    /// adapter can hand one over.
    pub fn for_kind(kind: ItemKind) -> &'static [Operation] {
        match kind {
            ItemKind::Login => &[Self::UseLogin, Self::UseTotp, Self::Reveal],
            ItemKind::Totp => &[Self::UseTotp, Self::Reveal],
            ItemKind::Passkey => &[Self::UsePasskey],
            ItemKind::SshKey | ItemKind::GpgKey => &[Self::Sign],
            ItemKind::Note => &[],
        }
    }

    /// Where this operation's result may go.
    pub fn destinations(self) -> &'static [DestinationKind] {
        match self {
            Self::UseLogin | Self::UseTotp => &[DestinationKind::Pipe, DestinationKind::Fill, DestinationKind::Clipboard],
            Self::UsePasskey | Self::Sign => &[DestinationKind::Pipe],
            Self::Reveal => &[DestinationKind::View, DestinationKind::Clipboard],
            Self::GrantCreate | Self::GrantRevoke | Self::SettingChange => &[],
        }
    }

    /// What the consumer can learn from this operation. Every destination
    /// a login or a code may take (`pipe`, `fill` into a window the consumer
    /// drives, `clipboard`) lets it read what it got.
    pub fn readable(self) -> Readable {
        match self {
            Self::UseLogin | Self::Reveal => Readable::Value,
            Self::UseTotp => Readable::Code,
            Self::UsePasskey | Self::Sign | Self::GrantCreate | Self::GrantRevoke | Self::SettingChange => Readable::No,
        }
    }

    /// A package may only `fill` these: a wrapper never reads the value.
    pub fn fill_only_for_packages(self) -> bool {
        matches!(self, Self::UseLogin | Self::UseTotp)
    }
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the consumer can learn: the prompt says it ("the agent will be able
/// to read this value"), its digest covers it, and the log carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readable {
    /// Nothing of the secret: a signature, a passkey assertion.
    No,
    /// One current TOTP code.
    Code,
    /// The value itself.
    Value,
}

/// An eDE space, as the compositor numbers it (per run).
pub type SpaceId = u32;

/// Where the value goes. Part of the request, the prompt and every log line.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Destination {
    /// To the asking consumer.
    Pipe,
    /// Typed by the compositor into the named field (the slot the wrapper
    /// declared) of space `space`, which must be the consumer's.
    Fill { space: SpaceId, field: String },
    /// The clipboard (the person only; any client of the session may read it).
    Clipboard,
    /// Shown to the person.
    View,
}

impl Destination {
    pub fn kind(&self) -> DestinationKind {
        match self {
            Self::Pipe => DestinationKind::Pipe,
            Self::Fill { .. } => DestinationKind::Fill,
            Self::Clipboard => DestinationKind::Clipboard,
            Self::View => DestinationKind::View,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestinationKind {
    Pipe,
    Fill,
    Clipboard,
    View,
}

impl DestinationKind {
    /// Only the person may send a value here.
    pub fn person_only(self) -> bool {
        matches!(self, Self::Clipboard | Self::View)
    }
}

/// An item's or a folder's setting. No setting anywhere = `ask`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    Never,
    Ask,
}

/// What a setting is set on: one item, or a folder (`path` empty = the
/// backend itself, a KeePass file; then its groups, outermost first). The
/// item's own setting beats every folder's; a nearer folder beats a farther
/// one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    Item { backend: BackendId, id: ItemId },
    Folder { backend: BackendId, path: Vec<String> },
}

/// One item, by backend and id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemRef {
    pub backend: BackendId,
    pub id: ItemId,
}

/// An item as the broker's metadata cache knows it: the names the prompt
/// and the log show come from here, never from a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInfo {
    pub item: ItemRef,
    pub name: String,
    pub kind: ItemKind,
    /// The KeePass group path, outermost first.
    pub folder: Vec<String>,
}

/// The broker's metadata cache (adapters' `list`).
pub trait Catalog: Send {
    fn item(&self, item: &ItemRef) -> Option<ItemInfo>;
    /// The backend's name as the Keys window shows it.
    fn backend_name(&self, backend: &BackendId) -> Option<String>;
}

/// One use as a consumer asks for it. `payload` = the data to sign (`sign`)
/// or the relying party's request (`use:passkey`); not a secret, empty for
/// the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub item: ItemRef,
    pub operation: Operation,
    pub destination: Destination,
    pub payload: Vec<u8>,
}

impl Request {
    /// A request as it arrives over a channel: `{item: {backend, id},
    /// operation, destination: {kind, …}, payload?: hex}`. Any other field
    /// (a `consumer` too) is malformed.
    pub fn parse(value: &Value) -> Result<Self, DenyReason> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            item: ItemRef,
            operation: String,
            destination: Destination,
            #[serde(default)]
            payload: Option<String>,
        }
        let raw: Raw = serde_json::from_value(value.clone()).map_err(|_| DenyReason::Malformed)?;
        let operation = Operation::parse(&raw.operation).ok_or(DenyReason::UnknownOperation)?;
        let payload = match raw.payload {
            Some(hex) => from_hex(&hex).ok_or(DenyReason::Malformed)?,
            None => Vec::new(),
        };
        Ok(Self { item: raw.item, operation, destination: raw.destination, payload })
    }
}

/// Why something was denied or refused: a closed list, spelled as in the
/// fixture and the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    UnknownConsumer,
    /// Not well formed, or a text that is not [`display_safe`].
    Malformed,
    UnknownOperation,
    UnknownItem,
    /// A managing operation sent to `decide`.
    NotAUse,
    OperationNotForKind,
    BadDestination,
    /// `clipboard` or `view` for someone other than the person.
    PersonOnly,
    /// A package asking for a login or a code anywhere but `fill`.
    FillOnly,
    /// A `fill` into a space that does not belong to the consumer.
    NotOwnSpace,
    /// `reveal` by someone other than the person.
    RevealPersonOnly,
    /// The item's effective setting is `never`.
    SettingNever,
    StoreUnavailable,
    /// The log line could not be written and synced: no use.
    LogFailed,
    EntropyUnavailable,
    TooManyPending,
    /// The grant was removed between the decision and the handover.
    Revoked,
    GrantExpired,
    /// The item is gone from, or changed kind in, the catalog since the decision.
    ItemChanged,
    PersonDenied,
    Cancelled,
    UnknownTicket,
    TicketExpired,
    WrongTicketKind,
    DigestMismatch,
    ProofMismatch,
    /// A lifetime the prompt does not offer for this consumer or operation.
    ChoiceNotAllowed,
    /// A managing call by someone other than the person.
    NotPerson,
    /// Another consumer's prompt.
    NotYours,
    /// A grant or a ticket ended by the person's answer not arriving.
    Unanswered,
    /// The session tree ended: its grants, prompts and requests with it.
    SessionEnded,
    ScreenLocked,
    /// A grant's time ran out.
    Time,
}

impl DenyReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownConsumer => "unknown_consumer",
            Self::Malformed => "malformed",
            Self::UnknownOperation => "unknown_operation",
            Self::UnknownItem => "unknown_item",
            Self::NotAUse => "not_a_use",
            Self::OperationNotForKind => "operation_not_for_kind",
            Self::BadDestination => "bad_destination",
            Self::PersonOnly => "person_only",
            Self::FillOnly => "fill_only",
            Self::NotOwnSpace => "not_own_space",
            Self::RevealPersonOnly => "reveal_person_only",
            Self::SettingNever => "setting_never",
            Self::StoreUnavailable => "store_unavailable",
            Self::LogFailed => "log_failed",
            Self::EntropyUnavailable => "entropy_unavailable",
            Self::TooManyPending => "too_many_pending",
            Self::Revoked => "revoked",
            Self::GrantExpired => "grant_expired",
            Self::ItemChanged => "item_changed",
            Self::PersonDenied => "person_denied",
            Self::Cancelled => "cancelled",
            Self::UnknownTicket => "unknown_ticket",
            Self::TicketExpired => "ticket_expired",
            Self::WrongTicketKind => "wrong_ticket_kind",
            Self::DigestMismatch => "digest_mismatch",
            Self::ProofMismatch => "proof_mismatch",
            Self::ChoiceNotAllowed => "choice_not_allowed",
            Self::NotPerson => "not_person",
            Self::NotYours => "not_yours",
            Self::Unanswered => "unanswered",
            Self::SessionEnded => "session_ended",
            Self::ScreenLocked => "screen_locked",
            Self::Time => "time",
        }
    }
}

impl fmt::Display for DenyReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for DenyReason {}

/// 32 random bytes, printed as hex.
macro_rules! id32 {
    ($name:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 32]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&to_hex(&self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), to_hex(&self.0))
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&to_hex(&self.0))
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                from_hex(&s).and_then(|v| <[u8; 32]>::try_from(v).ok()).map(Self).ok_or_else(|| serde::de::Error::custom("32 bytes of hex"))
            }
        }

        impl $name {
            pub fn parse(s: &str) -> Option<Self> {
                from_hex(s).and_then(|v| <[u8; 32]>::try_from(v).ok()).map(Self)
            }
        }
    };
}

id32!(TicketId);
id32!(Digest);
id32!(Nonce);
pub(crate) use id32;

/// What the sealed prompt shows about an item: the catalog's names, escaped
/// when they are not [`display_safe`] (`marked` = some had to be).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShownItem {
    pub backend: String,
    pub backend_name: String,
    pub id: String,
    pub name: String,
    pub marked: bool,
}

/// A change of the policy only the person may make, confirmed on the
/// sealed prompt ([`Policy::request_change`], [`Policy::confirm_change`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Set (or clear, `setting: None` = inherit) a setting. Setting `never`
    /// needs no prompt ([`Policy::set_never`]).
    SetSetting { scope: Scope, setting: Option<Setting> },
    /// A standing grant: "always allow" for agent sessions on one item
    /// (`Holder::AnySession`), or a package's slot (`Holder::Package`).
    /// `field` = the slot a `fill` rule types into (required for `fill`,
    /// absent otherwise).
    CreateStanding { holder: Holder, item: ItemRef, operations: BTreeSet<Operation>, destination: DestinationKind, field: Option<String> },
}

/// What a prompt asks about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptSubject {
    Use {
        consumer: Consumer,
        item: ShownItem,
        operation: Operation,
        destination: Destination,
        /// What the consumer will be able to read (the prompt says it).
        readable: Readable,
        /// SHA-256 of the payload (the data to sign, the passkey request).
        payload_sha256: Option<String>,
    },
    Change {
        change: Change,
        item: Option<ShownItem>,
        /// For a standing rule: what its holders will be able to read.
        readable: Option<Readable>,
    },
}

/// Exactly what the sealed prompt shows, and what its digest covers: the
/// ticket, the subject, a nonce and the expiry (wall time, as shown; the
/// policy counts it on its tick). A prompt edited after the
/// policy made it no longer hashes to its ticket's digest, and
/// [`SealedSeat::answered`] hashes what it was given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Prompt {
    pub ticket: TicketId,
    pub subject: PromptSubject,
    pub nonce: Nonce,
    pub expires: UnixTime,
    pub digest: Digest,
}

impl Prompt {
    /// The digest of what this prompt shows.
    pub fn compute_digest(&self) -> Digest {
        let body = json!({"ticket": self.ticket, "subject": self.subject, "nonce": self.nonce, "expires": self.expires});
        let mut hash = Sha256::new();
        hash.update(b"ede-secrets prompt v1\0");
        hash.update(serde_json::to_vec(&body).expect("a prompt serialises"));
        Digest(hash.finalize().into())
    }
}

/// The person's answer to a use prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Deny,
    Once,
    Session,
    Standing,
}

/// The person's answer on the sealed prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    Use(Choice),
    /// A change prompt: true = confirm.
    Change(bool),
}

impl Answer {
    fn tag(self) -> u8 {
        match self {
            Self::Use(Choice::Deny) => 1,
            Self::Use(Choice::Once) => 2,
            Self::Use(Choice::Session) => 3,
            Self::Use(Choice::Standing) => 4,
            Self::Change(false) => 5,
            Self::Change(true) => 6,
        }
    }
}

/// That the person answered `answer` on the sealed prompt showing the
/// prompt with digest `digest`, made by this policy's [`SealedSeat`] (a
/// keyed hash over ticket, digest and answer). No `Clone`, no
/// `Deserialize`, no constructor but [`SealedSeat::answered`]; a proof from
/// another policy's seat is refused.
pub struct Proof {
    ticket: TicketId,
    digest: Digest,
    answer: Answer,
    tag: [u8; 32],
}

impl fmt::Debug for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Proof({}, {:?})", self.ticket, self.answer)
    }
}

/// The sealed prompt's seat: the one value that can make a [`Proof`] for
/// this policy, returned once by [`Policy::new`]. The service hands it to
/// the sealed prompt's integration (the handler of the person's click on a
/// prompt the compositor paints black in captures and refuses agent input
/// to) and to nothing else: never to code that serves MCP, the session bus,
/// a chat reply or anything an agent can write. Not `Clone`; its key is
/// random per policy and never printed.
pub struct SealedSeat {
    key: [u8; 32],
}

impl fmt::Debug for SealedSeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SealedSeat")
    }
}

impl SealedSeat {
    /// The person answered `answer` on the prompt that showed `prompt`. The
    /// digest is computed from `prompt` as shown, not copied from it.
    pub fn answered(&self, prompt: &Prompt, answer: Answer) -> Proof {
        let digest = prompt.compute_digest();
        Proof { ticket: prompt.ticket, digest, answer, tag: proof_tag(&self.key, &prompt.ticket, &digest, answer) }
    }
}

fn proof_tag(key: &[u8; 32], ticket: &TicketId, digest: &Digest, answer: Answer) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"ede-secrets proof v1\0");
    hash.update(key);
    hash.update(ticket.0);
    hash.update(digest.0);
    hash.update([answer.tag()]);
    hash.finalize().into()
}

/// For tests only (feature `test-seam`, enabled by this crate's own
/// dev-dependency): cleared uses without a policy. A release build with it
/// does not compile.
#[cfg(all(feature = "test-seam", not(debug_assertions)))]
compile_error!("ede-secrets: the `test-seam` feature is for this crate's tests only");

#[cfg(feature = "test-seam")]
pub mod testing {
    use super::*;

    /// The person's redeemed use.
    pub fn redeemed(item: ItemRef, action: ClearedAction, destination: Destination) -> Redeemed {
        redeemed_for(Consumer::person(), item, action, destination)
    }

    pub fn redeemed_for(consumer: Consumer, item: ItemRef, action: ClearedAction, destination: Destination) -> Redeemed {
        Redeemed { consumer, item, action, destination }
    }

    /// A handover as the registry makes it, for an adapter's own tests.
    pub fn handover(redeemed: Redeemed) -> crate::adapter::Handover {
        crate::adapter::Handover::new(redeemed)
    }

    /// A planted standing grant, as a same-user process editing the file
    /// would (the attack tests).
    pub fn plant(store: &mut dyn GrantStore, grant: Grant) -> std::io::Result<()> {
        store.put(&StoreKey(()), grant)
    }

    pub fn unplant(store: &mut dyn GrantStore, id: &GrantId) -> std::io::Result<bool> {
        store.remove(&StoreKey(()), id)
    }

    /// A setting written past the policy (the fixture's setup).
    pub fn set_setting(store: &mut dyn SettingsStore, scope: &Scope, setting: Option<Setting>) -> std::io::Result<()> {
        store.set(&StoreKey(()), scope, setting)
    }
}

/// What [`Policy::decide`] says.
#[derive(Debug)]
pub enum Decision {
    /// A live grant covers it; the use still needs [`Policy::confirm_use`].
    Allow { grant: Allowance },
    /// The person must answer this prompt.
    Ask { ticket: Prompt },
    Deny { reason: DenyReason },
}

/// A decided use with the grant that covers it. No `Clone`, no public
/// constructor; [`Policy::confirm_use`] consumes it.
#[derive(Debug)]
pub struct Allowance {
    grant: GrantId,
    lifetime: Lifetime,
    consumer: Consumer,
    request: Request,
    item: ItemInfo,
    /// The prompt it came from (an approval).
    ticket: Option<TicketId>,
}

impl Allowance {
    pub fn consumer(&self) -> &Consumer {
        &self.consumer
    }
    pub fn request(&self) -> &Request {
        &self.request
    }
    pub fn lifetime(&self) -> Lifetime {
        self.lifetime
    }
}

/// What the adapter does for a [`Cleared`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClearedAction {
    Use(UseOp),
    /// Sign these bytes.
    Sign(Vec<u8>),
}

/// A use that passed [`Policy::confirm_use`]: checked again and logged.
/// Only `confirm_use` makes one; it cannot be cloned; [`Policy::redeem`]
/// turns it into the [`Redeemed`] the registry takes, until `not_after`
/// (the policy's tick, [`CLEARED_TTL`] after the check).
#[derive(Debug)]
pub struct Cleared {
    consumer: Consumer,
    item: ItemRef,
    action: ClearedAction,
    destination: Destination,
    not_after: u64,
}

/// A [`Cleared`] redeemed in time. Only [`Policy::redeem`] makes one; only
/// [`crate::adapter::Registry::use_item`] and
/// [`crate::adapter::Registry::sign`] take it, and they alone can hand it
/// to an adapter. The service builds the sink from [`Redeemed::destination`].
#[derive(Debug)]
pub struct Redeemed {
    consumer: Consumer,
    item: ItemRef,
    action: ClearedAction,
    destination: Destination,
}

impl Redeemed {
    pub fn consumer(&self) -> &Consumer {
        &self.consumer
    }
    pub fn backend(&self) -> &BackendId {
        &self.item.backend
    }
    pub fn item(&self) -> &ItemId {
        &self.item.id
    }
    pub fn action(&self) -> &ClearedAction {
        &self.action
    }
    pub fn destination(&self) -> &Destination {
        &self.destination
    }
}

impl Cleared {
    pub fn consumer(&self) -> &Consumer {
        &self.consumer
    }
    pub fn backend(&self) -> &BackendId {
        &self.item.backend
    }
    pub fn item(&self) -> &ItemId {
        &self.item.id
    }
    pub fn action(&self) -> &ClearedAction {
        &self.action
    }
    pub fn destination(&self) -> &Destination {
        &self.destination
    }
    /// The policy's tick after which it cannot be redeemed.
    pub fn not_after(&self) -> u64 {
        self.not_after
    }
}

/// An input the session's state machine reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The agent's session tree ended: its grants and prompts end, and it is
    /// denied from then on.
    SessionEnded(SessionId),
    /// The screen locked: every `once` and `session` grant and every open
    /// prompt ends.
    ScreenLocked,
}

/// What [`Policy::approve`] produced.
#[derive(Debug)]
pub enum Approval {
    Denied,
    /// The grant (for the ticket's consumer only), and the allowance for
    /// exactly the request the prompt showed. A `once` grant is only that
    /// allowance: no later request finds it.
    Granted { grant: Grant, allowance: Allowance },
}

struct Ticket {
    prompt: Prompt,
    /// Ticks: the prompt's own `expires` is the wall time it shows.
    created: u64,
    expires: u64,
    kind: TicketKind,
}

enum TicketKind {
    Use { consumer: Consumer, request: Request, item: ItemInfo },
    Change { change: Change },
}

impl Ticket {
    fn consumer(&self) -> Consumer {
        match &self.kind {
            TicketKind::Use { consumer, .. } => consumer.clone(),
            TicketKind::Change { .. } => Consumer::person(),
        }
    }
}

/// The token a store's mutators take: only the policy holds one, so only
/// the policy writes grants and settings (a caller can read a store, never
/// write one past the prompt and the log).
pub struct StoreKey(pub(crate) ());

/// The policy: settings, grants, open prompts and the log. The service
/// holds it behind one lock (`&mut self` everywhere), so `decide`,
/// `approve`, `confirm_use`, a revoke and an event never interleave.
pub struct Policy {
    catalog: Box<dyn Catalog>,
    settings: Box<dyn SettingsStore>,
    standing: Box<dyn GrantStore>,
    audit: Audit,
    /// The seat's key: proofs are checked against it.
    key: [u8; 32],
    /// `session` grants: memory only, gone with the process. Lookup candidates.
    grants: Vec<Grant>,
    /// `once` approvals waiting for their one use: never lookup candidates.
    once: Vec<Grant>,
    tickets: Vec<Ticket>,
    /// Session trees reported ended: denied from then on.
    ended: BTreeSet<SessionId>,
    /// The largest tick seen.
    high: u64,
    store_key: StoreKey,
}

impl Policy {
    /// The policy and its [`SealedSeat`], the only thing that can approve
    /// for it. The stores are claimed: a store another policy holds is
    /// refused (`store_unavailable`).
    pub fn new(catalog: Box<dyn Catalog>, mut settings: Box<dyn SettingsStore>, mut standing: Box<dyn GrantStore>, audit: Audit) -> Result<(Self, SealedSeat), DenyReason> {
        let store_key = StoreKey(());
        settings.claim(&store_key).map_err(|_| DenyReason::StoreUnavailable)?;
        standing.claim(&store_key).map_err(|_| DenyReason::StoreUnavailable)?;
        let key = random()?;
        let policy = Self { catalog, settings, standing, audit, key, grants: Vec::new(), once: Vec::new(), tickets: Vec::new(), ended: BTreeSet::new(), high: 0, store_key };
        Ok((policy, SealedSeat { key }))
    }

    pub fn audit(&self) -> &Audit {
        &self.audit
    }

    /// `now` with its tick raised to the largest seen, remembered.
    fn clock(&mut self, now: Now) -> Now {
        self.high = self.high.max(now.tick);
        Now { wall: now.wall, tick: self.high }
    }

    /// The `once` and `session` grants alive now, and the standing ones.
    pub fn grants(&self, now: Now) -> Result<Vec<Grant>, DenyReason> {
        let tick = self.high.max(now.tick);
        let mut out: Vec<Grant> = self.grants.iter().chain(&self.once).filter(|g| g.live(tick)).cloned().collect();
        out.extend(self.standing.list().map_err(|_| DenyReason::StoreUnavailable)?);
        Ok(out)
    }

    /// The open prompts.
    pub fn pending(&self) -> Vec<Prompt> {
        self.tickets.iter().map(|t| t.prompt.clone()).collect()
    }

    /// Decides one request of `consumer`. Both come from the channel, never
    /// from the request: `consumer` and `spaces`, the spaces that belong to
    /// it now (a `fill` into any other is denied).
    pub fn decide(&mut self, consumer: &Consumer, spaces: &BTreeSet<SpaceId>, request: Request, now: Now) -> Decision {
        let now = self.clock(now);
        if let Err(reason) = self.sweep(now) {
            return Decision::Deny { reason };
        }
        match self.judge(consumer, spaces, &request, now) {
            Ok(Judged::Grant(grant, item)) => Decision::Allow { grant: Allowance { grant: grant.id, lifetime: grant.lifetime, consumer: consumer.clone(), request, item, ticket: None } },
            Ok(Judged::Ask(item)) => match self.open_use_ticket(consumer, request, item, now) {
                Ok(ticket) => Decision::Ask { ticket },
                Err(reason) => Decision::Deny { reason },
            },
            Err((reason, item)) => {
                let entry = use_entry(consumer, &request, item.as_ref(), Outcome::Denied).reason(reason);
                let _ = self.audit.record(entry, now);
                Decision::Deny { reason }
            }
        }
    }

    /// Denies and logs a request that never became a [`Request`] or a
    /// [`Consumer`] (malformed, an unknown operation or consumer kind).
    pub fn deny_unparsed(&mut self, consumer: Option<&Consumer>, reason: DenyReason, now: Now) -> Decision {
        let now = self.clock(now);
        let mut entry = Entry::new(Outcome::Denied).reason(reason);
        entry.consumer = consumer.cloned();
        let _ = self.audit.record(entry, now);
        Decision::Deny { reason }
    }

    /// The person's answer to a use prompt. The ticket is spent by this
    /// call whatever the result; the grant is for the ticket's consumer.
    /// The prompt offers: `once` to everyone; `session` to a session (not
    /// for `reveal`); `standing` to a package (not for `reveal`).
    pub fn approve(&mut self, ticket: TicketId, digest: Digest, choice: Choice, proof: Proof, now: Now) -> Result<Approval, DenyReason> {
        let now = self.clock(now);
        self.sweep(now)?;
        let t = self.take_ticket(ticket, digest, Answer::Use(choice), proof, now)?;
        let TicketKind::Use { consumer, request, item } = t.kind else {
            unreachable!("take_ticket checked the kind")
        };
        let entry = |outcome| use_entry(&consumer, &request, Some(&item), outcome).ticket(ticket);
        let allowed = match choice {
            Choice::Deny => {
                self.audit.record(entry(Outcome::Denied).reason(DenyReason::PersonDenied), now).map_err(|_| DenyReason::LogFailed)?;
                return Ok(Approval::Denied);
            }
            Choice::Once => true,
            Choice::Session => request.operation != Operation::Reveal && consumer.session().is_some(),
            Choice::Standing => request.operation != Operation::Reveal && consumer.is_package(),
        };
        let refuse = |this: &mut Self, reason: DenyReason| {
            let _ = this.audit.record(entry(Outcome::Denied).reason(reason), now);
            Err(reason)
        };
        if !allowed {
            return refuse(self, DenyReason::ChoiceNotAllowed);
        }
        if consumer.session().is_some_and(|s| self.ended.contains(s)) {
            return refuse(self, DenyReason::SessionEnded);
        }
        // What changed while the prompt was open counts; the item as it is
        // now (a move into a `never` folder counts).
        let current = match self.catalog.item(&request.item) {
            Some(i) if i.kind == item.kind && i.item == item.item => i,
            _ => return refuse(self, DenyReason::ItemChanged),
        };
        match self.effective_setting(&current) {
            Ok(Setting::Never) => return refuse(self, DenyReason::SettingNever),
            Ok(Setting::Ask) => {}
            Err(reason) => return refuse(self, reason),
        }
        let lifetime = match choice {
            Choice::Once => Lifetime::Once,
            Choice::Session => Lifetime::Session,
            _ => Lifetime::Standing,
        };
        let id = match random() {
            Ok(id) => GrantId(id),
            Err(reason) => return refuse(self, reason),
        };
        let field = match &request.destination {
            Destination::Fill { field, .. } => Some(field.clone()),
            _ => None,
        };
        let grant = Grant { id, holder: Holder::of(&consumer), item: request.item.clone(), operations: BTreeSet::from([request.operation]), destination: request.destination.kind(), field, lifetime, created: now.wall, created_tick: now.tick };
        // Logged first: a grant that is not logged is not made.
        self.audit.record(entry(Outcome::Approved).lifetime(lifetime).grant(id), now).map_err(|_| DenyReason::LogFailed)?;
        match lifetime {
            Lifetime::Standing => {
                if self.standing.put(&self.store_key, grant.clone()).is_err() {
                    return refuse(self, DenyReason::StoreUnavailable);
                }
            }
            Lifetime::Session => self.grants.push(grant.clone()),
            Lifetime::Once => self.once.push(grant.clone()),
        }
        let allowance = Allowance { grant: id, lifetime, consumer, request, item, ticket: Some(ticket) };
        Ok(Approval::Granted { grant, allowance })
    }

    /// The second check, at the moment of the handover: the consumer's
    /// session, its spaces (`spaces` = the consumer's spaces NOW, from the
    /// channel), the item, the setting and the grant are looked up again;
    /// then the log line is written and synced (`allowed`, or `spent` for a
    /// `once`, which is gone after this). Only then is there a [`Cleared`].
    pub fn confirm_use(&mut self, allowance: Allowance, spaces: &BTreeSet<SpaceId>, now: Now) -> Result<Cleared, DenyReason> {
        let now = self.clock(now);
        let Allowance { grant: grant_id, lifetime, consumer, request, item, ticket } = allowance;
        let checked = self.sweep(now).and_then(|_| {
            if consumer.session().is_some_and(|s| self.ended.contains(s)) {
                return Err(DenyReason::SessionEnded);
            }
            if !owns_destination(spaces, &request.destination) {
                return Err(DenyReason::NotOwnSpace);
            }
            let current = match self.catalog.item(&request.item) {
                Some(i) if i.kind == item.kind && i.item == item.item => i,
                _ => return Err(DenyReason::ItemChanged),
            };
            if self.effective_setting(&current)? == Setting::Never {
                return Err(DenyReason::SettingNever);
            }
            let grant = match lifetime {
                Lifetime::Standing => self.standing.list().map_err(|_| DenyReason::StoreUnavailable)?.into_iter().find(|g| g.id == grant_id),
                Lifetime::Session => self.grants.iter().find(|g| g.id == grant_id).cloned(),
                Lifetime::Once => self.once.iter().find(|g| g.id == grant_id).cloned(),
            };
            let grant = grant.ok_or(DenyReason::Revoked)?;
            if grant.lifetime != lifetime || !grant.covers(&consumer, &request.item, request.operation, &request.destination) {
                return Err(DenyReason::Revoked);
            }
            if !grant.live(now.tick) {
                return Err(DenyReason::GrantExpired);
            }
            if request.operation == Operation::Reveal && !consumer.is_person() {
                return Err(DenyReason::RevealPersonOnly);
            }
            Ok(())
        });
        let base = |outcome| {
            let e = use_entry(&consumer, &request, Some(&item), outcome).lifetime(lifetime).grant(grant_id);
            match ticket {
                Some(t) => e.ticket(t),
                None => e,
            }
        };
        if let Err(reason) = checked {
            let _ = self.audit.record(base(Outcome::Denied).reason(reason), now);
            return Err(reason);
        }
        let outcome = if lifetime == Lifetime::Once { Outcome::Spent } else { Outcome::Allowed };
        self.audit.record(base(outcome), now).map_err(|_| DenyReason::LogFailed)?;
        if lifetime == Lifetime::Once {
            self.once.retain(|g| g.id != grant_id);
        }
        let action = match request.operation {
            Operation::UseLogin => ClearedAction::Use(UseOp::Login),
            Operation::UseTotp => ClearedAction::Use(UseOp::Totp),
            Operation::UsePasskey => ClearedAction::Use(UseOp::Passkey { request: request.payload }),
            Operation::Sign => ClearedAction::Sign(request.payload),
            Operation::Reveal => ClearedAction::Use(if item.kind == ItemKind::Totp { UseOp::Totp } else { UseOp::Login }),
            Operation::GrantCreate | Operation::GrantRevoke | Operation::SettingChange => unreachable!("decide never allows a managing operation"),
        };
        Ok(Cleared { consumer, item: request.item, action, destination: request.destination, not_after: now.tick.saturating_add(ticks(CLEARED_TTL)) })
    }

    /// The handover's last check: a [`Cleared`] past its deadline on the
    /// policy's tick is refused (and logged); in time, it becomes the
    /// [`Redeemed`] the registry takes.
    pub fn redeem(&mut self, cleared: Cleared, now: Now) -> Result<Redeemed, DenyReason> {
        let now = self.clock(now);
        let Cleared { consumer, item, action, destination, not_after } = cleared;
        if now.tick > not_after {
            let mut entry = Entry::new(Outcome::Denied).consumer(&consumer).destination(&destination).reason(DenyReason::GrantExpired);
            entry.item = Some(LogItem { backend: item.backend.clone(), id: item.id.clone(), name: String::new() });
            let _ = self.audit.record(entry, now);
            return Err(DenyReason::GrantExpired);
        }
        Ok(Redeemed { consumer, item, action, destination })
    }

    /// Withdraws an open prompt: denied, logged. Only its own consumer (the
    /// requester went away) or the person may.
    pub fn cancel(&mut self, by: &Consumer, ticket: TicketId, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        let Some(i) = self.tickets.iter().position(|t| t.prompt.ticket == ticket) else {
            let _ = self.audit.record(Entry::new(Outcome::Denied).consumer(by).ticket(ticket).reason(DenyReason::UnknownTicket), now);
            return Err(DenyReason::UnknownTicket);
        };
        if !by.is_person() && self.tickets[i].consumer() != *by {
            let _ = self.audit.record(Entry::new(Outcome::Denied).consumer(by).ticket(ticket).reason(DenyReason::NotYours), now);
            return Err(DenyReason::NotYours);
        }
        let t = self.tickets.remove(i);
        self.log_ticket_end(&t, Outcome::Denied, DenyReason::Cancelled, now)
    }

    /// Asks the person to confirm `change` on the sealed prompt. Only the
    /// person (the Keys window's channel) may ask.
    pub fn request_change(&mut self, by: &Consumer, change: Change, now: Now) -> Result<Prompt, DenyReason> {
        let now = self.clock(now);
        self.sweep(now)?;
        let item = match self.validate_change(by, &change) {
            Ok(item) => item,
            Err(reason) => {
                let _ = self.audit.record(change_entry(by, &change, None, Outcome::Denied).reason(reason), now);
                return Err(reason);
            }
        };
        let shown = item.as_ref().map(|i| self.shown(i));
        let readable = change_readable(&change);
        let prompt = self.new_prompt(PromptSubject::Change { change: change.clone(), item: shown, readable }, now)?;
        self.audit.record(change_entry(by, &change, item.as_ref(), Outcome::Asked).ticket(prompt.ticket), now).map_err(|_| DenyReason::LogFailed)?;
        self.tickets.push(Ticket { prompt: prompt.clone(), created: now.tick, expires: now.tick.saturating_add(ticks(TICKET_TTL)), kind: TicketKind::Change { change } });
        Ok(prompt)
    }

    /// The person's answer to a change prompt; the ticket is spent.
    pub fn confirm_change(&mut self, ticket: TicketId, digest: Digest, accept: bool, proof: Proof, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        self.sweep(now)?;
        let t = self.take_ticket(ticket, digest, Answer::Change(accept), proof, now)?;
        let TicketKind::Change { change } = t.kind else {
            unreachable!("take_ticket checked the kind")
        };
        let person = Consumer::person();
        let item = self.validate_change(&person, &change);
        let entry = |outcome| change_entry(&person, &change, item.as_ref().ok().and_then(|i| i.as_ref()), outcome).ticket(ticket);
        if !accept {
            return self.audit.record(entry(Outcome::Denied).reason(DenyReason::PersonDenied), now).map_err(|_| DenyReason::LogFailed);
        }
        if let Err(reason) = item {
            let _ = self.audit.record(entry(Outcome::Denied).reason(reason), now);
            return Err(reason);
        }
        match &change {
            Change::SetSetting { scope, setting } => {
                // Logged first: a weaker setting that is not logged is not set.
                self.audit.record(entry(Outcome::Approved), now).map_err(|_| DenyReason::LogFailed)?;
                self.settings.set(&self.store_key, scope, *setting).map_err(|_| DenyReason::StoreUnavailable)
            }
            Change::CreateStanding { holder, item, operations, destination, field } => {
                let id = GrantId(random()?);
                let grant = Grant { id, holder: holder.clone(), item: item.clone(), operations: operations.clone(), destination: *destination, field: field.clone(), lifetime: Lifetime::Standing, created: now.wall, created_tick: now.tick };
                self.audit.record(entry(Outcome::Approved).lifetime(Lifetime::Standing).grant(id), now).map_err(|_| DenyReason::LogFailed)?;
                self.standing.put(&self.store_key, grant).map_err(|_| DenyReason::StoreUnavailable)
            }
        }
    }

    /// Sets `never` on `scope` at once: tightening needs no prompt, but only
    /// the person manages settings. Takes effect for every grant at its next
    /// `confirm_use`.
    pub fn set_never(&mut self, by: &Consumer, scope: Scope, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        let change = Change::SetSetting { scope: scope.clone(), setting: Some(Setting::Never) };
        if !by.is_person() {
            let _ = self.audit.record(change_entry(by, &change, None, Outcome::Denied).reason(DenyReason::NotPerson), now);
            return Err(DenyReason::NotPerson);
        }
        // Set before the line: tightening must not wait on the log.
        self.settings.set(&self.store_key, &scope, Some(Setting::Never)).map_err(|_| DenyReason::StoreUnavailable)?;
        self.audit.record(change_entry(by, &change, None, Outcome::Allowed), now).map_err(|_| DenyReason::LogFailed)
    }

    /// Removes a grant at once. The person may revoke any grant; a session or
    /// package only one held by itself (narrowing only).
    pub fn revoke(&mut self, by: &Consumer, grant: GrantId, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        let found = match self.grants.iter().chain(&self.once).find(|g| g.id == grant) {
            Some(g) => Some((g.clone(), false)),
            None => self.standing.list().map_err(|_| DenyReason::StoreUnavailable)?.into_iter().find(|g| g.id == grant).map(|g| (g, true)),
        };
        let Some((g, standing)) = found else {
            let _ = self.audit.record(Entry::new(Outcome::Denied).consumer(by).operation(Operation::GrantRevoke).grant(grant).reason(DenyReason::Revoked), now);
            return Err(DenyReason::Revoked);
        };
        let entry = |outcome| grant_entry(Some(by), &g, Operation::GrantRevoke, outcome);
        let own = !matches!(g.holder, Holder::AnySession) && g.holder.matches(by);
        if !by.is_person() && !own {
            let _ = self.audit.record(entry(Outcome::Denied).reason(DenyReason::NotPerson), now);
            return Err(DenyReason::NotPerson);
        }
        // Removed before the line: revoking must not wait on the log.
        if standing {
            self.standing.remove(&self.store_key, &grant).map_err(|_| DenyReason::StoreUnavailable)?;
        } else {
            self.grants.retain(|x| x.id != grant);
            self.once.retain(|x| x.id != grant);
        }
        self.audit.record(entry(Outcome::Revoked), now).map_err(|_| DenyReason::LogFailed)
    }

    /// Reports a session or screen event; the grants and prompts it ends are
    /// gone before this returns (logged `expired`; a failed line does not
    /// keep them). An ended session stays denied.
    pub fn on_event(&mut self, event: Event, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        let (ends_grant, ends_ticket, reason): (Box<dyn Fn(&Grant) -> bool>, Box<dyn Fn(&Ticket) -> bool>, DenyReason) = match &event {
            Event::SessionEnded(id) => {
                self.ended.insert(id.clone());
                let held = Holder::Session { id: id.clone() };
                let id = id.clone();
                (Box::new(move |g: &Grant| g.holder == held), Box::new(move |t: &Ticket| t.consumer().session() == Some(&id)), DenyReason::SessionEnded)
            }
            Event::ScreenLocked => (Box::new(|g: &Grant| g.lifetime != Lifetime::Standing), Box::new(|_: &Ticket| true), DenyReason::ScreenLocked),
        };
        let mut ended = Vec::new();
        for list in [&mut self.grants, &mut self.once] {
            let (gone, kept): (Vec<Grant>, Vec<Grant>) = std::mem::take(list).into_iter().partition(|g| ends_grant(g));
            *list = kept;
            ended.extend(gone);
        }
        let (closed, open): (Vec<Ticket>, Vec<Ticket>) = std::mem::take(&mut self.tickets).into_iter().partition(|t| ends_ticket(t));
        self.tickets = open;
        let mut result = Ok(());
        for g in &ended {
            if self.audit.record(grant_entry(g.holder.as_consumer().as_ref(), g, Operation::GrantRevoke, Outcome::Expired).reason(reason), now).is_err() {
                result = Err(DenyReason::LogFailed);
            }
        }
        for t in &closed {
            if self.log_ticket_end(t, Outcome::Expired, reason, now).is_err() {
                result = Err(DenyReason::LogFailed);
            }
        }
        result
    }

    /// Ends what ran out of time: prompts unanswered after [`TICKET_TTL`]
    /// (denied, logged `expired`), `once` and `session` grants past their
    /// end. Every call above runs it first.
    pub fn sweep(&mut self, now: Now) -> Result<(), DenyReason> {
        let now = self.clock(now);
        let mut ended = Vec::new();
        for list in [&mut self.grants, &mut self.once] {
            let (gone, kept): (Vec<Grant>, Vec<Grant>) = std::mem::take(list).into_iter().partition(|g| !g.live(now.tick));
            *list = kept;
            ended.extend(gone);
        }
        let (closed, open): (Vec<Ticket>, Vec<Ticket>) = std::mem::take(&mut self.tickets).into_iter().partition(|t| !ticket_live(t, now.tick));
        self.tickets = open;
        let mut result = Ok(());
        for g in &ended {
            if self.audit.record(grant_entry(g.holder.as_consumer().as_ref(), g, Operation::GrantRevoke, Outcome::Expired).reason(DenyReason::Time), now).is_err() {
                result = Err(DenyReason::LogFailed);
            }
        }
        for t in &closed {
            if self.log_ticket_end(t, Outcome::Expired, DenyReason::Unanswered, now).is_err() {
                result = Err(DenyReason::LogFailed);
            }
        }
        result
    }

    /// The item's effective setting: its own, else the nearest folder's,
    /// else the backend's, else `ask`.
    pub fn effective_setting(&self, item: &ItemInfo) -> Result<Setting, DenyReason> {
        let get = |scope: Scope| self.settings.get(&scope).map_err(|_| DenyReason::StoreUnavailable);
        if let Some(s) = get(Scope::Item { backend: item.item.backend.clone(), id: item.item.id.clone() })? {
            return Ok(s);
        }
        for depth in (0..=item.folder.len()).rev() {
            if let Some(s) = get(Scope::Folder { backend: item.item.backend.clone(), path: item.folder[..depth].to_vec() })? {
                return Ok(s);
            }
        }
        Ok(Setting::Ask)
    }

    fn judge(&self, consumer: &Consumer, spaces: &BTreeSet<SpaceId>, request: &Request, now: Now) -> Result<Judged, (DenyReason, Option<ItemInfo>)> {
        if request.operation.is_managing() {
            return Err((DenyReason::NotAUse, None));
        }
        if consumer.session().is_some_and(|s| self.ended.contains(s)) {
            return Err((DenyReason::SessionEnded, None));
        }
        let item = match self.catalog.item(&request.item) {
            Some(item) if item.item == request.item => item,
            _ => return Err((DenyReason::UnknownItem, None)),
        };
        let deny = |reason| Err((reason, Some(item.clone())));
        let op = request.operation;
        if !Operation::for_kind(item.kind).contains(&op) {
            return deny(DenyReason::OperationNotForKind);
        }
        if op == Operation::Reveal && !consumer.is_person() {
            return deny(DenyReason::RevealPersonOnly);
        }
        let dest = request.destination.kind();
        if !op.destinations().contains(&dest) {
            return deny(DenyReason::BadDestination);
        }
        if dest.person_only() && !consumer.is_person() {
            return deny(DenyReason::PersonOnly);
        }
        if consumer.is_package() && op.fill_only_for_packages() && dest != DestinationKind::Fill {
            return deny(DenyReason::FillOnly);
        }
        if let Destination::Fill { field, .. } = &request.destination {
            if !display_safe(field) {
                return deny(DenyReason::Malformed);
            }
        }
        if !owns_destination(spaces, &request.destination) {
            return deny(DenyReason::NotOwnSpace);
        }
        let wants_payload = matches!(op, Operation::Sign | Operation::UsePasskey);
        if wants_payload == request.payload.is_empty() {
            return deny(DenyReason::Malformed);
        }
        match self.effective_setting(&item) {
            Ok(Setting::Never) => return deny(DenyReason::SettingNever),
            Ok(Setting::Ask) => {}
            Err(reason) => return deny(reason),
        }
        if op == Operation::Reveal {
            return Ok(Judged::Ask(item));
        }
        let standing = match self.standing.list() {
            Ok(list) => list,
            Err(_) => return deny(DenyReason::StoreUnavailable),
        };
        // Standing first, then session. A `once` approval is never a
        // candidate: it is its own allowance, for its own request.
        let candidates: Vec<&Grant> = standing.iter().filter(|g| g.lifetime == Lifetime::Standing).chain(self.grants.iter().filter(|g| g.lifetime == Lifetime::Session)).filter(|g| g.live(now.tick) && g.covers(consumer, &request.item, op, &request.destination)).collect();
        match candidates.first() {
            Some(g) => Ok(Judged::Grant((*g).clone(), item)),
            None => Ok(Judged::Ask(item)),
        }
    }

    fn open_use_ticket(&mut self, consumer: &Consumer, request: Request, item: ItemInfo, now: Now) -> Result<Prompt, DenyReason> {
        let deny = |this: &mut Self, reason: DenyReason, request: &Request, item: &ItemInfo| {
            let _ = this.audit.record(use_entry(consumer, request, Some(item), Outcome::Denied).reason(reason), now);
            Err(reason)
        };
        if self.tickets.iter().filter(|t| t.consumer() == *consumer).count() >= MAX_PENDING {
            return deny(self, DenyReason::TooManyPending, &request, &item);
        }
        let subject = PromptSubject::Use {
            consumer: consumer.clone(),
            item: self.shown(&item),
            operation: request.operation,
            destination: request.destination.clone(),
            readable: request.operation.readable(),
            payload_sha256: (!request.payload.is_empty()).then(|| to_hex(&Sha256::digest(&request.payload))),
        };
        let prompt = match self.new_prompt(subject, now) {
            Ok(p) => p,
            Err(reason) => return deny(self, reason, &request, &item),
        };
        // Logged before the prompt exists: no line, no prompt.
        self.audit.record(use_entry(consumer, &request, Some(&item), Outcome::Asked).ticket(prompt.ticket), now).map_err(|_| DenyReason::LogFailed)?;
        self.tickets.push(Ticket { prompt: prompt.clone(), created: now.tick, expires: now.tick.saturating_add(ticks(TICKET_TTL)), kind: TicketKind::Use { consumer: consumer.clone(), request, item } });
        Ok(prompt)
    }

    fn new_prompt(&self, subject: PromptSubject, now: Now) -> Result<Prompt, DenyReason> {
        let mut prompt = Prompt { ticket: TicketId(random()?), subject, nonce: Nonce(random()?), expires: now.wall.plus(TICKET_TTL), digest: Digest([0; 32]) };
        prompt.digest = prompt.compute_digest();
        Ok(prompt)
    }

    fn shown(&self, item: &ItemInfo) -> ShownItem {
        let backend_name = self.catalog.backend_name(&item.item.backend).unwrap_or_else(|| item.item.backend.0.clone());
        let (backend, m1) = shown_text(&item.item.backend.0);
        let (backend_name, m2) = shown_text(&backend_name);
        let (id, m3) = shown_text(&item.item.id.0);
        let (name, m4) = shown_text(&item.name);
        ShownItem { backend, backend_name, id, name, marked: m1 || m2 || m3 || m4 }
    }

    /// Removes the ticket (single use) and checks it: known, unexpired, of
    /// the answer's kind, the digest the caller and the proof name equal to
    /// the ticket's, the ticket unchanged, the proof made by this policy's
    /// seat for this ticket and this answer.
    fn take_ticket(&mut self, id: TicketId, digest: Digest, answer: Answer, proof: Proof, now: Now) -> Result<Ticket, DenyReason> {
        let Some(i) = self.tickets.iter().position(|t| t.prompt.ticket == id) else {
            let _ = self.audit.record(Entry::new(Outcome::Denied).ticket(id).reason(DenyReason::UnknownTicket), now);
            return Err(DenyReason::UnknownTicket);
        };
        let t = self.tickets.remove(i);
        let check = || {
            if !ticket_live(&t, now.tick) {
                return Err(DenyReason::TicketExpired);
            }
            let kind_ok = matches!((&t.kind, answer), (TicketKind::Use { .. }, Answer::Use(_)) | (TicketKind::Change { .. }, Answer::Change(_)));
            if !kind_ok {
                return Err(DenyReason::WrongTicketKind);
            }
            if !ct_eq(&digest.0, &t.prompt.digest.0) || !ct_eq(&t.prompt.compute_digest().0, &t.prompt.digest.0) {
                return Err(DenyReason::DigestMismatch);
            }
            let tag = proof_tag(&self.key, &proof.ticket, &proof.digest, proof.answer);
            if !ct_eq(&tag, &proof.tag) || proof.ticket != id || !ct_eq(&proof.digest.0, &t.prompt.digest.0) || proof.answer != answer {
                return Err(DenyReason::ProofMismatch);
            }
            Ok(())
        };
        if let Err(reason) = check() {
            let _ = self.log_ticket_end(&t, Outcome::Denied, reason, now);
            return Err(reason);
        }
        Ok(t)
    }

    fn log_ticket_end(&mut self, t: &Ticket, outcome: Outcome, reason: DenyReason, now: Now) -> Result<(), DenyReason> {
        let entry = match &t.kind {
            TicketKind::Use { consumer, request, item } => use_entry(consumer, request, Some(item), outcome),
            TicketKind::Change { change } => change_entry(&Consumer::person(), change, None, outcome),
        };
        self.audit.record(entry.reason(reason).ticket(t.prompt.ticket), now).map_err(|_| DenyReason::LogFailed)
    }

    /// Checks a change; returns the item it names, if any.
    fn validate_change(&self, by: &Consumer, change: &Change) -> Result<Option<ItemInfo>, DenyReason> {
        if !by.is_person() {
            return Err(DenyReason::NotPerson);
        }
        match change {
            Change::SetSetting { scope: Scope::Item { backend, id }, .. } => {
                let item = ItemRef { backend: backend.clone(), id: id.clone() };
                self.catalog.item(&item).filter(|i| i.item == item).map(Some).ok_or(DenyReason::UnknownItem)
            }
            Change::SetSetting { scope: Scope::Folder { backend, path }, .. } => {
                if !path.iter().all(|segment| display_safe(segment)) {
                    return Err(DenyReason::Malformed);
                }
                self.catalog.backend_name(backend).map(|_| None).ok_or(DenyReason::UnknownItem)
            }
            Change::CreateStanding { holder, item, operations, destination, field } => {
                if !matches!(holder, Holder::AnySession | Holder::Package { .. }) {
                    return Err(DenyReason::ChoiceNotAllowed);
                }
                if let Holder::Package { id, hash } = holder {
                    if !display_safe(id) || !display_safe(hash) {
                        return Err(DenyReason::Malformed);
                    }
                }
                let field_ok = match destination {
                    DestinationKind::Fill => field.as_deref().is_some_and(display_safe),
                    _ => field.is_none(),
                };
                if !field_ok {
                    return Err(DenyReason::Malformed);
                }
                let info = self.catalog.item(item).filter(|i| i.item == *item).ok_or(DenyReason::UnknownItem)?;
                if operations.is_empty() {
                    return Err(DenyReason::Malformed);
                }
                for op in operations {
                    if op.is_managing() || *op == Operation::Reveal {
                        return Err(DenyReason::ChoiceNotAllowed);
                    }
                    if !Operation::for_kind(info.kind).contains(op) {
                        return Err(DenyReason::OperationNotForKind);
                    }
                    if !op.destinations().contains(destination) {
                        return Err(DenyReason::BadDestination);
                    }
                    if matches!(holder, Holder::Package { .. }) && op.fill_only_for_packages() && *destination != DestinationKind::Fill {
                        return Err(DenyReason::FillOnly);
                    }
                }
                if destination.person_only() {
                    return Err(DenyReason::PersonOnly);
                }
                Ok(Some(info))
            }
        }
    }
}

enum Judged {
    Grant(Grant, ItemInfo),
    Ask(ItemInfo),
}

fn ticket_live(t: &Ticket, tick: u64) -> bool {
    tick >= t.created && tick < t.expires
}

/// What a change's holders could read: the most of its operations.
fn change_readable(change: &Change) -> Option<Readable> {
    match change {
        Change::CreateStanding { operations, .. } => operations.iter().map(|o| o.readable()).max(),
        Change::SetSetting { .. } => None,
    }
}

fn log_item(item: &ItemInfo) -> LogItem {
    LogItem { backend: item.item.backend.clone(), id: item.item.id.clone(), name: item.name.clone() }
}

/// A text a request carried, as a log line may hold it: escaped and capped
/// when it is not display-safe (a refused 1 MB field is not a 1 MB line).
fn logged(s: &str) -> String {
    shown_text(s).0
}

fn use_entry(consumer: &Consumer, request: &Request, item: Option<&ItemInfo>, outcome: Outcome) -> Entry {
    let destination = match &request.destination {
        Destination::Fill { space, field } => Destination::Fill { space: *space, field: logged(field) },
        other => other.clone(),
    };
    let mut entry = Entry::new(outcome).consumer(consumer).operation(request.operation).destination(&destination);
    entry.readable = Some(request.operation.readable());
    entry.item = Some(match item {
        Some(i) => log_item(i),
        // Unknown to the catalog: the ids as asked, escaped; no name.
        None => LogItem { backend: BackendId(logged(&request.item.backend.0)), id: ItemId(logged(&request.item.id.0)), name: String::new() },
    });
    entry
}

fn change_operation(change: &Change) -> Operation {
    match change {
        Change::SetSetting { .. } => Operation::SettingChange,
        Change::CreateStanding { .. } => Operation::GrantCreate,
    }
}

fn change_entry(by: &Consumer, change: &Change, item: Option<&ItemInfo>, outcome: Outcome) -> Entry {
    let mut entry = Entry::new(outcome).consumer(by).operation(change_operation(change));
    entry.item = item.map(log_item);
    entry.readable = change_readable(change);
    match change {
        Change::SetSetting { scope, setting } => {
            if let Scope::Folder { backend, path } = scope {
                entry.folder = Some(LogFolder { backend: BackendId(logged(&backend.0)), path: path.iter().map(|p| logged(p)).collect() });
            } else if let (None, Scope::Item { backend, id }) = (&entry.item, scope) {
                entry.item = Some(LogItem { backend: BackendId(logged(&backend.0)), id: ItemId(logged(&id.0)), name: String::new() });
            }
            entry.setting = Some(setting.map_or("inherit", |s| if s == Setting::Never { "never" } else { "ask" }).into());
        }
        Change::CreateStanding { holder, item: target, destination, field, .. } => {
            if entry.item.is_none() {
                entry.item = Some(LogItem { backend: BackendId(logged(&target.backend.0)), id: ItemId(logged(&target.id.0)), name: String::new() });
            }
            entry.holder = Some(holder.clone());
            entry.destination_kind = Some(*destination);
            entry.field = field.as_deref().map(logged);
        }
    }
    entry
}

fn grant_entry(by: Option<&Consumer>, g: &Grant, operation: Operation, outcome: Outcome) -> Entry {
    let mut entry = Entry::new(outcome).operation(operation).lifetime(g.lifetime).grant(g.id);
    entry.item = Some(LogItem { backend: g.item.backend.clone(), id: g.item.id.clone(), name: String::new() });
    entry.consumer = by.cloned();
    entry.holder = Some(g.holder.clone());
    entry.destination_kind = Some(g.destination);
    entry.field = g.field.clone();
    entry
}

/// A `fill` goes only into a space of the consumer's; every other
/// destination has no space.
fn owns_destination(spaces: &BTreeSet<SpaceId>, destination: &Destination) -> bool {
    match destination {
        Destination::Fill { space, .. } => spaces.contains(space),
        _ => true,
    }
}

/// 32 bytes from the OS random source.
pub(crate) fn random() -> Result<[u8; 32], DenyReason> {
    let mut out = [0u8; 32];
    getrandom::getrandom(&mut out).map_err(|_| DenyReason::EntropyUnavailable)?;
    Ok(out)
}

fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
