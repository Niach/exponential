//! Scan to connect (#ARC-18, amendments 11).
//!
//! The ARC shows a QR code with a web link,
//! `https://agentremotecontrols.com/a#1<base64url(ed_pk[32] ‖ secret[16])>`:
//! - `ed_pk` = the ARC's ed25519 identity; the phone pins it (the Noise
//!   static must be its X25519 form, the IdentityRecord must carry it).
//! - `secret` = 128 fresh random bits per QR, single use, valid 3 minutes.
//!
//! While the QR shows, the ARC advertises service data on the ARC service
//! UUID, 4 bytes [`tag`] = `BLAKE2b-512(secret)[0..4]`, so the phone finds
//! that ARC among several. After the Noise handshake the phone's first
//! transport message is `PAIR` ([`crate::sealed::Sealed::Pair`]) with
//! [`proof`] = keyed BLAKE2b-256(key = secret, msg = handshake hash): only
//! someone who saw the screen can make it, and it is bound to this session.

use blake2::digest::{Digest, KeyInit, Mac};
use blake2::{Blake2b512, Blake2bMac};

use crate::{Error, Result};

/// Everything before the version character.
pub const LINK_PREFIX: &str = "https://agentremotecontrols.com/a#";
/// The link format this crate reads and writes (the fragment's first character).
pub const LINK_VERSION: char = '1';
pub const SECRET_LEN: usize = 16;
pub const TAG_LEN: usize = 4;
pub const PROOF_LEN: usize = 32;

/// What the QR code carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrLink {
    pub ed25519_pk: [u8; 32],
    pub secret: [u8; SECRET_LEN],
}

impl QrLink {
    /// The link as the ARC encodes it (99 characters).
    pub fn encode(&self) -> String {
        let mut b = Vec::with_capacity(48);
        b.extend_from_slice(&self.ed25519_pk);
        b.extend_from_slice(&self.secret);
        format!("{LINK_PREFIX}{LINK_VERSION}{}", b64url_encode(&b))
    }

    /// Reads a scanned or opened link. Accepts `http` or `https`, any case
    /// in the scheme and host, an optional `www.`, and trailing `=` padding;
    /// everything else must match exactly. A known link with another
    /// version character is [`Error::Version`] (the app is too old).
    pub fn parse(link: &str) -> Result<Self> {
        const W: &str = "ARC link";
        let link = link.trim();
        let rest = strip_prefix_ci(link, "https://")
            .or_else(|| strip_prefix_ci(link, "http://"))
            .ok_or(Error::Malformed(W))?;
        let rest = strip_prefix_ci(rest, "www.").unwrap_or(rest);
        let rest = strip_prefix_ci(rest, "agentremotecontrols.com").ok_or(Error::Malformed(W))?;
        let fragment = rest.strip_prefix("/a#").ok_or(Error::Malformed(W))?;
        let mut chars = fragment.chars();
        let version = chars.next().ok_or(Error::Malformed(W))?;
        if version != LINK_VERSION {
            return Err(match version.to_digit(36) {
                Some(v) => Error::Version(v as u8),
                None => Error::Malformed(W),
            });
        }
        let body = b64url_decode(chars.as_str().trim_end_matches('=')).ok_or(Error::Malformed(W))?;
        if body.len() != 32 + SECRET_LEN {
            return Err(Error::Malformed(W));
        }
        let ed25519_pk: [u8; 32] = body[..32].try_into().expect("32");
        // Not a curve point: no ARC has this key.
        crate::identity::ed25519_pk_to_x25519(&ed25519_pk).map_err(|_| Error::BadKey("link ed25519_pk"))?;
        Ok(QrLink {
            ed25519_pk,
            secret: body[32..].try_into().expect("16"),
        })
    }

    /// The service data the ARC advertises while this QR shows.
    pub fn tag(&self) -> [u8; TAG_LEN] {
        tag(&self.secret)
    }

    /// The ARC's name, as both screens and the advert show it.
    pub fn name(&self) -> String {
        arc_name(&self.ed25519_pk)
    }
}

/// `BLAKE2b-512(secret)[0..4]` (unkeyed, 64-byte output, then truncated).
pub fn tag(secret: &[u8; SECRET_LEN]) -> [u8; TAG_LEN] {
    let h = Blake2b512::digest(secret);
    h[..TAG_LEN].try_into().expect("4")
}

/// The PAIR proof: keyed BLAKE2b with a 32-byte output, key = `secret`,
/// message = the Noise handshake hash `h` (64 B).
pub fn proof(secret: &[u8; SECRET_LEN], handshake_hash: &[u8]) -> [u8; PROOF_LEN] {
    let mut m = <Blake2bMac<blake2::digest::consts::U32> as KeyInit>::new_from_slice(secret).expect("16 B key");
    Mac::update(&mut m, handshake_hash);
    m.finalize().into_bytes().into()
}

/// Checks a PAIR proof in constant time (the ARC's side).
pub fn verify_proof(secret: &[u8; SECRET_LEN], handshake_hash: &[u8], proof: &[u8]) -> bool {
    let mut m = <Blake2bMac<blake2::digest::consts::U32> as KeyInit>::new_from_slice(secret).expect("16 B key");
    Mac::update(&mut m, handshake_hash);
    m.verify_slice(proof).is_ok()
}

/// `"ARC-"` + uppercase hex of `ed25519_pk[0..2]`, e.g. `ARC-7F3A`.
pub fn arc_name(ed25519_pk: &[u8; 32]) -> String {
    format!("ARC-{:02X}{:02X}", ed25519_pk[0], ed25519_pk[1])
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64url_encode(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for chunk in b.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &x)| n | (x as u32) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(B64URL[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// Unpadded base64url; `None` on any other character or a dangling bit.
fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = B64URL.iter().position(|&x| x == c)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // Leftover bits must be zero (one encoding per value).
    (acc == 0).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> QrLink {
        QrLink {
            ed25519_pk: crate::identity::ed25519_pk(&[7; 32]),
            secret: [9; 16],
        }
    }

    #[test]
    fn round_trip_and_length() {
        let l = link();
        let s = l.encode();
        assert_eq!(s.len(), 99, "{s}");
        assert_eq!(QrLink::parse(&s).unwrap(), l);
        assert_eq!(QrLink::parse(&format!("  {s}\n")).unwrap(), l);
        assert_eq!(QrLink::parse(&s.replace("https://", "HTTP://www.")).unwrap(), l);
        assert_eq!(
            QrLink::parse(&s.replace("agentremotecontrols", "AgentRemoteControls")).unwrap(),
            l
        );
    }

    #[test]
    fn rejects() {
        let s = link().encode();
        for bad in [
            String::new(),
            "https://example.com/a#1".into(),
            s.replace("/a#", "/b#"),
            s.replace("/a#", "/a?"),
            s.replace("agentremotecontrols.com", "agentremotecontrols.com.evil.io"),
            s[..s.len() - 1].to_string(),
            format!("{s}A"),
            s.replace("#1", "#1!"),
            "enet1abc".into(),
        ] {
            assert!(QrLink::parse(&bad).is_err(), "{bad}");
        }
        assert_eq!(QrLink::parse(&s.replace("#1", "#2")), Err(Error::Version(2)));
    }

    #[test]
    fn proof_checks() {
        let h = [3u8; 64];
        let p = proof(&[9; 16], &h);
        assert!(verify_proof(&[9; 16], &h, &p));
        assert!(!verify_proof(&[8; 16], &h, &p));
        assert!(!verify_proof(&[9; 16], &[4; 64], &p));
        assert!(!verify_proof(&[9; 16], &h, &p[..31]));
        assert_eq!(link().name().len(), 8);
    }

    #[test]
    fn base64url() {
        for n in 0..10 {
            let b: Vec<u8> = (0..n).map(|i| (i * 37 + 250) as u8).collect();
            assert_eq!(b64url_decode(&b64url_encode(&b)).unwrap(), b);
        }
        assert_eq!(b64url_encode(b"\xfb\xff"), "-_8");
        assert_eq!(b64url_decode("-_9"), None, "dangling bits");
    }
}
