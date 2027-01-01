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
//! the computer: `agent.get`, `agent.use`, and back `agent.info`; since
//! amendments 24 (#ARC-44) with the login, the model and the computer's key.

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

    /// Amendments 21 and 24 read each other, both ways: a message without
    /// the new fields decodes to none of them, the new ones only follow the
    /// old, and a field a side doesn't know is ignored.
    #[test]
    fn agent_messages_before_and_since_amendments_24() {
        use crate::cbor::{self, entry, text};
        use crate::sealed::{AgentOption, TYPE_COMMAND, TYPE_EVENT};
        use ciborium::Value;

        let wire = |ty: u8, fields: &[(Value, Value)]| {
            [MAGIC, &[ty], &cbor::to_bytes(&Value::Map(fields.to_vec()))].concat()
        };
        let agent_use = |account: Option<&str>, model: Option<&str>| {
            Sealed::Command(Command::AgentUse {
                who: "claude".into(),
                account: account.map(str::to_string),
                model: model.map(str::to_string),
            })
        };
        let agent_info = |account: Option<&str>, model: Option<&str>, key: Option<[u8; 32]>| {
            Sealed::Event(Event::AgentInfo {
                who: "claude".into(),
                voice: "ready".into(),
                progress: None,
                options: vec![AgentOption {
                    who: "claude".into(),
                    state: "ready".into(),
                    code: None,
                }],
                account: account.map(str::to_string),
                model: model.map(str::to_string),
                key,
                keeps: false,
            })
        };
        let old_use = vec![entry("t", text("agent.use")), entry("who", text("claude"))];
        let option = Value::Map(vec![entry("who", text("claude")), entry("state", text("ready"))]);
        let old_info = vec![
            entry("t", text("agent.info")),
            entry("who", text("claude")),
            entry("voice", text("ready")),
            entry("options", Value::Array(vec![option])),
        ];

        // From an old phone and an old computer; and what a new side sends
        // without the new fields is the old message, byte for byte.
        for (ty, old, new) in [
            (TYPE_COMMAND, &old_use, agent_use(None, None)),
            (TYPE_EVENT, &old_info, agent_info(None, None, None)),
        ] {
            assert_eq!(decode(&wire(ty, old)).unwrap(), new);
            assert_eq!(encode(&new).unwrap(), wire(ty, old));
        }
        // To an old side: the old fields unchanged, the new ones behind them.
        let picked = [entry("account", text("0a1b2c3d")), entry("model", text("opus"))];
        let mut new_use = [&old_use[..], &picked].concat();
        let mut new_info = [&old_info[..], &picked, &[entry("key", Value::Bytes(vec![7; 32]))]].concat();
        let (with_use, with_info) = (
            agent_use(Some("0a1b2c3d"), Some("opus")),
            agent_info(Some("0a1b2c3d"), Some("opus"), Some([7; 32])),
        );
        assert_eq!(encode(&with_use).unwrap(), wire(TYPE_COMMAND, &new_use));
        assert_eq!(encode(&with_info).unwrap(), wire(TYPE_EVENT, &new_info));
        // Fields nobody knows yet.
        new_use.push(entry("later", text("x")));
        new_info.push(entry("later", Value::Array(vec![])));
        assert_eq!(decode(&wire(TYPE_COMMAND, &new_use)).unwrap(), with_use);
        assert_eq!(decode(&wire(TYPE_EVENT, &new_info)).unwrap(), with_info);
        // A key that is none is an error, not a computer without one.
        *new_info.iter_mut().find(|(k, _)| *k == text("key")).unwrap() = entry("key", Value::Bytes(vec![7; 31]));
        assert!(decode(&wire(TYPE_EVENT, &new_info)).is_err());
    }
}
