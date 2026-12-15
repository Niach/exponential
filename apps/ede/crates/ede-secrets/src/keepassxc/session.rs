//! One encrypted session with KeePassXC: `change-public-keys` in clear, then
//! every message sealed with NaCl `crypto_box` (X25519, XSalsa20-Poly1305)
//! under a fresh random nonce. KeePassXC answers with the request's nonce + 1
//! (little-endian increment), outside and inside the sealed part; an answer
//! with any other nonce (a replay, a stale or forged answer) is refused.
//! Notifications (`database-locked`, `database-unlocked`) may arrive before
//! an answer and are skipped by their `action`.
//!
//! Our secret key lives only for the exchange; the precomputed box key
//! zeroes itself on drop, as does every decrypted message ([`Plain`]).
//! Errors are static texts: a parser's message can quote the input, and the
//! input may be a value.

use std::{io, time::Duration};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use crypto_box::{
    aead::{rand_core::RngCore, Aead, OsRng},
    Nonce, PublicKey, SalsaBox, SecretKey,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::transport::Transport;
use crate::adapter::{BackendId, SinkError};

pub const NONCE_LEN: usize = 24;

/// Where the session's randomness comes from: the OS, or a fixed stream in a
/// test that pins exact bytes. Draw order: our secret key (32), the
/// exchange's nonce (24), the client id (24), then one nonce (24) per sealed
/// request; `associate` draws its identity key (32) before its nonce.
pub trait Entropy: Send {
    fn fill(&mut self, out: &mut [u8]);
}

/// The operating system's random source.
#[derive(Debug, Default)]
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&mut self, out: &mut [u8]) {
        OsRng.fill_bytes(out);
    }
}

/// A decrypted message: zeroed when it drops.
pub(crate) type Plain = Zeroizing<Vec<u8>>;

/// Why a step failed, without any value in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    /// The socket is not there or nobody listens.
    NotRunning,
    Io(io::ErrorKind),
    /// KeePassXC's answer broke the protocol (static text only).
    Protocol(&'static str),
    /// KeePassXC answered with an `errorCode`.
    Answer(u32),
    /// The store has no association at all.
    NoAssociation,
    /// The active database has no association in the store.
    ActiveUnknown,
    Store(String),
    /// The backend is not the active database (for a list).
    Inactive,
    /// `get-database-entries` is off (the setting, error 19) or unknown
    /// (before 2.8.0, error 12).
    ListOff,
    ListTooOld,
    NotFound,
    /// Not found, and the backend is not in front: maybe only not searched.
    NotFoundInactive,
    /// Not a UUID this backend listed as its own.
    Unknown,
    /// The UUID is listed by more than one backend.
    Ambiguous,
    /// The person cancelled KeePassXC's dialog (error 22).
    Cancelled,
    NoUrl,
    NoTotp,
    Sink(SinkError),
    BadRequest(&'static str),
    AlreadyAssociated(BackendId),
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Self::NotRunning,
            kind => Self::Io(kind),
        }
    }
}

/// `sodium_increment`: the nonce as a little-endian number, plus one.
pub fn increment_nonce(nonce: &[u8; NONCE_LEN]) -> [u8; NONCE_LEN] {
    let mut out = *nonce;
    for b in out.iter_mut() {
        let (sum, carry) = b.overflowing_add(1);
        *b = sum;
        if !carry {
            break;
        }
    }
    out
}

const CHANGE_PUBLIC_KEYS: &str = "change-public-keys";
const NOTIFICATIONS: [&str; 2] = ["database-locked", "database-unlocked"];
/// Notifications skipped while waiting for one answer before giving up.
const MAX_SKIPPED: usize = 64;

#[derive(Serialize)]
struct KeyExchange<'a> {
    action: &'a str,
    #[serde(rename = "publicKey")]
    public_key: &'a str,
    nonce: &'a str,
    #[serde(rename = "clientID")]
    client_id: &'a str,
}

#[derive(Serialize)]
struct Sealed<'a> {
    action: &'a str,
    message: &'a str,
    nonce: &'a str,
    #[serde(rename = "clientID")]
    client_id: &'a str,
}

/// An answer's clear part: never a value (that is only in `message`).
#[derive(Deserialize)]
struct Outer {
    action: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default, rename = "publicKey")]
    public_key: Option<String>,
    #[serde(default)]
    success: Option<serde_json::Value>,
    #[serde(default, rename = "errorCode")]
    error_code: Option<serde_json::Value>,
}

/// The fields every sealed answer carries besides its own.
#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    success: Option<serde_json::Value>,
}

fn succeeded(success: &Option<serde_json::Value>) -> bool {
    matches!(success, Some(serde_json::Value::String(s)) if s == "true") || matches!(success, Some(serde_json::Value::Bool(true)))
}

pub(crate) fn error_code(v: &serde_json::Value) -> u32 {
    match v {
        serde_json::Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(u32::MAX),
        serde_json::Value::String(s) => s.parse().unwrap_or(u32::MAX),
        _ => u32::MAX,
    }
}

/// Serializes into a buffer of exactly the right size, so it never grows and
/// leaves an unzeroed copy behind.
pub(crate) fn to_plain(message: &impl Serialize) -> Result<Plain, Fail> {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, message).map_err(|_| Fail::Protocol("a request did not serialize"))?;
    let mut plain = Zeroizing::new(Vec::with_capacity(count.0));
    serde_json::to_writer(&mut *plain, message).map_err(|_| Fail::Protocol("a request did not serialize"))?;
    Ok(plain)
}

/// The next answer to `action`, notifications skipped; an `errorCode`
/// answer is [`Fail::Answer`].
fn receive(transport: &mut dyn Transport, action: &str, wait: Duration) -> Result<Outer, Fail> {
    for _ in 0..MAX_SKIPPED {
        let bytes = transport.receive(wait)?;
        let outer: Outer = serde_json::from_slice(&bytes).map_err(|_| Fail::Protocol("KeePassXC's answer is not a protocol message"))?;
        if outer.action != action && NOTIFICATIONS.contains(&outer.action.as_str()) {
            continue;
        }
        if outer.action != action {
            return Err(Fail::Protocol("KeePassXC answered another request"));
        }
        if let Some(code) = &outer.error_code {
            return Err(Fail::Answer(error_code(code)));
        }
        return Ok(outer);
    }
    Err(Fail::Protocol("KeePassXC sent only notifications"))
}

fn decode_nonce(text: &str) -> Option<[u8; NONCE_LEN]> {
    B64.decode(text).ok()?.try_into().ok()
}

pub(crate) struct Session {
    sbox: SalsaBox,
    /// Our public key, base64 (`associate` sends it again).
    public: String,
    client_id: String,
}

impl Session {
    /// The key exchange.
    pub(crate) fn open(transport: &mut dyn Transport, entropy: &mut dyn Entropy, wait: Duration) -> Result<Self, Fail> {
        let mut seed = Zeroizing::new([0u8; 32]);
        entropy.fill(&mut seed[..]);
        let secret = SecretKey::from(*seed);
        let public = B64.encode(secret.public_key().as_bytes());
        let mut nonce = [0u8; NONCE_LEN];
        entropy.fill(&mut nonce);
        let mut id = [0u8; NONCE_LEN];
        entropy.fill(&mut id);
        let client_id = B64.encode(id);

        let request = KeyExchange { action: CHANGE_PUBLIC_KEYS, public_key: &public, nonce: &B64.encode(nonce), client_id: &client_id };
        transport.send(&serde_json::to_vec(&request).map_err(|_| Fail::Protocol("a request did not serialize"))?)?;
        let answer = receive(transport, CHANGE_PUBLIC_KEYS, wait)?;
        if answer.nonce.as_deref().and_then(decode_nonce) != Some(increment_nonce(&nonce)) {
            return Err(Fail::Protocol("the key exchange's answer has the wrong nonce"));
        }
        if !succeeded(&answer.success) {
            return Err(Fail::Protocol("KeePassXC refused the key exchange"));
        }
        let server: [u8; 32] = answer.public_key.as_deref().and_then(|k| B64.decode(k).ok()).and_then(|k| k.try_into().ok()).ok_or(Fail::Protocol("KeePassXC's public key is not 32 bytes"))?;
        let sbox = SalsaBox::new(&PublicKey::from(server), &secret);
        Ok(Self { sbox, public, client_id })
    }

    pub(crate) fn public_key(&self) -> &str {
        &self.public
    }

    /// One sealed request and its answer, decrypted, its nonces checked and
    /// its `success` confirmed.
    pub(crate) fn call(&self, transport: &mut dyn Transport, entropy: &mut dyn Entropy, action: &str, message: &impl Serialize, wait: Duration) -> Result<Plain, Fail> {
        let plain = to_plain(message)?;
        let mut nonce = [0u8; NONCE_LEN];
        entropy.fill(&mut nonce);
        let sealed = self.sbox.encrypt(Nonce::from_slice(&nonce), &plain[..]).map_err(|_| Fail::Protocol("sealing failed"))?;
        drop(plain);
        let request = Sealed { action, message: &B64.encode(sealed), nonce: &B64.encode(nonce), client_id: &self.client_id };
        transport.send(&serde_json::to_vec(&request).map_err(|_| Fail::Protocol("a request did not serialize"))?)?;

        let answer = receive(transport, action, wait)?;
        let expected = increment_nonce(&nonce);
        if answer.nonce.as_deref().and_then(decode_nonce) != Some(expected) {
            return Err(Fail::Protocol("the answer's nonce is not the request's + 1"));
        }
        let sealed = answer.message.as_deref().and_then(|m| B64.decode(m).ok()).ok_or(Fail::Protocol("the answer is not sealed"))?;
        let plain: Plain = Zeroizing::new(self.sbox.decrypt(Nonce::from_slice(&expected), &sealed[..]).map_err(|_| Fail::Protocol("the answer does not open with the session's key"))?);
        let envelope: Envelope = serde_json::from_slice(&plain).map_err(|_| Fail::Protocol("the sealed answer is not JSON"))?;
        if envelope.nonce.as_deref().and_then(decode_nonce) != Some(expected) {
            return Err(Fail::Protocol("the sealed answer's nonce is not the request's + 1"));
        }
        if !succeeded(&envelope.success) {
            return Err(Fail::Protocol("KeePassXC's answer did not succeed"));
        }
        Ok(plain)
    }
}
