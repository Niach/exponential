//! The eNet relay envelope (phone ↔ runner, when the phone is not the
//! endpoint): CBOR `{1: ARC ed25519_pk (bstr 32), 2: link kind (uint 2
//! HANDSHAKE | 3 SEALED | 7 SEALED_AUDIO | 5 LOCAL | 6 DISPLAY), 3: bytes}`.
//! The phone tags but can't read the sealed bytes. The phone's SEALED_AUDIO
//! goes on the `call` channel (datagrams), everything else on `chat`, also the
//! runner's (#ARC-128: it has to arrive in order). Key 4 `true`
//! (amendments 31) = the SEALED bytes are a screen.
//!
//! Amendments 7 (#ARC-3): a runner endpoint reaches the display too. DISPLAY
//! (endpoint → phone) is one micro-display message the phone writes on the
//! display characteristic; LOCAL is plaintext CBOR the phone forwards only
//! when [`forwards`] allows it: `display.clear` toward the ARC,
//! `display.refresh` toward the endpoint. Everything else is dropped, so a
//! runner can't touch the ARC's trust, cert, endpoint or clock.

use ciborium::Value;

use crate::cbor::{self, uint};
use crate::frame::Kind;
use crate::{Error, Result};

/// The eNet channel an envelope travels on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Reliable, ordered.
    Chat,
    /// Datagrams (audio).
    Call,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub arc_pk: [u8; 32],
    /// [`Kind::Handshake`], [`Kind::Sealed`], [`Kind::SealedAudio`],
    /// [`Kind::Local`] or [`Kind::Display`].
    pub kind: Kind,
    /// The reassembled link message body (Noise or transport message, LOCAL
    /// CBOR, a DISPLAY message).
    pub bytes: Vec<u8>,
    /// The sealed bytes are a screen (amendments 31): the phone writes them on
    /// the display characteristic, where they don't hold up speech.
    pub screen: bool,
}

impl Envelope {
    pub fn channel(&self) -> Channel {
        if self.kind == Kind::SealedAudio {
            Channel::Call
        } else {
            Channel::Chat
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        check_kind(self.kind)?;
        let mut m = vec![
            (uint(1), Value::Bytes(self.arc_pk.to_vec())),
            (uint(2), uint(self.kind.to_u8() as u64)),
            (uint(3), Value::Bytes(self.bytes.clone())),
        ];
        if self.screen {
            m.push((uint(4), Value::Bool(true)));
        }
        Ok(cbor::to_bytes(&Value::Map(m)))
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        const W: &str = "relay envelope";
        let v = cbor::from_bytes(b, W)?;
        let m = cbor::map(&v, W)?;
        let arc_pk = cbor::key32(cbor::get_int(m, 1).ok_or(Error::Malformed(W))?, W)?;
        let kind = match cbor::get_int(m, 2) {
            Some(Value::Integer(i)) => match u8::try_from(*i) {
                Ok(k) if k <= crate::frame::KIND_MASK => Kind::from_u8(k),
                _ => return Err(Error::Malformed(W)),
            },
            _ => return Err(Error::Malformed(W)),
        };
        check_kind(kind)?;
        let bytes = match cbor::get_int(m, 3) {
            Some(Value::Bytes(b)) => b.clone(),
            _ => return Err(Error::Malformed(W)),
        };
        let screen = kind == Kind::Sealed && cbor::get_int(m, 4) == Some(&Value::Bool(true));
        Ok(Envelope { arc_pk, kind, bytes, screen })
    }
}

fn check_kind(k: Kind) -> Result<()> {
    match k {
        Kind::Handshake | Kind::Sealed | Kind::SealedAudio | Kind::Local | Kind::Display => Ok(()),
        _ => Err(Error::Malformed("relay kind")),
    }
}

/// Which way a relayed LOCAL or DISPLAY message travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Endpoint → phone → ARC.
    ToArc,
    /// ARC → phone → endpoint.
    ToEndpoint,
}

/// Whether the phone forwards this LOCAL message across the relay in
/// `direction` (amendments 7): only `display.clear` to the ARC, and
/// `display.refresh`, (#ARC-19) the ARC's `settings` snapshot and (#AOS-5)
/// its `battery` to the endpoint, which speaks in its `lang` and `voice` and
/// shows how full it is. `apps` and `app.*` (amendments 32) stay between the
/// phone and the ARC: no computer puts an app on an ARC.
pub fn forwards(local: &crate::local::Local, direction: Direction) -> bool {
    use crate::local::Local;
    matches!(
        (local, direction),
        (Local::DisplayClear, Direction::ToArc)
            | (Local::DisplayRefresh { .. }, Direction::ToEndpoint)
            | (Local::Settings(_), Direction::ToEndpoint)
            | (Local::Battery { .. }, Direction::ToEndpoint)
    )
}

/// Whether the phone forwards an envelope of `kind` in `direction` at all
/// (before looking inside a LOCAL): DISPLAY only toward the ARC; the sealed
/// kinds both ways.
pub fn kind_forwards(kind: Kind, direction: Direction) -> bool {
    match kind {
        Kind::Handshake | Kind::Sealed | Kind::SealedAudio | Kind::Local => true,
        Kind::Display => direction == Direction::ToArc,
        _ => false,
    }
}
