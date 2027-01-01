//! One ARC's sealed session with this endpoint (`docs/proto.md`
//! "Handshake", "Transport"): the Noise responder over the relay's
//! HANDSHAKE envelopes, then the transport for SEALED / SEALED_AUDIO.
//!
//! Every msg1 starts over, with new keys and counters from 0. A session may
//! outlive the phone's connection (amendments 27): the hub keeps it whole,
//! its keys, counters and replay window together, and asks
//! [`ArcSession::trusted`] before it goes on.

use arc_proto::frame::Kind;
use arc_proto::noise::{HandshakePayload, Responder, WaitsFor};
use arc_proto::relay::Envelope;
use arc_proto::sealed::Sealed;
use arc_proto::transport::Transport;

/// Who this endpoint is in the handshake.
#[derive(Clone)]
pub struct Me {
    /// The ed25519 seed (= the eNet identity's secret).
    pub seed: [u8; 32],
    /// Its #ARC-5 certificate (caps `runner`), handshake payload key 2.
    pub cert: Option<Vec<u8>>,
    /// Fixed Noise ephemeral: arc-proto's test vectors only.
    #[cfg(feature = "test-vectors")]
    pub ephemeral: Option<[u8; 32]>,
}

impl Me {
    pub fn new(seed: [u8; 32], cert: Option<Vec<u8>>) -> Self {
        Me {
            seed,
            cert,
            #[cfg(feature = "test-vectors")]
            ephemeral: None,
        }
    }

    pub fn ed25519_pk(&self) -> [u8; 32] {
        arc_proto::identity::ed25519_pk(&self.seed)
    }

    fn respond(&self, msg1: &[u8]) -> arc_proto::Result<(Responder, Vec<u8>)> {
        #[cfg(feature = "test-vectors")]
        if let Some(e) = &self.ephemeral {
            // chain.json's msg2, from before amendments 31.
            return Responder::respond_with_ephemeral(&self.seed, self.cert.clone(), msg1, e);
        }
        Responder::respond_sealing_screens(&self.seed, self.cert.clone(), msg1)
    }
}

impl std::fmt::Debug for Me {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Me")
            .field("ed25519_pk", &hex(&self.ed25519_pk()))
            .finish_non_exhaustive()
    }
}

/// Whether an ARC may talk to this endpoint: its handshake payload checked
/// against the device registry (`device_registry::noise::check`, cap
/// `remote`). `Err` = why not, for the log.
pub trait Trust: Send + Sync {
    fn check(&self, peer: &HandshakePayload) -> Result<(), String>;

    /// Whether `endpoint` (an eNet id) is one of the user's phones now. Only
    /// a phone app is heard (its commands, the live feed, the ARC it relays), and
    /// only a phone may go on with a session: the user's other computers and
    /// ARCs reach this one too.
    fn is_phone(&self, _endpoint: &str) -> bool {
        false
    }

    /// What the device list says of the ARC with ed25519 key `arc`.
    fn arc(&self, _arc: &[u8; 32]) -> ArcStanding {
        ArcStanding::Unknown
    }

    /// How `endpoint` is reached now, for the log: `direct` or `relay`.
    fn path(&self, _endpoint: &str) -> Option<&'static str> {
        None
    }
}

/// An ARC in the user's device list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcStanding {
    /// One of the user's ARCs.
    Mine,
    Removed,
    /// Not (yet) in the list, expired, or no ARC.
    Unknown,
}

/// What an envelope from the relay did.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Nothing to do (an ignored kind, a msg3 that did not establish).
    None,
    /// Send this HANDSHAKE (msg2) back.
    Reply(Envelope),
    /// The handshake finished: the ARC is trusted and the session sealed.
    Established { handshake_hash: [u8; 64], waits_for: WaitsFor },
    /// A decrypted sealed message.
    Opened(Sealed),
}

/// Why an envelope was refused. The session stays usable (a replay or a
/// forgery never tears it down); `Untrusted` leaves it unsealed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error("{0}")]
    Proto(#[from] arc_proto::Error),
    #[error("ARC refused: {0}")]
    Untrusted(String),
    #[error("not sealed")]
    NotSealed,
}

enum Hs {
    Idle,
    Responding(Responder),
    /// With what the ARC showed in the handshake, to check it again.
    Sealed(Transport, HandshakePayload),
}

/// One ARC's session.
pub struct ArcSession {
    arc_pk: [u8; 32],
    hs: Hs,
}

impl ArcSession {
    pub fn new(arc_pk: [u8; 32]) -> Self {
        ArcSession { arc_pk, hs: Hs::Idle }
    }

    pub fn arc_pk(&self) -> [u8; 32] {
        self.arc_pk
    }

    pub fn is_sealed(&self) -> bool {
        matches!(self.hs, Hs::Sealed(..))
    }

    /// Whether this session's ARC takes its screens sealed (amendments 31):
    /// then it gets no plain one.
    pub fn seals_screens(&self) -> bool {
        matches!(&self.hs, Hs::Sealed(_, peer) if peer.sealed_screens)
    }

    /// Whether this session's ARC paints pictures (amendments 34).
    pub fn paints_pictures(&self) -> bool {
        matches!(&self.hs, Hs::Sealed(_, peer) if peer.pictures)
    }

    /// Whether this session's ARC shows every question in full (amendments 37).
    pub fn whole_asks(&self) -> bool {
        matches!(&self.hs, Hs::Sealed(_, peer) if peer.whole_asks)
    }

    /// Whether the ARC of a sealed session is still the user's; `Ok` without one.
    pub fn trusted(&self, trust: &dyn Trust) -> Result<(), String> {
        match &self.hs {
            Hs::Sealed(_, peer) => trust.check(peer),
            _ => Ok(()),
        }
    }

    /// Drops the session (the phone lost the ARC); the next msg1 starts over.
    pub fn reset(&mut self) {
        self.hs = Hs::Idle;
    }

    /// One HANDSHAKE / SEALED / SEALED_AUDIO envelope from the relay.
    pub fn on_envelope(&mut self, me: &Me, trust: &dyn Trust, env: &Envelope) -> Result<Step, SessionError> {
        match env.kind {
            Kind::Handshake => self.on_handshake(me, trust, &env.bytes),
            Kind::Sealed | Kind::SealedAudio => {
                let Hs::Sealed(t, _) = &mut self.hs else {
                    return Err(SessionError::NotSealed);
                };
                let plain = t.open(&env.bytes)?;
                Ok(Step::Opened(Sealed::decode(&plain)?))
            }
            _ => Ok(Step::None),
        }
    }

    fn on_handshake(&mut self, me: &Me, trust: &dyn Trust, body: &[u8]) -> Result<Step, SessionError> {
        // A sealed session stays until a msg1 could be read.
        if self.is_sealed() {
            return self.on_msg1(me, body);
        }
        match std::mem::replace(&mut self.hs, Hs::Idle) {
            // msg3 for the msg2 we sent.
            Hs::Responding(r) => {
                let mut refused = None;
                let est = r.read_msg3(body, |peer| {
                    if peer.ed25519_pk != self.arc_pk {
                        // Another device: it says nothing about this ARC.
                        return false;
                    }
                    match trust.check(peer) {
                        Ok(()) => true,
                        Err(why) => {
                            refused = Some(why);
                            false
                        }
                    }
                });
                match est {
                    Ok(est) => {
                        let waits_for = est.peer.waits_for;
                        self.hs = Hs::Sealed(est.transport, est.peer);
                        Ok(Step::Established {
                            handshake_hash: est.handshake_hash,
                            waits_for,
                        })
                    }
                    Err(arc_proto::Error::Untrusted) if refused.is_some() => {
                        Err(SessionError::Untrusted(refused.unwrap_or_default()))
                    }
                    Err(e @ arc_proto::Error::Untrusted) => Err(e.into()),
                    // Not a msg3 (a new msg1 after a reconnect): start over.
                    Err(_) => self.on_msg1(me, body),
                }
            }
            _ => self.on_msg1(me, body),
        }
    }

    fn on_msg1(&mut self, me: &Me, msg1: &[u8]) -> Result<Step, SessionError> {
        let (r, msg2) = me.respond(msg1)?;
        self.hs = Hs::Responding(r);
        Ok(Step::Reply(Envelope {
            arc_pk: self.arc_pk,
            kind: Kind::Handshake,
            bytes: msg2,
            screen: false,
        }))
    }

    /// Seals `msg` for the ARC as an envelope (SEALED_AUDIO for audio).
    pub fn seal(&mut self, msg: &Sealed) -> Result<Envelope, SessionError> {
        let Hs::Sealed(t, _) = &mut self.hs else {
            return Err(SessionError::NotSealed);
        };
        let bytes = t.seal(&msg.encode()?)?;
        Ok(Envelope {
            arc_pk: self.arc_pk,
            kind: msg.link_kind(),
            bytes,
            screen: matches!(msg, Sealed::Screen(_)),
        })
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use arc_proto::noise::Initiator;
    use arc_proto::sealed::{Command, Event, State};

    struct Keys(Vec<[u8; 32]>);
    impl Trust for Keys {
        fn check(&self, peer: &HandshakePayload) -> Result<(), String> {
            self.0
                .contains(&peer.ed25519_pk)
                .then_some(())
                .ok_or_else(|| "unknown".into())
        }
    }

    fn env(arc_pk: [u8; 32], kind: Kind, bytes: Vec<u8>) -> Envelope {
        Envelope { arc_pk, kind, bytes, screen: false }
    }

    #[test]
    fn handshake_seal_open_and_restart() {
        let (arc_seed, me) = ([1u8; 32], Me::new([2u8; 32], None));
        let arc_pk = arc_proto::identity::ed25519_pk(&arc_seed);
        let trust = Keys(vec![arc_pk]);
        let mut s = ArcSession::new(arc_pk);
        for _ in 0..2 {
            let (i, m1) = Initiator::start(&arc_seed, None).unwrap();
            let Step::Reply(m2) = s.on_envelope(&me, &trust, &env(arc_pk, Kind::Handshake, m1)).unwrap() else {
                panic!()
            };
            let (m3, mut arc) = i.read_msg2(&m2.bytes, |p| p.ed25519_pk == me.ed25519_pk()).unwrap();
            assert!(matches!(
                s.on_envelope(&me, &trust, &env(arc_pk, Kind::Handshake, m3)).unwrap(),
                Step::Established { .. }
            ));
            let up = arc
                .transport
                .seal(&Sealed::Command(Command::Ping).encode().unwrap())
                .unwrap();
            assert_eq!(
                s.on_envelope(&me, &trust, &env(arc_pk, Kind::Sealed, up)).unwrap(),
                Step::Opened(Sealed::Command(Command::Ping))
            );
            assert!(arc.peer.sealed_screens, "this computer says that it seals its screens");
            assert!(!s.seals_screens(), "the ARC said nothing");
            let down = s.seal(&Sealed::Event(Event::State { s: State::Idle })).unwrap();
            assert_eq!(down.kind, Kind::Sealed);
            let plain = arc.transport.open(&down.bytes).unwrap();
            assert_eq!(
                Sealed::decode(&plain).unwrap(),
                Sealed::Event(Event::State { s: State::Idle })
            );
        }
    }

    #[test]
    fn untrusted_arc_stays_unsealed() {
        let me = Me::new([2u8; 32], None);
        let arc_pk = arc_proto::identity::ed25519_pk(&[1; 32]);
        let mut s = ArcSession::new(arc_pk);
        let (i, m1) = Initiator::start(&[1; 32], None).unwrap();
        let Step::Reply(m2) = s
            .on_envelope(&me, &Keys(vec![]), &env(arc_pk, Kind::Handshake, m1))
            .unwrap()
        else {
            panic!()
        };
        let (m3, _) = i.read_msg2(&m2.bytes, |_| true).unwrap();
        assert_eq!(
            s.on_envelope(&me, &Keys(vec![]), &env(arc_pk, Kind::Handshake, m3)),
            Err(SessionError::Untrusted("unknown".into()))
        );
        assert!(!s.is_sealed());
        assert_eq!(
            s.on_envelope(&me, &Keys(vec![]), &env(arc_pk, Kind::Sealed, vec![0; 40])),
            Err(SessionError::NotSealed)
        );
    }
}
