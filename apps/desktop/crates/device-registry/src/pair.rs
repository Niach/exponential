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
//! ```

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

use crate::cert::{clip_name, Caps, CertRequest, DeviceCert, DeviceKind, Revocation, MAX_NAME};
use crate::registry::Registry;
use crate::words::UserKey;
use crate::{hex, DeviceKey, Error, UserId};

pub const PAIR_CONTEXT: &[u8] = b"device-registry/pair/v1";
const VERSION: u8 = 1;
const NAME_AT: usize = 1 + 32 + 1 + 4 + 1;

/// The code both screens show while a device waits for approval: enet-core's
/// install code of its key (first 50 bits of SHA-256("exp/enet/install-code/1"
/// ‖ 0x00 ‖ key), Crockford base32, `XXXXX XXXXX`).
pub fn pairing_code(device: &DeviceKey) -> String {
    enet_core::install_trust::install_code(&hex(device)).expect("64 hex chars")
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

    /// Certifies a device known by other means (BLE: the ARC's verified
    /// `IdentityRecord`; or this device itself).
    pub fn certify(&self, req: &CertRequest, now: u64, expires_at: Option<u64>) -> Result<DeviceCert, Error> {
        DeviceCert::issue(&self.key, req, now, expires_at)
    }

    pub fn revoke(&self, device: &DeviceKey, now: u64) -> Revocation {
        Revocation::issue(&self.key, *device, now)
    }
}

/// What a new device does with a message from its approver.
#[derive(Debug)]
pub enum CandidateStep {
    /// Send these bytes back (the request).
    Reply(Vec<u8>),
    /// Approved: this device's certificate and the user's list.
    Paired {
        cert: DeviceCert,
        registry: Registry,
    },
    Declined,
}

/// The new device's side of pairing.
#[derive(Debug)]
pub struct Candidate {
    request: PairRequest,
    offered: Option<UserId>,
}

impl Candidate {
    pub fn new(device_seed: &[u8; 32], kind: DeviceKind, caps: Caps, name: &str) -> Self {
        Candidate {
            request: PairRequest::new(device_seed, kind, caps, name),
            offered: None,
        }
    }

    pub fn device(&self) -> DeviceKey {
        self.request.req.device
    }

    /// The code this device shows while it waits.
    pub fn code(&self) -> String {
        self.request.code()
    }

    /// The user an approver offered, once it did.
    pub fn offered(&self) -> Option<UserId> {
        self.offered
    }

    pub fn on_message(&mut self, b: &[u8]) -> Result<CandidateStep, Error> {
        match PairMessage::decode(b)? {
            PairMessage::Offer { user } => {
                self.offered = Some(user);
                Ok(CandidateStep::Reply(
                    PairMessage::Request(self.request.clone()).encode(),
                ))
            }
            PairMessage::Grant { cert, registry } => {
                let user = self.offered.ok_or(Error::Malformed("grant before offer"))?;
                let registry = accept_grant(&cert, &registry, &self.device(), &user)?;
                Ok(CandidateStep::Paired { cert, registry })
            }
            PairMessage::Decline => Ok(CandidateStep::Declined),
            PairMessage::Request(_) => Err(Error::Malformed("request sent to a candidate")),
        }
    }
}
