//! The `IdentityRecord` (identity characteristic) and the ed25519 → X25519
//! conversions that tie a party's Noise static key to its ed25519 identity.
//!
//! Record: `ver u8 = 1 | ed25519_pk [32] | p256_pk [65] | ed_sig [64] |
//! p256_sig_len u8 | p256_sig DER`, ≤ 235 B. Both signatures cover
//! `"arc/identity/v1" ‖ ed25519_pk ‖ p256_pk`: `ed_sig` with the ed25519 key,
//! `p256_sig` (ECDSA-P256-SHA256) with the #CHRM-8 device key.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use p256::ecdsa::signature::Verifier as _;
use sha2::{Digest, Sha512};

use crate::{Error, Result};

pub const DOMAIN: &[u8] = b"arc/identity/v1";
/// Uncompressed SEC1 P-256 point (`0x04 ‖ x ‖ y`).
pub const P256_PK_LEN: usize = 65;
/// The longest DER ECDSA-P256 signature.
pub const MAX_P256_SIG: usize = 72;
const FIXED_LEN: usize = 1 + 32 + P256_PK_LEN + 64 + 1;
pub const MAX_RECORD: usize = FIXED_LEN + MAX_P256_SIG;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityRecord {
    pub ed25519_pk: [u8; 32],
    pub p256_pk: [u8; P256_PK_LEN],
    pub ed_sig: [u8; 64],
    /// DER.
    pub p256_sig: Vec<u8>,
}

/// The bytes both signatures cover.
pub fn signed_bytes(ed25519_pk: &[u8; 32], p256_pk: &[u8; P256_PK_LEN]) -> Vec<u8> {
    [DOMAIN, ed25519_pk, p256_pk].concat()
}

impl IdentityRecord {
    /// Builds and signs a record from the ed25519 seed and the P-256 secret
    /// scalar (big-endian). ECDSA is RFC 6979 deterministic, Ed25519 is
    /// deterministic, so the record is a pure function of the two keys.
    pub fn sign(ed25519_seed: &[u8; 32], p256_sk: &[u8; 32]) -> Result<Self> {
        let ed = SigningKey::from_bytes(ed25519_seed);
        let ed25519_pk = ed.verifying_key().to_bytes();
        let p256 = p256::ecdsa::SigningKey::from_slice(p256_sk).map_err(|_| Error::BadKey("p256 secret"))?;
        let p256_pk = p256_pk_bytes(p256.verifying_key());
        let msg = signed_bytes(&ed25519_pk, &p256_pk);
        let ed_sig = ed.sign(&msg).to_bytes();
        let sig: p256::ecdsa::Signature = p256::ecdsa::signature::Signer::sign(&p256, &msg);
        let p256_sig = sig.to_der().as_bytes().to_vec();
        Ok(IdentityRecord {
            ed25519_pk,
            p256_pk,
            ed_sig,
            p256_sig,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(FIXED_LEN + self.p256_sig.len());
        v.push(crate::PROTO_VERSION);
        v.extend_from_slice(&self.ed25519_pk);
        v.extend_from_slice(&self.p256_pk);
        v.extend_from_slice(&self.ed_sig);
        v.push(self.p256_sig.len() as u8);
        v.extend_from_slice(&self.p256_sig);
        v
    }

    /// Parses (does not verify; call [`IdentityRecord::verify`]).
    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() < FIXED_LEN {
            return Err(Error::Malformed("identity record"));
        }
        if b[0] != crate::PROTO_VERSION {
            return Err(Error::Version(b[0]));
        }
        let sig_len = b[FIXED_LEN - 1] as usize;
        if sig_len > MAX_P256_SIG || b.len() != FIXED_LEN + sig_len {
            return Err(Error::Malformed("identity record"));
        }
        let mut at = 1;
        let mut take = |n: usize| {
            let s = &b[at..at + n];
            at += n;
            s
        };
        Ok(IdentityRecord {
            ed25519_pk: take(32).try_into().unwrap(),
            p256_pk: take(P256_PK_LEN).try_into().unwrap(),
            ed_sig: take(64).try_into().unwrap(),
            p256_sig: b[FIXED_LEN..].to_vec(),
        })
    }

    /// Checks both signatures (Ed25519 strict, ECDSA-P256-SHA256 over DER).
    pub fn verify(&self) -> Result<()> {
        let msg = signed_bytes(&self.ed25519_pk, &self.p256_pk);
        let ed = VerifyingKey::from_bytes(&self.ed25519_pk).map_err(|_| Error::BadKey("ed25519 public"))?;
        ed.verify_strict(&msg, &Signature::from_bytes(&self.ed_sig))
            .map_err(|_| Error::BadSignature("identity ed25519"))?;
        let p256 =
            p256::ecdsa::VerifyingKey::from_sec1_bytes(&self.p256_pk).map_err(|_| Error::BadKey("p256 public"))?;
        let sig =
            p256::ecdsa::Signature::from_der(&self.p256_sig).map_err(|_| Error::Malformed("identity p256 sig"))?;
        p256.verify(&msg, &sig)
            .map_err(|_| Error::BadSignature("identity p256"))
    }
}

fn p256_pk_bytes(vk: &p256::ecdsa::VerifyingKey) -> [u8; P256_PK_LEN] {
    vk.to_sec1_point(false)
        .as_bytes()
        .try_into()
        .expect("uncompressed P-256 point is 65 B")
}

/// The ed25519 public key for a seed.
pub fn ed25519_pk(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// libsodium `crypto_sign_ed25519_pk_to_curve25519`: the Montgomery u of the
/// Edwards point. Rejects what libsodium rejects: non-points, small-order
/// points and points outside the prime-order subgroup.
pub fn ed25519_pk_to_x25519(pk: &[u8; 32]) -> Result<[u8; 32]> {
    let vk = VerifyingKey::from_bytes(pk).map_err(|_| Error::BadKey("ed25519 public"))?;
    if vk.is_weak() || !vk.to_edwards().is_torsion_free() {
        return Err(Error::BadKey("ed25519 public"));
    }
    Ok(vk.to_montgomery().to_bytes())
}

/// libsodium `crypto_sign_ed25519_sk_to_curve25519` from the 32-byte seed:
/// `clamp(SHA-512(seed)[0..32])`.
pub fn ed25519_sk_to_x25519(seed: &[u8; 32]) -> [u8; 32] {
    let h = Sha512::digest(seed);
    let mut sk: [u8; 32] = h[..32].try_into().unwrap();
    sk[0] &= 248;
    sk[31] &= 127;
    sk[31] |= 64;
    sk
}

#[cfg(test)]
mod tests {
    use super::*;
    use curve25519_dalek::MontgomeryPoint;

    #[test]
    fn x25519_pair_matches() {
        for i in 0..8u8 {
            let seed = [i.wrapping_mul(37); 32];
            let sk = ed25519_sk_to_x25519(&seed);
            let pk = ed25519_pk_to_x25519(&ed25519_pk(&seed)).unwrap();
            assert_eq!(MontgomeryPoint::mul_base_clamped(sk).to_bytes(), pk);
        }
    }

    #[test]
    fn rejects_small_order() {
        let mut identity = [0u8; 32];
        identity[0] = 1; // the Edwards identity point
        assert!(ed25519_pk_to_x25519(&identity).is_err());
    }

    #[test]
    fn record_roundtrip_and_tamper() {
        let r = IdentityRecord::sign(&[1; 32], &[2; 32]).unwrap();
        let b = r.encode();
        assert!(b.len() <= MAX_RECORD);
        let d = IdentityRecord::decode(&b).unwrap();
        assert_eq!(d, r);
        d.verify().unwrap();
        let mut t = d.clone();
        t.p256_pk = IdentityRecord::sign(&[1; 32], &[3; 32]).unwrap().p256_pk;
        assert!(t.verify().is_err());
        assert!(IdentityRecord::decode(&b[..b.len() - 1]).is_err());
    }
}
