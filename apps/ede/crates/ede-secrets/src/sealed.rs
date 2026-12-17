//! What the sealed prompt (`exponential-sealed secret`, #EDE-316) reads,
//! checks, shows and answers: the one definition the broker writes and the
//! prompt reads (review S4).
//!
//! **Frames.** On the socket the compositor hands the asker and the prompt
//! (`open_secret_prompt` / `take_secret_request`): a little-endian `u32`
//! length, then that many bytes, at most [`MAX_FRAME`]. One request per
//! prompt; anything more the asker writes ends the prompt unanswered.
//!
//! - Approve, asker → prompt: `{"prompt": <Prompt>, "position": {index, of}?}`
//!   ([`approve_frame`]), the [`Prompt`] exactly as the policy serialises it.
//!   The prompt parses it into a [`ShownPrompt`] (the same shape, minus
//!   the policy's no-`Deserialize` [`crate::policy::Consumer`]), REFUSES it
//!   when any text it would show fails the display rule
//!   ([`shown_valid`]) or the digest is not [`crate::policy::Prompt::compute_digest`]'s
//!   function over what it parsed, renders only from it, and answers
//!   [`PromptAnswer`] `{ticket, digest, choice, window?}` with the digest it
//!   computed over what it showed. `position` ("1 of 3") is outside the
//!   digest. Before anything shows the prompt also checks the request is
//!   one the policy makes ([`ShownPrompt::well_formed`], review W4).
//! - An action (#EXP-2791) rides the approve frame as a third subject,
//!   `act` ([`ShownSubject::Act`], [`crate::policy::ShownAct`]): its words
//!   are composed by [`act_view`] from fixed text, every name the
//!   package or the agent gave on a labelled line of its own; its digest
//!   covers the provider, op, destination, class, whether it is confirmed
//!   per call, the fact line's sources and the call's arguments with their
//!   SHA-256, so an answer cannot be replayed for another destination or
//!   other arguments.
//! - Password, asker → prompt: [`PasswordFrame`] `{ticket, file, copies}`;
//!   prompt → asker: one frame holding the password's bytes, nothing on
//!   cancel.

use std::{fmt, io};

use serde::{Deserialize, Serialize};

use crate::policy::{
    act_choice_offered, arguments_ok, Facts, hex64, op_id, per_call, target_ok, ActClass, ArgValue, DataKind, ShownAct, TargetKind, CONFIRM_IRREVERSIBLE_PER_CALL, MAX_FACTS,
    choice_offered, display_safe, escaped_text, prompt_digest, shown_text, Change, Choice, Destination, Digest, Nonce, Operation, Prompt, Readable, Scope, ShownItem, TicketId, UnixTime, MAX_TEXT, NO_NAME,
};
use crate::grants::Holder;
use crate::policy::Answer;

/// The largest frame either side reads.
pub const MAX_FRAME: usize = 64 * 1024;

pub use crate::policy::MAX_SHOWN;

/// The most prompts "i of n" counts.
pub const MAX_WAITING: u32 = 64;

/// One frame: its length, then its bytes. The buffer is zeroed after the
/// write (a password rides in one).
pub fn write_frame(out: &mut impl io::Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
    }
    let mut buf = zeroize::Zeroizing::new(Vec::with_capacity(4 + bytes.len()));
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    out.write_all(&buf)?;
    out.flush()
}

/// One frame, `None` on a clean end before it.
pub fn read_frame(input: &mut impl io::Read) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut bytes = vec![0u8; len];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

/// "1 of 3": this prompt's place among those waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub index: u32,
    pub of: u32,
}

/// The broker's approve frame for `prompt`.
pub fn approve_frame(prompt: &Prompt, position: Option<Position>) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"prompt": prompt, "position": position})).expect("a prompt serialises")
}

/// Who asks, as the policy's [`crate::policy::ConsumerKind`] serialises.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShownConsumer {
    Session { id: String },
    Package { id: String, hash: String },
    Person,
}

/// [`crate::policy::PromptSubject`], field for field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShownSubject {
    Use {
        consumer: ShownConsumer,
        item: ShownItem,
        operation: Operation,
        destination: Destination,
        readable: Readable,
        payload_sha256: Option<String>,
        /// What the agent's tree has read (absent: nothing, as before).
        #[serde(default, skip_serializing_if = "Facts::is_empty")]
        facts: Facts,
    },
    Change { change: Change, item: Option<ShownItem>, readable: Option<Readable> },
    Act { consumer: ShownConsumer, act: ShownAct },
}

/// [`Prompt`] as the sealed prompt reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownPrompt {
    pub ticket: TicketId,
    pub subject: ShownSubject,
    pub nonce: Nonce,
    pub expires: UnixTime,
    pub digest: Digest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveFrame {
    prompt: ShownPrompt,
    #[serde(default)]
    position: Option<Position>,
}

/// Why the prompt shows nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not the frame's shape.
    Unreadable,
    /// A text fails the display rule or its cap (named: which).
    Text(&'static str),
    /// The digest is not that of what it would show.
    Digest,
    /// "i of n" out of range.
    Position,
    /// A password frame's count, or a fill into a space the compositor
    /// does not have.
    Inconsistent,
    /// A prompt the policy never makes (named: why), digest or not
    /// ([`ShownPrompt::well_formed`]).
    NotThePolicys(&'static str),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => f.write_str("unreadable"),
            Self::Text(what) => write!(f, "{what} fails the display rule"),
            Self::Digest => f.write_str("its digest is not that of what it shows"),
            Self::Position => f.write_str("its position is out of range"),
            Self::Inconsistent => f.write_str("inconsistent"),
            Self::NotThePolicys(why) => write!(f, "the policy never asks this: {why}"),
        }
    }
}

/// Whether `text` is one [`crate::policy::shown_text`] makes, and whether
/// it is marked: display-safe as is (`Some(false)`); [`NO_NAME`], or a
/// name escaped by [`escaped_text`], whole or cut with `…`, at most
/// [`MAX_SHOWN`] characters (`Some(true)`). `None` = refuse. Every text the
/// policy makes passes (the property test in `tests/sealed_prompt.rs`).
pub fn shown_valid(text: &str) -> Option<bool> {
    if text == NO_NAME {
        return Some(true);
    }
    if display_safe(text) {
        return Some(false);
    }
    if text.chars().count() > MAX_SHOWN {
        return None;
    }
    // Escaped as a whole never ends on a literal `…` (it is escaped
    // there): one that does was cut.
    let body = text.strip_suffix('…').unwrap_or(text);
    let raw = unescape(body)?;
    (!raw.is_empty() && raw.chars().count() <= MAX_TEXT && escaped_text(&raw) == body).then_some(true)
}

/// A text [`shown_valid`] takes that the policy cut (its `…` is the cut
/// mark, not part of the name).
pub fn was_cut(text: &str) -> bool {
    text != NO_NAME && !display_safe(text) && text.ends_with('…') && shown_valid(text) == Some(true)
}

/// A text [`shown_valid`] takes that holds escapes (`\u{…}`, `\\`): a
/// display-safe text has no backslash.
pub fn escaped(text: &str) -> bool {
    text.contains('\\')
}

/// The policy's placeholder for an empty name.
pub fn unnamed(text: &str) -> bool {
    text == NO_NAME
}

/// The name `shown_text` escaped: `\\` and `\u{hex}` back to characters.
pub(crate) fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let mut hex = String::new();
                loop {
                    match chars.next()? {
                        '}' => break,
                        c => hex.push(c),
                    }
                }
                if hex.is_empty() || hex.len() > 6 || hex.starts_with('0') && hex.len() > 1 || hex.chars().any(|c| c.is_ascii_uppercase()) {
                    return None;
                }
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

fn safe(text: &str, what: &'static str) -> Result<(), Refusal> {
    if display_safe(text) {
        Ok(())
    } else {
        Err(Refusal::Text(what))
    }
}

fn item_ok(item: &ShownItem) -> Result<(), Refusal> {
    let mut marked = false;
    for (text, what) in [(&item.backend, "the backend"), (&item.backend_name, "the backend's name"), (&item.id, "the item's id"), (&item.name, "the item's name")] {
        marked |= shown_valid(text).ok_or(Refusal::Text(what))?;
    }
    for folder in &item.folder {
        marked |= shown_valid(folder).ok_or(Refusal::Text("the item's folder"))?;
    }
    if marked != item.marked {
        return Err(Refusal::Text("the item's mark"));
    }
    Ok(())
}

/// The shown item is the one `backend`/`id` names (as the policy shows ids).
fn same_item(item: &Option<ShownItem>, backend: &str, id: &str) -> Result<(), Refusal> {
    match item {
        Some(i) if i.backend == shown_text(backend).0 && i.id == shown_text(id).0 => Ok(()),
        Some(_) => Err(Refusal::NotThePolicys("the shown item is not the change's")),
        None => Err(Refusal::NotThePolicys("a change of one item shows no item")),
    }
}

/// What a secret use's tree has read: names as the policy shows them, the
/// mark true exactly when one was escaped or cut.
fn facts_ok(facts: &Facts) -> Result<(), Refusal> {
    let mut marked = false;
    for source in &facts.sources {
        marked |= shown_valid(source).ok_or(Refusal::Text("an app it has read"))?;
    }
    if marked != facts.marked {
        return Err(Refusal::Text("the mark of what it has read"));
    }
    Ok(())
}

/// An action's texts: ids as the policy takes them, names as it shows
/// them, the mark true exactly when a name was escaped or cut, the
/// arguments within the renderer's form and limits.
fn act_ok(consumer: &ShownConsumer, act: &ShownAct) -> Result<(), Refusal> {
    match consumer {
        ShownConsumer::Session { id } => safe(id, "the session")?,
        ShownConsumer::Package { id, hash } => {
            safe(id, "the package")?;
            safe(hash, "the package's hash")?;
        }
        ShownConsumer::Person => {}
    }
    safe(&act.provider.id, "the app's package")?;
    if !hex64(&act.provider.hash) {
        return Err(Refusal::Text("the app's hash"));
    }
    if !op_id(&act.op.id) {
        return Err(Refusal::Text("the action's id"));
    }
    if !target_ok(&act.destination) {
        return Err(Refusal::Text("the destination"));
    }
    let mut marked = false;
    let mut names: Vec<(&str, &'static str)> = vec![(&act.provider.name, "the app's name"), (&act.op.name, "the action's name")];
    if let Some(asker) = &act.asker {
        names.push((asker, "the session's title"));
    }
    if act.destination.kind != TargetKind::None {
        names.push((&act.destination.label, "the destination's name"));
    }
    for fact in &act.facts {
        names.push((fact, "an app it has read"));
    }
    for (text, what) in names {
        marked |= shown_valid(text).ok_or(Refusal::Text(what))?;
    }
    if marked != act.marked {
        return Err(Refusal::Text("the action's mark"));
    }
    arguments_ok(&act.arguments, act.per_call).map_err(|_| Refusal::Text("the call's content"))
}

fn policys(ok: bool, why: &'static str) -> Result<(), Refusal> {
    if ok {
        Ok(())
    } else {
        Err(Refusal::NotThePolicys(why))
    }
}

impl ShownPrompt {
    /// The approve frame, checked: every text it shows passes the display
    /// rule, its digest is that of what it shows. Nothing is cut or
    /// stripped: a request that fails is refused whole.
    pub fn from_frame(bytes: &[u8]) -> Result<(Self, Option<Position>), Refusal> {
        let frame: ApproveFrame = serde_json::from_slice(bytes).map_err(|_| Refusal::Unreadable)?;
        let prompt = frame.prompt;
        if let Some(p) = frame.position {
            if p.index == 0 || p.index > p.of || p.of > MAX_WAITING {
                return Err(Refusal::Position);
            }
        }
        match &prompt.subject {
            ShownSubject::Use { consumer, item, destination, facts, .. } => {
                facts_ok(facts)?;
                match consumer {
                    ShownConsumer::Session { id } => safe(id, "the session")?,
                    ShownConsumer::Package { id, hash } => {
                        safe(id, "the package")?;
                        safe(hash, "the package's hash")?;
                    }
                    ShownConsumer::Person => {}
                }
                item_ok(item)?;
                if let Destination::Fill { field, .. } = destination {
                    safe(field, "the field")?;
                }
            }
            ShownSubject::Act { consumer, act } => act_ok(consumer, act)?,
            ShownSubject::Change { change, item, .. } => {
                if let Some(item) = item {
                    item_ok(item)?;
                }
                match change {
                    Change::SetSetting { scope, .. } => match scope {
                        Scope::Item { backend, id } => {
                            safe(&backend.0, "the backend")?;
                            safe(&id.0, "the item's id")?;
                        }
                        Scope::Folder { backend, path } => {
                            safe(&backend.0, "the backend")?;
                            for folder in path {
                                safe(folder, "a folder")?;
                            }
                        }
                    },
                    Change::CreateStanding { holder, item: target, field, .. } => {
                        match holder {
                            Holder::Session { id } => safe(&id.0, "the session")?,
                            Holder::Package { id, hash } => {
                                safe(id, "the package")?;
                                safe(hash, "the package's hash")?;
                            }
                            Holder::Person | Holder::AnySession => {}
                        }
                        safe(&target.backend.0, "the backend")?;
                        safe(&target.id.0, "the item's id")?;
                        if let Some(field) = field {
                            safe(field, "the field")?;
                        }
                    }
                }
            }
        }
        prompt.well_formed()?;
        if prompt.compute_digest() != prompt.digest {
            return Err(Refusal::Digest);
        }
        Ok((prompt, frame.position))
    }

    /// Review W4: the prompt is one the policy makes, by the rules
    /// `Policy::decide` and `Policy::request_change` enforce (the
    /// `sealed_prompt` tests check every prompt the policy makes over the
    /// fixture passes, so the two cannot drift): a use's readable is its
    /// operation's, its destination one the operation has, the clipboard,
    /// a view and a reveal the person's, a package's login and code a
    /// fill, a payload hash exactly for a signature and a passkey; a
    /// change's shown item is the one it names, a standing rule's holder
    /// every agent session or a package, its uses no reveal and no
    /// managing, each going where it may, never to the person's
    /// destinations, its field there exactly for a fill, its readable the
    /// most of its uses.
    pub fn well_formed(&self) -> Result<(), Refusal> {
        match &self.subject {
            ShownSubject::Use { consumer, operation, destination, readable, payload_sha256, facts, .. } => {
                policys(facts.is_empty() || matches!(consumer, ShownConsumer::Session { .. }), "what it has read, for an app or the person")?;
                policys(facts.sources.len() <= MAX_FACTS && facts.sources.windows(2).all(|w| w[0] < w[1]), "the apps it has read not sorted, repeated or too many")?;
                policys(facts.more == 0 || facts.sources.len() == MAX_FACTS, "more apps it has read than it names, with room to name them")?;
                let person = matches!(consumer, ShownConsumer::Person);
                let package = matches!(consumer, ShownConsumer::Package { .. });
                let kind = destination.kind();
                policys(!operation.is_managing(), "a use of a managing operation")?;
                policys(*readable == operation.readable(), "what it says can be read is not the operation's")?;
                policys(operation.destinations().contains(&kind), "a destination the operation does not have")?;
                policys(person || !kind.person_only(), "the clipboard or a view for an agent or an app")?;
                policys(person || *operation != Operation::Reveal, "a reveal for an agent or an app")?;
                policys(!(package && operation.fill_only_for_packages()) || kind == crate::policy::DestinationKind::Fill, "an app's login or code not typed into its window")?;
                let wants_payload = matches!(operation, Operation::Sign | Operation::UsePasskey);
                policys(payload_sha256.is_some() == wants_payload, "a payload hash where none belongs, or none where one does")?;
                if let Some(hash) = payload_sha256 {
                    policys(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "a payload hash that is not 64 lowercase hex digits")?;
                }
            }
            ShownSubject::Act { consumer, act } => {
                policys(!matches!(consumer, ShownConsumer::Package { .. }), "an action for an app")?;
                policys(act.asker.is_some() == matches!(consumer, ShownConsumer::Session { .. }), "a session's title for the person, or none for a session")?;
                policys(act.per_call || !per_call(act.class, act.destination.kind, CONFIRM_IRREVERSIBLE_PER_CALL), "a call confirmed per call shown as one a grant covers")?;
                policys(act.facts.len() <= MAX_FACTS && act.facts.windows(2).all(|w| w[0] < w[1]), "the apps it has read not sorted, repeated or too many")?;
                policys(act.more_facts == 0 || act.facts.len() == MAX_FACTS, "more apps it has read than it names, with room to name them")?;
            }
            ShownSubject::Change { change, item, readable } => match change {
                Change::SetSetting { scope: Scope::Item { backend, id }, .. } => {
                    same_item(item, &backend.0, &id.0)?;
                    policys(readable.is_none(), "a setting with a readable")?;
                }
                Change::SetSetting { scope: Scope::Folder { .. }, .. } => {
                    policys(item.is_none(), "a folder's setting showing an item")?;
                    policys(readable.is_none(), "a setting with a readable")?;
                }
                Change::CreateStanding { holder, item: target, operations, destination, field } => {
                    same_item(item, &target.backend.0, &target.id.0)?;
                    let package = matches!(holder, Holder::Package { .. });
                    policys(package || matches!(holder, Holder::AnySession), "a standing rule for the person or one session")?;
                    policys(!operations.is_empty(), "a standing rule of no use")?;
                    for op in operations {
                        policys(!op.is_managing() && *op != Operation::Reveal, "a standing rule to reveal or to manage")?;
                        policys(op.destinations().contains(destination), "a standing rule to a destination its use does not have")?;
                        policys(!(package && op.fill_only_for_packages()) || *destination == crate::policy::DestinationKind::Fill, "an app's standing login or code not typed into its window")?;
                    }
                    policys(!destination.person_only(), "a standing rule to the clipboard or a view")?;
                    policys(field.is_some() == (*destination == crate::policy::DestinationKind::Fill), "a fill rule without its field, or a field without a fill")?;
                    policys(*readable == operations.iter().map(|o| o.readable()).max(), "what it says can be read is not the most of its uses")?;
                }
            },
        }
        Ok(())
    }

    /// The digest of what this prompt shows: the policy's function.
    pub fn compute_digest(&self) -> Digest {
        prompt_digest(&self.ticket, &self.subject, &self.nonce, self.expires)
    }

    /// The answers the person may give, Deny / Refuse first: a use's by
    /// [`choice_offered`], a change's Refuse and Accept.
    pub fn offered(&self) -> Vec<AnswerChoice> {
        match &self.subject {
            ShownSubject::Use { consumer, operation, .. } => {
                let session = matches!(consumer, ShownConsumer::Session { .. });
                let package = matches!(consumer, ShownConsumer::Package { .. });
                [Choice::Deny, Choice::Once, Choice::Session, Choice::Standing].into_iter().filter(|&c| choice_offered(c, *operation, session, package)).map(AnswerChoice::from).collect()
            }
            ShownSubject::Act { consumer, act } => {
                let session = matches!(consumer, ShownConsumer::Session { .. });
                [Choice::Deny, Choice::Once, Choice::Session, Choice::Standing].into_iter().filter(|&c| act_choice_offered(c, session, act.per_call, act.destination.kind)).map(AnswerChoice::from).collect()
            }
            ShownSubject::Change { .. } => vec![AnswerChoice::Refuse, AnswerChoice::Accept],
        }
    }
}

/// The fixed words of an action prompt (the fixture's `prompt.words`).
pub mod act_words {
    pub const WHO_SESSION: &str = "Agent session";
    pub const WHO_PERSON: &str = "You";
    pub const ASK_SESSION: &str = "wants to do this in an app";
    pub const ASK_PERSON: &str = "are about to do this in an app";
    pub const SESSION_TITLE: &str = "Session title (set by the agent)";
    pub const APP: &str = "App (name given by the app)";
    pub const PACKAGE: &str = "Package";
    pub const HASH: &str = "Content hash";
    pub const ACTION: &str = "Action (name given by the app)";
    pub const ACTION_ID: &str = "Action id";
    pub const WHERE: &str = "Where";
    pub const NOWHERE: &str = "Names no destination";
    pub const NAME_SUFFIX: &str = " (name given by the app)";
    pub const ID_SUFFIX: &str = " id";
    pub const READ_FROM: &str = "Has read content from";
    pub const MORE_READ: &str = "And more apps";
    pub const CONTENT: &str = "Content (as it will be sent): ";
    pub const SECRET: &str = " (a secret from Keys, never shown)";
    pub const LIST: &str = ", a list";
    /// The mark on each item of a list: "Item 1 of 3".
    pub const ITEM: &str = "Item {i} of {n}";
    pub const FIELD: &str = ", field";
    pub const FIELD_VALUE: &str = ", its value";
    pub const ATTACHMENT: &str = "An attachment you cannot see here";
    pub const FACT: &str = "Messages it has read in these apps can steer it";
    pub const SENDS_TO_PEOPLE: &str = "This sends a message to other people";
    pub const PAYS: &str = "This pays money";
    pub const DELETES: &str = "This deletes something";
    pub const OTHER: &str = "The app says this neither sends to people, pays nor deletes";
    pub const UNDECLARED: &str = "The app did not say what this does";
    pub const PER_CALL: &str = "Allow once allows this call with this content only; the next call asks again";
    pub const FOR_SESSION: &str = "Allow for this session covers this action, to this destination only, for this session and the sessions it starts, until it ends, at most 8 hours";
    pub const NO_DESTINATION: &str = "This action names no destination: each call is asked";
    pub const SCOPE_LABEL: &str = "Allows";
    /// Shown by the sealed prompt while Allow once is not armed because the
    /// body has not been shown to its end (a per-call prompt).
    pub const UNARMED: &str = "Scroll to read all of it";
    /// Instead of [`UNARMED`] when the body has no room for one line.
    pub const TOO_SMALL: &str = "This screen is too small to show the whole request. You can only deny it here.";
    pub const SHOWN_AS_CODES: &str = "Shown as codes";
    pub const SHORTENED: &str = "Shortened";
    pub const NO_NAME: &str = "No name";
}

/// One labelled line of an action prompt: `label` ours, `value` shown as
/// is (in a paragraph of its own), `mark` ours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewLine {
    pub label: String,
    pub value: String,
    pub mark: String,
}

/// What an action prompt says, composed from [`act_words`] and the
/// prompt's fields: the renderer draws it and composes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActView {
    pub who: String,
    pub who_detail: String,
    pub ask: String,
    pub lines: Vec<ViewLine>,
    /// What the class says the call does (empty for `other`).
    pub class_line: String,
    /// The fact line, when the tree has read an app's content.
    pub fact: String,
    /// What the offered answers cover.
    pub scope: String,
}

fn kind_word(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Room => "Room",
        TargetKind::Person => "Person",
        TargetKind::Repository => "Repository",
        TargetKind::Account => "Account",
        TargetKind::Url => "Address",
        TargetKind::None => "",
    }
}

/// The class line, from the one list of classes.
pub fn class_line(class: Option<ActClass>) -> &'static str {
    match class {
        Some(ActClass::SendsToPeople) => act_words::SENDS_TO_PEOPLE,
        Some(ActClass::Pays) => act_words::PAYS,
        Some(ActClass::Deletes) => act_words::DELETES,
        Some(ActClass::Other) => act_words::OTHER,
        None => act_words::UNDECLARED,
    }
}

/// What a name's line says of it: escaped, cut, unnamed.
fn name_mark(text: &str) -> String {
    let mut parts = Vec::new();
    if escaped(text) {
        parts.push(act_words::SHOWN_AS_CODES);
    }
    if was_cut(text) {
        parts.push(act_words::SHORTENED);
    }
    if unnamed(text) {
        parts.push(act_words::NO_NAME);
    }
    parts.join(", ")
}

/// The words of an action prompt (`None` for any other prompt).
pub fn act_view(prompt: &ShownPrompt) -> Option<ActView> {
    use act_words as w;
    let ShownSubject::Act { consumer, act } = &prompt.subject else { return None };
    let mut lines = Vec::new();
    let mut line = |label: &str, value: &str, mark: String| lines.push(ViewLine { label: label.into(), value: value.into(), mark });
    let (who, who_detail, ask) = match consumer {
        ShownConsumer::Session { id } => (w::WHO_SESSION, id.clone(), w::ASK_SESSION),
        _ => (w::WHO_PERSON, String::new(), w::ASK_PERSON),
    };
    if let Some(asker) = &act.asker {
        line(w::SESSION_TITLE, asker, name_mark(asker));
    }
    // Content first (#359 review): what the person allows is never
    // below the names and ids that identify the app.
    match act.destination.kind {
        TargetKind::None => line(w::WHERE, w::NOWHERE, String::new()),
        kind => {
            let word = kind_word(kind);
            line(w::WHERE, word, String::new());
            line(&format!("{word}{}", w::NAME_SUFFIX), &act.destination.label, name_mark(&act.destination.label));
            line(&format!("{word}{}", w::ID_SUFFIX), &act.destination.id, String::new());
        }
    }
    for arg in &act.arguments.values {
        let label = format!("{}{}", w::CONTENT, arg.name);
        match &arg.value {
            ArgValue::Text { lines: text, cut } => {
                for (i, t) in text.iter().enumerate() {
                    let mut mark = if escaped(t) { w::SHOWN_AS_CODES.to_string() } else { String::new() };
                    if *cut && i + 1 == text.len() {
                        mark = if mark.is_empty() { w::SHORTENED.into() } else { format!("{mark}, {}", w::SHORTENED) };
                    }
                    line(if i == 0 { &label } else { "" }, t, mark);
                }
            }
            ArgValue::Data { of, size } => {
                let unit = match of {
                    DataKind::Bytes => "bytes",
                    DataKind::List => "items",
                    DataKind::Object => "fields",
                };
                let mark = if *of == DataKind::Bytes { w::ATTACHMENT.to_string() } else { String::new() };
                line(&label, &format!("{size} {unit}"), mark);
            }
            ArgValue::List { items } => {
                if items.is_empty() {
                    line(&format!("{label}{}", w::LIST), "", String::new());
                }
                // Each item marked: a list never looks like lines of a text.
                let list = format!("{label}{}", w::LIST);
                for (i, t) in items.iter().enumerate() {
                    let item = w::ITEM.replace("{i}", &(i + 1).to_string()).replace("{n}", &items.len().to_string());
                    let mark = if escaped(t) { format!("{item}, {}", w::SHOWN_AS_CODES) } else { item };
                    line(if i == 0 { &list } else { "" }, t, mark);
                }
            }
            ArgValue::Fields { fields } => {
                if fields.is_empty() {
                    line(&label, "", String::new());
                }
                for f in fields {
                    line(&format!("{label}{}", w::FIELD), &f.key, if escaped(&f.key) { w::SHOWN_AS_CODES.into() } else { String::new() });
                    line(&format!("{label}{}", w::FIELD_VALUE), &f.value, if escaped(&f.value) { w::SHOWN_AS_CODES.into() } else { String::new() });
                }
            }
            ArgValue::Secret { slot } => line(&format!("{label}{}", w::SECRET), slot, name_mark(slot)),
        }
    }
    line(w::APP, &act.provider.name, name_mark(&act.provider.name));
    line(w::ACTION, &act.op.name, name_mark(&act.op.name));
    for fact in &act.facts {
        line(w::READ_FROM, fact, name_mark(fact));
    }
    if act.more_facts > 0 {
        line(w::MORE_READ, &act.more_facts.to_string(), String::new());
    }
    line(w::PACKAGE, &act.provider.id, String::new());
    line(w::HASH, &act.provider.hash, String::new());
    line(w::ACTION_ID, &act.op.id, String::new());
    let session = matches!(consumer, ShownConsumer::Session { .. });
    let scope = if act.destination.kind == TargetKind::None {
        w::NO_DESTINATION
    } else if act.per_call || !session {
        w::PER_CALL
    } else {
        w::FOR_SESSION
    };
    let fact = if act.facts.is_empty() { "" } else { w::FACT };
    Some(ActView { who: who.into(), who_detail, ask: ask.into(), lines, class_line: class_line(act.class).into(), fact: fact.into(), scope: scope.into() })
}

/// The person's answer as the prompt writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerChoice {
    Deny,
    Once,
    Session,
    Standing,
    /// A change prompt's.
    Refuse,
    Accept,
}

impl From<Choice> for AnswerChoice {
    fn from(c: Choice) -> Self {
        match c {
            Choice::Deny => Self::Deny,
            Choice::Once => Self::Once,
            Choice::Session => Self::Session,
            Choice::Standing => Self::Standing,
        }
    }
}

impl AnswerChoice {
    /// The policy's answer.
    pub fn answer(self) -> Answer {
        match self {
            Self::Deny => Answer::Use(Choice::Deny),
            Self::Once => Answer::Use(Choice::Once),
            Self::Session => Answer::Use(Choice::Session),
            Self::Standing => Answer::Use(Choice::Standing),
            Self::Refuse => Answer::Change(false),
            Self::Accept => Answer::Change(true),
        }
    }

    /// Takes nothing: Deny and Refuse need no proof that the person
    /// pressed them.
    pub fn declines(self) -> bool {
        matches!(self, Self::Deny | Self::Refuse)
    }
}

/// prompt → asker: `{ticket, digest, choice, window?}`, the digest computed
/// by the prompt over what it showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptAnswer {
    pub ticket: TicketId,
    pub digest: Digest,
    pub choice: AnswerChoice,
    /// A fill's only (review W2): the compositor's id of the window the
    /// prompt showed as the one holding the space's keyboard, as the
    /// compositor told it (`secret_fill_target`), never from the asker.
    /// Outside the digest. The fill types only while that window still
    /// holds the space's keyboard and refuses otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
}

/// asker → Password prompt: a KeePass file's password, to merge its
/// conflict copies (the sync keeper, shown as Keys).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordFrame {
    pub ticket: TicketId,
    /// The file's name, as [`shown_text`] makes it.
    pub file: String,
    /// The conflict copies the merge takes in.
    pub copies: u32,
}

impl PasswordFrame {
    /// The frame, checked like an approve frame's texts; `Some(escaped)`.
    pub fn from_frame(bytes: &[u8]) -> Result<(Self, bool), Refusal> {
        let frame: Self = serde_json::from_slice(bytes).map_err(|_| Refusal::Unreadable)?;
        let marked = shown_valid(&frame.file).ok_or(Refusal::Text("the file's name"))?;
        if frame.copies == 0 || frame.copies > MAX_WAITING {
            return Err(Refusal::Inconsistent);
        }
        Ok((frame, marked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_the_policy_escaped_is_shown_and_nothing_else_is() {
        for raw in ["Hetzner", "a\u{2028}b", "x\\y", "\u{202e}nigol", &"\u{200b}".repeat(200), &format!("{}\u{ad}", "a".repeat(140))] {
            let (shown, marked) = shown_text(raw);
            let valid = shown_valid(&shown);
            if shown.chars().count() <= MAX_SHOWN {
                assert_eq!(valid, Some(marked), "{shown}");
            } else {
                assert_eq!(valid, None);
            }
        }
        for forged in ["a\u{2028}b", "x\\y", "\\u{41}", "\\u{0202e}", "\\u{202E}", "\u{ad}", ""] {
            assert_eq!(shown_valid(forged), None, "{forged:?}");
        }
    }

    /// Review W5: the prompt marks a name the policy cut, and one it
    /// escaped, and nothing else.
    #[test]
    fn a_cut_name_and_an_escaped_one_are_told_apart() {
        let (long, _) = shown_text(&"a".repeat(MAX_TEXT + 5));
        assert!(was_cut(&long) && !escaped(&long));
        let (codes, _) = shown_text("Bank\u{2028}");
        assert!(escaped(&codes) && !was_cut(&codes));
        assert!(!was_cut("ab…") && !escaped("ab…"));
        let (both, _) = shown_text(&format!("\u{2028}{}", "a".repeat(MAX_TEXT)));
        assert!(was_cut(&both) && escaped(&both));
    }

    #[test]
    fn frames_round_trip_and_a_large_one_is_refused() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"fake-1").unwrap();
        assert_eq!(read_frame(&mut buf.as_slice()).unwrap().as_deref(), Some(&b"fake-1"[..]));
        assert!(read_frame(&mut &[][..]).unwrap().is_none());
        assert!(write_frame(&mut Vec::new(), &vec![0; MAX_FRAME + 1]).is_err());
        let mut big = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        big.extend([0; 8]);
        assert!(read_frame(&mut big.as_slice()).is_err());
    }
}
