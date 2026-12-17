//! Scan to connect a computer (#EXP-2808): the QR code carries a one-time
//! secret beside the ticket, so a scan needs no comparing of codes.
//!
//! The new device shows `https://agentremotecontrols.com/c#1<base64url(secret
//! [16] ‖ ticket)>` (ticket = `enet_core::Ticket::to_bytes`). The approver
//! that scanned it dials the ticket and sends, instead of the plain offer:
//!
//! ```text
//! scanned offer (message tag 5) =
//!     ver u8 = 1 | user_pk [32] | answer u8 | name_len u8 (≤ 32) | name | proof [32]
//! proof = keyed BLAKE2b-256(key = secret, "device-registry/scan/v1"
//!         ‖ device_pk ‖ approver_pk ‖ every byte before proof)
//! ```
//!
//! - Only someone who saw the screen can make the proof. It names both ends
//!   of the eNet connection, so it is worth nothing to a third device.
//! - The proof tells the computer about the phone, never the reverse: anyone
//!   can make a link. The phone's person agrees to connect this computer
//!   first, then [`crate::Approver::approve_scanned`] pins the ticket's key and
//!   grants a runner, whatever was asked for.
//! - A secret opens once and for [`SCAN_TTL_SECS`]; the new device then shows
//!   a new code ([`ScanWindow`]). After a good proof only that approver can
//!   grant or decline.
//! - An offer that isn't taken is answered with `scan refused` (tag 6):
//!   [`ScanRefusal::Spent`] = scan the new code, [`ScanRefusal::Proof`] = go
//!   on with the plain offer and compare.
//! - A pasted `enet1…` ticket has no secret: plain offer, and the person
//!   compares [`crate::compare_code`] on both screens, and confirms on both.

use blake2::digest::{KeyInit, Mac};
use blake2::Blake2bMac;
use enet_core::sealed::{b64url_decode, b64url_encode};
use enet_core::Ticket;

use crate::cert::{clip_name, MAX_NAME};
use crate::{DeviceKey, Error, UserId};

pub const SCAN_CONTEXT: &[u8] = b"device-registry/scan/v1";
/// Everything before the version character.
pub const LINK_PREFIX: &str = "https://agentremotecontrols.com/c#";
pub const LINK_VERSION: char = '1';
pub const SECRET_LEN: usize = 16;
/// How long one QR code works.
pub const SCAN_TTL_SECS: u64 = 180;

const VERSION: u8 = 1;
const PROOF_LEN: usize = 32;
/// ver, user, answer, name_len.
const NAME_AT: usize = 1 + 32 + 1 + 1;

type ProofMac = Blake2bMac<blake2::digest::consts::U32>;

/// What the computer's QR code carries.
#[derive(Clone, PartialEq, Eq)]
pub struct ScanLink {
    pub ticket: Ticket,
    pub secret: [u8; SECRET_LEN],
}

impl std::fmt::Debug for ScanLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ScanLink({}, …)", self.ticket.endpoint_id)
    }
}

impl ScanLink {
    pub fn encode(&self) -> String {
        let body = [&self.secret[..], &self.ticket.to_bytes()].concat();
        format!("{LINK_PREFIX}{LINK_VERSION}{}", b64url_encode(&body))
    }

    /// Reads a scanned or opened link, as lenient as the ARC's own
    /// (`arc_proto::pairing::QrLink::parse`) but `https` only: any case in scheme
    /// and host, an optional `www.`, trailing `=`. A known link with another
    /// version character is [`Error::Version`] (the app is too old).
    pub fn parse(link: &str) -> Result<Self, Error> {
        const BAD: Error = Error::Malformed("computer link");
        let link = link.trim();
        let rest = strip_prefix_ci(link, "https://").ok_or(BAD)?;
        let rest = strip_prefix_ci(rest, "www.").unwrap_or(rest);
        let rest = strip_prefix_ci(rest, "agentremotecontrols.com").ok_or(BAD)?;
        let mut fragment = rest.strip_prefix("/c#").ok_or(BAD)?.chars();
        let version = fragment.next().ok_or(BAD)?;
        if version != LINK_VERSION {
            return Err(version.to_digit(36).map_or(BAD, |v| Error::Version(v as u8)));
        }
        let body = b64url_decode(fragment.as_str().trim_end_matches('=')).ok_or(BAD)?;
        let (secret, ticket) = body.split_at_checked(SECRET_LEN).ok_or(BAD)?;
        Ok(ScanLink {
            ticket: Ticket::from_bytes(ticket).map_err(|_| BAD)?,
            secret: secret.try_into().expect("16"),
        })
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// Who should answer, as the person chose it on the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Not chosen yet: the computer asks.
    Unset,
    /// Their Exponential Assistant.
    Exponential,
    /// Claude or Codex on this computer.
    Computer,
}

impl Answer {
    pub fn byte(self) -> u8 {
        match self {
            Answer::Unset => 0,
            Answer::Exponential => 1,
            Answer::Computer => 2,
        }
    }

    /// A choice this build doesn't know = not chosen.
    pub fn from_byte(b: u8) -> Self {
        match b {
            1 => Answer::Exponential,
            2 => Answer::Computer,
            _ => Answer::Unset,
        }
    }
}

/// Why a scanned offer wasn't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanRefusal {
    /// The code was used already or is too old: scan the new one.
    Spent,
    /// The proof is wrong: send the plain offer and compare the codes.
    Proof,
}

impl ScanRefusal {
    pub fn byte(self) -> u8 {
        match self {
            ScanRefusal::Spent => 1,
            ScanRefusal::Proof => 2,
        }
    }

    /// A reason this build doesn't know = compare the codes.
    pub fn from_byte(b: u8) -> Self {
        match b {
            1 => ScanRefusal::Spent,
            _ => ScanRefusal::Proof,
        }
    }
}

/// The offer of an approver that scanned the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedOffer {
    pub user: UserId,
    /// [`Answer`]'s byte, kept as sent (the proof covers it).
    pub answer: u8,
    /// The approver's name ("Anna's iPhone"), for the computer's screen.
    pub name: String,
    proof: [u8; PROOF_LEN],
}

impl ScannedOffer {
    /// `device` = the scanned ticket's endpoint id, `approver` = this
    /// phone's own.
    pub fn new(
        secret: &[u8; SECRET_LEN],
        device: &DeviceKey,
        approver: &DeviceKey,
        user: UserId,
        answer: Answer,
        name: &str,
    ) -> Self {
        let mut offer = ScannedOffer { user, answer: answer.byte(), name: clip_name(name), proof: [0; PROOF_LEN] };
        offer.proof = mac(secret, device, approver, &offer.body()).finalize().into_bytes().into();
        offer
    }

    fn body(&self) -> Vec<u8> {
        let mut b = vec![VERSION];
        b.extend_from_slice(&self.user.0);
        b.push(self.answer);
        b.push(self.name.len() as u8);
        b.extend_from_slice(self.name.as_bytes());
        b
    }

    pub fn encode(&self) -> Vec<u8> {
        [self.body(), self.proof.to_vec()].concat()
    }

    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let ver = *b.first().ok_or(Error::Malformed("empty scanned offer"))?;
        if ver != VERSION {
            return Err(Error::Version(ver));
        }
        let name_len = *b.get(NAME_AT - 1).ok_or(Error::Malformed("scanned offer"))? as usize;
        if name_len > MAX_NAME || b.len() != NAME_AT + name_len + PROOF_LEN {
            return Err(Error::Malformed("scanned offer length"));
        }
        Ok(ScannedOffer {
            user: UserId(b[1..33].try_into().expect("32")),
            answer: b[33],
            name: std::str::from_utf8(&b[NAME_AT..NAME_AT + name_len])
                .map_err(|_| Error::Malformed("scanned offer name"))?
                .to_string(),
            proof: b[NAME_AT + name_len..].try_into().expect("32"),
        })
    }

    /// Constant time.
    fn proves(&self, secret: &[u8; SECRET_LEN], device: &DeviceKey, approver: &DeviceKey) -> bool {
        mac(secret, device, approver, &self.body()).verify_slice(&self.proof).is_ok()
    }
}

fn mac(secret: &[u8; SECRET_LEN], device: &DeviceKey, approver: &DeviceKey, body: &[u8]) -> ProofMac {
    let mut m = <ProofMac as KeyInit>::new_from_slice(secret).expect("16 B key");
    for part in [SCAN_CONTEXT, device, approver, body] {
        Mac::update(&mut m, part);
    }
    m
}

/// The new device's side of one QR code: its secret, until it is used or
/// too old.
pub struct ScanWindow {
    secret: Option<[u8; SECRET_LEN]>,
    until: u64,
    /// Codes shown before, only to tell "too old" from "wrong".
    past: Vec<[u8; SECRET_LEN]>,
}

impl ScanWindow {
    /// `secret` = fresh random bytes, `now` = a clock in seconds (the same
    /// one [`Self::open`] gets; a monotonic one is best).
    pub fn new(secret: [u8; SECRET_LEN], now: u64) -> Self {
        ScanWindow { secret: Some(secret), until: now.saturating_add(SCAN_TTL_SECS), past: Vec::new() }
    }

    /// The next code.
    pub fn renew(&mut self, secret: [u8; SECRET_LEN], now: u64) {
        self.past.extend(self.secret.replace(secret));
        self.until = now.saturating_add(SCAN_TTL_SECS);
    }

    /// Whether the code on the screen must be replaced.
    pub fn spent(&self, now: u64) -> bool {
        self.secret.is_none() || now >= self.until
    }

    /// Checks `offer`, which came over eNet from `approver`. A good proof
    /// uses the secret up; a bad one leaves it.
    pub fn open(&mut self, offer: &ScannedOffer, device: &DeviceKey, approver: &DeviceKey, now: u64) -> Result<(), ScanRefusal> {
        if self.past.iter().any(|old| offer.proves(old, device, approver)) {
            return Err(ScanRefusal::Spent);
        }
        let secret = self.secret.filter(|_| now < self.until).ok_or(ScanRefusal::Spent)?;
        if !offer.proves(&secret, device, approver) {
            return Err(ScanRefusal::Proof);
        }
        self.past.extend(self.secret.take());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_this_build_does_not_know_is_no_choice() {
        let (secret, device, approver) = ([9; SECRET_LEN], [3; 32], [1; 32]);
        let mut offer = ScannedOffer::new(&secret, &device, &approver, UserId([7; 32]), Answer::Unset, "iPhone");
        offer.answer = 9;
        offer.proof = mac(&secret, &device, &approver, &offer.body()).finalize().into_bytes().into();
        let offer = ScannedOffer::decode(&offer.encode()).unwrap();
        assert_eq!(ScanWindow::new(secret, 0).open(&offer, &device, &approver, 1), Ok(()));
        assert_eq!(Answer::from_byte(offer.answer), Answer::Unset);
    }
}
