//! The user: one 32-byte seed, written as 24 words, and the user key made
//! from it.
//!
//! Ported from Rerusted's `identity::user` (github.com/Niach/rerusted
//! `crates/identity/src/user.rs` at eba1129) with the same formulas, so the
//! same 24 words name the same user in Rerusted and here (its `user-v1`
//! vectors are replayed in `tests/fixtures.rs`):
//!
//! ```text
//! words    = BIP39, English list: the 256 bits of the seed, then the first
//!            8 bits of SHA-256(seed), cut into 24 groups of 11 bits
//! user key = Ed25519, secret (seed) = SHA-256("rerusted/user/1" ‖ seed)
//! user id  = the user key's public key, 32 bytes
//! ```
//!
//! The words are another spelling of the seed: BIP39's PBKDF2 stretch is not
//! used. Nothing here stores or prints the seed.

use std::fmt;
use std::sync::OnceLock;

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

use crate::UserId;

const USER_CONTEXT: &[u8] = b"rerusted/user/1";

/// The number of words a seed is written as.
pub const WORDS: usize = 24;

fn list() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| include_str!("english.txt").lines().collect())
}

/// Why a phrase is not a seed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WordsError {
    #[error("{0} words instead of 24")]
    Count(usize),
    #[error("word {} is not in the list", .0 + 1)]
    Unknown(usize),
    #[error("the words do not fit together")]
    Checksum,
}

/// The 32 bytes a user is. Whoever holds them is the user.
#[derive(Clone, PartialEq, Eq)]
pub struct Seed([u8; 32]);

impl fmt::Debug for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Seed(…)")
    }
}

impl Seed {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the system has a random source");
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn bits(&self) -> [u8; 33] {
        let mut bits = [0u8; 33];
        bits[..32].copy_from_slice(&self.0);
        bits[32] = Sha256::digest(self.0)[0];
        bits
    }

    pub fn words(&self) -> [&'static str; WORDS] {
        let bits = self.bits();
        let list = list();
        std::array::from_fn(|word| {
            let index = (0..11).fold(0usize, |index, bit| {
                let at = word * 11 + bit;
                (index << 1) | usize::from((bits[at / 8] >> (7 - at % 8)) & 1)
            });
            list[index]
        })
    }

    /// The 24 words, separated by single spaces.
    pub fn phrase(&self) -> String {
        self.words().join(" ")
    }

    /// Reads 24 words back: any white space between them, any case.
    pub fn from_words(phrase: &str) -> Result<Self, WordsError> {
        let words: Vec<String> = phrase.split_whitespace().map(str::to_ascii_lowercase).collect();
        if words.len() != WORDS {
            return Err(WordsError::Count(words.len()));
        }
        let list = list();
        let mut bits = [0u8; 33];
        for (word, text) in words.iter().enumerate() {
            let index = list
                .binary_search(&text.as_str())
                .map_err(|_| WordsError::Unknown(word))?;
            for bit in 0..11 {
                if (index >> (10 - bit)) & 1 == 1 {
                    let at = word * 11 + bit;
                    bits[at / 8] |= 1 << (7 - at % 8);
                }
            }
        }
        let seed = Self(bits[..32].try_into().expect("32 of 33 bytes"));
        if seed.bits()[32] != bits[32] {
            return Err(WordsError::Checksum);
        }
        Ok(seed)
    }

    pub fn user_key(&self) -> UserKey {
        UserKey(SigningKey::from_bytes(
            &Sha256::new()
                .chain_update(USER_CONTEXT)
                .chain_update(self.0)
                .finalize()
                .into(),
        ))
    }
}

/// The user's signing key: it signs device certificates, revocations and the
/// apps the user's phone puts on an ARC, nothing else. Held only by the devices the user approves others with.
pub struct UserKey(SigningKey);

impl fmt::Debug for UserKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UserKey({:?})", self.id())
    }
}

impl UserKey {
    pub fn id(&self) -> UserId {
        UserId(self.0.verifying_key().to_bytes())
    }

    pub(crate) fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.0.sign(msg).to_bytes()
    }
}
