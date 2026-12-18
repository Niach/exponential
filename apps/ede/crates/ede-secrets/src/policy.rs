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
//! 5. [`Policy::hand_over`] (or [`Policy::hand_over_sign`]) takes the
//!    [`Cleared`] with the registry and the sink and, in one step under the
//!    policy's lock, checks it once more (its deadline, the clock, the
//!    session, the setting, the grant), lets the registry check the
//!    adapter's value channel and the sink's destination, and hands the use
//!    to the adapter. Nothing redeemed ever leaves the policy.
//!
//! **Time.** No clock is read here: every call takes a [`Now`]. Its `tick`
//! (milliseconds of a monotonic clock that counts suspend and cannot be
//! set, the boot-time clock) is what every lifetime, a prompt's expiry and
//! a cleared use's deadline count on. Its `wall` only goes into log lines
//! and the log's month files: a wall clock set ahead or back moves no
//! limit. A tick DISCONTINUITY (more than [`CLOCK_STEP`] ahead of the last
//! tick, or behind it at all) ends every `once` and `session` grant, every
//! open prompt and every cleared use not yet handed over, logs one
//! `clock_jump` line, and the clock follows the new tick from there: a
//! suspend costs a re-approval (the screen was locked anyway), a bogus
//! value the same, once. The service sweeps every minute, well inside the
//! step. Standing grants do not count on the tick at all (it restarts at
//! boot). A FROZEN tick (one value repeated) is the caller's word and keeps
//! everything alive: the tick's honesty is the caller's. "Behind it at all"
//! means the caller reads the tick while holding the policy's lock: two
//! callers arriving a millisecond out of order would end every session
//! grant.
//!
//! **What stays the caller's** (the reviews confirmed these cannot be
//! closed in this crate):
//! - whoever hands the policy a store holds its [`StoreKey`] in effect: the
//!   service must construct the stores itself and give them to nobody else;
//! - an adapter's `value_channel` and a sink's `destination` are their own
//!   claims;
//! - `Consumer::from_channel("person", ..)`, the `spaces` passed with each
//!   call, and the tick come from the service and are believed.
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
//! prompt shows names in a font and direction that make them plain. Emoji
//! and other symbols outside the Basic Multilingual Plane are refused or
//! shown escaped: acceptable for names on a security prompt.
//!
//! **Provider actions** ([`act`], #EXP-2791) go through this policy too:
//! [`Policy::decide_act`], [`Policy::approve_act`], [`Policy::confirm_act`],
//! with their own subject, memory-only grants and the same prompt and log.
//!
//! The only I/O is the stores and the log sink behind their traits, and the
//! OS random source for ids, nonces and the seat's key.

mod act;
pub use act::*;

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use unicode_general_category::{get_general_category, GeneralCategory};

use crate::{
    adapter::{AdapterError, BackendId, ItemId, ItemKind, Registry, Signature, Sink, UseOp},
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
/// The largest step the tick may take between two calls (seconds); a larger
/// one, or any step back, is a clock jump.
pub const CLOCK_STEP: u64 = 10 * 60;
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
/// U+0020 between other characters, no backslash (an escaped name and a
/// typed one must never look alike), and none of: controls (Cc), format
/// characters (Cf), unassigned code points (Cn), private use (Co), the
/// widest characters (U+FDFD, U+2E3A, U+2E3B) and more than
/// [`MAX_TATWEEL`] tatweels in a row,
/// surrogates, line and paragraph separators (Zl, Zp), any space but U+0020
/// (Zs), enclosing marks (Me), the combining overlays, the
/// default-ignorable characters that are letters (Hangul fillers), the
/// braille blank, U+FFFC, anything in planes 3–13, and anything outside the
/// Basic Multilingual Plane that is not a letter or digit (emoji too) or is
/// a mark. After each letter, digit, ASCII punctuation or space at most
/// [`MAX_MARKS`] marks or other characters (non-ASCII punctuation and
/// symbols) may follow. Categories come from the Unicode tables
/// (`unicode-general-category`).
pub fn display_safe(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= MAX_TEXT && unsafe_at(s).is_empty()
}

/// Marks or other characters allowed after a base.
pub const MAX_MARKS: usize = 2;
/// Arabic tatweels (U+0640, a stretch) allowed in a row.
pub const MAX_TATWEEL: usize = 3;

fn category(c: char) -> GeneralCategory {
    get_general_category(c)
}

fn mark(c: char) -> bool {
    matches!(category(c), GeneralCategory::NonspacingMark | GeneralCategory::SpacingMark | GeneralCategory::EnclosingMark)
}

/// A base: resets the count of what follows it.
fn base(c: char) -> bool {
    (c.is_alphanumeric() && !mark(c) && !jamo_tail(c)) || c.is_ascii_punctuation() || c == ' '
}

/// The positions (char indices) of the characters that make `s` unsafe.
fn unsafe_at(s: &str) -> Vec<usize> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut run = 0;
    let mut tatweel = 0;
    for (i, &c) in chars.iter().enumerate() {
        run = if base(c) { 0 } else { run + 1 };
        tatweel = if c == '\u{0640}' { tatweel + 1 } else { 0 };
        let space_wrong = c == ' ' && (i == 0 || i + 1 == chars.len() || chars[i - 1] == ' ');
        let lone_jamo = jamo_tail(c) && !(i > 0 && jamo(chars[i - 1]));
        if refused_char(c) || run > MAX_MARKS || tatweel > MAX_TATWEEL || space_wrong || lone_jamo {
            out.push(i);
        }
    }
    out
}

fn in_ranges(c: char, ranges: &[(u32, u32)]) -> bool {
    let u = c as u32;
    ranges.iter().any(|(a, b)| (*a..=*b).contains(&u))
}

/// Hangul vowel and final jamo: invisible without a jamo before them.
fn jamo_tail(c: char) -> bool {
    in_ranges(c, &[(0x1160, 0x11FF), (0xD7B0, 0xD7FF)])
}

fn jamo(c: char) -> bool {
    in_ranges(c, &[(0x1100, 0x11FF), (0xA960, 0xA97F), (0xD7B0, 0xD7FF)])
}

/// A character never shown as is.
fn refused_char(c: char) -> bool {
    use GeneralCategory as G;
    // Default-ignorable code points outside Cf/Mn (Hangul fillers and the
    // like) and the variation selectors.
    const IGNORABLE: &[(u32, u32)] = &[(0x034F, 0x034F), (0x115F, 0x1160), (0x17B4, 0x17B5), (0x180B, 0x180F), (0x303F, 0x303F), (0x3164, 0x3164), (0xFE00, 0xFE0F), (0xFFA0, 0xFFA0), (0xE0100, 0xE01EF)];
    // Characters far wider than a letter: one fills the prompt's line.
    const WIDE: &[(u32, u32)] = &[(0x2E3A, 0x2E3B), (0xFDFD, 0xFDFD)];
    // Combining overlays (strike-through and the like).
    const OVERLAY: &[(u32, u32)] = &[(0x0334, 0x0338), (0x20D2, 0x20D3), (0x20D8, 0x20DA), (0x20E5, 0x20E6), (0x20EA, 0x20EB)];
    let u = c as u32;
    let refused_category = match category(c) {
        G::Control | G::Format | G::Unassigned | G::PrivateUse | G::Surrogate | G::LineSeparator | G::ParagraphSeparator | G::EnclosingMark => true,
        G::SpaceSeparator => c != ' ',
        _ => false,
    };
    let far = (0x30000..=0xDFFFF).contains(&u) || (u > 0xFFFF && (!c.is_alphanumeric() || mark(c)));
    let nonchar = (0xFDD0..=0xFDEF).contains(&u) || (u & 0xFFFE) == 0xFFFE;
    c == '\\' || c == '\u{2800}' || c == '\u{FFFC}' || refused_category || far || nonchar || in_ranges(c, IGNORABLE) || in_ranges(c, OVERLAY) || in_ranges(c, WIDE)
}

/// `s` as the prompt and the log may show it, and whether it had to be
/// changed (the prompt marks it): as is when [`display_safe`]; else every
/// unsafe character (a backslash too, as `\\`) as `\u{…}` ([`escaped_text`]),
/// cut with `…` when `s` is longer than [`MAX_TEXT`] characters or its
/// escaped form longer than [`MAX_SHOWN`]; an empty name as [`NO_NAME`].
///
/// Valid by construction (#EDE-316 re-check): the sealed prompt takes
/// every text this makes (`sealed::shown_valid`), and tells a marked text
/// from a plain one by the text alone: a changed text is never
/// display-safe, but for [`NO_NAME`], which a real name never shows as
/// (a name that IS `(no name)` shows escaped). A cut is made on the cut
/// part's own terms ([`escaped_text`] of the prefix): a space it ends on
/// is escaped like any trailing space, so the cut text is never
/// display-safe (a trimmed `Hetzner Console …` would read like a name).
pub fn shown_text(s: &str) -> (String, bool) {
    shown_text_up_to(s, MAX_TEXT)
}

/// [`shown_text`] with `max` in place of [`MAX_TEXT`] (and twice it in
/// place of [`MAX_SHOWN`]): #EDE-322, a consent's body, a longer text
/// under the same rule.
pub fn shown_text_up_to(s: &str, max: usize) -> (String, bool) {
    let max_shown = 2 * max;
    if s.is_empty() {
        return (NO_NAME.into(), true);
    }
    if s.chars().count() <= max && unsafe_at(s).is_empty() && s != NO_NAME {
        return (s.to_owned(), false);
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        let whole = escaped_text(s);
        if whole.chars().count() <= max_shown {
            return (whole, true);
        }
    }
    let mut n = chars.len().min(max);
    loop {
        let prefix: String = chars[..n].iter().collect();
        let mut cut = escaped_text(&prefix);
        if cut.chars().count() < max_shown || n == 1 {
            cut.push('…');
            return (cut, true);
        }
        n -= 1;
    }
}

/// `s` with every character that makes it unsafe as `\u{hex}` and a
/// backslash as `\\`, judged on `s` alone ([`display_safe`]'s rules); a
/// trailing `…` too (it is the cut mark), and the first character of a
/// name that is [`NO_NAME`]. Never cut.
pub fn escaped_text(s: &str) -> String {
    let bad = unsafe_at(s);
    let last = s.chars().count().saturating_sub(1);
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c == '\\' {
            out.push_str("\\\\");
        } else if bad.binary_search(&i).is_ok() || (i == last && c == '…') || (i == 0 && s == NO_NAME) {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// The longest text the prompt shows, in characters: a name the policy had
/// to escape may grow past [`MAX_TEXT`]; [`shown_text`] cuts it here.
pub const MAX_SHOWN: usize = 2 * MAX_TEXT;

/// What [`shown_text`] shows for an empty name (marked): the one
/// placeholder the policy and the sealed prompt both know.
pub const NO_NAME: &str = "(no name)";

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
    /// The tick jumped: everything temporary ended.
    ClockJump,
    /// A cleared use made by another policy.
    OtherPolicy,
    /// An action asked for by an app: apps do not act through the policy.
    NotForApps,
    /// `standing` for an agent's action: action grants for agents last a
    /// call or a session, held in memory (#EXP-2791).
    StandingForAgent,
    /// An action's arguments over the prompt's limits.
    ArgumentsTooLarge,
    /// The arguments about to be sent are not those the person allowed.
    ArgumentsChanged,
    /// The agent's tree has read outside content since its grant was made:
    /// the grant is not ridden; the person is asked again.
    ReadSinceGranted,
    /// The caller's word when no policy or sealed prompt can be reached to
    /// ask (another platform, no eDE): never returned by the policy, and
    /// not [`DenyReason::PersonDenied`].
    NoConfirmationPossible,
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
            Self::ClockJump => "clock_jump",
            Self::OtherPolicy => "other_policy",
            Self::NotForApps => "not_for_apps",
            Self::StandingForAgent => "standing_for_agent",
            Self::ArgumentsTooLarge => "arguments_too_large",
            Self::ArgumentsChanged => "arguments_changed",
            Self::NoConfirmationPossible => "no_confirmation_possible",
            Self::ReadSinceGranted => "read_since_granted",
        }
    }

    /// The reason in plain words, for whoever was refused (an agent sees
    /// this, never the prompt's text).
    pub fn plain(self) -> &'static str {
        match self {
            Self::UnknownConsumer => "The request came from an unknown kind of caller.",
            Self::Malformed => "The request is not well formed.",
            Self::UnknownOperation => "The request names an unknown operation.",
            Self::UnknownItem => "The item is not known.",
            Self::NotAUse => "Managing the policy is not a use.",
            Self::OperationNotForKind => "This item has no such operation.",
            Self::BadDestination => "The value cannot go there.",
            Self::PersonOnly => "Only the person can send a value there.",
            Self::FillOnly => "An app only gets logins and codes typed into its window.",
            Self::NotOwnSpace => "That space is not the caller's.",
            Self::RevealPersonOnly => "Only the person can see a value.",
            Self::SettingNever => "The person set this item to never.",
            Self::StoreUnavailable => "The policy's store cannot be read.",
            Self::LogFailed => "The log line could not be written.",
            Self::EntropyUnavailable => "No random numbers are available.",
            Self::TooManyPending => "Too many requests are waiting for the person.",
            Self::Revoked => "The permission was removed.",
            Self::GrantExpired => "The permission ran out.",
            Self::ItemChanged => "The item changed since it was allowed.",
            Self::PersonDenied => "The person declined.",
            Self::Cancelled => "The request was withdrawn.",
            Self::UnknownTicket => "No such request is waiting.",
            Self::TicketExpired => "The person did not answer in time.",
            Self::WrongTicketKind => "The answer is for another kind of request.",
            Self::DigestMismatch => "The answer is for something other than what was shown.",
            Self::ProofMismatch => "The answer did not come from the sealed prompt.",
            Self::ChoiceNotAllowed => "The prompt does not offer that answer.",
            Self::NotPerson => "Only the person can change this.",
            Self::NotYours => "The request is someone else's.",
            Self::Unanswered => "The person did not answer.",
            Self::SessionEnded => "The session has ended.",
            Self::ScreenLocked => "The screen was locked.",
            Self::Time => "The permission's time ran out.",
            Self::ClockJump => "The clock jumped; permissions given for a while ended.",
            Self::OtherPolicy => "The permission was given by another policy.",
            Self::NotForApps => "Apps cannot run another app's actions.",
            Self::StandingForAgent => "An agent can be allowed an action once or for its session, never always.",
            Self::ArgumentsTooLarge => "The call's content is too large to show the person.",
            Self::ArgumentsChanged => "The call's content changed after the person allowed it.",
            Self::NoConfirmationPossible => "The person cannot be asked on this device.",
            Self::ReadSinceGranted => "The agent has read outside content since this was allowed; the person is asked again.",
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownItem {
    pub backend: String,
    pub backend_name: String,
    pub id: String,
    pub name: String,
    /// The KeePass group path, outermost first (#EDE-316 review W5: two
    /// entries of one title in two folders do not look the same).
    pub folder: Vec<String>,
    pub marked: bool,
}

/// A change of the policy only the person may make, confirmed on the
/// sealed prompt ([`Policy::request_change`], [`Policy::confirm_change`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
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
        /// What the agent's tree has read ([`Facts`]); absent when nothing:
        /// a prompt without them hashes as before.
        #[serde(skip_serializing_if = "Facts::is_empty")]
        facts: Facts,
    },
    Change {
        change: Change,
        item: Option<ShownItem>,
        /// For a standing rule: what its holders will be able to read.
        readable: Option<Readable>,
    },
    /// A provider action ([`act`]).
    Act { consumer: Consumer, act: ShownAct },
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
        prompt_digest(&self.ticket, &self.subject, &self.nonce, self.expires)
    }
}

/// THE digest of a prompt (#EDE-316 S4): the policy's over the [`Prompt`]
/// it makes and the sealed prompt's over what it read and shows
/// ([`crate::sealed::ShownPrompt`]) are this one function over the same
/// serialisation of `subject`.
///
/// The bytes are canonical: every object's keys in byte order, whatever the
/// build's `serde_json` keeps (`preserve_order` is a feature any crate in a
/// build can turn on; the prompt is built in another workspace than the
/// broker, and an unsorted map hashed differently there).
pub(crate) fn prompt_digest<S: Serialize>(ticket: &TicketId, subject: &S, nonce: &Nonce, expires: UnixTime) -> Digest {
    let body = canonical(json!({"ticket": ticket, "subject": subject, "nonce": nonce, "expires": expires}));
    let mut hash = Sha256::new();
    hash.update(b"ede-secrets prompt v1\0");
    hash.update(serde_json::to_vec(&body).expect("a prompt serialises"));
    Digest(hash.finalize().into())
}

/// `value` with every object's keys in byte order.
fn canonical(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().map(|(k, v)| (k, canonical(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        other => other,
    }
}

/// Whether the person may answer a use prompt with `choice` (#EDE-316 S4:
/// the one rule [`Policy::approve`] checks and the sealed prompt offers
/// buttons by): `deny` and `once` always; `session` to an agent session and
/// `standing` to a package, neither for `reveal`.
pub fn choice_offered(choice: Choice, operation: Operation, session: bool, package: bool) -> bool {
    match choice {
        Choice::Deny | Choice::Once => true,
        Choice::Session => operation != Operation::Reveal && session,
        Choice::Standing => operation != Operation::Reveal && package,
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

    /// A redeemed use, for an adapter's own tests.
    pub fn handover(consumer: Consumer, item: ItemRef, action: ClearedAction, destination: Destination) -> crate::adapter::Handover {
        crate::adapter::Handover::new(Redeemed { consumer, item, action, destination })
    }

    /// The registry's use, as [`Policy::hand_over`] calls it.
    pub fn registry_use(registry: &Registry, consumer: Consumer, item: ItemRef, action: ClearedAction, destination: Destination, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        registry.use_item(Redeemed { consumer, item, action, destination }, sink)
    }

    /// The registry's signature, as [`Policy::hand_over_sign`] calls it.
    pub fn registry_sign(registry: &Registry, consumer: Consumer, item: ItemRef, action: ClearedAction) -> Result<Signature, AdapterError> {
        registry.sign(Redeemed { consumer, item, action, destination: Destination::Pipe })
    }

    /// The person, without a channel (adapter tests).
    pub fn person() -> Consumer {
        Consumer::person()
    }

    /// The generic log open, any sink and head (tests).
    pub fn audit_open(sink: Box<dyn crate::audit::AuditSink>, head: Box<dyn crate::audit::HeadStore>, wall: UnixTime) -> std::io::Result<Audit> {
        Audit::open(sink, head, wall)
    }

    /// A planted standing grant, as a same-user process editing the file
    /// would (the attack tests).
    pub fn plant(store: &mut dyn GrantStore, grant: Grant) -> std::io::Result<()> {
        store.put(&StoreKey(()), grant)
    }

    pub fn unplant(store: &mut dyn GrantStore, id: &GrantId) -> std::io::Result<bool> {
        store.remove(&StoreKey(()), id)
    }

    /// The per-call setting's other answer ([`CONFIRM_IRREVERSIBLE_PER_CALL`]),
    /// for the fixture's replay of both.
    pub fn confirm_irreversible(policy: &mut Policy, on: bool) {
        policy.confirm_irreversible = on;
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
/// Only `confirm_use` makes one; it cannot be cloned; only
/// [`Policy::hand_over`] / [`Policy::hand_over_sign`] use it, until
/// `not_after` (the policy's tick, [`CLEARED_TTL`] after the check) and
/// before any clock jump or screen lock. The service builds the sink from
/// [`Cleared::destination`].
#[derive(Debug)]
pub struct Cleared {
    consumer: Consumer,
    item: ItemRef,
    action: ClearedAction,
    destination: Destination,
    not_after: u64,
    /// The policy's epoch: a clock jump or a screen lock moves it.
    epoch: u64,
    grant: GrantId,
    lifetime: Lifetime,
    /// The policy that cleared it: no other one hands it over.
    policy: [u8; 32],
    /// The item's kind when it was cleared.
    kind: ItemKind,
}

/// Why a handover did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoverError {
    /// The policy refused it (logged).
    Denied(DenyReason),
    /// The registry or the adapter could not.
    Adapter(AdapterError),
}

impl fmt::Display for HandoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Denied(r) => write!(f, "denied: {r}"),
            Self::Adapter(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for HandoverError {}

/// A [`Cleared`] redeemed in time, inside the policy's handover only.
#[derive(Debug)]
pub(crate) struct Redeemed {
    consumer: Consumer,
    item: ItemRef,
    action: ClearedAction,
    destination: Destination,
}

impl Redeemed {
    pub(crate) fn consumer(&self) -> &Consumer {
        &self.consumer
    }
    pub(crate) fn backend(&self) -> &BackendId {
        &self.item.backend
    }
    pub(crate) fn item(&self) -> &ItemId {
        &self.item.id
    }
    pub(crate) fn action(&self) -> &ClearedAction {
        &self.action
    }
    pub(crate) fn destination(&self) -> &Destination {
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
    Use { consumer: Consumer, request: Request, item: ItemInfo, labels: BTreeSet<Label> },
    Change { change: Change },
    Act { consumer: Consumer, request: ActRequest, labels: BTreeSet<Label>, per_call: bool },
}

/// The kind of answer a ticket is taken for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Use,
    Change,
    Act,
}

impl Ticket {
    fn consumer(&self) -> Consumer {
        match &self.kind {
            TicketKind::Use { consumer, .. } | TicketKind::Act { consumer, .. } => consumer.clone(),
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
    /// This policy's id: a [`Cleared`] names it.
    id: [u8; 32],
    /// `session` grants: memory only, gone with the process. Lookup candidates.
    grants: Vec<Grant>,
    /// `once` approvals waiting for their one use: never lookup candidates.
    once: Vec<Grant>,
    /// The labels a session's or a once grant was made under (absent =
    /// none: a standing grant, made in Keys, never has any).
    made_under: std::collections::BTreeMap<GrantId, BTreeSet<String>>,
    /// Action grants (`session`): memory only, like `grants`.
    act_grants: Vec<ActGrant>,
    /// Action `once` approvals, each for one call's arguments.
    act_once: Vec<ActGrant>,
    /// [`CONFIRM_IRREVERSIBLE_PER_CALL`] (a test seam replays the other answer).
    confirm_irreversible: bool,
    tickets: Vec<Ticket>,
    /// Session trees reported ended: denied from then on.
    ended: BTreeSet<SessionId>,
    /// The last tick seen (after the first call).
    high: u64,
    started: bool,
    /// Moved by a clock jump and a screen lock: an older [`Cleared`] is void.
    epoch: u64,
    /// Why the epoch last moved.
    epoch_reason: DenyReason,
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
        let id = random()?;
        let policy = Self { catalog, settings, standing, audit, key, id, grants: Vec::new(), once: Vec::new(), made_under: Default::default(), act_grants: Vec::new(), act_once: Vec::new(), confirm_irreversible: CONFIRM_IRREVERSIBLE_PER_CALL, tickets: Vec::new(), ended: BTreeSet::new(), high: 0, started: false, epoch: 0, epoch_reason: DenyReason::ClockJump, store_key };
        Ok((policy, SealedSeat { key }))
    }

    pub fn audit(&self) -> &Audit {
        &self.audit
    }

    /// Follows the tick; a jump (more than [`CLOCK_STEP`] ahead, or back)
    /// ends everything temporary first, with one `clock_jump` line.
    fn clock(&mut self, now: Now) -> Now {
        if self.started && (now.tick < self.high || now.tick - self.high > ticks(CLOCK_STEP)) {
            let from = self.high;
            self.grants.clear();
            self.once.clear();
            self.act_grants.clear();
            self.act_once.clear();
            self.tickets.clear();
            self.epoch += 1;
            self.epoch_reason = DenyReason::ClockJump;
            let mut entry = Entry::new(Outcome::ClockJump).reason(DenyReason::ClockJump);
            entry.from_tick = Some(from);
            entry.to_tick = Some(now.tick);
            let _ = self.audit.record(entry, now);
        }
        self.started = true;
        self.high = now.tick;
        now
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
    ///
    /// `labels` = what the consumer's tree has read (an agent session's;
    /// from the channel, never the request). They only ever make the policy
    /// ask MORE (#EXP-2791, the Assistant's decision of 2026-12-16): a
    /// session holding a label a grant was not made under does not ride
    /// that grant for any use (a login, a code, a fill, a signature, a
    /// passkey); the prompt says what it has read. No label proves nothing.
    pub fn decide(&mut self, consumer: &Consumer, spaces: &BTreeSet<SpaceId>, labels: &BTreeSet<Label>, request: Request, now: Now) -> Decision {
        let now = self.clock(now);
        if let Err(reason) = self.sweep(now) {
            return Decision::Deny { reason };
        }
        match self.judge(consumer, spaces, labels, &request, now) {
            Ok(Judged::Grant(grant, item)) => Decision::Allow { grant: Allowance { grant: grant.id, lifetime: grant.lifetime, consumer: consumer.clone(), request, item, ticket: None } },
            Ok(Judged::Ask(item)) => match self.open_use_ticket(consumer, labels, request, item, now) {
                Ok(ticket) => Decision::Ask { ticket },
                Err(reason) => Decision::Deny { reason },
            },
            Err((reason, item)) => {
                let entry = held(use_entry(consumer, &request, item.as_ref(), Outcome::Denied).reason(reason), consumer, labels);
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
        let t = self.take_ticket(ticket, digest, Want::Use, Answer::Use(choice), proof, now)?;
        let TicketKind::Use { consumer, request, item, labels } = t.kind else {
            unreachable!("take_ticket checked the kind")
        };
        let entry = |outcome| held(use_entry(&consumer, &request, Some(&item), outcome).ticket(ticket), &consumer, &labels);
        let allowed = match choice {
            Choice::Deny => {
                self.audit.record(entry(Outcome::Denied).reason(DenyReason::PersonDenied), now).map_err(|_| DenyReason::LogFailed)?;
                return Ok(Approval::Denied);
            }
            choice => choice_offered(choice, request.operation, consumer.session().is_some(), consumer.is_package()),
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
        // A standing grant does not count on the tick (it restarts at boot).
        let created_tick = if lifetime == Lifetime::Standing { 0 } else { now.tick };
        let grant = Grant { id, holder: Holder::of(&consumer), item: request.item.clone(), operations: BTreeSet::from([request.operation]), destination: request.destination.kind(), field, lifetime, created: now.wall, created_tick };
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
        // The grant is made under what the tree had read when it asked.
        if consumer.session().is_some() && !labels.is_empty() {
            self.made_under.insert(id, labels.iter().map(|l| l.source().to_owned()).collect());
        }
        let allowance = Allowance { grant: id, lifetime, consumer, request, item, ticket: Some(ticket) };
        Ok(Approval::Granted { grant, allowance })
    }

    /// The second check, at the moment of the handover: the consumer's
    /// session, its spaces (`spaces` = the consumer's spaces NOW, from the
    /// channel), the item, the setting and the grant are looked up again;
    /// then the log line is written and synced (`allowed`, or `spent` for a
    /// `once`, which is gone after this). Only then is there a [`Cleared`].
    /// `labels` = what the tree has read NOW: one read since the grant was
    /// made stops it ([`DenyReason::ReadSinceGranted`]).
    pub fn confirm_use(&mut self, allowance: Allowance, spaces: &BTreeSet<SpaceId>, labels: &BTreeSet<Label>, now: Now) -> Result<Cleared, DenyReason> {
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
            if !self.rides(&consumer, labels, &grant.id) {
                return Err(DenyReason::ReadSinceGranted);
            }
            Ok(())
        });
        let base = |outcome| {
            let e = held(use_entry(&consumer, &request, Some(&item), outcome).lifetime(lifetime).grant(grant_id), &consumer, labels);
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
        Ok(Cleared { consumer, item: request.item, action, destination: request.destination, not_after: now.tick.saturating_add(ticks(CLEARED_TTL)), epoch: self.epoch, grant: grant_id, lifetime, policy: self.id, kind: item.kind })
    }

    /// Hands a cleared use over: checked once more as `confirm_use` checks
    /// (made by this policy, no clock jump or screen lock since, within
    /// [`CLEARED_TTL`], the session not ended, the fill's space still the
    /// consumer's (`spaces` = its spaces NOW), the item there, of its kind
    /// and not `never`, the grant there and live), then the registry checks
    /// the adapter's channel and the sink's destination and the adapter
    /// delivers. All under the policy's `&mut self`.
    pub fn hand_over(&mut self, cleared: Cleared, spaces: &BTreeSet<SpaceId>, now: Now, registry: &Registry, sink: &mut dyn Sink) -> Result<(), HandoverError> {
        let redeemed = self.redeem(cleared, spaces, now).map_err(HandoverError::Denied)?;
        registry.use_item(redeemed, sink).map_err(HandoverError::Adapter)
    }

    /// [`Policy::hand_over`] for a signature.
    pub fn hand_over_sign(&mut self, cleared: Cleared, now: Now, registry: &Registry) -> Result<Signature, HandoverError> {
        let redeemed = self.redeem(cleared, &BTreeSet::new(), now).map_err(HandoverError::Denied)?;
        registry.sign(redeemed).map_err(HandoverError::Adapter)
    }

    /// The handover's last check (logged when refused).
    pub(crate) fn redeem(&mut self, cleared: Cleared, spaces: &BTreeSet<SpaceId>, now: Now) -> Result<Redeemed, DenyReason> {
        let now = self.clock(now);
        let Cleared { consumer, item, action, destination, not_after, epoch, grant, lifetime, policy, kind } = cleared;
        let check = || {
            if !ct_eq(&policy, &self.id) {
                return Err(DenyReason::OtherPolicy);
            }
            if epoch != self.epoch {
                return Err(self.epoch_reason);
            }
            if !owns_destination(spaces, &destination) {
                return Err(DenyReason::NotOwnSpace);
            }
            if now.tick > not_after {
                return Err(DenyReason::GrantExpired);
            }
            if consumer.session().is_some_and(|s| self.ended.contains(s)) {
                return Err(DenyReason::SessionEnded);
            }
            let current = self.catalog.item(&item).filter(|i| i.item == item && i.kind == kind).ok_or(DenyReason::ItemChanged)?;
            if self.effective_setting(&current)? == Setting::Never {
                return Err(DenyReason::SettingNever);
            }
            let found = match lifetime {
                // Spent by confirm_use; nothing to look up.
                Lifetime::Once => return Ok(()),
                Lifetime::Session => self.grants.iter().find(|g| g.id == grant).cloned(),
                Lifetime::Standing => self.standing.list().map_err(|_| DenyReason::StoreUnavailable)?.into_iter().find(|g| g.id == grant),
            };
            let g = found.ok_or(DenyReason::Revoked)?;
            if !g.live(now.tick) {
                return Err(DenyReason::GrantExpired);
            }
            Ok(())
        };
        if let Err(reason) = check() {
            let mut entry = Entry::new(Outcome::Denied).consumer(&consumer).destination(&destination).reason(reason).lifetime(lifetime).grant(grant);
            entry.item = Some(LogItem { backend: item.backend.clone(), id: item.id.clone(), name: String::new() });
            let _ = self.audit.record(entry, now);
            return Err(reason);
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
        let t = self.take_ticket(ticket, digest, Want::Change, Answer::Change(accept), proof, now)?;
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
                let grant = Grant { id, holder: holder.clone(), item: item.clone(), operations: operations.clone(), destination: *destination, field: field.clone(), lifetime: Lifetime::Standing, created: now.wall, created_tick: 0 };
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
        if let Some(g) = self.act_grants.iter().chain(&self.act_once).find(|g| g.id == grant).cloned() {
            let entry = |outcome| act_grant_entry(Some(by), &g, outcome);
            if !by.is_person() && !g.holder.matches(by) {
                let _ = self.audit.record(entry(Outcome::Denied).reason(DenyReason::NotPerson), now);
                return Err(DenyReason::NotPerson);
            }
            self.act_grants.retain(|x| x.id != grant);
            self.act_once.retain(|x| x.id != grant);
            return self.audit.record(entry(Outcome::Revoked), now).map_err(|_| DenyReason::LogFailed);
        }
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
        // Action grants are never standing: a lock ends them all, a
        // session's end its own.
        let ends_act = |g: &ActGrant| match &event {
            Event::SessionEnded(id) => g.holder == Holder::Session { id: id.clone() },
            Event::ScreenLocked => true,
        };
        let mut acts_ended = Vec::new();
        for list in [&mut self.act_grants, &mut self.act_once] {
            let (gone, kept): (Vec<ActGrant>, Vec<ActGrant>) = std::mem::take(list).into_iter().partition(|g| ends_act(g));
            *list = kept;
            acts_ended.extend(gone);
        }
        let (ends_grant, ends_ticket, reason): (Box<dyn Fn(&Grant) -> bool>, Box<dyn Fn(&Ticket) -> bool>, DenyReason) = match &event {
            Event::SessionEnded(id) => {
                self.ended.insert(id.clone());
                let held = Holder::Session { id: id.clone() };
                let id = id.clone();
                (Box::new(move |g: &Grant| g.holder == held), Box::new(move |t: &Ticket| t.consumer().session() == Some(&id)), DenyReason::SessionEnded)
            }
            Event::ScreenLocked => {
                // Cleared uses not yet handed over end too.
                self.epoch += 1;
                self.epoch_reason = DenyReason::ScreenLocked;
                (Box::new(|g: &Grant| g.lifetime != Lifetime::Standing), Box::new(|_: &Ticket| true), DenyReason::ScreenLocked)
            }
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
        for g in &acts_ended {
            if self.audit.record(act_grant_entry(None, g, Outcome::Expired).reason(reason), now).is_err() {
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
        // What a gone grant was made under goes with it.
        let (grants, once) = (&self.grants, &self.once);
        self.made_under.retain(|id, _| grants.iter().chain(once).any(|g| g.id == *id));
        let mut ended = Vec::new();
        for list in [&mut self.grants, &mut self.once] {
            let (gone, kept): (Vec<Grant>, Vec<Grant>) = std::mem::take(list).into_iter().partition(|g| !g.live(now.tick));
            *list = kept;
            ended.extend(gone);
        }
        let mut acts_ended = Vec::new();
        for list in [&mut self.act_grants, &mut self.act_once] {
            let (gone, kept): (Vec<ActGrant>, Vec<ActGrant>) = std::mem::take(list).into_iter().partition(|g| !g.live(now.tick));
            *list = kept;
            acts_ended.extend(gone);
        }
        let (closed, open): (Vec<Ticket>, Vec<Ticket>) = std::mem::take(&mut self.tickets).into_iter().partition(|t| !ticket_live(t, now.tick));
        self.tickets = open;
        let mut result = Ok(());
        for g in &ended {
            if self.audit.record(grant_entry(g.holder.as_consumer().as_ref(), g, Operation::GrantRevoke, Outcome::Expired).reason(DenyReason::Time), now).is_err() {
                result = Err(DenyReason::LogFailed);
            }
        }
        for g in &acts_ended {
            if self.audit.record(act_grant_entry(None, g, Outcome::Expired).reason(DenyReason::Time), now).is_err() {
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

    /// Whether `consumer`, holding `labels`, rides grant `id`: a session
    /// only when every label it holds was held when the grant was made.
    /// Packages and the person hold no labels.
    fn rides(&self, consumer: &Consumer, labels: &BTreeSet<Label>, id: &GrantId) -> bool {
        if consumer.session().is_none() || labels.is_empty() {
            return true;
        }
        let under = self.made_under.get(id);
        labels.iter().all(|l| under.is_some_and(|u| u.contains(l.source())))
    }

    fn judge(&self, consumer: &Consumer, spaces: &BTreeSet<SpaceId>, labels: &BTreeSet<Label>, request: &Request, now: Now) -> Result<Judged, (DenyReason, Option<ItemInfo>)> {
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
        let candidates: Vec<&Grant> = standing.iter().filter(|g| g.lifetime == Lifetime::Standing).chain(self.grants.iter().filter(|g| g.lifetime == Lifetime::Session)).filter(|g| g.live(now.tick) && g.covers(consumer, &request.item, op, &request.destination) && self.rides(consumer, labels, &g.id)).collect();
        match candidates.first() {
            Some(g) => Ok(Judged::Grant((*g).clone(), item)),
            None => Ok(Judged::Ask(item)),
        }
    }

    fn open_use_ticket(&mut self, consumer: &Consumer, labels: &BTreeSet<Label>, request: Request, item: ItemInfo, now: Now) -> Result<Prompt, DenyReason> {
        let deny = |this: &mut Self, reason: DenyReason, request: &Request, item: &ItemInfo| {
            let _ = this.audit.record(held(use_entry(consumer, request, Some(item), Outcome::Denied).reason(reason), consumer, labels), now);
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
            facts: Facts::of(consumer, labels),
        };
        let prompt = match self.new_prompt(subject, now) {
            Ok(p) => p,
            Err(reason) => return deny(self, reason, &request, &item),
        };
        // Logged before the prompt exists: no line, no prompt.
        self.audit.record(held(use_entry(consumer, &request, Some(&item), Outcome::Asked).ticket(prompt.ticket), consumer, labels), now).map_err(|_| DenyReason::LogFailed)?;
        self.tickets.push(Ticket { prompt: prompt.clone(), created: now.tick, expires: now.tick.saturating_add(ticks(TICKET_TTL)), kind: TicketKind::Use { consumer: consumer.clone(), request, item, labels: labels.clone() } });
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
        let folder: Vec<(String, bool)> = item.folder.iter().map(|f| shown_text(f)).collect();
        let m5 = folder.iter().any(|(_, m)| *m);
        ShownItem { backend, backend_name, id, name, folder: folder.into_iter().map(|(f, _)| f).collect(), marked: m1 || m2 || m3 || m4 || m5 }
    }

    /// Removes the ticket (single use) and checks it: known, unexpired, of
    /// the answer's kind, the digest the caller and the proof name equal to
    /// the ticket's, the ticket unchanged, the proof made by this policy's
    /// seat for this ticket and this answer.
    fn take_ticket(&mut self, id: TicketId, digest: Digest, want: Want, answer: Answer, proof: Proof, now: Now) -> Result<Ticket, DenyReason> {
        let Some(i) = self.tickets.iter().position(|t| t.prompt.ticket == id) else {
            let _ = self.audit.record(Entry::new(Outcome::Denied).ticket(id).reason(DenyReason::UnknownTicket), now);
            return Err(DenyReason::UnknownTicket);
        };
        let t = self.tickets.remove(i);
        let check = || {
            if !ticket_live(&t, now.tick) {
                return Err(DenyReason::TicketExpired);
            }
            let kind_ok = matches!((&t.kind, want, answer), (TicketKind::Use { .. }, Want::Use, Answer::Use(_)) | (TicketKind::Act { .. }, Want::Act, Answer::Use(_)) | (TicketKind::Change { .. }, Want::Change, Answer::Change(_)));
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
            TicketKind::Use { consumer, request, item, labels } => held(use_entry(consumer, request, Some(item), outcome), consumer, labels),
            TicketKind::Change { change } => change_entry(&Consumer::person(), change, None, outcome),
            TicketKind::Act { consumer, request, labels, per_call } => act_entry(consumer, request, labels, *per_call, outcome),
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

/// `entry` with the labels a session holds (none written for anyone else
/// or when it holds none).
fn held(mut entry: Entry, consumer: &Consumer, labels: &BTreeSet<Label>) -> Entry {
    if consumer.session().is_some() && !labels.is_empty() {
        entry.labels = Some(labels.iter().map(Label::as_line).collect());
    }
    entry
}

/// What an agent's tree has read, as a prompt shows it: the sources,
/// escaped, sorted, at most [`MAX_FACTS`], and a count of the rest. The
/// prompt says "Messages it has read in these apps can steer it".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    pub sources: Vec<String>,
    #[serde(default)]
    pub more: u32,
    /// A source had to be escaped or cut.
    #[serde(default)]
    pub marked: bool,
}

impl Facts {
    /// A session's labels (nobody else's).
    pub fn of(consumer: &Consumer, labels: &BTreeSet<Label>) -> Self {
        if consumer.session().is_none() {
            return Self::default();
        }
        let mut marked = false;
        let mut sources: Vec<String> = labels
            .iter()
            .map(|l| {
                let (t, m) = shown_text(l.source());
                marked |= m;
                t
            })
            .collect();
        sources.sort();
        sources.dedup();
        let more = sources.len().saturating_sub(MAX_FACTS) as u32;
        sources.truncate(MAX_FACTS);
        Self { sources, more, marked }
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty() && self.more == 0
    }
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

/// An action grant's line (revoked, expired): its scope, never a name.
fn act_grant_entry(by: Option<&Consumer>, g: &ActGrant, outcome: Outcome) -> Entry {
    let mut entry = Entry::new(outcome).lifetime(g.lifetime).grant(g.id);
    entry.consumer = by.cloned();
    entry.holder = Some(g.holder.clone());
    entry.act = Some(crate::audit::ActLine { provider: g.scope.provider.clone(), op: g.scope.op.clone(), destination: crate::audit::TargetLine { kind: g.scope.kind, id: g.scope.target.clone() }, class: None, per_call: None });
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
