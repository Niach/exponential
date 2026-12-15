//! #EDE-316: the secret manager's sealed prompts, the wire between the
//! process allowed to ask (the `exponential-secrets` service, a helper the
//! compositor starts) and `exponential-sealed secret`, which the compositor
//! starts for it ([`crate::Request::OpenSecretPrompt`]).
//!
//! Nothing of it travels through argv, the environment, stdout or a file.
//! The compositor makes one socket pair per prompt: the asker's end comes
//! with the `open_secret_prompt` reply, the prompt's end with the
//! `take_secret_request` reply on the prompt's own channel. Over it go
//! frames (a little-endian `u32` length, then the bytes, at most
//! [`MAX_FRAME`]):
//!
//! - **Approve** ([`PromptKind::Approve`]): the asker writes one
//!   [`Approve`] (JSON); the prompt shows it and writes an [`Answer`]
//!   (JSON), then ends (one prompt per request; anything more the asker
//!   writes ends it unanswered). The answer's `digest` is the prompt's own
//!   [`digest`] of what it SHOWED: an asker refuses an answer whose digest
//!   is not the one of the request it meant. A request whose `digest` does
//!   not match its content is shown to nobody.
//! - **Password** ([`PromptKind::Password`]): the asker writes a
//!   [`Password`] (JSON); Merge answers with one frame holding the
//!   password's bytes, Cancel closes the socket with no frame.
//!
//! Either side closing its end ends the prompt: the asker that stops
//! waiting (five minutes, the screen locked) closes it.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// The largest frame either side takes.
pub const MAX_FRAME: usize = 64 << 10;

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
    /// An agent's or a wrapper's use of a secret.
    Approve,
    /// The sync keeper's merge: a KeePass file's password.
    Password,
}

/// Who asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consumer {
    pub kind: ConsumerKind,
    /// The session's name, the wrapper package's name, the person's.
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsumerKind {
    /// An agent's session tree.
    Session,
    /// An app wrapper or app, by package id and hash.
    Package,
    /// The person (Reveal in the Keys window).
    Person,
}

/// One item of a backend.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    /// Where it lives: the KeePass file's name, "Keyring", "GnuPG".
    pub backend: String,
}

/// A wrapper's slot (its login) and the item that fills it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Covered {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    pub item: Item,
}

/// Where the value goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Destination {
    /// To the agent (a signature, a code, the value).
    Agent,
    /// Typed into a window of agent space `space` (`fill`).
    Space { space: u32 },
    /// The clipboard.
    Clipboard,
}

/// "1 of 3" when several wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub index: u32,
    pub of: u32,
}

/// An approval request. Either `item` (a use: Allow once, Allow for this
/// session) or `standing` (a standing grant: Allow always), never both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approve {
    pub ticket: String,
    /// [`digest`] of the rest, as the asker computed it.
    pub digest: String,
    pub consumer: Consumer,
    /// The operation in one sentence.
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
    pub destination: Destination,
    /// The consumer will be able to read the value (`fill`, `run`).
    #[serde(default)]
    pub readable: bool,
    /// A standing grant's slots and items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<Vec<Covered>>,
    /// Where this one is among those waiting; not part of the digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

/// What the digest covers: everything the person is asked, nothing else.
#[derive(Serialize)]
struct Shown<'a> {
    ticket: &'a str,
    consumer: &'a Consumer,
    operation: &'a str,
    item: &'a Option<Item>,
    destination: &'a Destination,
    readable: bool,
    standing: &'a Option<Vec<Covered>>,
}

/// The digest of `request` without its `digest` and `position`: lowercase
/// hex SHA-256 of their JSON in this fixed order.
pub fn digest(request: &Approve) -> String {
    let shown = Shown { ticket: &request.ticket, consumer: &request.consumer, operation: &request.operation, item: &request.item, destination: &request.destination, readable: request.readable, standing: &request.standing };
    let bytes = serde_json::to_vec(&shown).expect("plain data");
    Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Approve {
    /// `self` with its digest filled in (the asker's side).
    pub fn sealed(mut self) -> Self {
        self.digest = digest(&self);
        self
    }

    /// Why the prompt must not show it, if it must not.
    pub fn refused(&self) -> Option<&'static str> {
        if self.ticket.is_empty() || self.ticket.len() > 128 {
            return Some("a ticket of 1 to 128 bytes");
        }
        if digest(self) != self.digest {
            return Some("its digest is not the one of its content");
        }
        match (&self.item, &self.standing) {
            (Some(_), None) => {}
            (None, Some(covers)) if !covers.is_empty() && covers.len() <= 16 => {}
            _ => return Some("either one item or a standing grant's 1 to 16 items"),
        }
        if self.position.is_some_and(|p| p.index == 0 || p.index > p.of) {
            return Some("a position within its count");
        }
        None
    }

    pub fn is_standing(&self) -> bool {
        self.standing.is_some()
    }
}

/// The person's answer to an approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Deny,
    Once,
    Session,
    /// A standing grant's only yes.
    Always,
}

impl Choice {
    /// Whether the prompt offers `self` for `request` (Deny always).
    pub fn offered(self, request: &Approve) -> bool {
        match self {
            Choice::Deny => true,
            Choice::Once | Choice::Session => !request.is_standing(),
            Choice::Always => request.is_standing(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub ticket: String,
    /// The prompt's [`digest`] of what it showed.
    pub digest: String,
    pub choice: Choice,
}

impl Answer {
    /// The asker's check: an answer to `request`, as it meant it.
    pub fn answers(&self, request: &Approve) -> bool {
        self.ticket == request.ticket && self.digest == digest(request) && self.choice.offered(request)
    }
}

/// The sync keeper's merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Password {
    pub ticket: String,
    /// The KeePass file's name.
    pub file: String,
}

pub fn write_frame(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large"));
    }
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(bytes);
    let written = w.write_all(&frame);
    frame.fill(0);
    written
}

/// The next frame; `Ok(None)` = the other side closed between frames.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut len[got..])? {
            0 if got == 0 => return Ok(None),
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => got += n,
        }
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

pub fn write_json(w: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    write_frame(w, &serde_json::to_vec(value).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Approve {
        Approve {
            ticket: "t-1".into(),
            digest: String::new(),
            consumer: Consumer { kind: ConsumerKind::Session, name: "Fix the login flow".into() },
            operation: "Sign in to github.com with the SSH key \"work\"".into(),
            item: Some(Item { name: "work".into(), backend: "GnuPG".into() }),
            destination: Destination::Agent,
            readable: false,
            standing: None,
            position: Some(Position { index: 1, of: 3 }),
        }
        .sealed()
    }

    #[test]
    fn the_digest_covers_what_is_shown_and_nothing_else() {
        let r = request();
        assert_eq!(r.refused(), None);
        assert_eq!(r.digest.len(), 64);
        let mut moved = r.clone();
        moved.position = Some(Position { index: 2, of: 3 });
        assert_eq!(digest(&moved), r.digest, "the queue's position is no part of it");
        let swaps: [fn(&mut Approve); 8] = [
            |r: &mut Approve| r.ticket = "t-2".into(),
            |r: &mut Approve| r.consumer.name = "Another session".into(),
            |r: &mut Approve| r.consumer.kind = ConsumerKind::Package,
            |r: &mut Approve| r.operation = "Read the password".into(),
            |r: &mut Approve| r.item.as_mut().unwrap().name = "Hetzner".into(),
            |r: &mut Approve| r.item.as_mut().unwrap().backend = "Keyring".into(),
            |r: &mut Approve| r.destination = Destination::Clipboard,
            |r: &mut Approve| r.readable = true,
        ];
        for swap in swaps {
            let mut swapped = r.clone();
            swap(&mut swapped);
            assert_ne!(digest(&swapped), r.digest);
            assert!(swapped.refused().is_some(), "a request changed after its digest is shown to nobody");
        }
    }

    #[test]
    fn an_answer_counts_only_for_the_request_it_saw() {
        let r = request();
        let answer = Answer { ticket: r.ticket.clone(), digest: digest(&r), choice: Choice::Once };
        assert!(answer.answers(&r));
        let mut other = r.clone();
        other.operation = "Read the password \"Hetzner\"".into();
        assert!(!answer.answers(&other.sealed()), "an answer to a swapped request");
        assert!(!Answer { choice: Choice::Always, ..answer.clone() }.answers(&r), "Allow always is no answer to a use");
        let standing = Approve { item: None, standing: Some(vec![Covered { slot: Some("login".into()), item: Item { name: "Hetzner".into(), backend: "Passwords.kdbx".into() } }]), ..r.clone() }.sealed();
        assert_eq!(standing.refused(), None);
        assert!(Answer { ticket: r.ticket.clone(), digest: digest(&standing), choice: Choice::Always }.answers(&standing));
        assert!(!Answer { ticket: r.ticket.clone(), digest: digest(&standing), choice: Choice::Session }.answers(&standing));
    }

    #[test]
    fn a_request_is_one_item_or_a_standing_list() {
        let both = Approve { standing: Some(vec![]), ..request() }.sealed();
        assert!(both.refused().is_some());
        let neither = Approve { item: None, ..request() }.sealed();
        assert!(neither.refused().is_some());
        let empty = Approve { item: None, standing: Some(vec![]), ..request() }.sealed();
        assert!(empty.refused().is_some());
        let beyond = Approve { position: Some(Position { index: 4, of: 3 }), ..request() }.sealed();
        assert!(beyond.refused().is_some());
    }

    #[test]
    fn frames_round_trip_and_a_close_between_frames_is_none() {
        let mut buf = Vec::new();
        write_json(&mut buf, &request()).unwrap();
        write_frame(&mut buf, b"fake-1").unwrap();
        let mut r = buf.as_slice();
        let first: Approve = serde_json::from_slice(&read_frame(&mut r).unwrap().unwrap()).unwrap();
        assert_eq!(first, request());
        assert_eq!(read_frame(&mut r).unwrap().as_deref(), Some(&b"fake-1"[..]));
        assert!(read_frame(&mut r).unwrap().is_none());
        assert!(read_frame(&mut &[1u8, 0][..]).is_err(), "a cut length");
        assert!(read_frame(&mut &((MAX_FRAME as u32 + 1).to_le_bytes())[..]).is_err());
    }

    #[test]
    fn the_wire_reads_as_documented() {
        let r = request();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["consumer"], serde_json::json!({"kind": "session", "name": "Fix the login flow"}));
        assert_eq!(v["destination"], serde_json::json!({"to": "agent"}));
        assert_eq!(serde_json::to_value(Destination::Space { space: 2 }).unwrap(), serde_json::json!({"to": "space", "space": 2}));
        assert_eq!(serde_json::to_value(Choice::Session).unwrap(), "session");
        assert!(v.get("standing").is_none());
    }
}
