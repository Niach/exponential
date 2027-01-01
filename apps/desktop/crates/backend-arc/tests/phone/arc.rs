//! The ARC on the phone: the person taps what it shows, and the phone relays
//! both ways without reading along.

use std::time::Instant;

use arc_proto::frame::Kind;
use arc_proto::local::Local;
use arc_proto::noise::Initiator;
use arc_proto::relay::Envelope;
use arc_proto::transport::Transport;

use super::*;

const SEED: [u8; 32] = [77; 32];

fn key() -> [u8; 32] {
    arc_proto::identity::ed25519_pk(&SEED)
}

/// It may drive the user's computers.
pub(super) fn certificate(approver: &Approver) -> device_registry::DeviceCert {
    let request = CertRequest { device: key(), kind: DeviceKind::Remote, caps: Caps::REMOTE, name: "ARC".into() };
    approver.certify(&request, now_secs(), None).unwrap()
}

/// A session with `computer`.
pub struct Arc {
    computer: EndpointId,
    transport: Transport,
}

/// What reached the phone.
#[derive(Debug)]
pub enum Got {
    /// For the ARC.
    Said(Told),
    Screen(eui_micro::wire::Message),
    /// The connection to the computer closed.
    Gone,
}

impl Phone {
    async fn relays(&self, computer: EndpointId, kind: Kind, bytes: Vec<u8>) -> bool {
        let envelope = Envelope { arc_pk: key(), kind, bytes, screen: false }.encode().unwrap();
        matches!(tokio::time::timeout(AGAIN, self.node.send_chat(computer, envelope)).await, Ok(Ok(_)))
    }

    /// The ARC's next envelope from the computer; `None` = it hung up.
    async fn relayed(&mut self) -> Option<Envelope> {
        loop {
            let bytes = match self.events.recv().await.expect("events open") {
                Event::Chat { message, .. } => message.body,
                Event::PeerDisconnected { .. } => return None,
                _ => continue,
            };
            if !voice_wire::is_voice(&bytes) {
                if let Ok(envelope) = Envelope::decode(&bytes) {
                    return Some(envelope);
                }
            }
        }
    }

    /// The ARC connects, until the computer answers.
    pub async fn arc(&mut self, computer: EndpointId) -> Arc {
        tokio::time::timeout(WAIT, async {
            loop {
                while self.events.try_recv().is_ok() {}
                let (start, first) = Initiator::start(&SEED, Some(certificate(&self.approver).encode())).unwrap();
                if !self.relays(computer, Kind::Handshake, first).await {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                let Ok(Some(answer)) = tokio::time::timeout(AGAIN, self.relayed()).await else { continue };
                if answer.kind != Kind::Handshake {
                    continue;
                }
                let (last, made) = start.read_msg2(&answer.bytes, |peer| peer.ed25519_pk == *computer.as_bytes()).unwrap();
                assert!(self.relays(computer, Kind::Handshake, last).await);
                return Arc { computer, transport: made.transport };
            }
        })
        .await
        .expect("a session with the computer")
    }

    /// The next for `arc`, at most until `until`.
    pub async fn got(&mut self, arc: &mut Arc, until: Instant) -> Option<Got> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Some(envelope) = tokio::time::timeout(left, self.relayed()).await.ok()? else { return Some(Got::Gone) };
            match envelope.kind {
                Kind::Display => return Some(Got::Screen(eui_micro::wire::decode(&envelope.bytes).unwrap())),
                Kind::Sealed => {
                    let Ok(plain) = arc.transport.open(&envelope.bytes) else { continue };
                    if let Ok(Sealed::Event(event)) = Sealed::decode(&plain) {
                        return Some(Got::Said(event));
                    }
                }
                _ => {}
            }
        }
    }

    /// Holds the key and says `sound` (16 kHz) as `turn`, at the pace of speech.
    pub async fn speaks(&mut self, arc: &mut Arc, turn: u32, sound: &[i16]) {
        let mut opus = etalk_codec::Encoder::new(16_000, 24_000, None).unwrap();
        let mut says = vec![Sealed::Command(Command::TalkStart { turn })];
        for (seq, frame) in sound.chunks_exact(320).enumerate() {
            let mut packet = [0u8; 400];
            let len = opus.encode(frame, &mut packet).unwrap();
            says.push(Sealed::Audio { stream: 0, seq: seq as u16, opus: packet[..len].to_vec() });
        }
        let frames = says.len() as u16 - 1;
        says.push(Sealed::Command(Command::TalkEnd { turn, frames: Some(frames) }));
        let mut next = tokio::time::interval(Duration::from_millis(20));
        for message in says {
            next.tick().await;
            let sealed = arc.transport.seal(&message.encode().unwrap()).unwrap();
            assert!(self.relays(arc.computer, Kind::Sealed, sealed).await);
        }
    }

    /// Taps the first button of the screen the ARC shows.
    pub async fn taps(&mut self, arc: &mut Arc) {
        let asks = Local::DisplayRefresh { input: Some(1), screen: None, icons: None };
        assert!(self.relays(arc.computer, Kind::Local, asks.encode().unwrap()).await);
        let until = Instant::now() + WAIT;
        loop {
            let Got::Screen(screen) = self.got(arc, until).await.expect("a screen") else { continue };
            let Some(input) = screen.input.as_ref() else { continue };
            let el = input.elements.first().expect("a button").el;
            let tap = Command::DisplayTap { surface: input.surface, frame: Some(screen.frame), el, n: None };
            let sealed = arc.transport.seal(&Sealed::Command(tap).encode().unwrap()).unwrap();
            assert!(self.relays(arc.computer, Kind::Sealed, sealed).await);
            return;
        }
    }
}
