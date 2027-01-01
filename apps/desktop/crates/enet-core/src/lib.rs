//! eNet: Exponential's shared p2p + end-to-end encrypted networking core,
//! built on iroh 1.x. Consumed by Exponential and spezl (natively, through
//! `exponential-net-ffi` on iOS/Android, and in the browser through
//! `exponential-net-wasm`).
//!
//! One [`Node`] = one iroh endpoint (identity = an ed25519 [`Identity`]) and
//! a router with one versioned ALPN per channel:
//! - chat ([`CHAT_ALPN`]): reliable, ordered, acknowledged messages;
//! - files (`iroh_blobs::ALPN`): content-addressed blobs (BLAKE3);
//! - records ([`GOSSIP_ALPN`] + [`RECORDS_SYNC_ALPN`]): signed last-writer-wins
//!   records per 32-byte space over iroh-gossip, with a pull sync on join;
//! - call ([`CALL_ALPN`]): opaque audio frames over QUIC datagrams;
//! - xfer (feature `xfer`, #FEED-295): a file or directory copied between
//!   two of one person's nodes, streamed, resumable, BLAKE3-checked per file.
//!
//! Plus [`push`]: sealed push payloads (X25519 + HKDF-SHA256 +
//! ChaCha20-Poly1305) for the push relay's `/push` API, and [`sealed`]:
//! session content sealed to a tree key over the same primitive (EXP-1458),
//! [`sealed_file`] + [`sealed_message`]: a chat's files sealed block by block,
//! and the messages and cards that carry their keys (EXP-2969),
//! and [`call_seal`]: a Voice call's audio and events sealed between two
//! holders of a chat's tree secret (EXP-1941). With `node`, [`wrap_sig`]: a
//! tree key wrap signed by the install that made it (EXP-1950; ed25519 is
//! the identity's, so it needs iroh).
//!
//! Every connection is QUIC/TLS 1.3 authenticated by the peers' ed25519 keys;
//! a relay only ever forwards ciphertext between endpoint ids. Incoming
//! connections are gated by the node's [`Access`] policy.
//!
//! Feature `node` (default) = everything above. Without it
//! (`--no-default-features`) the crate is [`push`], [`sealed`], [`sealed_file`],
//! [`sealed_message`] and [`call_seal`] alone on RustCrypto (no
//! iroh, no tokio): what a Notification Service Extension links.

#[cfg(feature = "node")]
mod access;
#[cfg(feature = "node")]
mod blobs;
#[cfg(feature = "node")]
mod call;
pub mod call_seal;
#[cfg(feature = "node")]
mod chat;
#[cfg(feature = "node")]
mod config;
mod error;
#[cfg(feature = "node")]
mod event;
#[cfg(feature = "node")]
mod identity;
#[cfg(feature = "node")]
mod links;
#[cfg(feature = "node")]
mod node;
pub mod push;
pub mod sealed;
pub mod sealed_file;
pub mod sealed_message;
#[cfg(feature = "node")]
mod records;
#[cfg(feature = "node")]
mod ticket;
#[cfg(feature = "node")]
mod util;
#[cfg(feature = "node")]
pub mod wrap_sig;
#[cfg(all(feature = "xfer", not(wasm_browser)))]
mod xfer;
#[cfg(feature = "node")]
pub mod install_trust;
/// #EXP-2123: install-trust.json `keyMaker` (no eNet needed: `coding` reads it).
pub mod key_maker;
/// #EXP-1950: install-trust.json `copy` (no eNet needed: the daemon's doctor row).
pub mod install_trust_copy {
    pub const NEW_INSTALL: &str = "New install";
    pub const RESET: &str = "Reset";
    pub const APPROVE: &str = "Approve";
    pub const REMOVE: &str = "Remove";
    pub const WAITING: &str = "Waiting for approval";
}

#[cfg(feature = "node")]
pub use access::Access;
#[cfg(feature = "node")]
pub use blobs::BlobRef;
#[cfg(feature = "node")]
pub use call::{CallId, CALL_ALPN};
#[cfg(feature = "node")]
pub use chat::{ChatMessage, ChatPath, CHAT_ALPN, MAX_CHAT_MESSAGE, MAX_CHAT_RUN};
#[cfg(feature = "node")]
pub use config::{NetConfig, RelayChoice, DEFAULT_RELAY_URL};
pub use error::{NetError, Result};
#[cfg(feature = "node")]
pub use event::{CallEndReason, Event};
#[cfg(feature = "node")]
pub use identity::{verify_endpoint_signature, Identity};
#[cfg(feature = "node")]
pub use links::PathKind;
#[cfg(feature = "node")]
pub use node::{Node, IDLE_TIMEOUT, KEEP_ALIVE, PATH_IDLE_TIMEOUT};
pub use push::{push_open, push_seal, PushKeypair};
#[cfg(feature = "node")]
pub use records::{Clock, Record, SpaceId, Synced, GOSSIP_ALPN, MAX_RECORD_KEY, MAX_RECORD_VALUE, RECORDS_SYNC_ALPN};
#[cfg(feature = "node")]
pub use ticket::{Ticket, TICKET_PREFIX};

#[cfg(all(feature = "xfer", not(wasm_browser)))]
pub use xfer::{
    build_manifest, retryable as xfer_retryable, safe_rel, PathFilter, XferEnd, XferFile, XferManifest, XferOffer, XferProgress, XferSummary, PART_SUFFIX,
    XFER_ALPN, XFER_PARALLEL,
};

/// Re-exported iroh types that appear in this crate's API.
#[cfg(feature = "node")]
pub use iroh::{EndpointAddr, EndpointId, RelayUrl, SecretKey};
