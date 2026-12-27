//! A user's devices, peer to peer (#ARC-5; spec `docs/registry.md`,
//! vectors `fixtures/registry/*.json`).
//!
//! One user key, made from 24 words ([`words`]), signs a certificate per
//! device ([`cert`]): its ed25519 key (= its eNet endpoint id), kind,
//! capabilities, name, issue time and optional expiry. The user's devices
//! keep the list ([`Registry`]) in a signed eNet records space and take
//! devices out one at a time with revocations, which stick ([`net`]).
//! Pairing is by a scanned link ([`scan`]), a pasted `enet1…` ticket or BLE
//! ([`pair`]). With feature
//! `arc-proto`, [`noise`] is the Noise handshake's trust callback.
//!
//! Product-neutral: nothing here knows what a device is used for beyond its
//! [`Caps`].
//!
//! Where this departs from Rerusted's `identity` (which it ports the user
//! key and the 24 words from, formulas unchanged): there the user key signs
//! only the first device and later devices vouch for each other in a
//! certificate chain, revoked in each team's log. Here the user key signs
//! every certificate (held only by approving devices, e.g. phones), so a
//! certificate is one fixed ≤ 183 B record a firmware checks with one
//! Ed25519 verify, and revocations live in a last-writer-wins records space,
//! made sticky by the [`Registry`] rules.

pub mod cert;
pub mod net;
#[cfg(feature = "arc-proto")]
pub mod noise;
pub mod pair;
pub mod registry;
pub mod scan;
pub mod words;

use std::fmt;

pub use cert::{Caps, CertRequest, DeviceCert, DeviceKind, Revocation};
pub use net::{space_id, RegistryNode};
pub use pair::{accept_grant, compare_code, pairing_code, shown_name, Approver, Candidate, CandidateStep, PairMessage, PairRequest, Scanned};
pub use registry::{Change, DeviceEntry, Presence, Registry, Status};
pub use scan::{Answer, ScanLink, ScanRefusal, ScanWindow, ScannedOffer};
pub use words::{Seed, UserKey, WordsError};

/// A device's ed25519 public key (its eNet endpoint id).
pub type DeviceKey = [u8; 32];

/// A user: the user key's ed25519 public key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub [u8; 32]);

impl fmt::Debug for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UserId({}…)", &hex(&self.0)[..8])
    }
}

/// Why bytes are not a valid certificate, revocation or message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("malformed {0}")]
    Malformed(&'static str),
    #[error("unsupported version {0}")]
    Version(u8),
    #[error("bad signature")]
    BadSignature,
    #[error("signed by another user")]
    OtherUser,
    /// A message from a peer this device is not pairing with, or about
    /// something it did not ask for.
    #[error("not the device this one is pairing with")]
    NotAsked,
    #[error("refused: {0}")]
    Refused(Refusal),
    #[error("enet: {0}")]
    Net(String),
}

/// Why a device is not trusted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("no certificate presented")]
    NoCert,
    #[error("bad certificate: {0}")]
    BadCert(Box<Error>),
    #[error("certificate of another user")]
    OtherUser,
    #[error("certificate is for another key")]
    KeyMismatch,
    #[error("not a device of this user")]
    Unknown,
    #[error("revoked")]
    Revoked,
    #[error("certificate expired")]
    Expired,
    #[error("missing capability")]
    MissingCap,
}

impl From<enet_core::NetError> for Error {
    fn from(e: enet_core::NetError) -> Self {
        Error::Net(e.to_string())
    }
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
