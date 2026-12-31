//! Pairing: a new device asks, a device holding the user key approves.
//!
//! The transport is the caller's: an eNet chat after scanning the new
//! device's `enet1…` ticket (see [`crate::net`]), or BLE. The messages are
//! the same bytes on both.
//!
//! 1. Approver → new device: [`PairMessage::Offer`] (the user it would join).
//! 2. New device → approver: [`PairMessage::Request`], a [`PairRequest`]
//!    signed by the device key (proof it holds the key).
//! 3. Both screens show [`pairing_code`] of the device key, enet-core's
//!    install code (`XXXXX XXXXX`); the person compares and approves
//!    (`install_trust` copy: "Approve" / "Remove" / "Waiting for approval").
//! 4. Approver → new device: [`PairMessage::Grant`] (its certificate and the
//!    current list), or [`PairMessage::Decline`].
//!
//! ```text
//! request = ver u8 = 1 | device_pk [32] | kind u8 | caps u32 LE
//!         | name_len u8 (≤ 32) | name | sig [64]
//! sig     = Ed25519(device key, "device-registry/pair/v1" ‖ every byte before sig)
//!
//! message = tag u8 | body
//!   1 offer   = user_pk [32]
//!   2 request = request
//!   3 grant   = cert_len u8 | cert | registry export (Registry::export)
//!   4 decline = (empty)
//!   5 scanned offer = crate::scan (no comparing of codes)
//!   6 scan refused  = reason u8 (1 used or too old, 2 wrong proof)
//! ```

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::cert::{clip_name, Caps, CertRequest, DeviceCert, DeviceKind, Revocation, MAX_NAME};
use crate::registry::Registry;
use crate::scan::{Answer, ScanLink, ScanRefusal, ScanWindow, ScannedOffer};
use crate::words::UserKey;
use crate::{hex, DeviceKey, Error, UserId};

pub const PAIR_CONTEXT: &[u8] = b"device-registry/pair/v1";
pub const COMPARE_CONTEXT: &[u8] = b"device-registry/compare/v1";
const VERSION: u8 = 1;
const NAME_AT: usize = 1 + 32 + 1 + 4 + 1;

/// The code both screens show while a device waits for approval: enet-core's
/// install code of its key (first 50 bits of SHA-256("exp/enet/install-code/1"
/// ‖ 0x00 ‖ key), Crockford base32, `XXXXX XXXXX`).
pub fn pairing_code(device: &DeviceKey) -> String {
    enet_core::install_trust::install_code(&hex(device)).expect("64 hex chars")
}

/// The code two people compare when no QR code was scanned, `XXXXX XXXXX`:
/// [`pairing_code`] of SHA-256([`COMPARE_CONTEXT`] ‖ device key ‖ user key).
/// It names both ends, so each screen's person sees who the other one is.
pub fn compare_code(device: &DeviceKey, user: &UserId) -> String {
    pairing_code(&Sha256::digest([COMPARE_CONTEXT, device, &user.0].concat()).into())
}

/// A device asking to be certified, signed with its own key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairRequest {
    pub req: CertRequest,
    pub signature: [u8; 64],
}

impl PairRequest {
    /// `device_seed` = the device's ed25519 seed (its eNet identity bytes).
    pub fn new(device_seed: &[u8; 32], kind: DeviceKind, caps: Caps, name: &str) -> Self {
        let key = SigningKey::from_bytes(device_seed);
        let mut r = PairRequest {
            req: CertRequest {
                device: key.verifying_key().to_bytes(),
                kind,
                caps,
                name: clip_name(name),
            },
            signature: [0; 64],
        };
        r.signature = key.sign(&[PAIR_CONTEXT, &r.body()].concat()).to_bytes();
        r
    }

    fn body(&self) -> Vec<u8> {
        let mut b = vec![VERSION];
        b.extend_from_slice(&self.req.device);
        b.push(self.req.kind.byte());
        b.extend_from_slice(&self.req.caps.0.to_le_bytes());
        b.push(self.req.name.len() as u8);
        b.extend_from_slice(self.req.name.as_bytes());
        b
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.signature);
        b
    }

    /// Decodes and checks the device's signature.
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let ver = *b.first().ok_or(Error::Malformed("empty request"))?;
        if ver != VERSION {
            return Err(Error::Version(ver));
        }
        let name_len = *b.get(NAME_AT - 1).ok_or(Error::Malformed("request"))? as usize;
        if name_len > MAX_NAME || b.len() != NAME_AT + name_len + 64 {
            return Err(Error::Malformed("request length"));
        }
        let device: [u8; 32] = b[1..33].try_into().expect("32");
        let r = PairRequest {
            req: CertRequest {
                device,
                kind: DeviceKind::from_byte(b[33]),
                caps: Caps(u32::from_le_bytes(b[34..38].try_into().expect("4"))),
                name: std::str::from_utf8(&b[NAME_AT..NAME_AT + name_len])
                    .map_err(|_| Error::Malformed("request name"))?
                    .to_string(),
            },
            signature: b[NAME_AT + name_len..].try_into().expect("64"),
        };
        let key = VerifyingKey::from_bytes(&device).map_err(|_| Error::Malformed("device key"))?;
        key.verify_strict(
            &[PAIR_CONTEXT, &b[..NAME_AT + name_len]].concat(),
            &Signature::from_bytes(&r.signature),
        )
        .map_err(|_| Error::BadSignature)?;
        Ok(r)
    }

    pub fn code(&self) -> String {
        pairing_code(&self.req.device)
    }

    /// [`compare_code`] for the approver `user`.
    pub fn compare_code(&self, user: &UserId) -> String {
        compare_code(&self.req.device, user)
    }
}

/// What travels between a new device and its approver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairMessage {
    Offer {
        user: UserId,
    },
    Request(PairRequest),
    /// The new device's certificate and the user's list as the approver
    /// holds it (certificates and revocations, each verified on receipt).
    Grant {
        cert: DeviceCert,
        registry: Vec<u8>,
    },
    Decline,
    /// The offer of an approver that scanned the QR code.
    Scanned(ScannedOffer),
    /// The device's answer to a scanned offer it doesn't take.
    ScanRefused(ScanRefusal),
}

impl PairMessage {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            PairMessage::Offer { user } => [&[1u8][..], &user.0].concat(),
            PairMessage::Request(r) => [vec![2u8], r.encode()].concat(),
            PairMessage::Grant { cert, registry } => {
                let c = cert.encode();
                [vec![3u8, c.len() as u8], c, registry.clone()].concat()
            }
            PairMessage::Decline => vec![4],
            PairMessage::Scanned(offer) => [vec![5u8], offer.encode()].concat(),
            PairMessage::ScanRefused(why) => vec![6, why.byte()],
        }
    }

    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (tag, body) = b.split_first().ok_or(Error::Malformed("pair message"))?;
        match tag {
            1 => Ok(PairMessage::Offer {
                user: UserId(body.try_into().map_err(|_| Error::Malformed("offer"))?),
            }),
            2 => Ok(PairMessage::Request(PairRequest::decode(body)?)),
            3 => {
                let (len, rest) = body.split_first().ok_or(Error::Malformed("grant"))?;
                let len = *len as usize;
                if rest.len() < len {
                    return Err(Error::Malformed("grant"));
                }
                Ok(PairMessage::Grant {
                    cert: DeviceCert::decode(&rest[..len])?,
                    registry: rest[len..].to_vec(),
                })
            }
            4 if body.is_empty() => Ok(PairMessage::Decline),
            5 => Ok(PairMessage::Scanned(ScannedOffer::decode(body)?)),
            6 if body.len() == 1 => Ok(PairMessage::ScanRefused(ScanRefusal::from_byte(body[0]))),
            _ => Err(Error::Malformed("pair message")),
        }
    }
}

/// The new device's side of a grant: checks the certificate is its own
/// and of the offered user, and builds its registry from the list.
pub fn accept_grant(cert: &DeviceCert, registry: &[u8], device: &DeviceKey, user: &UserId) -> Result<Registry, Error> {
    if &cert.user != user {
        return Err(Error::OtherUser);
    }
    if &cert.device != device {
        return Err(Error::Malformed("grant for another device"));
    }
    let mut reg = Registry::import(registry)?;
    if reg.user() != *user {
        return Err(Error::OtherUser);
    }
    reg.add_cert(cert.clone())?;
    Ok(reg)
}

/// A device holding the user key: it certifies and revokes.
#[derive(Debug)]
pub struct Approver {
    key: UserKey,
}

impl Approver {
    pub fn new(key: UserKey) -> Self {
        Approver { key }
    }

    pub fn user(&self) -> UserId {
        self.key.id()
    }

    /// Certifies what a device asked for. `caps` = what the person granted
    /// (may differ from the request's).
    pub fn approve(
        &self,
        req: &PairRequest,
        caps: Caps,
        now: u64,
        expires_at: Option<u64>,
    ) -> Result<DeviceCert, Error> {
        self.certify(
            &CertRequest {
                caps,
                ..req.req.clone()
            },
            now,
            expires_at,
        )
    }

    /// Certifies the computer whose `link` this approver scanned; `from` =
    /// the peer eNet authenticated, which sent `req`. Whatever the request
    /// asks for, it becomes a runner and nothing else.
    pub fn approve_scanned(
        &self,
        link: &ScanLink,
        from: &DeviceKey,
        req: &PairRequest,
        now: u64,
    ) -> Result<DeviceCert, Error> {
        let scanned = link.ticket.endpoint_id.as_bytes();
        if from != scanned || req.req.device != *scanned {
            return Err(Error::NotAsked);
        }
        if req.req.kind != DeviceKind::Runner {
            return Err(Error::Malformed("not a computer"));
        }
        self.approve(req, Caps::RUNNER, now, None)
    }

    /// Certifies a device known by other means (BLE: the ARC's verified
    /// `IdentityRecord`; or this device itself).
    pub fn certify(&self, req: &CertRequest, now: u64, expires_at: Option<u64>) -> Result<DeviceCert, Error> {
        DeviceCert::issue(&self.key, req, now, expires_at)
    }

    pub fn revoke(&self, device: &DeviceKey, now: u64) -> Revocation {
        Revocation::issue(&self.key, *device, now)
    }

    /// The order that makes `arc` keep an app file: LOCAL `app.begin`'s `m`
    /// and `sig` (amendments 32). `arc_proto::app` checks id and size.
    #[cfg(feature = "arc-proto")]
    pub fn sign_app(
        &self,
        arc: &DeviceKey,
        id: &str,
        version: u32,
        file: &[u8],
    ) -> arc_proto::Result<(Vec<u8>, [u8; 64])> {
        let m = arc_proto::app::install(arc, id, version, file)?;
        let sig = self.key.sign(&arc_proto::app::signed_bytes(&m));
        Ok((m, sig))
    }
}

/// What the new device does after a message.
#[derive(Debug)]
pub enum CandidateStep {
    /// Send this to the peer the message came from.
    Reply(Vec<u8>),
    /// Send `reply`, show `code` and ask whether the approver's screen shows
    /// the same one: [`Candidate::confirm`] or [`Candidate::reject`].
    Compare { reply: Vec<u8>, code: String },
    /// Granted, but the person has not confirmed the code yet.
    Held,
    Paired { cert: DeviceCert, registry: Registry },
    /// The approver took its plain offer back: show the code for new ones.
    Withdrawn,
    Declined,
}

/// The new device's side of pairing. One approver at a time: only the peer
/// whose offer it took may grant or decline. After a scan its proof stands
/// for the person at this device; a plain offer needs [`Self::confirm`].
pub struct Candidate {
    request: PairRequest,
    current: Option<Current>,
    /// Peers the person said no to.
    rejected: Vec<DeviceKey>,
}

/// The approver whose offer was taken.
struct Current {
    peer: DeviceKey,
    user: UserId,
    scan: Option<(ScannedOffer, Scanned)>,
    confirmed: bool,
    granted: Option<(DeviceCert, Registry)>,
}

/// The approver whose scan was proven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanned {
    pub approver: DeviceKey,
    /// Safe to print: no control or text-direction characters.
    pub name: String,
    pub answer: Answer,
}

impl Candidate {
    pub fn new(device_seed: &[u8; 32], kind: DeviceKind, caps: Caps, name: &str) -> Self {
        Candidate {
            request: PairRequest::new(device_seed, kind, caps, name),
            current: None,
            rejected: Vec::new(),
        }
    }

    pub fn device(&self) -> DeviceKey {
        self.request.req.device
    }

    /// The peer whose offer was taken.
    pub fn peer(&self) -> Option<DeviceKey> {
        self.current.as_ref().map(|c| c.peer)
    }

    /// The user whose offer was taken.
    pub fn offered(&self) -> Option<UserId> {
        self.current.as_ref().map(|c| c.user)
    }

    /// The approver that scanned this device's code, once one proved it.
    pub fn scanned(&self) -> Option<&Scanned> {
        Some(&self.current.as_ref()?.scan.as_ref()?.1)
    }

    /// `from` = the peer eNet authenticated, `window` = the code on the
    /// screen. An error changes nothing and needs no answer. A scan that
    /// isn't taken is answered with [`PairMessage::ScanRefused`], so the
    /// approver can scan again or go on by comparing.
    pub fn on_message(
        &mut self,
        from: &DeviceKey,
        b: &[u8],
        window: &mut ScanWindow,
        now: u64,
    ) -> Result<CandidateStep, Error> {
        match PairMessage::decode(b)? {
            PairMessage::Scanned(offer) => Ok(self.on_scan(from, offer, window, now)),
            PairMessage::Offer { user } => self.on_offer(from, user),
            PairMessage::Grant { cert, registry } => {
                let device = self.device();
                let current = self.asked(from)?;
                let registry = accept_grant(&cert, &registry, &device, &current.user)?;
                if current.confirmed {
                    return Ok(CandidateStep::Paired { cert, registry });
                }
                current.granted = Some((cert, registry));
                Ok(CandidateStep::Held)
            }
            PairMessage::Decline => {
                if self.asked(from)?.confirmed {
                    return Ok(CandidateStep::Declined);
                }
                self.current = None;
                Ok(CandidateStep::Withdrawn)
            }
            PairMessage::Request(_) | PairMessage::ScanRefused(_) => Err(Error::Malformed("a candidate's own message")),
        }
    }

    /// The person saw the same code on the approver's screen. Returns the
    /// pairing when the grant is here already.
    pub fn confirm(&mut self) -> Option<CandidateStep> {
        let current = self.current.as_mut()?;
        current.confirmed = true;
        let (cert, registry) = current.granted.take()?;
        Some(CandidateStep::Paired { cert, registry })
    }

    /// The codes differ: forget that approver and hear it no more.
    pub fn reject(&mut self) {
        if let Some(current) = self.current.take() {
            self.rejected.push(current.peer);
        }
    }

    /// The approver that scanned never granted: take offers again.
    pub fn abandon(&mut self) {
        self.current = None;
    }

    fn asked(&mut self, from: &DeviceKey) -> Result<&mut Current, Error> {
        self.current.as_mut().filter(|c| c.peer == *from).ok_or(Error::NotAsked)
    }

    fn on_offer(&mut self, from: &DeviceKey, user: UserId) -> Result<CandidateStep, Error> {
        if self.rejected.contains(from) {
            return Err(Error::NotAsked);
        }
        if let Some(current) = &self.current {
            if current.peer != *from || current.user != user || current.scan.is_some() {
                return Err(Error::NotAsked);
            }
            return Ok(CandidateStep::Reply(self.request_message()));
        }
        self.current = Some(Current { peer: *from, user, scan: None, confirmed: false, granted: None });
        Ok(CandidateStep::Compare { reply: self.request_message(), code: compare_code(&self.device(), &user) })
    }

    fn on_scan(&mut self, from: &DeviceKey, offer: ScannedOffer, window: &mut ScanWindow, now: u64) -> CandidateStep {
        // The same offer once more: the answer got lost.
        let again = self.current.as_ref().is_some_and(|c| c.peer == *from && c.scan.as_ref().is_some_and(|s| s.0 == offer));
        if again {
            return CandidateStep::Reply(self.request_message());
        }
        if let Err(why) = window.open(&offer, &self.device(), from, now) {
            return CandidateStep::Reply(PairMessage::ScanRefused(why).encode());
        }
        let scanned = Scanned { approver: *from, name: shown_name(&offer.name, "Phone"), answer: Answer::from_byte(offer.answer) };
        self.current =
            Some(Current { peer: *from, user: offer.user, scan: Some((offer, scanned)), confirmed: true, granted: None });
        CandidateStep::Reply(self.request_message())
    }

    fn request_message(&self) -> Vec<u8> {
        PairMessage::Request(self.request.clone()).encode()
    }
}

/// A device's name for a screen: what another device calls itself, so without
/// what moves a cursor, turns the text around it or can't be seen, on one
/// line and at most [`crate::cert::MAX_NAME`] bytes. `fallback` when nothing
/// is left of it.
pub fn shown_name(name: &str, fallback: &str) -> String {
    let unseen = |c: char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    // They only join or colour what stands beside them (an emoji).
    let joins = |c: char| matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}');
    let seen: String = name.chars().filter(|c| c.is_whitespace() || !(c.is_control() || unseen(*c))).collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    let short = crate::cert::clip_name(&line).trim_end().to_string();
    if short.chars().all(joins) {
        return fallback.to_string();
    }
    short
}
