//! Device certificates and revocations: fixed binary layouts a firmware
//! checks with one Ed25519 verify (Monocypher `crypto_ed25519_check`), no
//! CBOR. Integers are little-endian. Spec: `docs/registry.md`.
//!
//! ```text
//! cert = ver u8 = 1 | user_pk [32] | device_pk [32] | kind u8 | caps u32
//!      | issued_at u64 | expires_at u64 (0 = never) | name_len u8 (≤ 32)
//!      | name [name_len] (UTF-8) | sig [64]                 151 + name_len B
//! sig  = Ed25519(user key, "device-registry/cert/v1" ‖ every byte before sig)
//!
//! revocation = ver u8 = 1 | user_pk [32] | device_pk [32] | revoked_at u64
//!            | sig [64]                                     137 B
//! sig        = Ed25519(user key, "device-registry/revoke/v1" ‖ every byte before sig)
//! ```
//!
//! Times are unix seconds. A certificate is signed by the user key itself,
//! never by another device: one level, so it stays under 200 B in a Noise
//! payload and a verifier needs nothing but the user's public key.

use std::fmt;

use ed25519_dalek::{Signature, VerifyingKey};

use crate::words::UserKey;
use crate::{DeviceKey, Error, UserId};

pub const CERT_CONTEXT: &[u8] = b"device-registry/cert/v1";
pub const REVOKE_CONTEXT: &[u8] = b"device-registry/revoke/v1";
pub const CERT_VERSION: u8 = 1;
pub const MAX_NAME: usize = 32;
/// Offset of `name` (and length of the fixed head).
const NAME_AT: usize = 1 + 32 + 32 + 1 + 4 + 8 + 8 + 1;
pub const MIN_CERT: usize = NAME_AT + 64;
pub const MAX_CERT: usize = MIN_CERT + MAX_NAME;
pub const REVOCATION_LEN: usize = 1 + 32 + 32 + 8 + 64;

/// What sort of device a certificate is for. Informational: what a device
/// may do is in its [`Caps`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceKind {
    /// A handheld remote (the ARC).
    Remote,
    Phone,
    Runner,
    Desktop,
    /// A kind this build does not know, kept as is.
    Other(u8),
}

impl DeviceKind {
    pub fn byte(self) -> u8 {
        match self {
            DeviceKind::Remote => 1,
            DeviceKind::Phone => 2,
            DeviceKind::Runner => 3,
            DeviceKind::Desktop => 4,
            DeviceKind::Other(b) => b,
        }
    }

    pub fn from_byte(b: u8) -> Self {
        match b {
            1 => DeviceKind::Remote,
            2 => DeviceKind::Phone,
            3 => DeviceKind::Runner,
            4 => DeviceKind::Desktop,
            b => DeviceKind::Other(b),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Remote => "remote",
            DeviceKind::Phone => "phone",
            DeviceKind::Runner => "runner",
            DeviceKind::Desktop => "desktop",
            DeviceKind::Other(_) => "other",
        }
    }
}

/// What a device may do: a bit set. Unknown bits are kept and ignored.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Caps(pub u32);

impl Caps {
    pub const NONE: Caps = Caps(0);
    /// Drives other devices as a remote control (the ARC).
    pub const REMOTE: Caps = Caps(1 << 0);
    /// Runs agent turns for the user's other devices.
    pub const RUNNER: Caps = Caps(1 << 1);
    /// Answers with a model running on the device itself.
    pub const LOCAL_MODEL: Caps = Caps(1 << 2);

    const NAMES: [(Caps, &'static str); 3] = [
        (Caps::REMOTE, "remote"),
        (Caps::RUNNER, "runner"),
        (Caps::LOCAL_MODEL, "local-model"),
    ];

    pub fn contains(self, other: Caps) -> bool {
        self.0 & other.0 == other.0
    }

    /// Has at least one of `other`'s bits.
    pub fn intersects(self, other: Caps) -> bool {
        self.0 & other.0 != 0
    }

    /// The known capability names, in bit order.
    pub fn names(self) -> Vec<&'static str> {
        Self::NAMES
            .iter()
            .filter(|(c, _)| self.contains(*c))
            .map(|(_, n)| *n)
            .collect()
    }

    pub fn from_name(name: &str) -> Option<Caps> {
        Self::NAMES.iter().find(|(_, n)| *n == name).map(|(c, _)| *c)
    }
}

impl std::ops::BitOr for Caps {
    type Output = Caps;
    fn bitor(self, rhs: Caps) -> Caps {
        Caps(self.0 | rhs.0)
    }
}

impl fmt::Debug for Caps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Caps({})", self.names().join("|"))
    }
}

fn verify(user: &UserId, context: &[u8], body: &[u8], sig: &[u8; 64]) -> Result<(), Error> {
    let key = VerifyingKey::from_bytes(&user.0).map_err(|_| Error::Malformed("user key"))?;
    key.verify_strict(&[context, body].concat(), &Signature::from_bytes(sig))
        .map_err(|_| Error::BadSignature)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4"))
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8"))
}

fn key_at(b: &[u8], at: usize) -> [u8; 32] {
    b[at..at + 32].try_into().expect("32")
}

/// A verified device certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCert {
    pub user: UserId,
    pub device: DeviceKey,
    pub kind: DeviceKind,
    pub caps: Caps,
    pub issued_at: u64,
    /// `None` = never.
    pub expires_at: Option<u64>,
    pub name: String,
    pub signature: [u8; 64],
}

/// A device's fields before the user key signs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertRequest {
    pub device: DeviceKey,
    pub kind: DeviceKind,
    pub caps: Caps,
    pub name: String,
}

/// Cuts a name to [`MAX_NAME`] bytes on a character boundary.
pub fn clip_name(name: &str) -> String {
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_string()
}

impl DeviceCert {
    /// Signs `req` with the user key. The name is clipped to 32 bytes.
    pub fn issue(user: &UserKey, req: &CertRequest, issued_at: u64, expires_at: Option<u64>) -> Result<Self, Error> {
        if req.device == user.id().0 {
            return Err(Error::Malformed("certificate for the user key"));
        }
        VerifyingKey::from_bytes(&req.device).map_err(|_| Error::Malformed("device key"))?;
        if expires_at == Some(0) {
            return Err(Error::Malformed("expires_at 0"));
        }
        let mut cert = DeviceCert {
            user: user.id(),
            device: req.device,
            kind: req.kind,
            caps: req.caps,
            issued_at,
            expires_at,
            name: clip_name(&req.name),
            signature: [0; 64],
        };
        cert.signature = user.sign(&[CERT_CONTEXT, &cert.body()].concat());
        Ok(cert)
    }

    /// The signed bytes after the context: everything but `sig`.
    pub fn body(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(MAX_CERT);
        b.push(CERT_VERSION);
        b.extend_from_slice(&self.user.0);
        b.extend_from_slice(&self.device);
        b.push(self.kind.byte());
        b.extend_from_slice(&self.caps.0.to_le_bytes());
        b.extend_from_slice(&self.issued_at.to_le_bytes());
        b.extend_from_slice(&self.expires_at.unwrap_or(0).to_le_bytes());
        b.push(self.name.len() as u8);
        b.extend_from_slice(self.name.as_bytes());
        b
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.signature);
        b
    }

    /// Decodes and checks the signature against the user key it names.
    /// Whether that user is the one you expect is yours to check.
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let ver = *b.first().ok_or(Error::Malformed("empty certificate"))?;
        if ver != CERT_VERSION {
            return Err(Error::Version(ver));
        }
        if b.len() < MIN_CERT || b.len() > MAX_CERT {
            return Err(Error::Malformed("certificate length"));
        }
        let name_len = b[NAME_AT - 1] as usize;
        if name_len > MAX_NAME || b.len() != MIN_CERT + name_len {
            return Err(Error::Malformed("certificate name length"));
        }
        let name = std::str::from_utf8(&b[NAME_AT..NAME_AT + name_len])
            .map_err(|_| Error::Malformed("certificate name"))?
            .to_string();
        let expires = u64_at(b, 78);
        let cert = DeviceCert {
            user: UserId(key_at(b, 1)),
            device: key_at(b, 33),
            kind: DeviceKind::from_byte(b[65]),
            caps: Caps(u32_at(b, 66)),
            issued_at: u64_at(b, 70),
            expires_at: (expires != 0).then_some(expires),
            name,
            signature: b[NAME_AT + name_len..].try_into().expect("64"),
        };
        if cert.device == cert.user.0 {
            return Err(Error::Malformed("certificate for the user key"));
        }
        verify(&cert.user, CERT_CONTEXT, &b[..NAME_AT + name_len], &cert.signature)?;
        Ok(cert)
    }

    /// Not expired at `now` (unix seconds).
    pub fn is_live(&self, now: u64) -> bool {
        self.expires_at.is_none_or(|e| now < e)
    }
}

/// A verified revocation: the user key takes `device` out, for good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    pub user: UserId,
    pub device: DeviceKey,
    pub revoked_at: u64,
    pub signature: [u8; 64],
}

impl Revocation {
    pub fn issue(user: &UserKey, device: DeviceKey, revoked_at: u64) -> Self {
        let mut r = Revocation {
            user: user.id(),
            device,
            revoked_at,
            signature: [0; 64],
        };
        r.signature = user.sign(&[REVOKE_CONTEXT, &r.body()].concat());
        r
    }

    pub fn body(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(REVOCATION_LEN);
        b.push(CERT_VERSION);
        b.extend_from_slice(&self.user.0);
        b.extend_from_slice(&self.device);
        b.extend_from_slice(&self.revoked_at.to_le_bytes());
        b
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.body();
        b.extend_from_slice(&self.signature);
        b
    }

    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let ver = *b.first().ok_or(Error::Malformed("empty revocation"))?;
        if ver != CERT_VERSION {
            return Err(Error::Version(ver));
        }
        if b.len() != REVOCATION_LEN {
            return Err(Error::Malformed("revocation length"));
        }
        let r = Revocation {
            user: UserId(key_at(b, 1)),
            device: key_at(b, 33),
            revoked_at: u64_at(b, 65),
            signature: b[73..].try_into().expect("64"),
        };
        verify(&r.user, REVOKE_CONTEXT, &b[..73], &r.signature)?;
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::Seed;

    fn device(n: u8) -> DeviceKey {
        ed25519_dalek::SigningKey::from_bytes(&[n; 32])
            .verifying_key()
            .to_bytes()
    }

    #[test]
    fn cert_round_trip_and_tamper() {
        let user = Seed::from_bytes([7; 32]).user_key();
        let req = CertRequest {
            device: device(1),
            kind: DeviceKind::Remote,
            caps: Caps::REMOTE,
            name: "ARC".into(),
        };
        let cert = DeviceCert::issue(&user, &req, 1_800_000_000, None).unwrap();
        let b = cert.encode();
        assert_eq!(b.len(), MIN_CERT + 3);
        assert_eq!(DeviceCert::decode(&b).unwrap(), cert);
        for i in 0..b.len() {
            let mut t = b.clone();
            t[i] ^= 1;
            assert!(DeviceCert::decode(&t).is_err(), "flip at {i} accepted");
        }
        let long = CertRequest {
            name: "ééééééééééééééééééé".into(),
            ..req
        };
        let cert = DeviceCert::issue(&user, &long, 1, Some(2)).unwrap();
        assert!(cert.encode().len() <= MAX_CERT && MAX_CERT <= 200);
        assert_eq!(cert.name.len(), 32);
        assert!(cert.is_live(1) && !cert.is_live(2));
    }

    #[test]
    fn revocation_round_trip() {
        let user = Seed::from_bytes([7; 32]).user_key();
        let r = Revocation::issue(&user, device(1), 5);
        let b = r.encode();
        assert_eq!(b.len(), REVOCATION_LEN);
        assert_eq!(Revocation::decode(&b).unwrap(), r);
        let mut t = b.clone();
        t[70] ^= 1;
        assert_eq!(Revocation::decode(&t).unwrap_err(), Error::BadSignature);
    }
}
