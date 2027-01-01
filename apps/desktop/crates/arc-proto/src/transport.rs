//! Sealed transport messages: `ctr u64 LE | ChaCha20-Poly1305-IETF(k, nonce
//! = 0x00000000 ‖ ctr LE, aad = empty, plaintext)`, 24 B overhead.
//!
//! The counter is explicit (not Noise's implicit nonce) so audio relayed
//! over lossy eNet datagrams survives loss and reordering: the receiver
//! keeps a 64-message replay window. Counters start at 0 per handshake.
//!
//! A computer may keep a session while the phone is away (amendments 27), so
//! a key can outlive its connection. That is safe only because the keys, the
//! send counter and the replay window live and die together: a [`Transport`]
//! is moved or dropped whole, never copied, rebuilt from its keys or reset.
//! Frames lost meanwhile are a gap in the counter, which `open` accepts.
//! Dropping it wipes the keys.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

use crate::{Error, Result};

pub const CTR_LEN: usize = 8;
pub const TAG_LEN: usize = 16;
pub const OVERHEAD: usize = CTR_LEN + TAG_LEN;
/// Messages the replay window covers (the newest counter seen and the 63
/// below it).
pub const WINDOW: u64 = 64;

fn nonce(ctr: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&ctr.to_le_bytes());
    Nonce::from(n)
}

fn cipher(key: &[u8; 32]) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(&Key::from(*key))
}

/// One direction, sending.
pub struct Sender {
    cipher: ChaCha20Poly1305,
    next: u64,
    #[cfg(feature = "test-vectors")]
    key: [u8; 32],
}

impl Sender {
    pub fn new(key: &[u8; 32]) -> Self {
        Sender {
            cipher: cipher(key),
            next: 0,
            #[cfg(feature = "test-vectors")]
            key: *key,
        }
    }

    /// The counter the next [`Sender::seal`] uses.
    pub fn next_counter(&self) -> u64 {
        self.next
    }

    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        // 2^64 - 1 is reserved, as in Noise.
        if self.next == u64::MAX {
            return Err(Error::CounterExhausted);
        }
        let ctr = self.next;
        let ct = self
            .cipher
            .encrypt(&nonce(ctr), plaintext)
            .map_err(|_| Error::TooLarge(plaintext.len()))?;
        self.next += 1;
        let mut out = Vec::with_capacity(CTR_LEN + ct.len());
        out.extend_from_slice(&ctr.to_le_bytes());
        out.extend_from_slice(&ct);
        Ok(out)
    }

    #[cfg(feature = "test-vectors")]
    pub fn key(&self) -> [u8; 32] {
        self.key
    }
}

/// The 64-message sliding window: bit `i` of `bits` = counter `top - i` seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplayWindow {
    top: Option<u64>,
    bits: u64,
}

impl ReplayWindow {
    /// Whether `ctr` is new and inside the window (does not record it).
    pub fn check(&self, ctr: u64) -> Result<()> {
        let Some(top) = self.top else { return Ok(()) };
        if ctr > top {
            return Ok(());
        }
        let diff = top - ctr;
        if diff >= WINDOW || (self.bits >> diff) & 1 == 1 {
            return Err(Error::Replay(ctr));
        }
        Ok(())
    }

    /// Records `ctr` (after [`ReplayWindow::check`] and authentication).
    pub fn record(&mut self, ctr: u64) {
        match self.top {
            None => {
                self.top = Some(ctr);
                self.bits = 1;
            }
            Some(top) if ctr > top => {
                let shift = ctr - top;
                self.bits = if shift >= WINDOW { 0 } else { self.bits << shift } | 1;
                self.top = Some(ctr);
            }
            Some(top) => self.bits |= 1 << (top - ctr),
        }
    }
}

/// One direction, receiving.
pub struct Receiver {
    cipher: ChaCha20Poly1305,
    window: ReplayWindow,
    #[cfg(feature = "test-vectors")]
    key: [u8; 32],
}

impl Receiver {
    pub fn new(key: &[u8; 32]) -> Self {
        Receiver {
            cipher: cipher(key),
            window: ReplayWindow::default(),
            #[cfg(feature = "test-vectors")]
            key: *key,
        }
    }

    /// Authenticates and decrypts; rejects replays and counters more than
    /// 63 behind the newest. The window only advances on success.
    pub fn open(&mut self, msg: &[u8]) -> Result<Vec<u8>> {
        if msg.len() < OVERHEAD {
            return Err(Error::Malformed("sealed message"));
        }
        let ctr = u64::from_le_bytes(msg[..CTR_LEN].try_into().unwrap());
        if ctr == u64::MAX {
            return Err(Error::CounterExhausted);
        }
        self.window.check(ctr)?;
        let pt = self
            .cipher
            .decrypt(&nonce(ctr), &msg[CTR_LEN..])
            .map_err(|_| Error::Decrypt)?;
        self.window.record(ctr);
        Ok(pt)
    }

    #[cfg(feature = "test-vectors")]
    pub fn key(&self) -> [u8; 32] {
        self.key
    }
}

/// Both directions of one session.
pub struct Transport {
    pub send: Sender,
    pub recv: Receiver,
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transport")
            .field("next_counter", &self.send.next)
            .finish_non_exhaustive()
    }
}

impl Transport {
    pub fn new(send_key: &[u8; 32], recv_key: &[u8; 32]) -> Self {
        Transport {
            send: Sender::new(send_key),
            recv: Receiver::new(recv_key),
        }
    }

    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        self.send.seal(plaintext)
    }

    pub fn open(&mut self, msg: &[u8]) -> Result<Vec<u8>> {
        self.recv.open(msg)
    }

    /// The two halves, e.g. for separate tasks.
    pub fn split(self) -> (Sender, Receiver) {
        (self.send, self.recv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window() {
        let k = [5u8; 32];
        let mut s = Sender::new(&k);
        let mut r = Receiver::new(&k);
        let msgs: Vec<_> = (0..100).map(|i| s.seal(&[i as u8]).unwrap()).collect();
        assert_eq!(r.open(&msgs[2]).unwrap(), [2]);
        assert_eq!(r.open(&msgs[0]).unwrap(), [0]);
        assert_eq!(r.open(&msgs[0]), Err(Error::Replay(0)));
        assert_eq!(r.open(&msgs[1]).unwrap(), [1]);
        assert_eq!(r.open(&msgs[66]).unwrap(), [66]);
        assert_eq!(r.open(&msgs[3]).unwrap(), [3]); // 66 - 3 = 63: last slot
        assert_eq!(r.open(&msgs[2]), Err(Error::Replay(2))); // out of window
        let mut bad = msgs[70].clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(r.open(&bad), Err(Error::Decrypt));
        assert_eq!(r.open(&msgs[70]).unwrap(), [70]); // a forgery doesn't burn the counter
    }
}
