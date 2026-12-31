//! ARC wire v1, the reference implementation (#ARC-3, spec: `docs/proto.md`).
//!
//! Every party (the ARC, a runner, the phone) codes against this crate and
//! the vectors in `fixtures/proto/*.json`; the firmware replays the same
//! vectors byte for byte. Product-neutral, no FFI, no I/O.
//!
//! Layers, bottom up:
//! - [`frame`]: one GATT value = one link fragment; fragmenter + reassembler.
//! - [`identity`]: the `IdentityRecord` the ARC serves on the identity
//!   characteristic, and the ed25519 → X25519 conversions.
//! - [`noise`]: `Noise_XX_25519_ChaChaPoly_BLAKE2b` with the CBOR payloads
//!   and the static-key binding check.
//! - [`transport`]: sealed messages with an explicit counter and a replay
//!   window.
//! - [`sealed`], [`local`], [`relay`]: what travels inside.
//! - [`voice_wire`]: the phone app's own voice messages to an endpoint
//!   (amendments 14).
//! - [`pairing`]: scan to connect, the QR link, its advert tag and the
//!   PAIR proof (#ARC-18).

pub mod app;
pub mod cbor;
pub mod frame;
pub mod identity;
pub mod local;
pub mod noise;
pub mod pairing;
pub mod relay;
pub mod sealed;
pub mod transport;
pub mod voice_wire;

pub use frame::{Fragmenter, Hello, Kind, Message, Reassembler};
pub use identity::{ed25519_pk_to_x25519, ed25519_sk_to_x25519, IdentityRecord};
pub use noise::{Established, HandshakePayload, Initiator, Responder};
pub use pairing::QrLink;
pub use transport::{Receiver, Sender, Transport};

/// The wire version this crate implements (HELLO `proto_ver`, IdentityRecord `ver`).
pub const PROTO_VERSION: u8 = 1;

/// Everything that can go wrong decoding or verifying ARC wire data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("truncated or malformed {0}")]
    Malformed(&'static str),
    #[error("unsupported version {0}")]
    Version(u8),
    #[error("fragment out of sequence, message dropped")]
    Gap,
    #[error("message too large: {0} B")]
    TooLarge(usize),
    #[error("bad signature on {0}")]
    BadSignature(&'static str),
    #[error("invalid key: {0}")]
    BadKey(&'static str),
    #[error("noise: {0}")]
    Noise(String),
    #[error("peer static key does not match its ed25519 identity")]
    StaticMismatch,
    #[error("peer not trusted")]
    Untrusted,
    #[error("decryption failed")]
    Decrypt,
    #[error("replayed or too old counter {0}")]
    Replay(u64),
    #[error("counter exhausted")]
    CounterExhausted,
}

impl From<snow::Error> for Error {
    fn from(e: snow::Error) -> Self {
        Error::Noise(e.to_string())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
