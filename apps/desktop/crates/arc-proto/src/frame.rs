//! Link frames: one GATT value = one fragment, `hdr u8 | seq u8 | body…`.
//!
//! `hdr` bit 7 = FIRST, bit 6 = LAST, bits 0-5 = [`Kind`]. `seq` is a
//! per-direction, per-characteristic message counter (wrapping) that every
//! fragment of one message shares. A reassembled body is at most
//! [`MAX_MESSAGE`] bytes; a fragment that doesn't continue the message in
//! progress drops it. A lost *middle* fragment is not detectable here (all
//! fragments share `seq`); the layer above (AEAD, Noise, CBOR) rejects the
//! short message.

use crate::{Error, Result};

pub const FIRST: u8 = 0x80;
pub const LAST: u8 = 0x40;
pub const KIND_MASK: u8 = 0x3f;
/// `hdr` + `seq`.
pub const HEADER_LEN: usize = 2;
/// The largest reassembled message body.
pub const MAX_MESSAGE: usize = 4096;
/// The ATT MTU the phone requests; a GATT value carries `att_mtu - 3` bytes.
pub const PREFERRED_ATT_MTU: u16 = 247;
/// ATT protocol overhead per value (opcode + handle).
pub const ATT_OVERHEAD: usize = 3;

/// The frame kind, `hdr` bits 0-5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Plaintext [`Hello`].
    Hello,
    /// A Noise handshake message (opaque).
    Handshake,
    /// A transport message whose plaintext is not audio (opaque).
    Sealed,
    /// Plaintext [`Close`].
    Close,
    /// Plaintext CBOR, phone ↔ ARC only ([`crate::local`]).
    Local,
    /// Plaintext display list (#CHRM-4); display characteristic only.
    Display,
    /// A transport message whose plaintext is AUDIO or AUDIO_END, so a
    /// relaying phone can route it to eNet `call` without decrypting.
    SealedAudio,
    /// A kind this version doesn't know; reassembled, then ignored.
    Unknown(u8),
}

impl Kind {
    pub fn from_u8(k: u8) -> Kind {
        match k & KIND_MASK {
            0x01 => Kind::Hello,
            0x02 => Kind::Handshake,
            0x03 => Kind::Sealed,
            0x04 => Kind::Close,
            0x05 => Kind::Local,
            0x06 => Kind::Display,
            0x07 => Kind::SealedAudio,
            k => Kind::Unknown(k),
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Kind::Hello => 0x01,
            Kind::Handshake => 0x02,
            Kind::Sealed => 0x03,
            Kind::Close => 0x04,
            Kind::Local => 0x05,
            Kind::Display => 0x06,
            Kind::SealedAudio => 0x07,
            Kind::Unknown(k) => k & KIND_MASK,
        }
    }

    /// SEALED or SEALED_AUDIO: a [`crate::transport`] message.
    pub fn is_sealed(self) -> bool {
        matches!(self, Kind::Sealed | Kind::SealedAudio)
    }
}

/// One reassembled link message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub kind: Kind,
    pub seq: u8,
    pub body: Vec<u8>,
}

/// Splits `body` into GATT values for an ATT MTU of `att_mtu`
/// (`att_mtu - 3` bytes per value, 2 of them the header). An empty body is
/// one FIRST|LAST fragment.
pub fn fragment(kind: Kind, seq: u8, body: &[u8], att_mtu: u16) -> Result<Vec<Vec<u8>>> {
    if body.len() > MAX_MESSAGE {
        return Err(Error::TooLarge(body.len()));
    }
    let chunk = (att_mtu as usize)
        .checked_sub(ATT_OVERHEAD + HEADER_LEN)
        .filter(|&c| c > 0)
        .ok_or(Error::Malformed("att mtu"))?;
    let k = kind.to_u8();
    let chunks: Vec<&[u8]> = if body.is_empty() {
        vec![&[][..]]
    } else {
        body.chunks(chunk).collect()
    };
    let n = chunks.len();
    Ok(chunks
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let mut hdr = k;
            if i == 0 {
                hdr |= FIRST;
            }
            if i == n - 1 {
                hdr |= LAST;
            }
            let mut v = Vec::with_capacity(HEADER_LEN + c.len());
            v.push(hdr);
            v.push(seq);
            v.extend_from_slice(c);
            v
        })
        .collect())
}

/// The sending side of one direction of one characteristic: owns `seq`.
#[derive(Debug, Clone)]
pub struct Fragmenter {
    att_mtu: u16,
    next_seq: u8,
}

impl Fragmenter {
    pub fn new(att_mtu: u16) -> Self {
        Fragmenter { att_mtu, next_seq: 0 }
    }

    /// Call when the MTU exchange completes.
    pub fn set_att_mtu(&mut self, att_mtu: u16) {
        self.att_mtu = att_mtu;
    }

    /// The fragments of the next message; advances `seq` (wrapping).
    pub fn push(&mut self, kind: Kind, body: &[u8]) -> Result<Vec<Vec<u8>>> {
        let frags = fragment(kind, self.next_seq, body, self.att_mtu)?;
        self.next_seq = self.next_seq.wrapping_add(1);
        Ok(frags)
    }
}

/// The receiving side of one direction of one characteristic.
#[derive(Debug, Clone, Default)]
pub struct Reassembler {
    partial: Option<Message>,
    dropped: u64,
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Partly reassembled messages discarded so far (a gap, oversize, a
    /// FIRST that interrupted one). Stray continuation fragments with no
    /// message in progress are reported as [`Error::Gap`] but not counted.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Feeds one GATT value. `Ok(Some)` = a complete message; `Ok(None)` =
    /// more fragments expected; `Err` = this fragment was rejected (and any
    /// message in progress dropped).
    pub fn push(&mut self, value: &[u8]) -> Result<Option<Message>> {
        if value.len() < HEADER_LEN {
            self.drop_partial();
            return Err(Error::Malformed("fragment"));
        }
        let (hdr, seq, chunk) = (value[0], value[1], &value[HEADER_LEN..]);
        let kind = Kind::from_u8(hdr);
        if hdr & FIRST != 0 {
            self.drop_partial();
            self.partial = Some(Message {
                kind,
                seq,
                body: Vec::new(),
            });
        } else {
            match &self.partial {
                Some(m) if m.seq == seq && m.kind == kind => {}
                _ => {
                    self.drop_partial();
                    return Err(Error::Gap);
                }
            }
        }
        let m = self.partial.as_mut().expect("message in progress");
        if m.body.len() + chunk.len() > MAX_MESSAGE {
            let len = m.body.len() + chunk.len();
            self.drop_partial();
            return Err(Error::TooLarge(len));
        }
        m.body.extend_from_slice(chunk);
        if hdr & LAST != 0 {
            return Ok(self.partial.take());
        }
        Ok(None)
    }

    /// Drops a message in progress (e.g. on disconnect).
    pub fn reset(&mut self) {
        self.drop_partial();
    }

    fn drop_partial(&mut self) {
        if self.partial.take().is_some() {
            self.dropped += 1;
        }
    }
}

/// HELLO: `proto_ver u8 | max_msg u16 LE | features u32 LE`. Trailing bytes
/// (a later version's fields) are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello {
    pub proto_ver: u8,
    pub max_msg: u16,
    pub features: u32,
}

impl Default for Hello {
    fn default() -> Self {
        Hello {
            proto_ver: crate::PROTO_VERSION,
            max_msg: MAX_MESSAGE as u16,
            features: 0,
        }
    }
}

impl Hello {
    pub const LEN: usize = 7;

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::LEN);
        v.push(self.proto_ver);
        v.extend_from_slice(&self.max_msg.to_le_bytes());
        v.extend_from_slice(&self.features.to_le_bytes());
        v
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        if b.len() < Self::LEN {
            return Err(Error::Malformed("hello"));
        }
        Ok(Hello {
            proto_ver: b[0],
            max_msg: u16::from_le_bytes([b[1], b[2]]),
            features: u32::from_le_bytes([b[3], b[4], b[5], b[6]]),
        })
    }
}

/// CLOSE `code`: the ARC shows a pairing code and keeps its one connection
/// free for the scanning phone (amendments 11): back off 30 s, then retry
/// only once the advert no longer carries the tag.
pub const CLOSE_PAIRING: u8 = 0x10;

/// CLOSE: `code u8` ([`CLOSE_PAIRING`]); trailing bytes are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Close {
    pub code: u8,
}

impl Close {
    pub fn encode(&self) -> Vec<u8> {
        vec![self.code]
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        b.first().map(|&code| Close { code }).ok_or(Error::Malformed("close"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_multi_fragment() {
        let body: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        let mut f = Fragmenter::new(PREFERRED_ATT_MTU);
        let frags = f.push(Kind::Sealed, &body).unwrap();
        assert_eq!(frags.len(), 5); // 242 B per fragment
        assert!(frags.iter().all(|v| v.len() <= 244));
        let mut r = Reassembler::new();
        for v in &frags[..4] {
            assert_eq!(r.push(v).unwrap(), None);
        }
        let m = r.push(&frags[4]).unwrap().unwrap();
        assert_eq!((m.kind, m.seq, m.body), (Kind::Sealed, 0, body));
        assert_eq!(f.push(Kind::Close, &[]).unwrap(), vec![vec![FIRST | LAST | 4, 1]]);
    }

    #[test]
    fn gaps_drop() {
        let body = [7u8; 50];
        let a = fragment(Kind::Local, 3, &body, 23).unwrap();
        let b = fragment(Kind::Local, 4, &body, 23).unwrap();
        let mut r = Reassembler::new();
        // Lost first fragment.
        assert_eq!(r.push(&a[1]), Err(Error::Gap));
        // Lost last fragment: the next FIRST drops the partial one.
        r.push(&a[0]).unwrap();
        r.push(&a[1]).unwrap();
        r.push(&b[0]).unwrap();
        assert_eq!(r.dropped(), 1);
        // Seq mismatch mid-message drops b.
        assert_eq!(r.push(&a[2]), Err(Error::Gap));
        assert_eq!(r.dropped(), 2);
    }

    #[test]
    fn cap() {
        assert_eq!(fragment(Kind::Sealed, 0, &[0; 4097], 247), Err(Error::TooLarge(4097)));
        let mut r = Reassembler::new();
        let mut first = vec![FIRST | 3, 0];
        first.extend_from_slice(&[0; 4000]);
        let mut last = vec![LAST | 3, 0];
        last.extend_from_slice(&[0; 97]);
        r.push(&first).unwrap();
        assert_eq!(r.push(&last), Err(Error::TooLarge(4097)));
    }
}
