//! The handshake: `Noise_XX_25519_ChaChaPoly_BLAKE2b`, prologue
//! `"arc/noise/v1"`. The ARC initiates.
//!
//! - msg1 → `e` (empty payload)
//! - msg2 ← `e, ee, s, es`, payload [`HandshakePayload`] of the endpoint
//! - msg3 → `s, se`, payload [`HandshakePayload`] of the ARC
//!
//! Each side checks that the peer's Noise static equals the X25519 form of
//! the payload's ed25519 key, then asks its trust callback about that key.
//! After msg3 both sides hold a [`Transport`] from Split (`k1` ARC →
//! endpoint, `k2` endpoint → ARC).

use ciborium::Value;
use snow::{Builder, HandshakeState};
use zeroize::Zeroizing;

use crate::cbor;
use crate::identity::{ed25519_pk_to_x25519, ed25519_sk_to_x25519};
use crate::transport::Transport;
use crate::{Error, Result};

pub const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2b";
pub const PROLOGUE: &[u8] = b"arc/noise/v1";
const MAX_NOISE: usize = 65535;

/// The CBOR payload of msg2 and msg3: `{1: ed25519_pk (bstr 32), 2: cert
/// (bstr, optional until #ARC-5), 3: waits_for (uint or null, optional, msg3
/// only), 4: abilities (uint, a bit field, optional)}`.
/// Unknown keys are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakePayload {
    pub ed25519_pk: [u8; 32],
    pub cert: Option<Vec<u8>>,
    pub waits_for: WaitsFor,
    /// Amendments 31 (#ARC-115), key 4 bit 0: in msg3 the ARC takes screens
    /// inside the sealed session, in msg2 the endpoint sends them only there
    /// to an ARC that does. Said in the handshake, because nobody on the way
    /// can take it out there.
    pub sealed_screens: bool,
    /// Amendments 34 (#ARC-134), key 4 bit 1, msg3 only: the ARC paints
    /// pictures. They only travel inside the session, so it is never said
    /// (nor read) without `sealed_screens`.
    pub pictures: bool,
    /// Amendments 37 (#ARC-135), key 4 bit 2, in msg3: the ARC shows a
    /// question and all its options in full, and what doesn't fit scrolls.
    pub whole_asks: bool,
}

/// Key 4, bit 0: [`HandshakePayload::sealed_screens`].
const SEALED_SCREENS: u64 = 1;
/// Key 4, bit 1: [`HandshakePayload::pictures`].
const PICTURES: u64 = 2;
/// Key 4, bit 2: [`HandshakePayload::whole_asks`].
const WHOLE_ASKS: u64 = 4;

/// Which answer the ARC still waits for (amendments 30, #ARC-109).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WaitsFor {
    /// No key 3: an older ARC, or one that just restarted. A cancel that got
    /// lost doesn't come again.
    #[default]
    Unsaid,
    /// `null`: for none.
    Nothing,
    Turn(u32),
}

impl HandshakePayload {
    pub fn encode(&self) -> Vec<u8> {
        let mut m = vec![(cbor::uint(1), Value::Bytes(self.ed25519_pk.to_vec()))];
        if let Some(c) = &self.cert {
            m.push((cbor::uint(2), Value::Bytes(c.clone())));
        }
        match self.waits_for {
            WaitsFor::Unsaid => {}
            WaitsFor::Nothing => m.push((cbor::uint(3), Value::Null)),
            WaitsFor::Turn(turn) => m.push((cbor::uint(3), cbor::uint(turn.into()))),
        }
        let abilities = match (self.sealed_screens, self.pictures) {
            (_, true) => SEALED_SCREENS | PICTURES,
            (true, false) => SEALED_SCREENS,
            (false, false) => 0,
        } | if self.whole_asks { WHOLE_ASKS } else { 0 };
        if abilities != 0 {
            m.push((cbor::uint(4), cbor::uint(abilities)));
        }
        cbor::to_bytes(&Value::Map(m))
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        const W: &str = "handshake payload";
        let v = cbor::from_bytes(b, W)?;
        let m = cbor::map(&v, W)?;
        let ed25519_pk = cbor::key32(cbor::get_int(m, 1).ok_or(Error::Malformed(W))?, W)?;
        let cert = match cbor::get_int(m, 2) {
            None | Some(Value::Null) => None,
            Some(Value::Bytes(c)) => Some(c.clone()),
            Some(_) => return Err(Error::Malformed(W)),
        };
        let waits_for = match cbor::get_int(m, 3) {
            None => WaitsFor::Unsaid,
            Some(Value::Null) => WaitsFor::Nothing,
            Some(Value::Integer(n)) => WaitsFor::Turn(u32::try_from(*n).map_err(|_| Error::Malformed(W))?),
            Some(_) => return Err(Error::Malformed(W)),
        };
        // Later bits and forms are not ours to refuse.
        let abilities = match cbor::get_int(m, 4) {
            Some(Value::Integer(n)) => u64::try_from(*n).unwrap_or(0),
            _ => 0,
        };
        Ok(HandshakePayload {
            ed25519_pk,
            cert,
            waits_for,
            // Pictures imply sealed screens, whoever forgot to say so.
            sealed_screens: abilities & (SEALED_SCREENS | PICTURES) != 0,
            pictures: abilities & PICTURES != 0,
            whole_asks: abilities & WHOLE_ASKS != 0,
        })
    }
}

/// A finished handshake.
#[derive(Debug)]
pub struct Established {
    /// The peer's verified, trusted identity.
    pub peer: HandshakePayload,
    /// Noise `h` after msg3 (64 B, BLAKE2b): a channel binding.
    pub handshake_hash: [u8; 64],
    pub transport: Transport,
}

fn builder_state(seed: &[u8; 32], ephemeral: Option<&[u8; 32]>, initiator: bool) -> Result<HandshakeState> {
    let sk = Zeroizing::new(ed25519_sk_to_x25519(seed));
    let mut b = Builder::new(PATTERN.parse()?)
        .local_private_key(&sk[..])?
        .prologue(PROLOGUE)?;
    if let Some(e) = ephemeral {
        b = b.fixed_ephemeral_key_for_testing_only(e);
    }
    Ok(if initiator {
        b.build_initiator()?
    } else {
        b.build_responder()?
    })
}

fn write(hs: &mut HandshakeState, payload: &[u8]) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; MAX_NOISE];
    let n = hs.write_message(payload, &mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

fn read(hs: &mut HandshakeState, msg: &[u8]) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; MAX_NOISE];
    let n = hs.read_message(msg, &mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Decodes the peer's payload, checks its static key binding, asks `trust`.
fn check_peer(
    hs: &HandshakeState,
    payload: &[u8],
    trust: impl FnOnce(&HandshakePayload) -> bool,
) -> Result<HandshakePayload> {
    let peer = HandshakePayload::decode(payload)?;
    let expected = ed25519_pk_to_x25519(&peer.ed25519_pk)?;
    if hs.get_remote_static() != Some(&expected[..]) {
        return Err(Error::StaticMismatch);
    }
    if !trust(&peer) {
        return Err(Error::Untrusted);
    }
    Ok(peer)
}

fn finish(mut hs: HandshakeState, peer: HandshakePayload, initiator: bool) -> Established {
    let handshake_hash: [u8; 64] = hs.get_handshake_hash().try_into().expect("BLAKE2b hash is 64 B");
    let (k1, k2) = hs.dangerously_get_raw_split();
    let (k1, k2) = (Zeroizing::new(k1), Zeroizing::new(k2));
    let transport = if initiator {
        Transport::new(&k1, &k2)
    } else {
        Transport::new(&k2, &k1)
    };
    Established {
        peer,
        handshake_hash,
        transport,
    }
}

/// The ARC side.
pub struct Initiator {
    hs: HandshakeState,
    payload: HandshakePayload,
}

impl Initiator {
    /// Starts a handshake as `seed` (ed25519) presenting `cert`; returns msg1.
    pub fn start(seed: &[u8; 32], cert: Option<Vec<u8>>) -> Result<(Self, Vec<u8>)> {
        Self::start_inner(seed, cert, None)
    }

    /// [`Initiator::start`] with a fixed ephemeral secret: test vectors only.
    #[cfg(feature = "test-vectors")]
    pub fn start_with_ephemeral(seed: &[u8; 32], cert: Option<Vec<u8>>, e: &[u8; 32]) -> Result<(Self, Vec<u8>)> {
        Self::start_inner(seed, cert, Some(e))
    }

    fn start_inner(seed: &[u8; 32], cert: Option<Vec<u8>>, e: Option<&[u8; 32]>) -> Result<(Self, Vec<u8>)> {
        let mut hs = builder_state(seed, e, true)?;
        let msg1 = write(&mut hs, &[])?;
        let payload = HandshakePayload {
            ed25519_pk: crate::identity::ed25519_pk(seed),
            cert,
            waits_for: WaitsFor::Unsaid,
            sealed_screens: false,
            pictures: false,
            whole_asks: false,
        };
        Ok((Initiator { hs, payload }, msg1))
    }

    /// What msg3 says the ARC still waits for.
    pub fn waits_for(mut self, what: WaitsFor) -> Self {
        self.payload.waits_for = what;
        self
    }

    /// Says in msg3 that this ARC takes sealed screens.
    pub fn sealed_screens(mut self) -> Self {
        self.payload.sealed_screens = true;
        self
    }

    /// Says in msg3 that this ARC paints pictures; that implies sealed screens.
    pub fn pictures(mut self) -> Self {
        self.payload.sealed_screens = true;
        self.payload.pictures = true;
        self
    }

    /// Says in msg3 that this ARC shows every question in full.
    pub fn whole_asks(mut self) -> Self {
        self.payload.whole_asks = true;
        self
    }

    /// Reads msg2, verifies and trusts the endpoint; returns msg3 and the
    /// session (usable once msg3 is sent).
    pub fn read_msg2(
        mut self,
        msg2: &[u8],
        trust: impl FnOnce(&HandshakePayload) -> bool,
    ) -> Result<(Vec<u8>, Established)> {
        let payload = read(&mut self.hs, msg2)?;
        let peer = check_peer(&self.hs, &payload, trust)?;
        let msg3 = write(&mut self.hs, &self.payload.encode())?;
        Ok((msg3, finish(self.hs, peer, true)))
    }
}

/// The endpoint side (runner or phone).
pub struct Responder {
    hs: HandshakeState,
}

impl Responder {
    /// Reads msg1 and answers as `seed` presenting `cert`; returns msg2.
    pub fn respond(seed: &[u8; 32], cert: Option<Vec<u8>>, msg1: &[u8]) -> Result<(Self, Vec<u8>)> {
        Self::respond_inner(seed, cert, msg1, None, false)
    }

    /// [`Responder::respond`] of an endpoint that seals its screens for an ARC
    /// that takes them so (amendments 31): such an ARC refuses its plain ones.
    pub fn respond_sealing_screens(
        seed: &[u8; 32],
        cert: Option<Vec<u8>>,
        msg1: &[u8],
    ) -> Result<(Self, Vec<u8>)> {
        Self::respond_inner(seed, cert, msg1, None, true)
    }

    /// [`Responder::respond`] with a fixed ephemeral secret: test vectors only.
    #[cfg(feature = "test-vectors")]
    pub fn respond_with_ephemeral(
        seed: &[u8; 32],
        cert: Option<Vec<u8>>,
        msg1: &[u8],
        e: &[u8; 32],
    ) -> Result<(Self, Vec<u8>)> {
        Self::respond_inner(seed, cert, msg1, Some(e), false)
    }

    /// [`Responder::respond_sealing_screens`] with a fixed ephemeral secret:
    /// test vectors only.
    #[cfg(feature = "test-vectors")]
    pub fn respond_sealing_screens_with_ephemeral(
        seed: &[u8; 32],
        cert: Option<Vec<u8>>,
        msg1: &[u8],
        e: &[u8; 32],
    ) -> Result<(Self, Vec<u8>)> {
        Self::respond_inner(seed, cert, msg1, Some(e), true)
    }

    fn respond_inner(
        seed: &[u8; 32],
        cert: Option<Vec<u8>>,
        msg1: &[u8],
        e: Option<&[u8; 32]>,
        sealed_screens: bool,
    ) -> Result<(Self, Vec<u8>)> {
        let mut hs = builder_state(seed, e, false)?;
        // msg1's payload is empty in v1; anything there is ignored.
        read(&mut hs, msg1)?;
        let payload = HandshakePayload {
            ed25519_pk: crate::identity::ed25519_pk(seed),
            cert,
            waits_for: WaitsFor::Unsaid,
            sealed_screens,
            pictures: false,
            whole_asks: false,
        }
        .encode();
        let msg2 = write(&mut hs, &payload)?;
        Ok((Responder { hs }, msg2))
    }

    /// Reads msg3, verifies and trusts the ARC.
    pub fn read_msg3(mut self, msg3: &[u8], trust: impl FnOnce(&HandshakePayload) -> bool) -> Result<Established> {
        let payload = read(&mut self.hs, msg3)?;
        let peer = check_peer(&self.hs, &payload, trust)?;
        Ok(finish(self.hs, peer, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::ed25519_pk;

    #[test]
    fn handshake_and_transport() {
        let (arc, ep) = ([1u8; 32], [2u8; 32]);
        let (i, m1) = Initiator::start(&arc, None).unwrap();
        let (r, m2) = Responder::respond(&ep, Some(b"cert".to_vec()), &m1).unwrap();
        let (m3, mut a) = i.read_msg2(&m2, |p| p.ed25519_pk == ed25519_pk(&ep)).unwrap();
        let mut b = r.read_msg3(&m3, |p| p.ed25519_pk == ed25519_pk(&arc)).unwrap();
        assert_eq!(a.handshake_hash, b.handshake_hash);
        assert_eq!(a.peer.cert.as_deref(), Some(&b"cert"[..]));
        let s = a.transport.seal(b"hi").unwrap();
        assert_eq!(b.transport.open(&s).unwrap(), b"hi");
        let s = b.transport.seal(b"yo").unwrap();
        assert_eq!(a.transport.open(&s).unwrap(), b"yo");
    }

    /// Amendments 31: each side hears what the other can, an older one says
    /// nothing, and what a later version adds to key 4 is no error.
    #[test]
    fn abilities() {
        let (arc, ep) = ([1u8; 32], [2u8; 32]);
        for (arc_can, ep_can) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut i, m1) = Initiator::start(&arc, None).unwrap();
            if arc_can {
                i = i.sealed_screens();
            }
            let (r, m2) = if ep_can {
                Responder::respond_sealing_screens(&ep, None, &m1).unwrap()
            } else {
                Responder::respond(&ep, None, &m1).unwrap()
            };
            let (m3, a) = i.read_msg2(&m2, |_| true).unwrap();
            let b = r.read_msg3(&m3, |_| true).unwrap();
            assert_eq!(
                (b.peer.sealed_screens, a.peer.sealed_screens),
                (arc_can, ep_can)
            );
        }
        let with = |v: Value| {
            let m = vec![
                (cbor::uint(1), Value::Bytes(vec![7; 32])),
                (cbor::uint(4), v),
            ];
            HandshakePayload::decode(&cbor::to_bytes(&Value::Map(m)))
                .map(|p| (p.sealed_screens, p.pictures, p.whole_asks))
                .unwrap()
        };
        assert_eq!(with(cbor::uint(1)), (true, false, false));
        assert_eq!(with(cbor::uint(0x81)), (true, false, false));
        // Pictures imply sealed screens.
        assert_eq!(with(cbor::uint(2)), (true, true, false));
        assert_eq!(with(cbor::uint(0x83)), (true, true, false));
        // Whole questions imply nothing.
        assert_eq!(with(cbor::uint(4)), (false, false, true));
        assert_eq!(with(cbor::uint(5)), (true, false, true));
        assert_eq!(with(cbor::uint(7)), (true, true, true));
        for none in [cbor::uint(0), cbor::uint(8), cbor::text("x"), Value::Null] {
            assert_eq!(with(none), (false, false, false));
        }

        // Today's ARC says all three.
        let (i, m1) = Initiator::start(&arc, None).unwrap();
        let (r, m2) = Responder::respond_sealing_screens(&ep, None, &m1).unwrap();
        let (m3, a) = i.pictures().whole_asks().read_msg2(&m2, |_| true).unwrap();
        let b = r.read_msg3(&m3, |_| true).unwrap();
        assert!(b.peer.sealed_screens && b.peer.pictures && b.peer.whole_asks);
        assert!(!a.peer.pictures && !a.peer.whole_asks);
    }

    #[test]
    fn untrusted_and_mismatch() {
        let (i, m1) = Initiator::start(&[1; 32], None).unwrap();
        let (_r, m2) = Responder::respond(&[2; 32], None, &m1).unwrap();
        assert_eq!(i.read_msg2(&m2, |_| false).unwrap_err(), Error::Untrusted);

        // An endpoint claiming someone else's ed25519 key.
        let (i, m1) = Initiator::start(&[1; 32], None).unwrap();
        let mut hs = builder_state(&[2; 32], None, false).unwrap();
        read(&mut hs, &m1).unwrap();
        let lie = HandshakePayload {
            ed25519_pk: ed25519_pk(&[9; 32]),
            cert: None,
            waits_for: WaitsFor::Unsaid,
            sealed_screens: false,
            pictures: false,
            whole_asks: false,
        }
        .encode();
        let m2 = write(&mut hs, &lie).unwrap();
        assert_eq!(i.read_msg2(&m2, |_| true).unwrap_err(), Error::StaticMismatch);
    }
}
