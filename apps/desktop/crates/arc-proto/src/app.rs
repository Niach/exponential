//! What the user signs so that an ARC keeps an app or drops it (amendments
//! 32): the `m` of LOCAL `app.begin`, a CBOR map `{1: the ARC's ed25519_pk,
//! 2: 1 install | 2 remove, 3: id, 4: version, 5: size, 6: SHA-256}`, a
//! removal only 1–3. `sig` is the user key's ed25519 over
//! `"arc/app/v1" ‖ m`, over the very bytes that are sent.

use ciborium::Value;
use sha2::{Digest, Sha256};

use crate::cbor::{self, text, uint};
use crate::{Error, Result};

pub const DOMAIN: &[u8] = b"arc/app/v1";
pub const MAX_ID: usize = 32;
/// The largest app file, in bytes.
pub const MAX_SIZE: usize = 16 * 1024;
/// The most bytes in one `app.part`.
pub const MAX_PART: usize = 960;

/// `m` for an app file. `id`: 1–32 of `a-z 0-9 -`.
pub fn install(arc_pk: &[u8; 32], id: &str, version: u32, file: &[u8]) -> Result<Vec<u8>> {
    if file.is_empty() || file.len() > MAX_SIZE {
        return Err(Error::TooLarge(file.len()));
    }
    let mut m = head(arc_pk, 1, id)?;
    m.push((uint(4), uint(version as u64)));
    m.push((uint(5), uint(file.len() as u64)));
    m.push((uint(6), Value::Bytes(Sha256::digest(file).to_vec())));
    Ok(cbor::to_bytes(&Value::Map(m)))
}

/// `m` for taking an app away.
pub fn remove(arc_pk: &[u8; 32], id: &str) -> Result<Vec<u8>> {
    Ok(cbor::to_bytes(&Value::Map(head(arc_pk, 2, id)?)))
}

fn head(arc_pk: &[u8; 32], what: u64, id: &str) -> Result<Vec<(Value, Value)>> {
    let ok = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    if id.is_empty() || id.len() > MAX_ID || !id.bytes().all(ok) {
        return Err(Error::Malformed("app id"));
    }
    Ok(vec![
        (uint(1), Value::Bytes(arc_pk.to_vec())),
        (uint(2), uint(what)),
        (uint(3), text(id)),
    ])
}

/// The bytes the user key signs.
pub fn signed_bytes(m: &[u8]) -> Vec<u8> {
    [DOMAIN, m].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_an_arc_takes_is_built() {
        let pk = [7; 32];
        assert!(install(&pk, "focus", 1, &[b'x'; MAX_SIZE]).is_ok());
        assert!(install(&pk, "focus", 1, &[b'x'; MAX_SIZE + 1]).is_err());
        assert!(install(&pk, "focus", 1, b"").is_err());
        assert!(remove(&pk, &"x".repeat(MAX_ID)).is_ok());
        for id in ["", "Focus", "a b", "ä", &"x".repeat(MAX_ID + 1)] {
            assert!(remove(&pk, id).is_err(), "{id}");
        }
    }
}
