//! A computer that only listens (amendments 18, #ARC-61): the hub's side of
//! `listen.*`, with a scripted recognizer and a clock of its own. The phone
//! app's client against the whole worker is tested with the phone app.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_display::Display;
use arc_proto::frame::Kind;
use arc_proto::noise::{HandshakePayload, Initiator};
use arc_proto::relay::Envelope;
use arc_proto::sealed::{Command, Event, Sealed};
use arc_proto::voice_wire;
use backend_arc::agent::Agent;
use backend_arc::hub::listen::{LISTEN_SILENCE, LOAD_WAIT};
use backend_arc::hub::{Hub, Input, Output, FINAL_WAIT, SETTLE};
use backend_arc::modules::Modules;
use backend_arc::net::StaticTrust;
use backend_arc::publisher;
use backend_arc::session::{Me, Trust};
use backend_arc::speech::{SpeakAs, Speech, SpeechEvent};
use device_registry::net::now_secs;
use device_registry::{Approver, Caps, CertRequest, DeviceKind, Registry, Seed};

const PHONE: &str = "phone";
const OTHER: &str = "other-phone";

#[derive(Default)]
struct Log {
    deaf: AtomicBool,
    said: Mutex<Vec<String>>,
    /// The turn last begun, and the samples it got.
    turn: Mutex<u32>,
    samples: Mutex<usize>,
    /// What hearing needs is not on this computer yet.
    missing: AtomicBool,
    /// Why it can't hear, as this computer's screens were told.
    told: Mutex<Option<String>>,
    /// The person asked there to try again.
    again: AtomicBool,
}

struct Recognizer(Arc<Log>);

impl Speech for Recognizer {
    fn hears(&self) -> bool {
        !self.0.deaf.load(Ordering::SeqCst)
    }
    fn begin(&mut self, turn: u32, hint: arc_voice::Lang) {
        *self.0.turn.lock().unwrap() = turn;
        *self.0.samples.lock().unwrap() = 0;
        self.0.said.lock().unwrap().push(format!("begin {}", hint.code()));
    }
    fn audio(&mut self, _turn: u32, pcm: &[i16]) {
        *self.0.samples.lock().unwrap() += pcm.len();
    }
    fn finish(&mut self, _turn: u32) {
        self.0.said.lock().unwrap().push("finish".into());
    }
    fn speak(&mut self, _turn: u32, _text: &str, _how: &SpeakAs) {
        panic!("a listened turn is not answered here");
    }
    fn end(&mut self, _turn: u32) {
        self.0.said.lock().unwrap().push("end".into());
    }
    fn fetched(&self) -> bool {
        !self.0.missing.load(Ordering::SeqCst)
    }
    fn retry(&mut self) {
        self.0.said.lock().unwrap().push("retry".into());
    }
    fn deaf(&mut self, why: Option<&str>) {
        *self.0.told.lock().unwrap() = why.map(str::to_string);
    }
    fn asked_again(&self) -> bool {
        self.0.again.swap(false, Ordering::SeqCst)
    }
}

struct NoAgent;

impl Agent for NoAgent {
    fn prompt(&mut self, _turn: u32, _text: &str) {
        panic!("a listened turn reached this computer's agent");
    }
    fn answer(&mut self, _ask: &str, _option: u32) {}
    fn refuse(&mut self, _ask: &str) {}
    fn interrupt(&mut self) {}
}

/// Whoever writes is the user's phone.
struct APhone;

impl Trust for APhone {
    fn check(&self, _: &HandshakePayload) -> Result<(), String> {
        Err("no ARC here".into())
    }
    fn is_phone(&self, _: &str) -> bool {
        true
    }
}

struct Rig {
    hub: Hub,
    log: Arc<Log>,
    now: Instant,
}

impl Rig {
    fn new() -> Self {
        Self::trusting(Arc::new(APhone))
    }

    fn trusting(trust: Arc<dyn Trust>) -> Self {
        let log: Arc<Log> = Arc::default();
        let hub = Hub::new(
            Me::new([7; 32], None),
            trust,
            Box::new(Recognizer(log.clone())),
            Box::new(NoAgent),
            Display::new(None),
            Arc::new(Mutex::new(Modules::new(None))),
        );
        Rig {
            hub,
            log,
            now: Instant::now(),
        }
    }

    fn input(&mut self, input: Input) -> Vec<(String, Event)> {
        let outs = self.hub.handle(input, self.now);
        outs.into_iter()
            .map(|o| {
                let Output::Send { to, bytes, .. } = o;
                match voice_wire::decode(&bytes).unwrap() {
                    Sealed::Event(e) => (to, e),
                    other => panic!("not an event: {other:?}"),
                }
            })
            .collect()
    }

    fn from(&mut self, phone: &str, cmd: Command) -> Vec<(String, Event)> {
        let bytes = voice_wire::encode(&Sealed::Command(cmd)).unwrap();
        self.input(Input::Relay {
            from: phone.into(),
            bytes,
        })
    }

    fn phone(&mut self, cmd: Command) -> Vec<(String, Event)> {
        self.from(PHONE, cmd)
    }

    fn speech(&mut self, e: impl Fn(u32) -> SpeechEvent) -> Vec<(String, Event)> {
        let turn = *self.log.turn.lock().unwrap();
        self.input(Input::Speech(e(turn)))
    }

    fn tick(&mut self, by: Duration) -> Vec<(String, Event)> {
        self.now += by;
        self.input(Input::Tick)
    }

    fn said(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.said.lock().unwrap())
    }

    fn start(&mut self, listen: u32) {
        let got = self.phone(Command::ListenStart {
            listen,
            lang: "de".into(),
        });
        assert_eq!(got, to_phone(Event::ListenReady { listen }));
    }
}

fn to_phone(e: Event) -> Vec<(String, Event)> {
    vec![(PHONE.to_string(), e)]
}

fn info(state: &str) -> Event {
    Event::ListenInfo { state: state.into() }
}

fn text(listen: u32, text: &str, is_final: bool) -> Event {
    Event::ListenText {
        listen,
        text: text.into(),
        is_final,
    }
}

fn failed(listen: u32, reason: &str) -> Event {
    Event::ListenError {
        listen,
        reason: reason.into(),
    }
}

fn heard(words: &str) -> impl Fn(u32) -> SpeechEvent + '_ {
    move |turn| SpeechEvent::Heard {
        turn,
        text: words.into(),
    }
}

/// `n` packets of a tone.
fn packets(n: usize) -> Vec<Vec<u8>> {
    let mut enc = etalk_codec::Encoder::new(16_000, 24_000, None).unwrap();
    let pcm: Vec<i16> = (0..320 * n)
        .map(|i| ((i as f32 * 0.17).sin() * 9000.0) as i16)
        .collect();
    pcm.chunks(320)
        .map(|c| {
            let mut p = [0u8; 400];
            let n = enc.encode(c, &mut p).unwrap();
            p[..n].to_vec()
        })
        .collect()
}

#[test]
fn a_turn_is_heard_and_goes_back_to_the_phone_only() {
    let mut r = Rig::new();
    r.start(1);
    assert_eq!(r.said(), ["begin de"]);
    r.speech(|turn| SpeechEvent::Listening { turn });
    assert_eq!(
        r.phone(Command::ListenAudio {
            listen: 1,
            seq: 0,
            opus: packets(50)
        }),
        []
    );
    assert_eq!(*r.log.samples.lock().unwrap(), 50 * 320);
    // Another phone's message, or another turn's, is not this one's.
    let stray = |listen| Command::ListenAudio {
        listen,
        seq: 50,
        opus: packets(5),
    };
    assert_eq!(r.from(OTHER, stray(1)), [(OTHER.to_string(), failed(1, "unknown"))]);
    assert_eq!(r.phone(stray(9)), to_phone(failed(9, "unknown")));
    assert_eq!(*r.log.samples.lock().unwrap(), 50 * 320);
    assert_eq!(r.speech(heard("guten Tag")), to_phone(text(1, "guten Tag", false)));
    r.phone(Command::ListenEnd { listen: 1 });
    r.speech(heard("wie spät ist es"));
    assert_eq!(r.tick(SETTLE / 2), []);
    assert_eq!(r.tick(SETTLE), to_phone(text(1, "guten Tag wie spät ist es", true)));
    assert_eq!(r.said(), ["finish", "end"]);
    // A late word is nobody's, and nothing is left of the turn.
    assert_eq!(r.speech(heard("zu spät")), []);
    assert_eq!(r.tick(LISTEN_SILENCE), []);
}

#[test]
fn nothing_heard_is_an_empty_text() {
    let mut r = Rig::new();
    r.start(1);
    r.speech(|turn| SpeechEvent::Listening { turn });
    r.phone(Command::ListenEnd { listen: 1 });
    assert_eq!(r.tick(FINAL_WAIT), to_phone(text(1, "", true)));
}

/// #ARC-94: words with a piece missing are nobody's question.
#[test]
fn a_turn_with_a_piece_missing_is_not_heard() {
    // The numbers of the first packet of each message of 50, and the end.
    for (seqs, whole) in [
        (vec![0, 50], true),
        (vec![0, 75], true),
        (vec![0, 76], false),
        (vec![25, 75], true),
        (vec![26, 76], false),
        (vec![0, 70, 140, 210], false),
    ] {
        let mut r = Rig::new();
        r.start(1);
        r.speech(|turn| SpeechEvent::Listening { turn });
        for seq in &seqs {
            let opus = packets(50);
            r.phone(Command::ListenAudio { listen: 1, seq: *seq, opus });
        }
        r.speech(heard("merge"));
        r.phone(Command::ListenEnd { listen: 1 });
        let ends = if whole { text(1, "merge", true) } else { failed(1, "error") };
        assert_eq!(r.tick(FINAL_WAIT), to_phone(ends), "{seqs:?}");
    }
}

#[test]
fn cancel_and_a_lost_phone_drop_the_turn() {
    let mut r = Rig::new();
    r.start(1);
    assert_eq!(r.phone(Command::ListenCancel { listen: 1 }), []);
    assert_eq!(r.said(), ["begin de", "end"]);
    assert_eq!(r.speech(heard("weg")), []);
    // What was still on its way.
    let late = Command::ListenEnd { listen: 1 };
    assert_eq!(r.phone(late), to_phone(failed(1, "unknown")));
    assert_eq!(r.phone(Command::ListenCancel { listen: 1 }), []);

    r.start(2);
    assert_eq!(r.input(Input::PeerGone { from: PHONE.into() }), []);
    assert_eq!(r.said(), ["begin de", "end"]);

    // One whose sound stops without an end: 10 s after the last of it.
    r.start(3);
    assert_eq!(r.tick(Duration::from_secs(9)), []);
    r.phone(Command::ListenAudio {
        listen: 3,
        seq: 0,
        opus: packets(1),
    });
    assert_eq!(r.tick(Duration::from_secs(9)), []);
    assert_eq!(r.tick(Duration::from_secs(1)), to_phone(failed(3, "timeout")));
    assert_eq!(r.said(), ["begin de", "end"]);
}

#[test]
fn one_turn_at_a_time() {
    let mut r = Rig::new();
    r.start(1);
    let other = Command::ListenStart {
        listen: 5,
        lang: "en".into(),
    };
    assert_eq!(r.from(OTHER, other), [(OTHER.to_string(), failed(5, "busy"))]);
    // The same phone's new turn replaces its old one.
    r.start(2);
    assert_eq!(r.said(), ["begin de", "end", "begin de"]);
    r.speech(|turn| SpeechEvent::Listening { turn });
    assert_eq!(r.speech(heard("neu")), to_phone(text(2, "neu", false)));
}

#[test]
fn a_check_loads_the_recognizer_once() {
    let mut r = Rig::new();
    assert_eq!(r.phone(Command::ListenCheck), to_phone(info("loading")));
    assert_eq!(
        r.from(OTHER, Command::ListenCheck),
        [(OTHER.to_string(), info("loading"))]
    );
    assert_eq!(r.said().len(), 1, "loaded once");
    // Still a download: a turn can't be heard yet.
    r.tick(LOAD_WAIT);
    let start = Command::ListenStart {
        listen: 1,
        lang: "de".into(),
    };
    assert_eq!(r.phone(start), to_phone(failed(1, "loading")));
    let got = r.speech(|turn| SpeechEvent::Listening { turn });
    assert_eq!(got, [(PHONE.into(), info("ready")), (OTHER.into(), info("ready"))]);
    assert_eq!(r.said(), ["end"]);
    assert_eq!(r.phone(Command::ListenCheck), to_phone(info("ready")));
    assert_eq!(r.said(), Vec::<String>::new());
}

#[test]
fn a_computer_without_speech_says_so() {
    let mut r = Rig::new();
    r.log.deaf.store(true, Ordering::SeqCst);
    assert_eq!(r.phone(Command::ListenCheck), to_phone(info("unavailable")));
    let start = Command::ListenStart {
        listen: 1,
        lang: "de".into(),
    };
    assert_eq!(r.phone(start), to_phone(failed(1, "unavailable")));
    assert_eq!(r.said(), Vec::<String>::new());
}

fn cannot(why: &str) -> impl Fn(u32) -> SpeechEvent + '_ {
    move |_| SpeechEvent::Unavailable { reason: why.into(), deaf: true }
}

/// Nothing there and nothing to be had: tried twice at once, then it says so,
/// and goes on trying, ever more rarely or when the person asks.
#[test]
fn a_computer_that_never_gets_its_speech_says_so() {
    let mut r = Rig::new();
    r.log.missing.store(true, Ordering::SeqCst);
    // Before the first question.
    r.tick(Duration::ZERO);
    assert_eq!(r.said(), ["begin en"]);
    assert_eq!(r.phone(Command::ListenCheck), to_phone(info("loading")));
    assert_eq!(r.speech(cannot("no library")), []);
    assert_eq!(*r.log.told.lock().unwrap(), None, "one failure is not told");
    assert_eq!(r.tick(Duration::from_millis(4_900)), []);
    assert_eq!(r.said(), ["end"]);
    r.tick(Duration::from_millis(100));
    assert_eq!(r.said(), ["retry", "begin en"]);
    assert_eq!(r.speech(cannot("no library")), to_phone(info("unavailable")));
    assert_eq!(r.log.told.lock().unwrap().as_deref(), Some("no library"));
    r.said();

    assert_eq!(r.from(OTHER, Command::ListenCheck), [(OTHER.to_string(), info("unavailable"))]);
    let start = Command::ListenStart { listen: 1, lang: "de".into() };
    assert_eq!(r.phone(start), to_phone(failed(1, "unavailable")));
    // A worker that fails meanwhile makes the next try no later.
    r.speech(cannot("ended"));
    r.tick(Duration::from_secs(59));
    assert_eq!(r.said(), Vec::<String>::new());
    r.tick(Duration::from_secs(1));
    assert_eq!(r.said(), ["retry", "begin en"]);
    r.speech(cannot("no library"));
    r.said();
    r.tick(Duration::from_secs(61));
    assert_eq!(r.said(), Vec::<String>::new());
    r.log.again.store(true, Ordering::SeqCst);
    r.tick(Duration::from_secs(1));
    assert_eq!(r.said(), ["retry", "begin en"]);
    // This time it comes: loading while it does, then everybody hears of it.
    let both = |state: &str| vec![(PHONE.to_string(), info(state)), (OTHER.to_string(), info(state))];
    assert_eq!(r.speech(|_| SpeechEvent::Coming), both("loading"));
    assert_eq!(r.speech(|_| SpeechEvent::Coming), []);
    assert_eq!(*r.log.told.lock().unwrap(), None);
    assert_eq!(r.speech(|turn| SpeechEvent::Listening { turn }), both("ready"));
    assert_eq!(r.phone(Command::ListenCheck), to_phone(info("ready")));
    r.said();
    r.tick(Duration::from_secs(4000));
    assert_eq!(r.said(), Vec::<String>::new());
}

/// A question in the middle of the first download: it goes on afterwards, so
/// that its end is noticed.
#[test]
fn a_question_does_not_end_the_first_download() {
    let mut r = Rig::new();
    r.log.missing.store(true, Ordering::SeqCst);
    r.tick(Duration::ZERO);
    r.start(1);
    assert_eq!(r.said(), ["begin en", "end", "begin de"]);
    r.phone(Command::ListenCancel { listen: 1 });
    r.tick(Duration::ZERO);
    assert_eq!(r.said(), ["end", "begin en"]);
    r.speech(|turn| SpeechEvent::Listening { turn });
    r.said();
    r.tick(Duration::from_secs(60));
    assert_eq!(r.said(), Vec::<String>::new());
}

/// A try that is due while speech is in use waits for its end, and only then
/// tells the worker to try again: once, not on every tick.
#[test]
fn a_try_that_is_due_waits_for_the_question() {
    let mut r = Rig::new();
    r.log.missing.store(true, Ordering::SeqCst);
    r.tick(Duration::ZERO);
    r.speech(cannot("no library"));
    r.start(1);
    r.said();
    for _ in 0..120 {
        r.tick(Duration::from_millis(50));
    }
    assert_eq!(r.said(), Vec::<String>::new());
    r.phone(Command::ListenCancel { listen: 1 });
    r.said();
    for _ in 0..20 {
        r.tick(Duration::from_millis(50));
    }
    assert_eq!(r.said(), ["retry", "begin en"]);
}

/// Only a phone that is one of the user's devices now steers this computer
/// (#ARC-87): not another computer, an ARC, a removed phone or a stranger.
#[test]
fn only_a_current_phone_is_heard() {
    let approver = Approver::new(Seed::from_bytes([5; 32]).user_key());
    let id = |seed: u8| enet_core::Identity::from_bytes([seed; 32]).endpoint_id();
    let mut registry = Registry::new(approver.user());
    let devices = [
        (1, DeviceKind::Phone, true),
        (2, DeviceKind::Runner, false),
        (3, DeviceKind::Remote, false),
        (4, DeviceKind::Desktop, false),
        // Removed below.
        (5, DeviceKind::Phone, false),
    ];
    for (seed, kind, _) in devices {
        let request = CertRequest { device: *id(seed).as_bytes(), kind, caps: Caps::NONE, name: "x".into() };
        registry.add_cert(approver.certify(&request, now_secs(), None).unwrap()).unwrap();
    }
    registry.add_revocation(approver.revoke(id(5).as_bytes(), now_secs())).unwrap();
    let mut rig = Rig::trusting(Arc::new(StaticTrust(registry)));
    // Something the live feed keeps for those who come later.
    rig.hub.handle(Input::Speech(SpeechEvent::Unavailable { reason: "x".into(), deaf: false }), rig.now);
    let stranger = (6, DeviceKind::Phone, false);
    for (seed, kind, heard) in devices.into_iter().chain([stranger]) {
        for command in [Command::VoicesGet, Command::ListenStart { listen: 1, lang: "de".into() }] {
            let answers = rig.from(&id(seed).to_string(), command.clone());
            assert_eq!(!answers.is_empty(), heard, "{seed} {kind:?} {command:?}");
        }
        assert_eq!(!rig.said().is_empty(), heard, "{seed} {kind:?}");
        // The live feed (what is said and shown here), and an ARC's handshake.
        let subscribe = [publisher::MAGIC, br#"{"t":"subscribe","since":0}"#].concat();
        let (_, hello) = Initiator::start(&[8; 32], None).unwrap();
        let handshake = Envelope { arc_pk: [8; 32], kind: Kind::Handshake, bytes: hello, screen: false }.encode().unwrap();
        for bytes in [subscribe, handshake] {
            let sent = rig.hub.handle(Input::Relay { from: id(seed).to_string(), bytes }, rig.now);
            assert_eq!(!sent.is_empty(), heard, "{seed} {kind:?}");
        }
    }
    assert!(rig.from("no endpoint", Command::VoicesGet).is_empty());
    // A message of a newer phone that means nothing here is ignored.
    let known = arc_proto::voice_wire::encode(&Sealed::Command(Command::AppsGet)).unwrap();
    let bytes = known.iter().map(|b| if *b == b'p' { b'q' } else { *b }).collect();
    assert!(rig.hub.handle(Input::Relay { from: id(1).to_string(), bytes }, rig.now).is_empty());
}
