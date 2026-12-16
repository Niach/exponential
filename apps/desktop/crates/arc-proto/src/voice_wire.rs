//! Amendments 14 (#ARC-21): the phone app's own voice messages to a runner
//! endpoint, over eNet chat. In relay mode the phone can't read or write the
//! ARC's sealed session, so the app's voice list, rename, delete, preview
//! and wizard talk to the endpoint directly.
//!
//! A message is [`MAGIC`] ‖ a [`Sealed`] plaintext (type byte + body), so
//! the COMMAND / EVENT / AUDIO / AUDIO_END codecs are the same as the ARC's.
//! Like the live feed's `AF1` it is never taken for a relay envelope (a CBOR
//! map) or a pairing message. There is no Noise layer: eNet already
//! authenticates the peer, and the endpoint's access list admits only the
//! user's current devices.
//!
//! - phone → endpoint: COMMAND `voices.get`, `voice.rename`, `voice.delete`,
//!   `voice.preview`, the wizard's `voice.new` … `voice.cancel` (`wizard`
//!   picked by the phone), and the takes as AUDIO on
//!   [`crate::sealed::VOICE_STREAM`] + AUDIO_END, on chat (a take must
//!   arrive whole).
//! - endpoint → phone: EVENT `voices`, `voice.lines`, `voice.take`,
//!   `voice.making`, `voice.done`, `voice.failed`, `voice.sample`,
//!   `voice.error`.
//!
//! Amendments 18 (#ARC-61), a computer that only listens, the same way:
//! `listen.check` … `listen.cancel`, the sound in `listen.audio`; back
//! `listen.info` … `listen.error`. Amendments 21 (#ARC-63), who answers on
//! the computer: `agent.get`, `agent.use`, and back `agent.info`.

use crate::sealed::Sealed;
use crate::{Error, Result};

/// The prefix of a voice message on eNet chat.
pub const MAGIC: &[u8] = b"AV1";

/// Whether a chat message is a voice message.
pub fn is_voice(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn encode(msg: &Sealed) -> Result<Vec<u8>> {
    Ok([MAGIC, &msg.encode()?].concat())
}

pub fn decode(bytes: &[u8]) -> Result<Sealed> {
    Sealed::decode(bytes.strip_prefix(MAGIC).ok_or(Error::Malformed("voice message"))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed::{Command, Event};

    #[test]
    fn round_trip_and_magic() {
        let m = Sealed::Command(Command::VoiceRename {
            voice: "0123456789abcdef".into(),
            name: "Studio".into(),
        });
        let b = encode(&m).unwrap();
        assert!(is_voice(&b));
        assert_eq!(decode(&b).unwrap(), m);
        assert!(decode(&m.encode().unwrap()).is_err());
        let long = Sealed::Event(Event::VoiceSample {
            voice: "builtin".into(),
            wav: vec![0; crate::sealed::MAX_VOICE_SAMPLE + 1],
        });
        assert!(encode(&long).is_err());
    }
}
