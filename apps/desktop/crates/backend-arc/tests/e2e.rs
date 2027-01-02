//! The endpoint end to end on one machine (#ARC-6 "done when"): arc-proto's
//! vectors drive the hub through a simulated phone relay.
//!
//! - The ARC is arc-proto's `Initiator` with `fixtures/registry/chain.json`'s
//!   seeds, ephemerals and certificates; the hub answers as the chain's
//!   runner endpoint, so msg2 must be the fixture's byte for byte.
//! - The phone is [`PhoneRelay`], what the app's `ArcLink` does in relay
//!   mode: the ARC's GATT values become eNet envelopes for the hub and the
//!   hub's envelopes become downlink and display values (amendments 7). The
//!   app's own library has its test of this backend.
//! - `fixtures/arcd/voice-turn.json`: a voice turn (Opus mic frames) →
//!   transcript, thinking, reply, speaking, TTS audio, idle; a show →
//!   DISPLAY frames, a `display.refresh` → a keyframe, a clear → LOCAL
//!   `display.clear`. Speech and the agent are scripted (their real
//!   implementations need models and a login).
//!
//! `ARCD_BLESS=1 cargo test -p backend-arc --test e2e` rewrites the fixture.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_display::{Display, Load, Loader, NoPicture, Origin};
use arc_proto::frame::{fragment, Fragmenter, Kind, Reassembler};
use arc_proto::local::{Local, Screen};
use arc_proto::noise::{HandshakePayload, Initiator, WaitsFor};
use arc_proto::relay::{forwards, Direction, Envelope};
use arc_proto::sealed::{Command, Event, Priority, Sealed, State};
use arc_proto::transport::Transport;
use backend_arc::accounts::{Moved, Why};
use backend_arc::agent::{Agent, AgentEvent};
use backend_arc::hub::{
    cannot_hear, Hub, Input, Output, VoiceSetup, FINAL_WAIT, FIRST_SIGN, HEAR_WAIT, HOLD_MAX, IDLE_WAIT, LOAD_HOLD, NOT_READY, SETTLE, SILENCE, SPEECH_STALL, TALK_STALL,
    THINKING_BEAT,
};
use backend_arc::modules::Modules;
use backend_arc::session::{ArcStanding, Me, Trust};
use backend_arc::speech::{Speech, SpeechEvent};
use backend_arc::trouble::Trouble;
use device_registry::{Approver, Caps, CertRequest, DeviceCert, DeviceKind, Registry, Seed, UserId};
use serde_json::{json, Value};

const PHONE: &str = "phone-endpoint-id";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../arc")
}

fn fixture(path: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(root().join(path)).unwrap()).unwrap()
}

fn unhex(v: &Value) -> Vec<u8> {
    hex::decode(v.as_str().unwrap()).unwrap()
}

fn key32(v: &Value) -> [u8; 32] {
    unhex(v).try_into().unwrap()
}

/// Inputs the scripted speech and agent emit, fed back into the hub.
type Queue = Arc<Mutex<VecDeque<Input>>>;

/// Speech: hears `partial` after `after` frames, `last` on the flush; says
/// the reply as `tts_ms` of a tone at 24 kHz.
struct ScriptedSpeech {
    q: Queue,
    frames: usize,
    after: usize,
    partial: String,
    last: String,
    tts_ms: usize,
    /// The recognizer is loaded (`Listening` at begin); `false` = still downloading.
    listens: bool,
    /// Its files are on disk: it only has to load.
    fetched: bool,
    /// The flush after talk.end says `last`; `false` = every utterance was
    /// already said before the key came up.
    flush_heard: bool,
    /// It isn't done with the sound when the turn ends: the test says when.
    slow: bool,
    /// What speech was asked: `begin <hint>` and `speak <lang> <voice file>`.
    log: Arc<Mutex<Vec<String>>>,
}

/// What a server says to a refused call: for the log only.
const SERVER_SAYS: &str = "Only the member whose voice conversation this is can answer its cards";

impl Speech for ScriptedSpeech {
    fn fetched(&self) -> bool {
        self.fetched
    }
    fn begin(&mut self, turn: u32, hint: arc_voice::Lang) {
        self.log.lock().unwrap().push(format!("begin {}", hint.code()));
        self.frames = 0;
        if self.listens {
            self.q
                .lock()
                .unwrap()
                .push_back(Input::Speech(SpeechEvent::Listening { turn }));
        }
    }
    fn audio(&mut self, turn: u32, pcm: &[i16]) {
        assert!(pcm.iter().any(|s| *s != 0), "the mic frames decode to sound");
        self.frames += 1;
        if !self.listens {
            return;
        }
        if self.frames == self.after {
            self.q.lock().unwrap().push_back(Input::Speech(SpeechEvent::Heard {
                turn,
                text: self.partial.clone(),
            }));
        }
    }
    fn finish(&mut self, turn: u32) {
        if !self.listens || self.slow {
            return;
        }
        let mut q = self.q.lock().unwrap();
        if self.flush_heard {
            q.push_back(Input::Speech(SpeechEvent::Heard {
                turn,
                text: self.last.clone(),
            }));
        }
        q.push_back(Input::Speech(SpeechEvent::Flushed { turn }));
    }
    fn speak(&mut self, turn: u32, text: &str, how: &backend_arc::speech::SpeakAs) {
        assert!(!text.contains(SERVER_SAYS), "never spoken");
        let voice = how.voice.as_ref().map_or("builtin".into(), |v| {
            v.wav
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        });
        self.log
            .lock()
            .unwrap()
            .push(format!("speak {} {voice}", how.lang.code()));
        if self.tts_ms == 0 {
            return; // the worker is stuck, or died
        }
        let n = 24 * self.tts_ms;
        let pcm = (0..n).map(|i| ((i as f32 * 0.07).sin() * 6000.0) as i16).collect();
        let mut q = self.q.lock().unwrap();
        q.push_back(Input::Speech(SpeechEvent::Audio {
            turn,
            pcm,
            rate: 24_000,
        }));
        q.push_back(Input::Speech(SpeechEvent::Spoken { turn }));
    }
    fn told(&mut self, unspoken: Option<&str>) {
        self.log.lock().unwrap().push(format!("told {unspoken:?}"));
    }
    fn end(&mut self, _turn: u32) {}
}

struct ScriptedAgent {
    q: Queue,
    reply: String,
    prompts: Arc<Mutex<Vec<String>>>,
    /// It takes a prompt and says nothing (the CLI retrying a dead connection).
    silent: bool,
    /// It can't answer, because of this.
    fails: Option<Trouble>,
    interrupts: Arc<AtomicUsize>,
}

impl Agent for ScriptedAgent {
    fn prompt(&mut self, turn: u32, text: &str) {
        self.prompts.lock().unwrap().push(text.to_string());
        if self.silent {
            return;
        }
        if let Some(trouble) = self.fails {
            let error = format!("403: {SERVER_SAYS}");
            let failed = AgentEvent::Failed { turn, trouble, error };
            self.q.lock().unwrap().push_back(Input::Agent(failed));
            return;
        }
        self.q.lock().unwrap().push_back(Input::Agent(AgentEvent::Reply {
            turn,
            text: self.reply.clone(),
        }));
    }
    fn answer(&mut self, ask: &str, option: u32) {
        self.prompts.lock().unwrap().push(format!("(answered {ask}: {option})"));
    }
    fn refuse(&mut self, ask: &str) {
        self.prompts.lock().unwrap().push(format!("(refused {ask})"));
    }
    fn interrupt(&mut self) {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
    }
    fn reset(&mut self) {
        self.prompts.lock().unwrap().push("(reset)".into());
    }
}

/// The ARC: Noise initiator + its GATT framing.
struct FakeArc {
    up: Fragmenter,
    down: Reassembler,
    display: Reassembler,
    transport: Option<Transport>,
}

/// What the ARC got from one batch of the hub's output.
#[derive(Default, Debug)]
struct Got {
    handshake: Vec<Vec<u8>>,
    events: Vec<Event>,
    audio: Vec<Sealed>,
    display: Vec<eui_micro::wire::Message>,
    /// How many of them came sealed (amendments 31).
    sealed_screens: usize,
    local: Vec<Local>,
    /// Amendments 14: the endpoint's `AV1` messages to the phone's app.
    phone: Vec<Vec<u8>>,
}

/// The phone in relay mode: it forwards and never decrypts.
struct PhoneRelay {
    arc_pk: [u8; 32],
    up: Reassembler,
    down: Fragmenter,
    display: Fragmenter,
}

impl PhoneRelay {
    fn new(arc_pk: [u8; 32]) -> Self {
        PhoneRelay {
            arc_pk,
            up: Reassembler::new(),
            down: Fragmenter::new(247),
            display: Fragmenter::new(247),
        }
    }

    /// One uplink value; the envelope for the endpoint once a message is whole.
    fn on_uplink(&mut self, value: &[u8]) -> Option<Vec<u8>> {
        let m = self.up.push(value).unwrap()?;
        let goes = match m.kind {
            Kind::Handshake | Kind::Sealed | Kind::SealedAudio => true,
            Kind::Local => {
                let l = Local::decode(&m.body).unwrap();
                matches!(l, Local::Settings(_)) || forwards(&l, Direction::ToEndpoint)
            }
            _ => false,
        };
        assert!(goes, "the relay keeps {:?}", m.kind);
        let env = Envelope {
            arc_pk: self.arc_pk,
            kind: m.kind,
            bytes: m.body,
            screen: false,
        };
        Some(env.encode().unwrap())
    }

    /// An envelope from the endpoint: (downlink values, display values).
    fn relay_in(&mut self, envelope: &[u8]) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let env = Envelope::decode(envelope).unwrap();
        assert_eq!(env.arc_pk, self.arc_pk);
        match env.kind {
            Kind::Display => (vec![], self.display.push(Kind::Display, &env.bytes).unwrap()),
            Kind::Local if !forwards(&Local::decode(&env.bytes).unwrap(), Direction::ToArc) => (vec![], vec![]),
            kind if env.screen => (vec![], self.display.push(kind, &env.bytes).unwrap()),
            kind => (self.down.push(kind, &env.bytes).unwrap(), vec![]),
        }
    }
}

/// One picture at every https address, and in a file for who may name one.
struct TestPictures;

impl Loader for TestPictures {
    fn load(&self, load: Load) {
        let ok = load.src().starts_with("https://") || (load.src() == "/a.png" && load.origin() == Origin::ThisComputer);
        let mut png = std::io::Cursor::new(Vec::new());
        let picture = image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([(x * y % 251) as u8, (x * 7 % 256) as u8, (y * 3 % 256) as u8]));
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        load.done(if ok { Ok(png.into_inner()) } else { Err(NoPicture) });
    }
}

/// The device list, changed while the hub runs.
struct TestTrust {
    registry: Mutex<Registry>,
    phones_removed: Mutex<Vec<String>>,
}

impl Trust for TestTrust {
    fn check(&self, peer: &HandshakePayload) -> Result<(), String> {
        let now = device_registry::net::now_secs();
        device_registry::noise::check(&self.registry.lock().unwrap(), peer, Caps::REMOTE, now)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn is_phone(&self, endpoint: &str) -> bool {
        !self.phones_removed.lock().unwrap().iter().any(|p| p == endpoint)
    }

    fn arc(&self, arc: &[u8; 32]) -> ArcStanding {
        backend_arc::net::arc_standing(&self.registry.lock().unwrap(), arc)
    }
}

struct Rig {
    hub: Hub,
    trust: Arc<TestTrust>,
    /// The phone that relays the ARC.
    phone: &'static str,
    q: Queue,
    link: PhoneRelay,
    arc: FakeArc,
    now: Instant,
    speech_log: Arc<Mutex<Vec<String>>>,
    /// How often the agent's work was stopped.
    interrupts: Arc<AtomicUsize>,
}

impl Rig {
    /// Runs `input` and everything the scripted parts emit; the ARC's view.
    fn run(&mut self, input: Input) -> Got {
        let mut outs = self.hub.handle(input, self.now);
        loop {
            let next = self.q.lock().unwrap().pop_front();
            let Some(next) = next else { break };
            outs.extend(self.hub.handle(next, self.now));
        }
        self.deliver(outs)
    }

    fn tick(&mut self, by: Duration) -> Got {
        self.now += by;
        self.run(Input::Tick)
    }

    /// The phone relays the hub's envelopes to the ARC.
    fn deliver(&mut self, outs: Vec<Output>) -> Got {
        let mut got = Got::default();
        for Output::Send { to, bytes, .. } in outs {
            assert_eq!(to, self.phone);
            if arc_proto::voice_wire::is_voice(&bytes) {
                got.phone.push(bytes);
                continue;
            }
            let (downlink, display) = self.link.relay_in(&bytes);
            for v in downlink {
                let Some(m) = self.arc.down.push(&v).unwrap() else {
                    continue;
                };
                match m.kind {
                    Kind::Handshake => got.handshake.push(m.body),
                    Kind::Local => got.local.push(Local::decode(&m.body).unwrap()),
                    Kind::Sealed | Kind::SealedAudio => {
                        let plain = self.arc.transport.as_mut().expect("sealed").open(&m.body).unwrap();
                        match Sealed::decode(&plain).unwrap() {
                            Sealed::Event(e) => {
                                assert_eq!(m.kind, Kind::Sealed);
                                got.events.push(e)
                            }
                            a => {
                                assert_eq!(m.kind, Kind::SealedAudio);
                                got.audio.push(a)
                            }
                        }
                    }
                    k => panic!("unexpected {k:?} on the downlink"),
                }
            }
            for v in display {
                if let Some(m) = self.arc.display.push(&v).unwrap() {
                    let message = if m.kind == Kind::Sealed {
                        let plain = self
                            .arc
                            .transport
                            .as_mut()
                            .expect("sealed")
                            .open(&m.body)
                            .unwrap();
                        let Sealed::Screen(message) = Sealed::decode(&plain).unwrap() else {
                            panic!("only screens go to the display characteristic");
                        };
                        got.sealed_screens += 1;
                        message
                    } else {
                        assert_eq!(m.kind, Kind::Display);
                        m.body
                    };
                    got.display.push(eui_micro::wire::decode(&message).unwrap());
                }
            }
        }
        got
    }

    /// The ARC sends a link message; the phone relays it to the hub.
    fn uplink(&mut self, kind: Kind, body: &[u8]) -> Got {
        let mut got = Got::default();
        for v in self.arc.up.push(kind, body).unwrap() {
            if let Some(envelope) = self.link.on_uplink(&v) {
                let g = self.run(Input::Relay {
                    from: self.phone.into(),
                    bytes: envelope,
                });
                got.handshake.extend(g.handshake);
                got.events.extend(g.events);
                got.audio.extend(g.audio);
                got.display.extend(g.display);
                got.sealed_screens += g.sealed_screens;
                got.local.extend(g.local);
                got.phone.extend(g.phone);
            }
        }
        got
    }

    fn seal(&mut self, msg: &Sealed) -> Got {
        let body = self
            .arc
            .transport
            .as_mut()
            .unwrap()
            .seal(&msg.encode().unwrap())
            .unwrap();
        self.uplink(msg.link_kind(), &body)
    }
}

fn event_json(e: &Event) -> Value {
    match e {
        Event::State { s } => json!({"t": "state", "s": s.as_str()}),
        Event::Transcript { turn, text, is_final } => {
            json!({"t": "transcript", "turn": turn, "text": text, "final": is_final})
        }
        Event::Reply { turn, text } => json!({"t": "reply", "turn": turn, "text": text}),
        Event::Glance { g, items } => json!({"t": "glance", "g": g, "items": items.len()}),
        Event::Pong => json!({"t": "pong"}),
        other => json!({"t": other.t()}),
    }
}

fn tone(n: usize) -> Vec<i16> {
    (0..n)
        .map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin() * 9000.0) as i16)
        .collect()
}

fn rig(chain: &Value, prompts: Arc<Mutex<Vec<String>>>, script: &Value, revoked: bool) -> (Rig, Initiator, Vec<u8>) {
    rig_with(chain, prompts, script, revoked, None)
}

fn rig_with(
    chain: &Value,
    prompts: Arc<Mutex<Vec<String>>>,
    script: &Value,
    revoked: bool,
    voice: Option<VoiceSetup>,
) -> (Rig, Initiator, Vec<u8>) {
    let user = UserId(key32(&chain["user_pk"]));
    let mut registry = Registry::new(user);
    registry
        .add_cert(DeviceCert::decode(&unhex(&chain["arc"]["cert"])).unwrap())
        .unwrap();
    if revoked {
        registry
            .add_revocation_bytes(&unhex(&chain["revoked_arc"]["revocation"]))
            .unwrap();
    }
    let trust = Arc::new(TestTrust {
        registry: Mutex::new(registry),
        phones_removed: Mutex::default(),
    });
    let ep = &chain["endpoint"];
    let mut me = Me::new(key32(&ep["ed25519_seed"]), Some(unhex(&ep["cert"])));
    me.ephemeral = Some(key32(&ep["ephemeral_sk"]));
    let q: Queue = Arc::default();
    let speech_log: Arc<Mutex<Vec<String>>> = Arc::default();
    let speech = ScriptedSpeech {
        log: speech_log.clone(),
        q: q.clone(),
        frames: 0,
        after: script["heard_after_frames"].as_u64().unwrap() as usize,
        partial: script["heard"][0].as_str().unwrap().into(),
        last: script["heard"][1].as_str().unwrap().into(),
        tts_ms: script["tts_ms"].as_u64().unwrap() as usize,
        listens: script["listens"].as_bool().unwrap_or(true),
        fetched: script["fetched"].as_bool().unwrap_or(true),
        flush_heard: script["flush_heard"].as_bool().unwrap_or(true),
        slow: script["slow"].as_bool().unwrap_or(false),
    };
    let interrupts: Arc<AtomicUsize> = Arc::default();
    let agent = ScriptedAgent {
        interrupts: interrupts.clone(),
        q: q.clone(),
        reply: script["reply"].as_str().unwrap().into(),
        prompts,
        silent: script["agent"] == "silent",
        fails: match script["agent"].as_str() {
            Some("signed out") => Some(Trouble::SignedOut { agent: "Claude" }),
            Some("asks") => Some(Trouble::AssistantAsks),
            _ => None,
        },
    };
    let modules = Arc::new(Mutex::new(Modules::new(None)));
    modules
        .lock()
        .unwrap()
        .add_task("Ship ARC-6", Some("doing"), None)
        .unwrap();
    let mut display = Display::new(None);
    // A folder for the setting of a chat's pictures; without, they always load.
    let setting = script["pictures"]
        .as_str()
        .map(|dir| backend_arc::pictures::Setting::load(backend_arc::store::Store::new(dir.into()), &[]));
    match &setting {
        Some(setting) => display.set_loader(Box::new(Switched(setting.switch()))),
        None => display.set_loader(Box::new(TestPictures)),
    }
    let hub = Hub::new(
        me,
        trust.clone(),
        Box::new(speech),
        Box::new(agent),
        display,
        modules,
    );
    let hub = match voice {
        Some(v) => hub.with_voice(v),
        None => hub,
    };
    let hub = match setting {
        Some(s) => hub.with_pictures(s),
        None => hub,
    };
    let arc_pk = key32(&chain["arc"]["ed25519_pk"]);
    let link = PhoneRelay::new(arc_pk);
    let arc = FakeArc {
        up: Fragmenter::new(247),
        down: Reassembler::new(),
        display: Reassembler::new(),
        transport: None,
    };
    let (init, msg1) = Initiator::start_with_ephemeral(
        &key32(&chain["arc"]["ed25519_seed"]),
        Some(unhex(&chain["arc"]["cert"])),
        &key32(&chain["arc"]["ephemeral_sk"]),
    )
    .unwrap();
    assert_eq!(msg1, unhex(&chain["msg1"]));
    (
        Rig {
            hub,
            trust,
            phone: PHONE,
            q,
            link,
            arc,
            now: Instant::now(),
            speech_log,
            interrupts,
        },
        init,
        msg1,
    )
}

/// The handshake through the relay, checked against chain.json; returns
/// what the ARC got once sealed.
fn handshake(r: &mut Rig, chain: &Value, init: Initiator, msg1: &[u8]) -> Got {
    handshake_msg3(r, chain, init, msg1, Some(&unhex(&chain["msg3"])))
}

fn handshake_msg3(r: &mut Rig, chain: &Value, init: Initiator, msg1: &[u8], fixture: Option<&[u8]>) -> Got {
    let got = r.uplink(Kind::Handshake, msg1);
    assert_eq!(got.handshake, vec![unhex(&chain["msg2"])], "msg2 is the fixture's");
    let ep_pk = key32(&chain["endpoint"]["ed25519_pk"]);
    let (msg3, est) = init.read_msg2(&got.handshake[0], |p| p.ed25519_pk == ep_pk).unwrap();
    if let Some(fixture) = fixture {
        assert_eq!(msg3, fixture);
    }
    assert_eq!(est.peer.cert.as_deref(), Some(&unhex(&chain["endpoint"]["cert"])[..]));
    r.arc.transport = Some(est.transport);
    r.uplink(Kind::Handshake, &msg3)
}

fn script() -> Value {
    json!({
        "turn": 7,
        "mic_frames": 60,
        "heard_after_frames": 30,
        "heard": ["what's on my list", "for today"],
        "reply": "You have one task: ship ARC-6.",
        "tts_ms": 1000,
    })
}

#[test]
fn voice_turn_and_display_through_a_simulated_phone() {
    let chain = fixture("fixtures/registry/chain.json");
    let path = root().join("fixtures/arcd/voice-turn.json");
    let bless = std::env::var_os("ARCD_BLESS").is_some();
    let stored = (!bless).then(|| fixture("fixtures/arcd/voice-turn.json"));
    let script = stored.as_ref().map(|f| f["script"].clone()).unwrap_or_else(script);
    let turn = script["turn"].as_u64().unwrap() as u32;

    // The mic: Opus frames of a tone (the fixture's, or new ones to bless).
    let mic: Vec<Vec<u8>> = match &stored {
        Some(f) => f["mic"].as_array().unwrap().iter().map(unhex).collect(),
        None => {
            let mut enc = etalk_codec::Encoder::new(16_000, 24_000, None).unwrap();
            let pcm = tone(320 * script["mic_frames"].as_u64().unwrap() as usize);
            pcm.chunks(320)
                .map(|c| {
                    let mut p = [0u8; 400];
                    let n = enc.encode(c, &mut p).unwrap();
                    p[..n].to_vec()
                })
                .collect()
        }
    };

    let prompts = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script, false);
    let mut log: Vec<Value> = Vec::new();
    let mut note = |step: &str, got: &Got| {
        log.push(json!({
            "step": step,
            "events": got.events.iter().map(event_json).collect::<Vec<_>>(),
            "audio": got.audio.len(),
            "display": got.display.len(),
            "local": got.local.iter().map(|l| l.t().to_string()).collect::<Vec<_>>(),
        }));
    };

    let got = handshake(&mut r, &chain, init, &msg1);
    note("sealed", &got);
    assert_eq!(r.hub.sealed_arcs(), vec![key32(&chain["arc"]["ed25519_pk"])]);

    note("ping", &r.seal(&Sealed::Command(Command::Ping)));
    note("talk.start", &r.seal(&Sealed::Command(Command::TalkStart { turn })));
    let mut heard = Got::default();
    for (seq, opus) in mic.iter().enumerate() {
        let g = r.seal(&Sealed::Audio {
            stream: 0,
            seq: seq as u16,
            opus: opus.clone(),
        });
        heard.events.extend(g.events);
    }
    note("mic", &heard);
    note(
        "audio_end",
        &r.seal(&Sealed::AudioEnd {
            stream: 0,
            frames: mic.len() as u16,
        }),
    );
    let reply = r.seal(&Sealed::Command(Command::TalkEnd { turn, frames: None }));
    // TTS audio, decoded as the ARC would.
    let mut out = etalk_codec::Uplink::new(16_000).unwrap();
    let mut samples = 0;
    for a in &reply.audio {
        if let Sealed::Audio { stream, seq, opus } = a {
            assert!(*stream >= 0x80);
            samples += out.push(*seq, opus).len();
        }
    }
    assert!(matches!(reply.audio.last(), Some(Sealed::AudioEnd { .. })));
    assert_eq!(samples, 16 * script["tts_ms"].as_u64().unwrap() as usize);
    note("talk.end", &reply);
    assert_eq!(
        *prompts.lock().unwrap(),
        vec![format!(
            "{} {}",
            script["heard"][0].as_str().unwrap(),
            script["heard"][1].as_str().unwrap()
        )]
    );
    note("tick", &r.tick(Duration::from_secs(1)));

    // The show tool: DISPLAY frames, a keyframe on refresh, then a clear.
    let surface = serde_json::from_value(json!({
        "version": "1.0",
        "root": {"id": "root", "component": "Stack", "props": {"direction": "vertical", "gap": "sm", "align": "center", "justify": "center"},
                 "style": {"width": "100%", "height": "100%", "padding": 28},
                 "children": [{"id": "t", "component": "Text", "props": {"text": {"@path": "/title"}, "variant": "body"}}]},
        "data": {"title": "Ship ARC-6"}
    }))
    .unwrap();
    let (tx, rx) = flume::bounded(1);
    let shown = r.run(Input::Show {
        surface: Some(surface),
        origin: Origin::Elsewhere,
        reply: Some(tx),
    });
    assert_eq!(
        rx.recv().unwrap(),
        Ok("Shown on the ARC (it stays until the next show).".into())
    );
    assert!(!shown.display.is_empty() && shown.display[0].key, "a keyframe");
    assert!(shown.display.iter().all(|m| m.parts as usize == shown.display.len()));
    note("show", &shown);
    let refresh = r.uplink(
        Kind::Local,
        &Local::DisplayRefresh {
            input: None,
            screen: None,
            icons: None,
        }
        .encode()
        .unwrap(),
    );
    assert!(refresh.display[0].key);
    note("display.refresh", &refresh);
    let (tx, rx) = flume::bounded(1);
    let cleared = r.run(Input::Show {
        surface: None,
        origin: Origin::Elsewhere,
        reply: Some(tx),
    });
    assert!(rx.recv().unwrap().is_ok());
    assert_eq!(cleared.local, vec![Local::DisplayClear]);
    note("clear", &cleared);
    // A refresh with no surface is told so (amendments 15): a surface the
    // ARC kept goes away.
    let refresh = r.uplink(
        Kind::Local,
        &Local::DisplayRefresh {
            input: Some(1),
            screen: None,
            icons: None,
        }
        .encode()
        .unwrap(),
    );
    assert!(refresh.display.is_empty());
    assert_eq!(refresh.local, vec![Local::DisplayClear]);
    note("refresh_cleared", &refresh);

    let mic_hex: Vec<String> = mic.iter().map(hex::encode).collect();
    let fresh = json!({
        "description": "arcd end to end (#ARC-6): the ARC (fixtures/registry/chain.json's seeds, ephemerals and certs) through a simulated phone relay (ArcLink, relay mode) to the hub as chain.json's runner endpoint. `script` drives the scripted speech and agent; `mic` = the turn's Opus frames (16 kHz mono, 20 ms); `steps` = what the ARC receives after each step: sealed EVENTs (glances by item count), TTS audio messages, DISPLAY messages and LOCAL messages.",
        "script": script,
        "mic": mic_hex,
        "steps": log,
    });
    if bless {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&fresh).unwrap() + "\n").unwrap();
    } else {
        assert_eq!(
            stored.unwrap()["steps"],
            fresh["steps"],
            "fixtures/arcd/voice-turn.json drifted (ARCD_BLESS=1 rewrites it)"
        );
    }
}

/// The ARC connects again: a fresh handshake of the same identity.
fn reconnect(r: &mut Rig, chain: &Value) -> Got {
    reconnect_for(r, chain, WaitsFor::Unsaid)
}

/// [`reconnect`] of an ARC that says which answer it still waits for.
fn reconnect_for(r: &mut Rig, chain: &Value, waits_for: WaitsFor) -> Got {
    let (init, msg1) = Initiator::start_with_ephemeral(
        &key32(&chain["arc"]["ed25519_seed"]),
        Some(unhex(&chain["arc"]["cert"])),
        &key32(&chain["arc"]["ephemeral_sk"]),
    )
    .unwrap();
    match waits_for {
        WaitsFor::Unsaid => handshake(r, chain, init, &msg1),
        said => handshake_msg3(r, chain, init.waits_for(said), &msg1, None),
    }
}

fn refresh(r: &mut Rig, input: Option<u32>) -> Got {
    r.uplink(
        Kind::Local,
        &Local::DisplayRefresh {
            input,
            screen: None,
            icons: None,
        }
        .encode()
        .unwrap(),
    )
}

fn show(r: &mut Rig, root: Value) -> Got {
    let surface = serde_json::from_value(json!({"version": "1.0", "root": root, "data": {"on": false}})).unwrap();
    r.run(Input::Show {
        surface: Some(surface),
        origin: Origin::Elsewhere,
        reply: None,
    })
}

/// Amendments 31 (#ARC-115): an ARC that takes sealed screens gets no other,
/// however it is asked; an older one still gets plain ones.
#[test]
fn screens_go_inside_the_session() {
    let chain = fixture("fixtures/registry/chain.json");
    let hi = || json!({"id": "t", "component": "Text", "props": {"text": "Hi"}});
    for sealed in [true, false] {
        let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), false);
        if sealed {
            handshake_msg3(&mut r, &chain, init.sealed_screens(), &msg1, None);
        } else {
            handshake(&mut r, &chain, init, &msg1);
        }
        let all = |got: &Got| {
            assert!(!got.display.is_empty() && got.display[0].key);
            assert_eq!(
                got.sealed_screens,
                if sealed { got.display.len() } else { 0 }
            );
        };
        all(&show(&mut r, hi()));
        // Asked in plain, as anyone on the way could.
        all(&refresh(&mut r, Some(1)));
        all(&refresh(&mut r, None));

        // A part that never got to the phone: a keyframe with the next word.
        let surface = serde_json::from_value(json!({"version": "1.0", "root": hi()})).unwrap();
        let out = r.hub.handle(
            Input::Show {
                surface: Some(surface),
                origin: Origin::Elsewhere,
                reply: None,
            },
            r.now,
        );
        for Output::Send { to, bytes, .. } in out {
            r.run(Input::Undelivered { to, bytes });
        }
        all(&ping(&mut r));
        assert!(ping(&mut r).display.is_empty(), "once");
    }
}

/// The IMAGE op's `pic` and the texts of what the ARC got.
fn picture_of(got: &Got) -> (Option<u32>, Vec<String>) {
    use eui_micro::display::Op;
    use eui_micro::wire::WireOp;
    let (mut pic, mut texts) = (None, Vec::new());
    for op in got.display.iter().flat_map(|m| &m.patches).flat_map(|p| &p.ops) {
        match op {
            WireOp::Draw(Op::Image { pic: id, .. }) => pic = Some(*id),
            WireOp::Draw(Op::Text { text, .. }) => texts.push(text.clone()),
            _ => {}
        }
    }
    (pic, texts)
}

fn cat(src: &str) -> Value {
    json!({"id": "p", "component": "Image", "props": {"src": src, "alt": "A cat"}, "style": {"width": 150, "height": 150}})
}

/// A rig whose ARC paints pictures.
fn picture_rig(extra: Value) -> (Value, Rig) {
    let chain = fixture("fixtures/registry/chain.json");
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &quick_script(extra), false);
    handshake_msg3(&mut r, &chain, init.pictures(), &msg1, None);
    (chain, r)
}

const TICK: Duration = Duration::from_millis(50);

/// Amendments 34 (#ARC-134): the screen comes at once, the picture with a
/// diff, its file part by part.
#[test]
fn an_arc_fetches_the_pictures_on_its_screen() {
    let (_, mut r) = picture_rig(json!({}));
    let first = show(&mut r, cat("https://example.com/cat.png"));
    assert!(first.display[0].key);
    assert_eq!(picture_of(&first), (None, vec![]));
    let diff = r.tick(TICK);
    assert!(!diff.display[0].key && diff.sealed_screens == diff.display.len());
    let id = picture_of(&diff).0.expect("the IMAGE op");

    let mut file: Vec<u8> = Vec::new();
    loop {
        let off = file.len() as u32;
        let got = r.seal(&Sealed::Command(Command::PicGet { id, off, n: 1 }));
        let [Event::PicPart { id: of, size, off: at, d }] = &got.events[..] else { panic!("{:?}", got.events) };
        assert_eq!((*of, *at), (id, off));
        file.extend(d);
        assert!(d.len() == 960 || file.len() == *size as usize);
        if file.len() == *size as usize {
            break;
        }
    }
    assert!(file.len() > 960 && file[..2] == [0xff, 0xd8]);
    // Asked again, the same part again.
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 960, n: 1 }));
    assert!(matches!(&got.events[..], [Event::PicPart { d, .. }] if d[..] == file[960..(1920).min(file.len())]));

    // In plain, as anyone on the way could: nothing.
    let plain = Sealed::Command(Command::PicGet { id, off: 0, n: 1 }).encode().unwrap()[1..].to_vec();
    let env = Envelope { arc_pk: r.link.arc_pk, kind: Kind::Local, bytes: plain, screen: false };
    let got = r.run(Input::Relay { from: PHONE.into(), bytes: env.encode().unwrap() });
    assert!(got.events.is_empty() && got.local.is_empty());

    // One that isn't on the screen; the screen keeps its picture.
    let got = r.seal(&Sealed::Command(Command::PicGet { id: id ^ 1, off: 0, n: 1 }));
    assert_eq!(got.events, vec![Event::PicNone { id: id ^ 1 }]);
    assert!(got.display.is_empty());

    // It didn't work there: words, and no such picture any more.
    let got = r.seal(&Sealed::Command(Command::PicBad { id }));
    assert_eq!(picture_of(&got), (None, vec!["A cat".into()]));
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 }));
    assert_eq!(got.events, vec![Event::PicNone { id }]);
    // Nor with the next show; in the next session again.
    show(&mut r, cat("https://example.com/cat.png"));
    assert_eq!(picture_of(&r.tick(TICK)), (None, vec!["A cat".into()]));
}

/// As the computer's own: for a chat's screen only when switched on.
struct Switched(arc_pictures::Switch);

impl Loader for Switched {
    fn load(&self, load: Load) {
        if load.origin() == Origin::ThisComputer || self.0.on() {
            TestPictures.load(load);
        }
    }
}

/// Amendments 39 (#ARC-134): off until a phone says otherwise, and at once
/// both ways. Every phone of the user hears what counts.
#[test]
fn a_phone_switches_a_chats_pictures_on_and_off() {
    let dir = std::env::temp_dir().join(format!("arc-e2e-pictures-{}", std::process::id()));
    let (_, mut r) = picture_rig(json!({"pictures": dir.to_str().unwrap()}));
    r.trust.phones_removed.lock().unwrap().push("somebody else".into());
    // What the phones hear of `c` from `from`.
    let relay = |r: &mut Rig, from: &str, c: Command| -> Vec<(String, Event)> {
        let bytes = arc_proto::voice_wire::encode(&Sealed::Command(c)).unwrap();
        let outs = r.hub.handle(Input::Relay { from: from.into(), bytes }, r.now);
        let heard = |Output::Send { to, bytes, .. }| match arc_proto::voice_wire::decode(&bytes) {
            Ok(Sealed::Event(e @ Event::PicturesWeb { .. })) => Some((to, e)),
            _ => None,
        };
        outs.into_iter().filter_map(heard).collect()
    };
    let screen = |r: &mut Rig| {
        r.tick(TICK);
        picture_of(&r.tick(TICK))
    };
    let web = |on, at| Command::PicturesWeb { on, at };
    let says = |to: &str, on, at| (to.to_string(), Event::PicturesWeb { on, at });
    let words = (None, vec!["A cat".to_string()]);

    show(&mut r, cat("https://example.com/cat.png"));
    assert_eq!(picture_of(&r.tick(TICK)), words, "never told");
    assert!(relay(&mut r, PHONE, Command::VoicesGet).is_empty(), "nor does it say so");
    assert!(relay(&mut r, "somebody else", web(true, 1)).is_empty(), "only a phone of the user's");
    assert_eq!(screen(&mut r), (None, vec![]));
    assert_eq!(relay(&mut r, PHONE, web(true, 1)), [says(PHONE, true, 1)]);
    let id = screen(&mut r).0.expect("the picture");
    assert!(matches!(&r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 })).events[..], [Event::PicPart { .. }]));

    // Another phone connects, and turns it off.
    assert_eq!(relay(&mut r, "second", Command::VoicesGet), [says("second", true, 1)]);
    assert!(relay(&mut r, "second", Command::VoicesGet).is_empty(), "once");
    assert_eq!(relay(&mut r, "second", web(false, 2)), [says("second", false, 2), says(PHONE, false, 2)]);
    assert_eq!(screen(&mut r), words);
    assert_eq!(r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 })).events, [Event::PicNone { id }]);
    // The first one's old choice: it alone hears what counts.
    assert_eq!(relay(&mut r, PHONE, web(true, 1)), [says(PHONE, false, 2)]);
    show(&mut r, cat("https://example.com/cat.png"));
    assert_eq!(picture_of(&r.tick(TICK)), words);

    // On again, until another account is signed in on this computer.
    r.hub.handle(Input::Account(vec!["me".into()]), r.now);
    assert_eq!(relay(&mut r, PHONE, web(true, 3)).len(), 2);
    assert!(screen(&mut r).0.is_some());
    r.hub.handle(Input::Account(vec!["you".into()]), r.now);
    assert_eq!(screen(&mut r), words);
    r.hub.handle(Input::PeerGone { from: "second".into() }, r.now);
    assert!(relay(&mut r, "second", Command::VoicesGet).is_empty(), "nothing is kept");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The ARC forgets its pictures with every session; they aren't loaded again
/// after a short break, unless they went meanwhile.
#[test]
fn a_short_break_loads_no_picture_again() {
    let meanwhile: [(&str, bool, fn(&mut Rig, &Value)); 3] = [
        ("nothing", true, |r, _| assert!(r.run(Input::DevicesChanged).events.is_empty())),
        ("somebody else signed in", false, |r, _| drop(r.run(Input::Account(vec!["you".into()])))),
        ("the ARC was removed, then added again", false, |r, chain| {
            let before = r.trust.registry.lock().unwrap().clone();
            revoke_arc(r, chain);
            r.run(Input::DevicesChanged);
            *r.trust.registry.lock().unwrap() = before;
        }),
    ];
    for (what, stays, happens) in meanwhile {
        let (chain, mut r) = picture_rig(json!({}));
        show(&mut r, cat("https://example.com/cat.png"));
        let id = picture_of(&r.tick(TICK)).0.expect("the picture");
        gone(&mut r);
        // Its session isn't used again.
        r.run(Input::Unchecked { from: PHONE.into() });
        happens(&mut r, &chain);
        let (init, msg1) = Initiator::start_with_ephemeral(
            &key32(&chain["arc"]["ed25519_seed"]),
            Some(unhex(&chain["arc"]["cert"])),
            &key32(&chain["arc"]["ephemeral_sk"]),
        )
        .unwrap();
        let back = handshake_msg3(&mut r, &chain, init.pictures(), &msg1, None);
        assert_eq!(picture_of(&back), (stays.then_some(id), vec![]), "{what}");
        if !stays {
            assert_eq!(picture_of(&r.tick(TICK)).0, Some(id), "{what}: loaded anew");
        }
        assert!(matches!(&r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 })).events[..], [Event::PicPart { .. }]));
    }
}

#[test]
fn past_the_end_of_a_picture_is_nothing() {
    let (_, mut r) = picture_rig(json!({}));
    show(&mut r, cat("https://example.com/cat.png"));
    let id = picture_of(&r.tick(TICK)).0.unwrap();
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: u32::MAX, n: 1 }));
    assert_eq!(got.events, vec![Event::PicNone { id }]);
    assert_eq!(picture_of(&got), (None, vec!["A cat".into()]), "the description by itself");
}

/// The ARC asks for the next parts while another screen is on its way: the
/// picture isn't there now, but nothing is wrong with it.
#[test]
fn a_late_request_doesnt_spoil_a_picture() {
    let (_, mut r) = picture_rig(json!({}));
    show(&mut r, cat("https://example.com/cat.png"));
    let id = picture_of(&r.tick(TICK)).0.unwrap();
    r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 }));
    show(&mut r, words());
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 960, n: 1 }));
    assert_eq!(got.events, vec![Event::PicNone { id }]);
    assert!(got.display.is_empty(), "the new screen stays");
    show(&mut r, cat("https://example.com/cat.png"));
    assert_eq!(picture_of(&r.tick(TICK)).0, Some(id));
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 }));
    assert!(matches!(&got.events[..], [Event::PicPart { off: 0, .. }]));
}

#[test]
fn an_older_arc_gets_the_description() {
    let chain = fixture("fixtures/registry/chain.json");
    for sealed in [true, false] {
        let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), false);
        if sealed {
            handshake_msg3(&mut r, &chain, init.sealed_screens(), &msg1, None);
        } else {
            handshake(&mut r, &chain, init, &msg1);
        }
        let got = show(&mut r, cat("https://example.com/cat.png"));
        assert_eq!(picture_of(&got), (None, vec!["A cat".into()]));
        assert!(r.tick(TICK).display.is_empty());
    }
}

/// Only the tool of an agent on this computer names files here.
#[test]
fn a_file_only_from_the_tool_never_from_a_chat() {
    let (_, mut r) = picture_rig(json!({}));
    let surface = || serde_json::from_value(json!({"version": "1.0", "root": cat("/a.png")})).unwrap();
    r.run(Input::Show { surface: Some(surface()), origin: Origin::ThisComputer, reply: None });
    assert!(picture_of(&r.tick(TICK)).0.is_some());
    r.run(Input::Agent(AgentEvent::Show(surface())));
    assert_eq!(picture_of(&r.tick(TICK)), (None, vec!["A cat".into()]));
}

/// An app's screen shows descriptions: at once, with new data, and also when
/// it goes on with what a chat drew.
#[test]
fn an_apps_screen_shows_descriptions() {
    use backend_arc::apps::Told;
    use eui_core::catalog::{A2UI_VERSION, CORE_MICRO_CATALOG_ID};

    let (chain, mut r) = picture_rig(json!({}));
    let arc = key32(&chain["arc"]["ed25519_pk"]);
    let screen = |alt: &str, fresh: bool| {
        let messages = vec![json!({"version": A2UI_VERSION, "createSurface": {
            "surfaceId": "app", "catalogId": CORE_MICRO_CATALOG_ID,
            "components": [{"id": "root", "component": "Image", "src": "https://example.com/cat.png", "alt": {"@path": "/alt"},
                "style": {"width": 150, "height": 150}}],
            "dataModel": {"alt": alt}}})];
        Input::Apps(Told::Screen { arc, messages, fresh, repeat: Vec::new(), private: false })
    };
    for _ in 0..2 {
        assert_eq!(picture_of(&r.run(screen("A cat", true))), (None, vec!["A cat".into()]));
        assert_eq!(picture_of(&r.run(screen("A dog", false))), (None, vec!["A dog".into()]));
        assert!(r.tick(TICK).display.is_empty());
        show(&mut r, cat("https://example.com/cat.png"));
        assert!(picture_of(&r.tick(TICK)).0.is_some(), "a chat's has its picture");
    }
}

/// The parts among the events: `(off, length)`, and the picture's size.
fn parts(got: &Got) -> (Vec<(u32, usize)>, u32) {
    let mut whole = 0;
    let parts = got.events.iter().filter_map(|e| match e {
        Event::PicPart { size, off, d, .. } => {
            whole = *size;
            Some((*off, d.len()))
        }
        _ => None,
    });
    (parts.collect(), whole)
}

/// A screen without a picture.
fn words() -> Value {
    json!({"id": "t", "component": "Text", "props": {"text": "Hello"}})
}

/// One request gets up to eight parts, one per tick, each 960 B but the last,
/// and nothing past the end.
#[test]
fn one_request_gets_several_parts() {
    let (_, mut r) = picture_rig(json!({}));
    show(&mut r, cat("https://example.com/cat.png"));
    let id = picture_of(&r.tick(TICK)).0.unwrap();
    // What one request gets, over more ticks than it may take.
    let ask = |r: &mut Rig, off: u32, n: u32| {
        let first = r.seal(&Sealed::Command(Command::PicGet { id, off, n }));
        let (mut all, size) = parts(&first);
        assert_eq!(all.len(), 1, "the first at once");
        for _ in 0..12 {
            let (more, _) = parts(&r.tick(TICK));
            assert!(more.len() <= 1, "never a burst");
            all.extend(more);
        }
        (all, size)
    };
    let (_, size) = ask(&mut r, 0, 1);
    assert!(size > 9 * 960, "the test needs a larger picture: {size}");
    for (n, count) in [(0, 1), (1, 1), (3, 3), (8, 8), (9, 8), (u32::MAX, 8)] {
        let (got, _) = ask(&mut r, 960, n);
        assert_eq!(got, (1..=count).map(|i| (i * 960, 960)).collect::<Vec<_>>(), "n = {n}");
    }
    // Stops at the end.
    let last = (size - 1) / 960 * 960;
    let (got, _) = ask(&mut r, last - 960, 8);
    assert_eq!(got, [(last - 960, 960), (last, (size - last) as usize)]);

    // A new request replaces what is left of the one before.
    r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 8 }));
    assert_eq!(ask(&mut r, 1920, 1).0, [(1920, 960)]);

    // Another screen in between: the rest just doesn't come, and the picture
    // still works when it is shown again.
    r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 8 }));
    show(&mut r, words());
    for _ in 0..3 {
        let got = r.tick(TICK);
        assert!(!got.events.iter().any(|e| matches!(e, Event::PicPart { .. } | Event::PicNone { .. })));
    }
    show(&mut r, cat("https://example.com/cat.png"));
    assert_eq!(picture_of(&r.tick(TICK)).0, Some(id));
}

/// The person starts to talk: what hasn't gone out never does, until the ARC
/// asks again.
#[test]
fn talking_drops_the_parts_on_their_way() {
    let (_, mut r) = picture_rig(json!({"agent": "silent"}));
    show(&mut r, cat("https://example.com/cat.png"));
    let id = picture_of(&r.tick(TICK)).0.unwrap();
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 8 }));
    assert_eq!(parts(&got).0, [(0, 960)]);
    let got = r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    assert!(parts(&got).0.is_empty());
    for _ in 0..10 {
        assert!(parts(&r.tick(TICK)).0.is_empty());
    }
    // Asked for in the turn: it comes, further apart.
    r.seal(&Sealed::Command(Command::PicGet { id, off: 960, n: 2 }));
    let got: Vec<usize> = (0..8).map(|_| parts(&r.tick(TICK)).0.len()).collect();
    assert_eq!(got, [0, 0, 1, 0, 0, 1, 0, 0]);
}

/// Several parts asked for during an answer: speech that is due goes out
/// between them.
#[test]
fn speech_goes_between_the_parts_of_one_request() {
    let (_, mut r) = picture_rig(json!({"agent": "silent", "tts_ms": 8000}));
    show(&mut r, cat("https://example.com/cat.png"));
    let id = picture_of(&r.tick(TICK)).0.unwrap();
    talk(&mut r, 5, 60);
    r.run(answer(5));
    r.tick(TICK);
    r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 8 }));
    let (mut got, mut speech) = (0, 0);
    // Four parts take two seconds.
    for _ in 0..60 {
        r.now += TICK;
        let outs = r.hub.handle(Input::Tick, r.now);
        speech += outs.iter().filter(|Output::Send { channel, .. }| *channel == arc_proto::relay::Channel::Call).count();
        let (now, _) = parts(&r.deliver(outs));
        assert!(now.len() <= 1);
        if !now.is_empty() {
            assert!(speech > 0, "speech before part {got}");
            (got, speech) = (got + 1, 0);
        }
    }
    assert!((4..=6).contains(&got), "{got}");
}

/// While the ARC gets an answer spoken, a part waits a moment and goes out
/// behind the speech that is due.
#[test]
fn a_part_never_overtakes_speech() {
    let (_, mut r) = picture_rig(json!({"agent": "silent", "tts_ms": 8000}));
    show(&mut r, cat("https://example.com/cat.png"));
    let id = picture_of(&r.tick(TICK)).0.unwrap();
    talk(&mut r, 5, 60);
    r.run(answer(5));
    r.tick(TICK);
    let is_part = |e: &Event| matches!(e, Event::PicPart { .. });
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 }));
    assert!(!got.events.iter().any(is_part));
    let (mut waited, mut speech) = (Duration::ZERO, 0);
    loop {
        waited += TICK;
        r.now += TICK;
        let outs = r.hub.handle(Input::Tick, r.now);
        let audio: Vec<bool> = outs
            .iter()
            .map(|Output::Send { channel, .. }| *channel == arc_proto::relay::Channel::Call)
            .collect();
        speech += audio.iter().filter(|a| **a).count();
        let got = r.deliver(outs);
        if got.events.iter().any(is_part) {
            assert_eq!(audio.last(), Some(&false), "behind the speech");
            assert!(audio[..audio.len() - 1].iter().all(|a| *a));
            break;
        }
    }
    assert!(waited >= Duration::from_millis(500) && waited <= Duration::from_secs(1), "{waited:?}");
    assert!(speech > 0);
    // The phone goes to sleep with a request open: it is dropped, not refused.
    r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 }));
    gone(&mut r);
    r.tick(Duration::from_secs(1));
    ping(&mut r);
    let got = r.seal(&Sealed::Command(Command::PicGet { id, off: 0, n: 1 }));
    let all = hear_out(&mut r, got);
    assert!(all.events.iter().any(is_part), "{:?}", all.events);
}

/// Amendments 15: `display.refresh` is always answered, and the surface's
/// frames keep counting over it and over a reconnect.
#[test]
fn a_refresh_gets_a_keyframe_or_a_clear() {
    let chain = fixture("fixtures/registry/chain.json");
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), false);
    handshake(&mut r, &chain, init, &msg1);
    let got = refresh(&mut r, Some(1));
    assert!(got.display.is_empty());
    assert_eq!(got.local, vec![Local::DisplayClear], "nothing shown");

    let shown = show(&mut r, json!({"id": "t", "component": "Text", "props": {"text": "Hi"}}));
    let first = shown.display[0].frame;
    let got = refresh(&mut r, Some(1));
    assert!(got.display[0].key && got.local.is_empty());
    assert_eq!(got.display[0].frame, first + 1);

    // This ARC asks by itself, so the new session paints nothing unasked.
    let got = reconnect(&mut r, &chain);
    assert!(!got.events.is_empty() && got.display.is_empty() && got.local.is_empty());
    let got = refresh(&mut r, Some(1));
    assert!(got.display[0].key);
    assert_eq!(got.display[0].frame, first + 2);
}

fn tap(r: &mut Rig, surface: u32, frame: u16, el: u16) -> Got {
    r.seal(&Sealed::Command(Command::DisplayTap {
        surface,
        frame: Some(frame),
        el,
        n: None,
    }))
}

fn acks(got: &Got) -> Vec<(u32, u16, u16, bool)> {
    got.events
        .iter()
        .filter_map(|e| match e {
            Event::DisplayAck { surface, frame, el, ok, .. } => Some((*surface, *frame, *el, *ok)),
            _ => None,
        })
        .collect()
}

/// The last input table in `got`: the surface, its elements, the frame.
fn table(got: &Got) -> (u32, Vec<u16>, u16) {
    let m = got.display.iter().rev().find(|m| m.input.is_some()).expect("a table");
    let t = m.input.as_ref().unwrap();
    (t.surface, t.elements.iter().map(|e| e.el).collect(), m.frame)
}

/// A Button that flips its own label (`set`) and one that tells the agent.
fn two_buttons() -> Value {
    json!({"id": "root", "component": "Stack", "children": [
        {"id": "state", "component": "Text", "props": {"text": {"@path": "/on"}}},
        {"id": "flip", "component": "Button", "props": {"label": "Turn on"},
         "on": {"press": {"functionCall": {"@call": "set", "args": {"path": "/on", "value": true}}}}},
        {"id": "merge", "component": "Button", "props": {"label": "Merge"},
         "on": {"press": {"event": {"name": "merge", "context": {"pr": 31}}}}}
    ]})
}

/// Amendments 36: a numbered tap runs once, also when it comes again after a
/// new session; another number is another press, in whatever order.
#[test]
fn a_numbered_tap_runs_once() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script(), false);
    handshake(&mut r, &chain, init, &msg1);
    show(&mut r, two_buttons());
    let (surface, els, frame) = table(&refresh(&mut r, Some(1)));
    let press = |r: &mut Rig, surface: u32, frame: u16, n: u32| {
        let got = r.seal(&Sealed::Command(Command::DisplayTap { surface, frame: Some(frame), el: els[1], n: Some(n) }));
        let ack = got.events.iter().find(|e| matches!(e, Event::DisplayAck { .. })).cloned();
        ack.expect("an ack")
    };
    let ack = |surface: u32, frame: u16, ok: bool, n: u32| Event::DisplayAck { surface, frame, el: els[1], ok, n: Some(n) };
    let count = || prompts.lock().unwrap().len();
    assert_eq!(press(&mut r, surface, frame, 4_000_000_000), ack(surface, frame, true, 4_000_000_000));
    assert_eq!(count(), 1);
    assert_eq!(press(&mut r, surface, frame, 4_000_000_000), ack(surface, frame, true, 4_000_000_000));
    assert_eq!(count(), 1, "the same ack, nothing run");
    press(&mut r, surface, frame, 7);
    assert_eq!(count(), 2);

    // The connection dropped before the ack came.
    reconnect(&mut r, &chain);
    let (same, _, _) = table(&refresh(&mut r, Some(1)));
    assert_eq!(same, surface);
    assert_eq!(press(&mut r, surface, frame, 7), ack(surface, frame, true, 7));
    assert_eq!(count(), 2);
    press(&mut r, surface, frame, 8);
    assert_eq!(count(), 3, "pressed before it dropped, never arrived: runs now");

    // Another surface: its own numbers, and the old one's are over.
    let (next, _, frame) = table(&show(&mut r, two_buttons()));
    assert_eq!(press(&mut r, surface, frame, 9), ack(surface, frame, false, 9));
    assert_eq!(press(&mut r, next, frame, 7), ack(next, frame, true, 7));
    assert_eq!(count(), 4);
}

/// Amendments 15 (#ARC-34): tables only after `input`, a tap's ack and
/// frame, stale taps, the event to the agent, leaving the surface.
#[test]
fn taps_on_a_shown_surface() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script(), false);
    handshake(&mut r, &chain, init, &msg1);

    let shown = show(&mut r, two_buttons());
    assert!(!shown.display.is_empty());
    assert!(shown.display.iter().all(|m| m.input.is_none()), "not asked for yet");
    let key = refresh(&mut r, Some(1));
    assert!(key.display[0].key);
    let (surface, els, frame) = table(&key);
    assert_ne!(surface, 0);
    assert_eq!(els.len(), 2);

    // The press changes the surface: the ack first, then a new frame.
    let got = tap(&mut r, surface, frame, els[0]);
    assert_eq!(acks(&got), vec![(surface, frame, els[0], true)]);
    assert!(!got.display.is_empty() && !got.display[0].key);
    assert_eq!(got.display[0].frame, frame + 1);
    assert!(prompts.lock().unwrap().is_empty(), "`set` stays on the surface");

    // Stale: an older frame than the change, another surface, no such element.
    for (s, f, el) in [
        (surface, frame.wrapping_sub(1), els[1]),
        (surface.wrapping_add(1), frame + 1, els[1]),
        (surface, frame + 1, 999),
    ] {
        let got = tap(&mut r, s, f, el);
        assert_eq!(acks(&got), vec![(s, f, el, false)]);
        assert!(got.display.is_empty() && got.local.is_empty());
    }
    assert!(prompts.lock().unwrap().is_empty());

    // An event goes to the agent; its words come back as a reply.
    let got = tap(&mut r, surface, frame + 1, els[1]);
    assert_eq!(acks(&got), vec![(surface, frame + 1, els[1], true)]);
    assert_eq!(
        *prompts.lock().unwrap(),
        vec![r#"The user tapped merge on the ARC: merge {"pr":31}"#.to_string()]
    );
    assert!(got.events.iter().any(|e| matches!(e, Event::Reply { .. })));

    // A new show is a new surface; a tap made on the old one is stale.
    let next = show(&mut r, two_buttons());
    let (second, els, frame) = table(&next);
    assert_ne!(second, surface);
    assert_eq!(
        acks(&tap(&mut r, surface, frame, els[0])),
        vec![(surface, frame, els[0], false)]
    );

    // Left: over until the next show, also after a reconnect.
    r.seal(&Sealed::Command(Command::DisplayClose { surface }));
    assert!(!refresh(&mut r, Some(1)).display.is_empty(), "an old id closes nothing");
    r.seal(&Sealed::Command(Command::DisplayClose { surface: second }));
    assert!(!acks(&tap(&mut r, second, frame, els[0]))[0].3);
    for _ in 0..2 {
        let got = refresh(&mut r, Some(1));
        assert!(got.display.is_empty());
        assert_eq!(got.local, vec![Local::DisplayClear]);
        assert!(reconnect(&mut r, &chain).display.is_empty());
    }

    // In a new session the table needs `input` again.
    let shown = show(&mut r, two_buttons());
    assert!(!shown.display.is_empty() && shown.display.iter().all(|m| m.input.is_none()));
    table(&refresh(&mut r, Some(1)));
}

/// The canvas a keyframe tiles.
fn extent(got: &Got) -> (i32, i32) {
    assert!(got.display[0].key);
    got.display.iter().flat_map(|m| &m.patches).fold((0, 0), |(w, h), p| {
        (w.max(p.rect.x + p.rect.w), h.max(p.rect.y + p.rect.h))
    })
}

/// Amendments 17 (#ARC-43), through the phone's relay: the surface is laid
/// out for the screen the ARC reports, keeps its id, state and frame count
/// when that changes, and a tap on the old layout is stale.
#[test]
fn the_arc_reports_its_screen() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script(), false);
    handshake(&mut r, &chain, init, &msg1);
    let sized = |r: &mut Rig, screen: Option<Screen>| {
        let l = Local::DisplayRefresh {
            input: Some(1),
            screen,
            icons: None,
        };
        r.uplink(Kind::Local, &l.encode().unwrap())
    };
    let rect = Screen {
        w: 368,
        h: 448,
        round: false,
    };
    show(&mut r, two_buttons());
    let round = sized(&mut r, None);
    assert_eq!(extent(&round), (466, 466));
    let (surface, els, frame) = table(&round);

    // A tap changes the surface's state on the round layout.
    let got = tap(&mut r, surface, frame, els[0]);
    assert!(acks(&got)[0].3);
    let frame = got.display.last().unwrap().frame;

    let key = sized(&mut r, Some(rect));
    assert_eq!(extent(&key), (368, 448));
    let (same, els, now) = table(&key);
    assert_eq!((same, now), (surface, frame + 1), "the same surface, counting on");
    let t = key.display.iter().find_map(|m| m.input.as_ref()).unwrap();
    assert!(t
        .elements
        .iter()
        .all(|e| e.rect.x + e.rect.w <= 368 && e.rect.y + e.rect.h <= 448));

    // Made on the old layout: stale. Without a frame: the new table counts.
    assert_eq!(
        acks(&tap(&mut r, surface, frame, els[1])),
        vec![(surface, frame, els[1], false)]
    );
    assert!(prompts.lock().unwrap().is_empty());
    let no_frame = |r: &mut Rig, surface: u32, el: u16| {
        r.seal(&Sealed::Command(Command::DisplayTap {
            surface,
            frame: None,
            el,
            n: None,
        }))
    };
    assert_eq!(
        acks(&no_frame(&mut r, surface, els[1])),
        vec![(surface, now, els[1], true)]
    );
    assert_eq!(prompts.lock().unwrap().len(), 1);
    assert!(!acks(&no_frame(&mut r, surface.wrapping_add(1), els[1]))[0].3);
    assert!(!acks(&no_frame(&mut r, surface, 999))[0].3);

    // The same screen again makes nothing stale.
    sized(&mut r, Some(rect));
    assert!(acks(&tap(&mut r, surface, now, els[1]))[0].3);

    // A new session: a show comes before its first refresh.
    reconnect(&mut r, &chain);
    assert_eq!(extent(&show(&mut r, two_buttons())), (368, 448));

    // A bad screen counts as none, and the refresh is still answered.
    let m = fixture("fixtures/proto/messages.json");
    for case in m["local_lenient"].as_array().unwrap() {
        assert_eq!(extent(&sized(&mut r, Some(rect))), (368, 448));
        let got = r.uplink(Kind::Local, &unhex(&case["body"]));
        assert_eq!(extent(&got), (466, 466), "{}", case["name"]);
    }
}

/// A tap while the user speaks waits for the spoken turn.
#[test]
fn a_taps_event_waits_for_the_spoken_turn() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script(), false);
    handshake(&mut r, &chain, init, &msg1);
    show(&mut r, two_buttons());
    let (surface, els, frame) = table(&refresh(&mut r, Some(1)));
    r.seal(&Sealed::Command(Command::TalkStart { turn: 4 }));
    for i in 0..9 {
        // Eight wait, the ninth is refused.
        assert_eq!(acks(&tap(&mut r, surface, frame, els[1]))[0].3, i < 8, "tap {i}");
    }
    assert!(prompts.lock().unwrap().is_empty());
    r.seal(&Sealed::Command(Command::TalkCancel { turn: 4 }));
    for _ in 0..8 {
        r.tick(Duration::from_millis(50));
    }
    assert_eq!(prompts.lock().unwrap().len(), 8);
}

/// From the tap's envelope reaching arcd to its first display message being
/// ready to send (`--nocapture` prints it; a release build is the real one).
#[test]
fn a_tap_is_answered_fast() {
    let chain = fixture("fixtures/registry/chain.json");
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), false);
    handshake(&mut r, &chain, init, &msg1);
    let mut took = Vec::new();
    for _ in 0..50 {
        show(&mut r, two_buttons());
        let (surface, els, frame) = table(&refresh(&mut r, Some(1)));
        let msg = Sealed::Command(Command::DisplayTap {
            surface,
            frame: Some(frame),
            el: els[0],
            n: None,
        });
        let body = r.arc.transport.as_mut().unwrap().seal(&msg.encode().unwrap()).unwrap();
        let bytes = arc_proto::relay::Envelope {
            arc_pk: key32(&chain["arc"]["ed25519_pk"]),
            kind: Kind::Sealed,
            bytes: body,
            screen: false,
        }
        .encode()
        .unwrap();
        let from = PHONE.to_string();
        let start = Instant::now();
        let outs = r.hub.handle(Input::Relay { from, bytes }, r.now);
        took.push(start.elapsed());
        assert!(!r.deliver(outs).display.is_empty());
    }
    took.sort();
    let (median, max) = (took[took.len() / 2], took[took.len() - 1]);
    println!("tap to first display message: median {median:?}, max {max:?}");
    assert!(median < Duration::from_millis(250), "{median:?}");
}

#[test]
fn a_revoked_arc_is_refused() {
    let chain = fixture("fixtures/registry/chain.json");
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), true);
    let got = r.uplink(Kind::Handshake, &msg1);
    let ep_pk = key32(&chain["endpoint"]["ed25519_pk"]);
    let (msg3, _) = init.read_msg2(&got.handshake[0], |p| p.ed25519_pk == ep_pk).unwrap();
    let after = r.uplink(Kind::Handshake, &msg3);
    assert!(after.events.is_empty());
    assert!(r.hub.sealed_arcs().is_empty());
    assert_eq!(chain["revoked_arc"]["endpoint_accepts_msg3"], false);
}

#[test]
fn local_messages_other_than_refresh_are_ignored() {
    let chain = fixture("fixtures/registry/chain.json");
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), false);
    handshake(&mut r, &chain, init, &msg1);
    // A phone that forwards more than it should: the hub draws nothing.
    let env = arc_proto::relay::Envelope {
        arc_pk: key32(&chain["arc"]["ed25519_pk"]),
        kind: Kind::Local,
        bytes: Local::Time { unix: 1, tz: 0 }.encode().unwrap(),
        screen: false,
    };
    let got = r.run(Input::Relay {
        from: PHONE.into(),
        bytes: env.encode().unwrap(),
    });
    assert!(got.display.is_empty() && got.events.is_empty());
    // A turn from an ARC that never handshook through this phone is dropped.
    let other = fragment(Kind::Sealed, 0, &[0; 40], 247).unwrap();
    assert!(r.link.on_uplink(&other[0]).is_some());
}

/// A talk turn of `script` up to talk.end (the key comes up): the ARC's view of talk.end.
fn talk(r: &mut Rig, turn: u32, frames: usize) -> Got {
    r.seal(&Sealed::Command(Command::TalkStart { turn }));
    speak_into(r, 0, frames);
    r.seal(&Sealed::Command(Command::TalkEnd { turn, frames: None }))
}

/// The microphone's next `frames`, counted from `first`.
fn speak_into(r: &mut Rig, first: usize, frames: usize) {
    let mut enc = etalk_codec::Encoder::new(16_000, 24_000, None).unwrap();
    for (seq, c) in tone(320 * frames).chunks(320).enumerate() {
        let mut p = [0u8; 400];
        let n = enc.encode(c, &mut p).unwrap();
        r.seal(&Sealed::Audio {
            stream: 0,
            seq: (first + seq) as u16,
            opus: p[..n].to_vec(),
        });
    }
}

fn quick_script(extra: Value) -> Value {
    let mut s = script();
    s.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s
}

/// The real run on the ARC sim (2026-12-14): the utterance was said before the
/// key came up and the flush heard nothing more, yet the transcript sat out
/// the whole FINAL_WAIT (2.5 s) before the agent got it. Now SETTLE closes it.
#[test]
fn a_turn_said_before_the_key_came_up_closes_after_settle() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(
        &chain,
        Arc::clone(&prompts),
        &quick_script(json!({"flush_heard": false})),
        false,
    );
    handshake(&mut r, &chain, init, &msg1);
    talk(&mut r, 3, 60);
    assert!(prompts.lock().unwrap().is_empty(), "not before SETTLE");
    r.tick(SETTLE - Duration::from_millis(1));
    assert!(prompts.lock().unwrap().is_empty());
    let got = r.tick(Duration::from_millis(1));
    assert_eq!(*prompts.lock().unwrap(), vec!["what's on my list".to_string()]);
    assert!(got.events.contains(&Event::Transcript {
        turn: 3,
        text: "what's on my list".into(),
        is_final: true
    }));
}

/// A computer without a graphics card is still at it long after the question:
/// it is waited for, the ARC shows that it thinks, and all of the words count.
#[test]
fn a_slow_computer_hears_the_whole_question() {
    let (_, mut r, prompts) = sealed_rig(json!({"slow": true, "heard_after_frames": 0}));
    let speech = |e| Input::Speech(e);
    let heard = |turn, text: &str| speech(SpeechEvent::Heard { turn, text: text.into() });
    let thinking = vec![Event::State { s: State::Thinking }];
    let idle = Event::State { s: State::Idle };
    talk(&mut r, 4, 60);
    assert_eq!(r.tick(FINAL_WAIT).events, vec![]);
    assert_eq!(r.tick(THINKING_BEAT - FINAL_WAIT).events, thinking);
    r.run(heard(4, "merge it"));
    assert_eq!(r.tick(THINKING_BEAT).events, thinking, "more may follow");
    r.run(heard(4, "and tell me"));
    assert!(prompts.lock().unwrap().is_empty());
    let got = r.run(speech(SpeechEvent::Flushed { turn: 4 }));
    assert_eq!(*prompts.lock().unwrap(), vec!["merge it and tell me".to_string()]);
    assert!(got.events.contains(&thinking[0]));

    // It never gets through: the ARC says so.
    let (_, mut r, prompts) = sealed_rig(json!({"slow": true, "heard_after_frames": 0}));
    talk(&mut r, 5, 60);
    assert!(!r.tick(HEAR_WAIT - Duration::from_millis(1)).events.contains(&idle));
    let got = r.tick(Duration::from_millis(1));
    assert!(matches!(&got.events[..], [Event::Reply { turn: 5, text }, last] if text.starts_with("Didn't catch that") && *last == idle), "{:?}", got.events);
    // What it still says of it is nobody's.
    assert_eq!(r.run(heard(5, "too late")).events, vec![]);
    assert_eq!(r.run(speech(SpeechEvent::Flushed { turn: 5 })).events, vec![]);

    // Nothing was said: back to idle as ever, without a word.
    talk(&mut r, 6, 60);
    r.run(speech(SpeechEvent::Flushed { turn: 6 }));
    assert_eq!(r.tick(FINAL_WAIT - Duration::from_millis(1)).events, vec![]);
    assert_eq!(r.tick(Duration::from_millis(1)).events, vec![idle.clone()]);

    // A cancel and a new question end the wait at once.
    talk(&mut r, 7, 60);
    assert_eq!(r.seal(&Sealed::Command(Command::TalkCancel { turn: 7 })).events, vec![idle]);
    talk(&mut r, 8, 60);
    let got = r.seal(&Sealed::Command(Command::TalkStart { turn: 9 }));
    assert_eq!(got.events, vec![Event::State { s: State::Listening }]);
    r.run(heard(8, "the old one"));
    r.run(speech(SpeechEvent::Flushed { turn: 8 }));
    assert!(prompts.lock().unwrap().is_empty());
}

/// An ARC that restarted counts its turns from the start: what speech still
/// says of a dropped one is not the new one's with the same number.
#[test]
fn old_words_are_not_the_next_question_of_that_number() {
    let (_, mut r, prompts) = sealed_rig(json!({"listens": false}));
    let heard = |text: &str| Input::Speech(SpeechEvent::Heard { turn: 5, text: text.into() });
    let listens = || Input::Speech(SpeechEvent::Listening { turn: 5 });
    let flushed = || Input::Speech(SpeechEvent::Flushed { turn: 5 });
    talk(&mut r, 5, 60);
    r.run(listens());
    r.seal(&Sealed::Command(Command::TalkCancel { turn: 5 }));
    talk(&mut r, 5, 60);
    assert_eq!(r.run(heard("the old one")).events, vec![]);
    assert_eq!(r.run(flushed()).events, vec![]);
    r.run(listens());
    r.run(heard("the new one"));
    r.run(flushed());
    assert_eq!(*prompts.lock().unwrap(), vec!["the new one".to_string()]);
}

/// Speech that cannot listen yet (its models still downloading): the ARC is
/// told plainly to try again, instead of a silent "nothing heard".
#[test]
fn a_turn_before_speech_listens_says_getting_ready() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(
        &chain,
        Arc::clone(&prompts),
        &quick_script(json!({"listens": false, "fetched": false})),
        false,
    );
    handshake(&mut r, &chain, init, &msg1);
    talk(&mut r, 5, 60);
    let got = r.tick(FINAL_WAIT);
    assert!(prompts.lock().unwrap().is_empty());
    assert_eq!(
        got.events,
        vec![
            Event::Notify {
                title: None,
                text: NOT_READY.into(),
                priority: Priority::Normal
            },
            Event::State { s: State::Idle },
        ]
    );
}

/// A question to a computer that can't hear is answered with what to do, once
/// the second try to load speech failed too; a single failure is not told.
#[test]
fn a_computer_that_cannot_hear_says_so() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &quick_script(json!({"listens": false, "fetched": false})), false);
    handshake(&mut r, &chain, init, &msg1);
    let fails = || Input::Speech(SpeechEvent::Unavailable { reason: "no library".into(), deaf: true });
    let not_ready = |events: &[Event]| events.iter().any(|e| matches!(e, Event::Notify { text, .. } if text == NOT_READY));
    let say = cannot_hear(arc_voice::Lang::En).to_string();
    let told = |turn| Event::Reply { turn, text: say.clone() };

    talk(&mut r, 5, 60);
    r.run(fails());
    let got = r.tick(FINAL_WAIT);
    assert!(not_ready(&got.events), "{:?}", got.events);
    // The next try, a moment later.
    r.tick(Duration::from_secs(5));
    r.run(fails());
    for turn in [6, 7] {
        talk(&mut r, turn, 60);
        r.run(fails());
        let got = r.tick(FINAL_WAIT);
        assert_eq!(got.events, vec![told(turn), Event::State { s: State::Idle }]);
    }
    // A later try gets further: it is getting ready again.
    r.run(Input::Speech(SpeechEvent::Coming));
    talk(&mut r, 8, 60);
    let got = r.tick(FINAL_WAIT);
    assert!(not_ready(&got.events), "{:?}", got.events);
    assert!(prompts.lock().unwrap().is_empty());
}

/// The voice's download fails in the middle of a question: it is heard all
/// the same.
#[test]
fn a_question_outlives_a_failed_download_of_the_voice() {
    let chain = fixture("fixtures/registry/chain.json");
    let ask = |frames: usize, fails: bool| {
        let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
        let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &quick_script(json!({"flush_heard": false})), false);
        handshake(&mut r, &chain, init, &msg1);
        let failed = || Input::Speech(SpeechEvent::Unavailable { reason: "no network".into(), deaf: false });
        r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
        speak_into(&mut r, 0, frames);
        if fails {
            r.run(failed());
        }
        speak_into(&mut r, frames, frames);
        let mut events = r.seal(&Sealed::Command(Command::TalkEnd { turn: 5, frames: None })).events;
        if fails {
            r.run(failed());
        }
        events.extend(r.tick(FINAL_WAIT).events);
        let prompts = prompts.lock().unwrap().clone();
        (events, prompts)
    };
    let heard = ask(30, false);
    assert_eq!(heard.1.len(), 1, "{:?}", heard.0);
    assert_eq!(ask(30, true), heard);
    // Nothing was said: that isn't "getting ready".
    assert_eq!(ask(0, true), ask(0, false));
}

/// #ARC-63: an answer the server refuses ends in plain words; what the
/// server said is neither shown nor spoken (`ScriptedSpeech::speak`).
#[test]
fn a_servers_words_are_neither_shown_nor_spoken() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &quick_script(json!({"agent": "asks"})), false);
    handshake(&mut r, &chain, init, &msg1);
    let mut events = talk(&mut r, 5, 60).events;
    events.extend(r.tick(FINAL_WAIT).events);
    let text = "Your Assistant needs your decision. Answer it in Exponential.".to_string();
    assert!(events.contains(&Event::Reply { turn: 5, text }), "{events:?}");
    assert!(!format!("{events:?}").contains("Only the member"), "{events:?}");
    let spoken = r.speech_log.lock().unwrap().iter().any(|l| l.starts_with("speak"));
    assert!(spoken, "the plain words are spoken");
}

/// A cold recognizer starts listening only after talk.end (the ARC sim's
/// first turn: 3.6 s after talk.start): the turn's audio is still ahead of it,
/// so the wait starts over instead of closing on "nothing heard".
#[test]
fn speech_that_listens_late_still_gets_the_turn() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(
        &chain,
        Arc::clone(&prompts),
        &quick_script(json!({"listens": false})),
        false,
    );
    handshake(&mut r, &chain, init, &msg1);
    talk(&mut r, 6, 60);
    r.tick(FINAL_WAIT - Duration::from_millis(500));
    r.run(Input::Speech(SpeechEvent::Listening { turn: 6 }));
    r.tick(FINAL_WAIT - Duration::from_millis(100));
    assert!(prompts.lock().unwrap().is_empty());
    r.run(Input::Speech(SpeechEvent::Heard {
        turn: 6,
        text: "late but heard".into(),
    }));
    r.run(Input::Speech(SpeechEvent::Flushed { turn: 6 }));
    assert_eq!(*prompts.lock().unwrap(), vec!["late but heard".to_string()]);
}

/// Its files are there and it takes long to load, or its memory comes back
/// after a long rest: the question is held, the ARC keeps showing that it
/// thinks, and all of the question is asked, not only its first words.
#[test]
fn a_question_is_held_while_speech_loads() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &quick_script(json!({"listens": false})), false);
    handshake(&mut r, &chain, init, &msg1);
    let thinking = vec![Event::State { s: State::Thinking }];
    let heard = |text: &str| Input::Speech(SpeechEvent::Heard { turn: 6, text: text.into() });
    talk(&mut r, 6, 60);
    assert_eq!(r.tick(FINAL_WAIT).events, vec![]);
    for _ in 0..4 {
        assert_eq!(r.tick(THINKING_BEAT).events, thinking);
    }
    r.run(Input::Speech(SpeechEvent::Listening { turn: 6 }));
    r.run(Input::Speech(SpeechEvent::Open { turn: 6 }));
    // The first words of a recognizer that just loaded take long too.
    assert_eq!(r.tick(THINKING_BEAT).events, thinking);
    r.run(heard("merge it"));
    r.run(Input::Speech(SpeechEvent::Open { turn: 6 }));
    r.tick(SETTLE);
    r.run(heard("and tell me"));
    assert!(prompts.lock().unwrap().is_empty(), "more may follow");
    r.run(Input::Speech(SpeechEvent::Flushed { turn: 6 }));
    assert_eq!(*prompts.lock().unwrap(), vec!["merge it and tell me".to_string()]);
}

/// A question is not held for ever, nor for speech that failed.
#[test]
fn a_held_question_ends_when_speech_does_not_come() {
    let chain = fixture("fixtures/registry/chain.json");
    let fails = || Input::Speech(SpeechEvent::Unavailable { reason: "crashed".into(), deaf: true });
    let not_ready = |events: &[Event]| events.iter().any(|e| matches!(e, Event::Notify { text, .. } if text == NOT_READY));
    let start = || {
        let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
        let (mut r, init, msg1) = rig(&chain, prompts, &quick_script(json!({"listens": false})), false);
        handshake(&mut r, &chain, init, &msg1);
        r
    };
    let mut r = start();
    talk(&mut r, 5, 60);
    assert!(!not_ready(&r.tick(LOAD_HOLD - Duration::from_millis(1)).events));
    assert!(not_ready(&r.tick(Duration::from_millis(1)).events));
    // It listens, and never stops hearing the start of something.
    let mut r = start();
    talk(&mut r, 5, 60);
    r.run(Input::Speech(SpeechEvent::Listening { turn: 5 }));
    let mut held = Duration::ZERO;
    let idle = |events: &[Event]| events.contains(&Event::State { s: State::Idle });
    while !idle(&r.tick(Duration::from_secs(1)).events) {
        held += Duration::from_secs(1);
        assert!(held < HOLD_MAX);
        r.run(Input::Speech(SpeechEvent::Open { turn: 5 }));
    }
    assert!(held > LOAD_HOLD);
    // It fails while the question is held.
    let mut r = start();
    talk(&mut r, 5, 60);
    r.tick(FINAL_WAIT * 2);
    r.run(fails());
    assert!(not_ready(&r.tick(Duration::from_millis(1)).events));
    // It fails while the person speaks.
    let mut r = start();
    r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    speak_into(&mut r, 0, 30);
    r.run(fails());
    r.seal(&Sealed::Command(Command::TalkEnd { turn: 5, frames: None }));
    assert!(not_ready(&r.tick(FINAL_WAIT).events));
}

/// Wizard audio: `secs` of a 440 Hz tone at `amp` on the voice stream.
fn take(r: &mut Rig, wizard: u32, line: u32, secs: f32, amp: f32) -> Got {
    r.seal(&Sealed::Command(Command::VoiceRecStart { wizard, line }));
    let mut enc = etalk_codec::Encoder::new(16_000, 24_000, None).unwrap();
    let n = (16_000.0 * secs) as usize;
    let pcm: Vec<i16> = tone(n).iter().map(|s| (*s as f32 * amp / 9000.0) as i16).collect();
    for (seq, c) in pcm.chunks(320).enumerate() {
        let mut p = [0u8; 400];
        let n = enc.encode(c, &mut p).unwrap();
        r.seal(&Sealed::Audio {
            stream: arc_proto::sealed::VOICE_STREAM,
            seq: seq as u16,
            opus: p[..n].to_vec(),
        });
    }
    r.seal(&Sealed::Command(Command::VoiceRecEnd { wizard, line }))
}

/// The phone's app changes a setting: LOCAL `settings`, forwarded to the endpoint.
fn settings(r: &mut Rig, s: arc_proto::local::Settings) {
    let got = r.uplink(Kind::Local, &Local::Settings(s).encode().unwrap());
    assert!(got.events.is_empty());
}

/// #ARC-19/#ARC-20 with synthetic tones only: the voice list on connect, the
/// wizard (one quiet take refused, three good ones make a voice), the ARC's
/// language setting choosing the reply language, its voice setting choosing
/// the clip, and a preview in that voice.
#[test]
fn voices_wizard_and_language_settings() {
    let chain = fixture("fixtures/registry/chain.json");
    let dir = std::env::temp_dir().join(format!("arcd-e2e-voices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let setup = VoiceSetup {
        store: arc_voice::Store::new(&dir),
        default_lang: arc_voice::Setting::Auto,
    };
    let (mut r, init, msg1) = rig_with(&chain, Arc::default(), &script(), false, Some(setup));
    let got = handshake(&mut r, &chain, init, &msg1);
    let voices = got
        .events
        .iter()
        .find_map(|e| match e {
            Event::Voices { items, default } => Some((items.clone(), default.clone())),
            _ => None,
        })
        .expect("the voice list on connect");
    assert_eq!(voices.0.len(), 1);
    assert_eq!(voices.0[0].id, "builtin");
    assert_eq!(voices.1, "builtin");

    // The wizard, in English.
    let got = r.seal(&Sealed::Command(Command::VoiceNew {
        wizard: 3,
        lang: "en".into(),
    }));
    let lines = got
        .events
        .iter()
        .find_map(|e| match e {
            Event::VoiceLines { wizard: 3, lang, lines } => Some((lang.clone(), lines.len())),
            _ => None,
        })
        .expect("voice.lines");
    assert_eq!(lines, ("en".into(), 6));
    let quiet = take(&mut r, 3, 3, 2.0, 1000.0);
    assert!(
        quiet.events.iter().any(|e| matches!(e,
            Event::VoiceTake { wizard: 3, line: 3, ok: false, reason: Some(r) } if r == "quiet")),
        "{quiet:?}"
    );
    for line in 0..3 {
        let got = take(&mut r, 3, line, 2.0, 9000.0);
        assert!(
            got.events.iter().any(|e| matches!(
                e,
                Event::VoiceTake {
                    wizard: 3,
                    ok: true,
                    reason: None,
                    ..
                }
            )),
            "line {line}: {got:?}"
        );
    }
    let got = r.seal(&Sealed::Command(Command::VoiceMake { wizard: 3 }));
    let ts: Vec<&str> = got.events.iter().map(|e| e.t()).collect();
    assert_eq!(ts, ["voice.making", "voice.done", "voices"]);
    let Event::VoiceDone { voice, name, .. } = &got.events[1] else {
        unreachable!()
    };
    assert_eq!(name, "My voice");
    let made = arc_voice::Store::new(&dir).get(voice).unwrap();
    assert_eq!(made.meta.lang, arc_voice::Lang::En);
    assert!(!made.meta.private);
    let Event::Voices { items, .. } = &got.events[2] else {
        unreachable!()
    };
    assert_eq!(items.len(), 2);

    // German, fixed: the turn's hint and its reply are German in the built-in voice.
    settings(
        &mut r,
        arc_proto::local::Settings {
            lang: Some("de".into()),
            ..Default::default()
        },
    );
    talk(&mut r, 7, 60);
    r.tick(SETTLE + Duration::from_millis(10));
    assert_eq!(
        r.speech_log.lock().unwrap().drain(..).collect::<Vec<_>>(),
        ["begin de", "speak de builtin", "told None"]
    );

    // Auto and the new voice: an English turn is answered in English, in that voice.
    settings(
        &mut r,
        arc_proto::local::Settings {
            lang: Some("auto".into()),
            voice: Some(voice.clone()),
            ..Default::default()
        },
    );
    talk(&mut r, 8, 60);
    r.tick(SETTLE + Duration::from_millis(10));
    let log: Vec<String> = r.speech_log.lock().unwrap().drain(..).collect();
    assert!(log.contains(&format!("speak en {voice}")), "{log:?}");

    // A preview of the new voice.
    let got = r.seal(&Sealed::Command(Command::VoicePreview { voice: voice.clone() }));
    let log: Vec<String> = r.speech_log.lock().unwrap().drain(..).collect();
    assert!(log.contains(&format!("speak en {voice}")), "{log:?}");
    assert!(!got.audio.is_empty(), "the preview plays on the ARC");
    let _ = std::fs::remove_dir_all(&dir);
}

fn thinking_beats(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, Event::State { s: State::Thinking }))
        .count()
}

/// #ARC-40: the CLI retried a dead connection for three minutes and the ARC
/// stayed on "Thinking". Now it hears a beat every 3 s, then why not, then idle.
#[test]
fn an_agent_without_a_sign_of_life_is_given_up() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let script = quick_script(json!({"agent": "silent"}));
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script, false);
    handshake(&mut r, &chain, init, &msg1);
    let got = talk(&mut r, 8, 60);
    assert_eq!(thinking_beats(&got.events), 1);
    let got = r.tick(THINKING_BEAT);
    assert_eq!(got.events, vec![Event::State { s: State::Thinking }]);

    // A sign of work (a tool call): the long patience counts from there.
    let event = eagent::wire::ActivityEvent::narration("Looking.");
    r.run(Input::Agent(AgentEvent::Activity(event)));
    let got = r.tick(FIRST_SIGN);
    assert_eq!(got.events, vec![Event::State { s: State::Thinking }], "still working");
    let got = r.tick(SILENCE - FIRST_SIGN);
    let text = "Couldn't reach the agent.".to_string();
    assert!(got.events.contains(&Event::Reply { turn: 8, text }), "{:?}", got.events);
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(reset)");
    assert_eq!(got.events.last(), Some(&Event::State { s: State::Idle }));

    // The next turn gets no sign at all: the short patience.
    talk(&mut r, 9, 60);
    let got = r.tick(FIRST_SIGN - Duration::from_millis(1));
    assert_eq!(got.events, vec![Event::State { s: State::Thinking }]);
    let got = r.tick(Duration::from_millis(1));
    assert!(got.events.iter().any(|e| matches!(e, Event::Reply { turn: 9, .. })));
}

/// A question to the person is no silence: the turn waits for the answer.
#[test]
fn a_question_is_waited_for() {
    let chain = fixture("fixtures/registry/chain.json");
    let script = quick_script(json!({"agent": "silent"}));
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &script, false);
    handshake(&mut r, &chain, init, &msg1);
    talk(&mut r, 8, 60);
    r.run(Input::Agent(AgentEvent::Ask {
        ask: "q1".into(),
        text: "Merge it?".into(),
        options: vec!["Yes".into(), "No".into()],
        about: vec![],
        partial: false,
    }));
    let got = r.tick(SILENCE * 2);
    assert_eq!(got.events, vec![Event::State { s: State::Thinking }]);
}

#[test]
fn an_agent_that_cannot_answer_says_why() {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let script = quick_script(json!({"agent": "signed out"}));
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script, false);
    handshake(&mut r, &chain, init, &msg1);
    let got = talk(&mut r, 8, 60);
    let text = "Claude is signed out on your computer.".to_string();
    assert!(got.events.contains(&Event::Reply { turn: 8, text }), "{:?}", got.events);
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(reset)");
    assert_eq!(got.events.last(), Some(&Event::State { s: State::Idle }));
}

/// #EXP-2806: a run on another login than the chosen one says so once.
#[test]
fn a_moved_login_is_said_with_the_next_answer() {
    let chain = fixture("fixtures/registry/chain.json");
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &quick_script(json!({})), false);
    handshake(&mut r, &chain, init, &msg1);
    r.run(Input::Agent(AgentEvent::Moved(Moved {
        agent: eagent::agent::CodingAgent::Claude,
        why: Why::OutOfQuota(None),
    })));
    let reply = |got: &Got| {
        got.events.iter().find_map(|e| match e {
            Event::Reply { text, .. } => Some(text.clone()),
            _ => None,
        })
    };
    let said = reply(&talk(&mut r, 1, 60)).expect("a reply");
    let note = "Your Claude account has reached its limit, so I'm using another one. ";
    assert!(said.starts_with(note) && said.len() > note.len(), "{said}");
    r.tick(Duration::from_secs(30));
    let again = reply(&talk(&mut r, 2, 60)).expect("a reply");
    assert_eq!(again, said[note.len()..]);
}

/// #ARC-40: the speech worker crashed (no GPU memory) after the reply's text
/// and the turn never ended.
#[test]
fn a_reply_without_sound_still_ends() {
    let chain = fixture("fixtures/registry/chain.json");
    let script = quick_script(json!({"tts_ms": 0}));
    let (mut r, init, msg1) = rig(&chain, Arc::default(), &script, false);
    handshake(&mut r, &chain, init, &msg1);
    let idle = Event::State { s: State::Idle };
    let got = talk(&mut r, 8, 60);
    assert!(
        matches!(got.events.last(), Some(Event::Reply { turn: 8, .. })),
        "{:?}",
        got.events
    );
    let reason = "speech worker ended (SIGABRT)".to_string();
    let got = r.run(Input::Speech(SpeechEvent::Unavailable { reason, deaf: true }));
    assert_eq!(got.events, vec![idle.clone()]);

    // It only went quiet.
    talk(&mut r, 9, 60);
    assert_eq!(r.tick(Duration::ZERO).events, vec![]);
    assert_eq!(r.tick(SPEECH_STALL - Duration::from_millis(1)).events, vec![]);
    assert_eq!(r.tick(Duration::from_millis(1)).events, vec![idle]);
}

/// #ARC-46: no memory for the voice, before an answer or in the middle of it.
/// The text is there either way, and the reason goes to the doctor.
#[test]
fn an_answer_without_its_voice_is_text_and_says_why() {
    let (_, mut r, _) = sealed_rig(json!({"tts_ms": 0}));
    let why = || "too little graphics memory".to_string();
    let told = |r: &Rig| r.speech_log.lock().unwrap().iter().rfind(|l| l.starts_with("told")).cloned();
    for (turn, sound) in [(8, false), (9, true)] {
        let got = talk(&mut r, turn, 60);
        assert!(got.events.iter().any(|e| matches!(e, Event::Reply { turn: of, .. } if *of == turn)), "{:?}", got.events);
        if sound {
            let pcm = vec![4000; 24_000];
            let got = r.run(Input::Speech(SpeechEvent::Audio { turn, pcm, rate: 24_000 }));
            assert!(!got.audio.iter().any(|a| matches!(a, Sealed::AudioEnd { .. })));
        }
        let got = r.run(Input::Speech(SpeechEvent::Unspoken { turn, why: why() }));
        assert_eq!(matches!(got.audio.last(), Some(Sealed::AudioEnd { .. })), sound);
        assert_eq!(told(&r), Some(format!("told {:?}", Some(why()))));
        r.tick(Duration::from_secs(5));
        assert!(!r.hub.busy());
    }
    // The next one is spoken again.
    talk(&mut r, 10, 60);
    let pcm = vec![4000; 24_000];
    r.run(Input::Speech(SpeechEvent::Audio { turn: 10, pcm, rate: 24_000 }));
    r.run(Input::Speech(SpeechEvent::Spoken { turn: 10 }));
    assert_eq!(told(&r).as_deref(), Some("told None"));
}

/// The `idle` right behind a burst of speech waits, so that it can't overtake
/// it; what the person needs at once doesn't.
#[test]
fn only_the_idle_after_a_burst_of_speech_waits() {
    let st = |s| Event::State { s };
    let spoken = |r: &mut Rig, turn| {
        let got = talk(r, turn, 60);
        assert!(got.audio.len() > 64);
        assert_eq!(got.events.last(), Some(&st(State::Speaking)));
    };
    let (_, mut r, _) = sealed_rig(json!({"tts_ms": 1500}));
    spoken(&mut r, 5);
    assert_eq!(ping(&mut r).events, vec![Event::Pong]);
    assert_eq!(r.tick(IDLE_WAIT - Duration::from_millis(1)).events, vec![]);
    assert_eq!(r.tick(Duration::from_millis(1)).events, vec![st(State::Idle)]);

    // A new question: a late idle would end it.
    spoken(&mut r, 6);
    let got = r.seal(&Sealed::Command(Command::TalkStart { turn: 7 }));
    assert_eq!(got.events, vec![st(State::Listening)]);
    assert_eq!(r.tick(IDLE_WAIT).events, vec![]);
    r.seal(&Sealed::Command(Command::TalkCancel { turn: 7 }));

    // A cancel while the ARC still plays the answer.
    spoken(&mut r, 8);
    let got = r.seal(&Sealed::Command(Command::TalkCancel { turn: 8 }));
    assert_eq!(got.events, vec![st(State::Idle)]);
    assert_eq!(r.tick(IDLE_WAIT).events, vec![]);
    assert!(!r.hub.busy());

    // The same cancel again, or an old one: nobody answers it.
    let again = |r: &mut Rig, turn| r.seal(&Sealed::Command(Command::TalkCancel { turn })).events;
    assert_eq!(again(&mut r, 8), vec![]);
    spoken(&mut r, 9);
    assert_eq!(again(&mut r, 8), vec![]);
    assert_eq!(r.tick(IDLE_WAIT).events, vec![st(State::Idle)]);
    let got = r.seal(&Sealed::Command(Command::TalkStart { turn: 10 }));
    assert_eq!(got.events, vec![st(State::Listening)]);
    assert_eq!(again(&mut r, 9), vec![]);
    assert!(r.hub.busy());
}

// ---- the phone goes away and comes back (amendments 27, #ARC-94) ----

const MINUTE: Duration = Duration::from_secs(60);

fn gone(r: &mut Rig) {
    let from = r.phone.to_string();
    let got = r.run(Input::PeerGone { from });
    assert!(
        got.events.is_empty() && got.audio.is_empty() && got.display.is_empty() && got.local.is_empty(),
        "nothing goes to a phone that is away: {got:?}"
    );
}

/// What the ARC sends once its phone is back (`endpoint {check: 1}`).
fn ping(r: &mut Rig) -> Got {
    r.seal(&Sealed::Command(Command::Ping))
}

fn sealed_rig(extra: Value) -> (Value, Rig, Arc<Mutex<Vec<String>>>) {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &quick_script(extra), false);
    handshake(&mut r, &chain, init, &msg1);
    (chain, r, prompts)
}

fn answer(turn: u32) -> Input {
    let text = "It passed.".into();
    Input::Agent(AgentEvent::Reply { turn, text })
}

fn reply(turn: u32) -> Event {
    let text = "It passed.".into();
    Event::Reply { turn, text }
}

/// `got` and everything the ARC gets of a spoken answer from here on (the
/// first seconds of it go out at once).
fn hear_out(r: &mut Rig, got: Got) -> Got {
    let mut all = got;
    for _ in 0..40 {
        let got = r.tick(Duration::from_millis(100));
        all.events.extend(got.events);
        all.audio.extend(got.audio);
    }
    all
}

#[test]
fn a_question_after_an_hour_away_is_answered() {
    for away in [2 * MINUTE, 10 * MINUTE, 60 * MINUTE, 23 * 60 * MINUTE] {
        let (_, mut r, prompts) = sealed_rig(json!({}));
        r.tick(MINUTE);
        gone(&mut r);
        assert!(r.tick(away).events.is_empty());
        let got = talk(&mut r, 1, 60);
        assert_eq!(prompts.lock().unwrap().len(), 1, "{away:?}");
        let said = got.events.iter().any(|e| matches!(e, Event::Reply { turn: 1, .. }));
        assert!(said, "{away:?}: {:?}", got.events);
        assert!(!hear_out(&mut r, got).audio.is_empty());
    }
}

#[test]
fn the_session_is_kept_for_a_day_at_most() {
    let (chain, mut r, _) = sealed_rig(json!({}));
    gone(&mut r);
    r.tick(23 * 60 * MINUTE);
    assert!(ping(&mut r).events.contains(&Event::Pong));
    gone(&mut r);
    r.tick(24 * 60 * MINUTE);
    assert!(ping(&mut r).events.is_empty());
    // As after a restart, the ARC starts over.
    assert!(!reconnect(&mut r, &chain).events.is_empty());
}

#[test]
fn an_answer_that_came_while_the_phone_was_away_is_kept() {
    // Back soon: shown and spoken.
    let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    gone(&mut r);
    assert!(r.tick(Duration::from_secs(20)).events.is_empty());
    let got = r.run(answer(5));
    assert!(got.events.is_empty() && got.audio.is_empty());
    r.tick(Duration::from_secs(10));
    let got = ping(&mut r);
    assert_eq!(got.events.iter().filter(|e| **e == reply(5)).count(), 1, "{:?}", got.events);
    let heard = hear_out(&mut r, got);
    assert!(!heard.audio.is_empty());
    let states: Vec<&Event> = heard.events.iter().filter(|e| matches!(e, Event::State { .. })).collect();
    // An idle first would close the answer on the ARC.
    assert_eq!(states, [&Event::State { s: State::Speaking }, &Event::State { s: State::Idle }]);
    assert_eq!(prompts.lock().unwrap().len(), 1, "never asked or cut off again");
    assert!(!ping(&mut r).events.contains(&reply(5)), "once");

    // Back after 5 minutes: shown only.
    let (_, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 6, 60);
    gone(&mut r);
    r.tick(Duration::from_secs(20));
    r.run(answer(6));
    r.tick(5 * MINUTE);
    let got = ping(&mut r);
    assert!(got.events.contains(&reply(6)), "{:?}", got.events);
    assert!(got.events.contains(&Event::State { s: State::Idle }));
    assert!(hear_out(&mut r, got).audio.is_empty());

    // Later than 10 minutes it is over.
    talk(&mut r, 7, 60);
    gone(&mut r);
    r.run(answer(7));
    r.tick(11 * MINUTE);
    let got = ping(&mut r);
    assert!(got.events.contains(&Event::Pong) && !got.events.contains(&reply(7)));
}

/// The agent works on, and the ARC sees that once the phone is back.
#[test]
fn a_turn_goes_on_while_the_phone_is_away() {
    for away in [Duration::from_secs(30), 5 * MINUTE] {
        let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
        talk(&mut r, 5, 60);
        gone(&mut r);
        let mut left = away;
        while !left.is_zero() {
            let event = eagent::wire::ActivityEvent::narration("Looking.");
            r.run(Input::Agent(AgentEvent::Activity(event)));
            r.tick(Duration::from_secs(10));
            left -= Duration::from_secs(10);
        }
        assert_eq!(prompts.lock().unwrap().len(), 1, "not given up, not cut off");
        assert_eq!(thinking_beats(&ping(&mut r).events), 1);
        let got = r.run(answer(5));
        assert!(got.events.contains(&reply(5)), "{away:?}: {:?}", got.events);
        assert!(!hear_out(&mut r, got).audio.is_empty());
    }
}

/// A question held for speech that never listens, its phone away meanwhile:
/// the ARC is told so once it is back.
#[test]
fn a_held_question_is_not_lost_while_the_phone_is_away() {
    let (_, mut r, prompts) = sealed_rig(json!({"listens": false}));
    talk(&mut r, 5, 60);
    gone(&mut r);
    let got = r.tick(LOAD_HOLD);
    assert!(got.events.is_empty(), "{:?}", got.events);
    let told = Event::Reply { turn: 5, text: NOT_READY.into() };
    assert!(ping(&mut r).events.contains(&told));
    // It listens while the phone is away: asked all the same.
    talk(&mut r, 6, 60);
    gone(&mut r);
    r.tick(THINKING_BEAT);
    r.run(Input::Speech(SpeechEvent::Listening { turn: 6 }));
    r.run(Input::Speech(SpeechEvent::Heard { turn: 6, text: "merge it".into() }));
    r.run(Input::Speech(SpeechEvent::Flushed { turn: 6 }));
    assert_eq!(*prompts.lock().unwrap(), vec!["merge it".to_string()]);
}

#[test]
fn words_cut_off_by_the_phone_leaving_end_the_turn() {
    let (_, mut r, prompts) = sealed_rig(json!({}));
    r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    gone(&mut r);
    r.tick(MINUTE);
    let got = ping(&mut r);
    assert!(got.events.contains(&Event::State { s: State::Idle }), "{:?}", got.events);
    assert!(prompts.lock().unwrap().is_empty());
}

/// It left in the middle of the spoken answer.
#[test]
fn an_answer_cut_off_is_given_again() {
    let (_, mut r, _) = sealed_rig(json!({"agent": "silent", "tts_ms": 8000}));
    talk(&mut r, 5, 60);
    assert!(r.run(answer(5)).events.contains(&reply(5)));
    r.tick(Duration::from_secs(1));
    gone(&mut r);
    assert!(r.tick(Duration::from_secs(10)).audio.is_empty());
    let got = ping(&mut r);
    assert!(got.events.contains(&reply(5)), "{:?}", got.events);
    assert!(!hear_out(&mut r, got).audio.is_empty());
}

#[test]
fn a_question_to_the_person_waits_for_the_phone() {
    let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    gone(&mut r);
    let ask = Event::Ask {
        ask: "q1".into(),
        text: "Merge it?".into(),
        options: vec!["Yes".into(), "No".into()],
    };
    r.run(Input::Agent(AgentEvent::Ask {
        ask: "q1".into(),
        text: "Merge it?".into(),
        options: vec!["Yes".into(), "No".into()],
        about: vec![],
        partial: false,
    }));
    r.tick(30 * MINUTE);
    assert_eq!(prompts.lock().unwrap().len(), 1);
    assert!(ping(&mut r).events.contains(&ask));
    r.seal(&Sealed::Command(Command::AskAnswer {
        ask: "q1".into(),
        option: 0,
        turn: None,
    }));
    gone(&mut r);
    assert!(!ping(&mut r).events.contains(&ask), "answered");
}

/// #ARC-135: whoever asks, a question the ARC would cut never gets there, nor
/// after a reconnect: it is declined, and the turn goes on.
#[test]
fn a_question_the_arc_would_cut_is_declined() {
    let long = "Delete the old branch and everything that was never pushed from it?";
    let four = ["A", "B", "C", "D"];
    let cases: [(&str, &[&str], bool); 4] = [
        (long, &["Yes", "No"], false),
        ("Which one?", &four, false),
        ("Delete it?", &["Yes, and never ask me again about it", "No"], false),
        ("Delete it?", &["Yes", "No"], true),
    ];
    for (text, options, partial) in cases {
        let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
        talk(&mut r, 5, 60);
        let asks = |got: &Got| got.events.iter().filter(|e| matches!(e, Event::Ask { .. })).count();
        let ask = |ask: &str, text: &str, options: &[&str], partial| {
            Input::Agent(AgentEvent::Ask {
                ask: ask.into(),
                text: text.into(),
                options: options.iter().map(|o| o.to_string()).collect(),
                about: vec![],
                partial,
            })
        };
        assert_eq!(asks(&r.run(ask("q1", text, options, partial))), 0, "{text}");
        assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q1)");
        gone(&mut r);
        assert_eq!(asks(&ping(&mut r)), 0, "{text}");
        // Asked again in fewer words, or said in the answer.
        assert_eq!(asks(&r.run(ask("q2", "Delete the branch?", &["Yes", "No"], false))), 1);
        assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q1)", "asked, not refused");
        assert!(r.run(answer(5)).events.contains(&reply(5)));
    }
    // Nobody is waited for: an agent that goes quiet then is given up.
    let (_, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    r.run(Input::Agent(AgentEvent::Ask {
        ask: "q1".into(),
        text: long.into(),
        options: vec!["Yes".into()],
        about: vec![],
        partial: false,
    }));
    let got = r.tick(SILENCE);
    assert!(got.events.iter().any(|e| matches!(e, Event::Reply { turn: 5, .. })), "{:?}", got.events);
}

/// A session with an ARC that says it shows every question in full.
fn whole_rig() -> (Value, Rig, Arc<Mutex<Vec<String>>>) {
    let chain = fixture("fixtures/registry/chain.json");
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let script = quick_script(json!({"agent": "silent"}));
    let (mut r, init, msg1) = rig(&chain, Arc::clone(&prompts), &script, false);
    let got = handshake_msg3(&mut r, &chain, init.whole_asks(), &msg1, None);
    assert_eq!(asks(&got), [Event::AsksOpen { asks: vec![] }], "also when there are none");
    talk(&mut r, 5, 60);
    (chain, r, prompts)
}

/// What `got` says about questions, in order.
fn asks(got: &Got) -> Vec<Event> {
    let about = |e: &&Event| matches!(e, Event::Ask { .. } | Event::AskDone { .. } | Event::AsksOpen { .. });
    got.events.iter().filter(about).cloned().collect()
}

fn agent_asks(r: &mut Rig, ask: &str, text: &str, options: &[&str]) -> Vec<Event> {
    let options = options.iter().map(|o| o.to_string()).collect();
    let (ask, text) = (ask.into(), text.into());
    asks(&r.run(Input::Agent(AgentEvent::Ask { ask, text, options, about: vec![], partial: false })))
}

const LONG: &str = "Delete the old branch, and with it everything that was never pushed?\nIt can't be undone.";

/// Amendments 37 (#ARC-135): an ARC that says it shows every question in full
/// gets long ones, word for word; one that doesn't gets none it would cut.
#[test]
fn an_arc_that_shows_questions_in_full_gets_long_ones() {
    let options = ["Yes, delete it with all its commits", "No", "Later", "Show me\u{a0}first"];
    let sent = |options: &[&str]| Event::Ask {
        ask: "q1".into(),
        text: LONG.into(),
        options: options.iter().map(|o| o.replace('\u{a0}', " ")).collect(),
    };
    let (chain, mut r, prompts) = whole_rig();
    assert_eq!(agent_asks(&mut r, "q1", LONG, &options), [sent(&options)]);
    // A new session: first what is still open, then the question again.
    let again = |r: &mut Rig, whole: bool| {
        let (init, msg1) = Initiator::start_with_ephemeral(
            &key32(&chain["arc"]["ed25519_seed"]),
            Some(unhex(&chain["arc"]["cert"])),
            &key32(&chain["arc"]["ephemeral_sk"]),
        )
        .unwrap();
        let init = init.waits_for(WaitsFor::Turn(5));
        asks(&handshake_msg3(r, &chain, if whole { init.whole_asks() } else { init }, &msg1, None))
    };
    let open = Event::AsksOpen { asks: vec!["q1".into()] };
    assert_eq!(again(&mut r, true), [open, sent(&options)]);
    assert_eq!(prompts.lock().unwrap().len(), 1, "never declined");
    // Too much for it as well.
    assert!(agent_asks(&mut r, "q2", &"i".repeat(997), &["Yes"]).is_empty());
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q2)");
    // Another version that shows less: declined, not cut.
    assert!(again(&mut r, false).is_empty());
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q1)");

    let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    assert!(agent_asks(&mut r, "q1", LONG, &options).is_empty());
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q1)");
}

/// Most of Claude's questions say something about each option: an ARC that
/// shows every question in full gets it with the option, to the last byte;
/// for any other the question is declined. The answer names the option.
#[test]
fn what_is_said_about_an_option_goes_with_it() {
    let ask = |ask: &str, about: &[&str]| {
        Input::Agent(AgentEvent::Ask {
            ask: ask.into(),
            text: "Delete it?".into(),
            options: vec!["Yes".into(), "No".into()],
            about: about.iter().map(|a| a.to_string()).collect(),
            partial: false,
        })
    };
    let (_, mut r, prompts) = whole_rig();
    // "Yes: " and 195 more are 200 bytes.
    let (fits, over) = ("x".repeat(195), "x".repeat(196));
    for (n, about) in [["Its commits go too", ""], [fits.as_str(), "It stays"]].into_iter().enumerate() {
        let id = format!("q{n}");
        let no = if about[1].is_empty() { "No".into() } else { format!("No: {}", about[1]) };
        let sent = Event::Ask {
            ask: id.clone(),
            text: "Delete it?".into(),
            options: vec![format!("Yes: {}", about[0]), no],
        };
        assert_eq!(asks(&r.run(ask(&id, &about))), [sent]);
        r.seal(&Sealed::Command(Command::AskAnswer { ask: id.clone(), option: 1, turn: None }));
        assert_eq!(*prompts.lock().unwrap().last().unwrap(), format!("(answered {id}: 1)"));
    }
    assert!(asks(&r.run(ask("q2", &[&over, ""]))).is_empty(), "never shortened");
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q2)");

    let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    assert!(asks(&r.run(ask("q1", &["Go", ""]))).is_empty(), "short enough, but not the label alone");
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(refused q1)");
    assert_eq!(asks(&r.run(ask("q2", &["", " "]))).len(), 1);
}

/// Amendments 37, rules 7 and 8: a question that is over goes away on the ARC
/// too, also when that was while it was away. An older ARC hears neither.
#[test]
fn a_question_that_is_over_goes_away_on_the_arc() {
    let done = |ask: &str| Event::AskDone { ask: ask.into() };
    let over = |ask: &str| Input::Agent(AgentEvent::AskDone { ask: ask.into() });
    let tap = |ask: &str| {
        Sealed::Command(Command::AskAnswer {
            ask: ask.into(),
            option: 0,
            turn: None,
        })
    };
    let (_, mut r, prompts) = whole_rig();
    // Answered elsewhere. A tap that crosses it does nothing.
    agent_asks(&mut r, "q1", "Merge it?", &["Yes", "No"]);
    assert_eq!(asks(&r.run(over("q1"))), [done("q1")]);
    assert!(asks(&r.run(over("q1"))).is_empty(), "once");
    let before = prompts.lock().unwrap().clone();
    r.seal(&tap("q1"));
    assert_eq!(*prompts.lock().unwrap(), before);
    // Answered on this ARC: it knows.
    agent_asks(&mut r, "q2", "Merge it?", &["Yes", "No"]);
    assert!(asks(&r.seal(&tap("q2"))).is_empty());
    assert_eq!(prompts.lock().unwrap().last().unwrap(), "(answered q2: 0)");
    assert!(asks(&r.run(over("q2"))).is_empty());
    // While the phone is away; the session is the same.
    agent_asks(&mut r, "q3", "Merge it?", &["Yes", "No"]);
    gone(&mut r);
    r.run(over("q3"));
    assert_eq!(asks(&ping(&mut r)), [Event::AsksOpen { asks: vec![] }]);
    // The word that it is over got lost on the way.
    agent_asks(&mut r, "q4", "Merge it?", &["Yes", "No"]);
    for Output::Send { to, bytes, .. } in r.hub.handle(over("q4"), r.now) {
        r.run(Input::Undelivered { to, bytes });
    }
    assert_eq!(asks(&ping(&mut r)), [Event::AsksOpen { asks: vec![] }]);
    // The turn ends without an answer to it.
    agent_asks(&mut r, "q5", "Merge it?", &["Yes", "No"]);
    let got = r.run(answer(5));
    assert_eq!(asks(&got), [done("q5")]);

    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    assert_eq!(agent_asks(&mut r, "q1", "Merge it?", &["Yes", "No"]).len(), 1);
    assert!(asks(&r.run(over("q1"))).is_empty());
    gone(&mut r);
    assert!(asks(&ping(&mut r)).is_empty() && asks(&reconnect(&mut r, &chain)).is_empty());
}

fn revoke_arc(r: &Rig, chain: &Value) {
    let revocation = unhex(&chain["revoked_arc"]["revocation"]);
    r.trust.registry.lock().unwrap().add_revocation_bytes(&revocation).unwrap();
}

/// A removed ARC used to keep the session it had.
#[test]
fn an_arc_removed_during_its_session_is_out_with_its_next_message() {
    let (chain, mut r, prompts) = sealed_rig(json!({}));
    assert_eq!(ping(&mut r).events, vec![Event::Pong]);
    revoke_arc(&r, &chain);
    assert!(ping(&mut r).events.is_empty());
    assert!(talk(&mut r, 1, 60).events.is_empty());
    assert!(prompts.lock().unwrap().is_empty() && r.hub.sealed_arcs().is_empty());
}

#[test]
fn an_arc_removed_while_away_does_not_come_back() {
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    gone(&mut r);
    r.run(answer(5));
    revoke_arc(&r, &chain);
    let got = ping(&mut r);
    assert!(got.events.is_empty() && got.display.is_empty(), "{got:?}");
    assert!(r.hub.sealed_arcs().is_empty());
}

/// arcd lost the keys: silence, then the ARC's new handshake.
#[test]
fn a_restart_while_away_starts_over() {
    let (chain, mut r, _) = sealed_rig(json!({}));
    gone(&mut r);
    let old = r.arc.transport.take();
    let (mut new, _, _) = rig(&chain, Arc::default(), &quick_script(json!({})), false);
    new.arc.transport = old;
    assert!(ping(&mut new).events.is_empty());
    assert!(!reconnect(&mut new, &chain).events.is_empty());
    assert!(ping(&mut new).events.contains(&Event::Pong));
}

#[test]
fn old_frames_stay_refused_and_the_counters_go_on() {
    let (_, mut r, prompts) = sealed_rig(json!({}));
    let seal = |r: &mut Rig, c: Command| {
        let plain = Sealed::Command(c).encode().unwrap();
        r.arc.transport.as_mut().unwrap().seal(&plain).unwrap()
    };
    let old = seal(&mut r, Command::TalkStart { turn: 1 });
    assert!(!r.uplink(Kind::Sealed, &old).events.is_empty());
    let lost = seal(&mut r, Command::Ping);
    gone(&mut r);
    r.tick(60 * MINUTE);
    // Replayed first: refused, and it doesn't count as the phone being back.
    assert!(r.uplink(Kind::Sealed, &old).events.is_empty());
    assert!(r.hub.sealed_arcs().is_empty());
    // Frames lost on the way leave a gap, more than the window is wide.
    for _ in 0..100 {
        seal(&mut r, Command::Ping);
    }
    let before = r.arc.transport.as_ref().unwrap().send.next_counter();
    let got = ping(&mut r);
    assert!(before > 100 && got.events.contains(&Event::Pong));
    for frame in [&old, &lost] {
        assert!(r.uplink(Kind::Sealed, frame).events.is_empty());
    }
    assert!(prompts.lock().unwrap().is_empty());
}

#[test]
fn only_the_same_phone_goes_on_and_another_needs_a_handshake() {
    let (chain, mut r, _) = sealed_rig(json!({}));
    gone(&mut r);
    r.phone = "another-phone";
    assert!(ping(&mut r).events.is_empty());
    r.phone = PHONE;
    assert!(ping(&mut r).events.contains(&Event::Pong));

    // The ARC starts over through the other phone: the old session is over.
    gone(&mut r);
    r.phone = "another-phone";
    let old = r.arc.transport.take();
    assert!(!reconnect(&mut r, &chain).events.is_empty());
    let new = std::mem::replace(&mut r.arc.transport, old);
    r.phone = PHONE;
    assert!(ping(&mut r).events.is_empty());
    // The first phone leaving again is nothing to the new session.
    gone(&mut r);
    (r.phone, r.arc.transport) = ("another-phone", new);
    assert!(ping(&mut r).events.contains(&Event::Pong));
}

/// The ARC began a new session by itself: its turn goes on there.
#[test]
fn a_new_handshake_after_the_absence_gets_the_answer() {
    let (chain, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    gone(&mut r);
    let got = reconnect(&mut r, &chain);
    assert_eq!(thinking_beats(&got.events), 1, "{:?}", got.events);
    gone(&mut r);
    r.run(answer(5));
    let got = reconnect(&mut r, &chain);
    assert!(got.events.contains(&reply(5)), "{:?}", got.events);
    assert_eq!(prompts.lock().unwrap().len(), 1);
}

fn states(got: &Got) -> Vec<Event> {
    got.events.iter().filter(|e| matches!(e, Event::State { .. })).cloned().collect()
}

/// Amendments 30 (#ARC-109): only the way between phone and ARC died, so
/// nobody told us the phone left, and the ARC says which turn it waits for.
#[test]
fn a_new_handshake_that_waits_for_the_turn_keeps_it() {
    let (thinking, idle) = (Event::State { s: State::Thinking }, Event::State { s: State::Idle });
    let replies = |got: &Got, turn: u32| got.events.iter().filter(|e| **e == reply(turn)).count();

    // The agent works on it, and has a question meanwhile.
    let (chain, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    r.run(Input::Agent(AgentEvent::Ask {
        ask: "q1".into(),
        text: "Merge it?".into(),
        options: vec!["Yes".into(), "No".into()],
        about: vec![],
        partial: false,
    }));
    for _ in 0..2 {
        let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(5));
        assert_eq!(states(&got), [thinking.clone()]);
        assert_eq!(got.events.iter().filter(|e| matches!(e, Event::Ask { .. })).count(), 1, "{:?}", got.events);
    }
    let got = r.run(answer(5));
    assert_eq!(replies(&got, 5), 1, "{:?}", got.events);
    assert!(!hear_out(&mut r, got).audio.is_empty());
    assert_eq!(prompts.lock().unwrap().len(), 1);

    // Said, and not understood yet.
    let (chain, mut r, prompts) = sealed_rig(json!({"listens": false}));
    talk(&mut r, 6, 60);
    assert_eq!(states(&reconnect_for(&mut r, &chain, WaitsFor::Turn(6))), [thinking]);
    r.run(Input::Speech(SpeechEvent::Listening { turn: 6 }));
    r.run(Input::Speech(SpeechEvent::Heard { turn: 6, text: "merge it".into() }));
    r.run(Input::Speech(SpeechEvent::Flushed { turn: 6 }));
    assert_eq!(*prompts.lock().unwrap(), vec!["merge it".to_string()]);

    // The answer went into the dead session, spoken in part or to its end:
    // all of it once more, before the first state.
    for heard in [Duration::from_secs(1), Duration::from_secs(20)] {
        let (chain, mut r, _) = sealed_rig(json!({"agent": "silent", "tts_ms": 8000}));
        talk(&mut r, 7, 60);
        assert_eq!(replies(&r.run(answer(7)), 7), 1);
        let mut left = heard;
        while !left.is_zero() {
            r.tick(Duration::from_millis(500));
            left -= Duration::from_millis(500);
        }
        let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(7));
        assert_eq!(replies(&got, 7), 1, "{heard:?}: {:?}", got.events);
        assert!(!states(&got).contains(&idle), "an idle first would close the answer on the ARC");
        assert!(!hear_out(&mut r, got).audio.is_empty());
        assert_eq!(replies(&ping(&mut r), 7), 0, "once per handshake");
    }

    // Older than a minute: only shown.
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 7, 60);
    let got = r.run(answer(7));
    hear_out(&mut r, got);
    r.tick(2 * MINUTE);
    let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(7));
    assert_eq!((replies(&got, 7), states(&got)), (1, vec![idle.clone()]));
    assert!(hear_out(&mut r, got).audio.is_empty());

    // Still speaking: those words are lost, the turn is over.
    let (chain, mut r, prompts) = sealed_rig(json!({}));
    r.seal(&Sealed::Command(Command::TalkStart { turn: 8 }));
    assert_eq!(states(&reconnect_for(&mut r, &chain, WaitsFor::Turn(8))), [idle]);
    r.tick(MINUTE);
    assert!(prompts.lock().unwrap().is_empty());
}

/// Amendments 30: what the ARC doesn't wait for is never given to it, and
/// without the key nothing is sent twice.
#[test]
fn a_new_handshake_gets_no_answer_it_does_not_wait_for() {
    let idle = [Event::State { s: State::Idle }];
    // Another number, or an unknown one: the turn and its answer are over.
    for finished in [false, true] {
        let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
        talk(&mut r, 5, 60);
        if finished {
            let got = r.run(answer(5));
            hear_out(&mut r, got);
        }
        let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(4));
        assert_eq!(states(&got), idle, "{finished}");
        assert!(!got.events.contains(&reply(5)));
        // Only its work goes on.
        assert_eq!(r.hub.busy(), !finished);
        if finished {
            assert!(!reconnect_for(&mut r, &chain, WaitsFor::Turn(5)).events.contains(&reply(5)), "it was thrown away");
        }
    }
    // Without the key: an unanswered turn is over, and nothing goes out twice.
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 6, 60);
    let got = r.run(answer(6));
    hear_out(&mut r, got);
    let got = reconnect(&mut r, &chain);
    assert_eq!(states(&got), idle);
    assert!(!got.events.contains(&reply(6)), "it was sent already");
    // The ARC restarted and counts from the start: the old answer to 6 is
    // not the new question's.
    r.seal(&Sealed::Command(Command::TalkStart { turn: 6 }));
    let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(6));
    assert_eq!(states(&got), idle);
    assert!(!got.events.contains(&reply(6)), "{:?}", got.events);
}

/// A tap has no turn number: its question stays, or the agent would wait for
/// a word nobody can give.
#[test]
fn a_taps_question_survives_a_new_handshake() {
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    show(&mut r, two_buttons());
    let (surface, els, frame) = table(&refresh(&mut r, Some(1)));
    tap(&mut r, surface, frame, els[1]);
    let ask = Event::Ask {
        ask: "q1".into(),
        text: "Merge it?".into(),
        options: vec!["Yes".into(), "No".into()],
    };
    let got = r.run(Input::Agent(AgentEvent::Ask {
        ask: "q1".into(),
        text: "Merge it?".into(),
        options: vec!["Yes".into(), "No".into()],
        about: vec![],
        partial: false,
    }));
    assert!(got.events.contains(&ask), "{:?}", got.events);
    let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(9));
    assert!(got.events.contains(&ask), "{:?}", got.events);
}

/// Amendments 30: the new handshake of an ARC that says a lost cancel again
/// never stops the agent. What stops it is a new question, a cancel, or the
/// ARC's removal.
#[test]
fn a_new_handshake_never_stops_the_agent() {
    let (thinking, idle) = (Event::State { s: State::Thinking }, Event::State { s: State::Idle });
    let replies = |got: &Got| got.events.iter().filter(|e| **e == reply(5)).count();
    let stops = |r: &Rig| r.interrupts.load(Ordering::SeqCst);

    // It waits for nothing, or for another one.
    for (waits_for, first) in [(WaitsFor::Nothing, &thinking), (WaitsFor::Turn(4), &idle)] {
        let (chain, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
        talk(&mut r, 5, 60);
        r.run(Input::Agent(AgentEvent::Ask {
            ask: "q1".into(),
            text: "Merge it?".into(),
            options: vec!["Yes".into(), "No".into()],
            about: vec![],
            partial: false,
        }));
        for _ in 0..2 {
            let got = reconnect_for(&mut r, &chain, waits_for);
            assert_eq!(states(&got), [first.clone()], "{waits_for:?}");
            assert_eq!(got.events.iter().filter(|e| matches!(e, Event::Ask { .. })).count(), 1);
        }
        assert!(states(&r.tick(Duration::from_secs(4))).contains(&thinking), "something still runs");
        // Nobody waits for it: shown, not spoken.
        let got = r.run(answer(5));
        assert_eq!((replies(&got), states(&got)), (1, vec![idle.clone()]));
        assert!(hear_out(&mut r, got).audio.is_empty() && !r.hub.busy());
        assert_eq!((stops(&r), prompts.lock().unwrap().len()), (0, 1));
    }

    // The answer is out, the agent works on and says more: shown once, also
    // when the phone is away by then, whatever turn the ARC waits for.
    for waits_for in [WaitsFor::Unsaid, WaitsFor::Nothing, WaitsFor::Turn(4), WaitsFor::Turn(5)] {
        for away in [false, true] {
            let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
            talk(&mut r, 5, 60);
            let got = r.run(answer(5));
            hear_out(&mut r, got);
            reconnect_for(&mut r, &chain, waits_for);
            let more = Input::Agent(AgentEvent::Reply { turn: 5, text: "Merged.".into() });
            let merged = Event::Reply { turn: 5, text: "Merged.".into() };
            let got = if away {
                gone(&mut r);
                r.run(more);
                reconnect_for(&mut r, &chain, waits_for)
            } else {
                r.run(more)
            };
            assert_eq!(got.events.iter().filter(|e| **e == merged).count(), 1, "{waits_for:?} {away}");
            assert_eq!(stops(&r), 0);
        }
    }

    // Later words don't silence the answer the ARC waits for.
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    let got = r.run(answer(5));
    hear_out(&mut r, got);
    r.run(Input::Agent(AgentEvent::Reply { turn: 5, text: "Merged.".into() }));
    let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(5));
    assert_eq!(replies(&got), 1);
    assert!(!hear_out(&mut r, got).audio.is_empty());

    // The cancel that got lost comes again, first thing in the new session.
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    reconnect_for(&mut r, &chain, WaitsFor::Nothing);
    let got = r.seal(&Sealed::Command(Command::TalkCancel { turn: 5 }));
    assert_eq!((states(&got), stops(&r), r.hub.busy()), (vec![idle.clone()], 1, false));

    // An older ARC can't say it again, nor can one that restarted: over. That
    // one counts from the start: the old words are not the new answer.
    let (chain, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    assert_eq!(states(&reconnect(&mut r, &chain)), [idle]);
    assert_eq!((stops(&r), r.hub.busy()), (1, false));
    r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    assert_eq!(replies(&r.run(answer(5))), 0, "the old question's");
    assert_eq!(prompts.lock().unwrap().len(), 1);

    // Another number the ARC did name: only that one is cancelled.
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    reconnect_for(&mut r, &chain, WaitsFor::Turn(4));
    r.seal(&Sealed::Command(Command::TalkCancel { turn: 4 }));
    assert_eq!((stops(&r), r.hub.busy()), (0, true));
    // Removed: at once.
    revoke_arc(&r, &chain);
    ping(&mut r);
    r.tick(Duration::from_secs(1));
    assert!(!r.hub.busy());
    assert_eq!(stops(&r), 1);
}

/// Another device's handshake under the ARC's name: refused, and the ARC's
/// question isn't touched.
#[test]
fn a_strangers_handshake_ends_nobodys_work() {
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    let (init, msg1) = Initiator::start(&[0x77; 32], None).unwrap();
    let got = r.uplink(Kind::Handshake, &msg1);
    let (msg3, _) = init.read_msg2(&got.handshake[0], |_| true).unwrap();
    assert_eq!(r.uplink(Kind::Handshake, &msg3).events, vec![]);
    assert!(r.hub.sealed_arcs().is_empty());
    assert_eq!((r.interrupts.load(Ordering::SeqCst), r.hub.busy()), (0, true));
    let got = reconnect_for(&mut r, &chain, WaitsFor::Turn(5));
    assert_eq!(states(&got), [Event::State { s: State::Thinking }]);
}

/// The key gets a removed ARC nothing, and another ARC of the same user
/// nothing of the first one's turn: each counts for itself.
#[test]
fn a_turn_is_only_for_the_arc_that_asked() {
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    gone(&mut r);
    r.run(answer(5));
    revoke_arc(&r, &chain);
    assert!(reconnect_for(&mut r, &chain, WaitsFor::Turn(5)).events.is_empty());
    assert!(r.hub.sealed_arcs().is_empty());

    for answered in [false, true] {
        let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
        talk(&mut r, 5, 60);
        gone(&mut r);
        if answered {
            r.run(answer(5));
        }
        let got = second_arc(&mut r, &chain);
        assert_eq!(states(&got), [Event::State { s: State::Idle }], "{answered}: {:?}", got.events);
        assert!(!got.events.contains(&reply(5)), "{answered}");
        // It comes late, after the first ARC's turn is over.
        assert!(!r.run(answer(5)).events.contains(&reply(5)), "{answered}");
        assert!(!ping(&mut r).events.contains(&reply(5)), "{answered}");
    }
}

/// Another ARC of the same user, through another phone, that waits for turn
/// 5; the rig is this one's from here on.
fn second_arc(r: &mut Rig, chain: &Value) -> Got {
    let seed = [0x77; 32];
    let arc_pk = arc_proto::identity::ed25519_pk(&seed);
    let user = Seed::from_words(chain["user_words"].as_str().unwrap()).unwrap().user_key();
    let req = CertRequest {
        device: arc_pk,
        kind: DeviceKind::Remote,
        caps: Caps::REMOTE,
        name: "second".into(),
    };
    let cert = Approver::new(user).certify(&req, chain["now"].as_u64().unwrap(), None).unwrap();
    r.trust.registry.lock().unwrap().add_cert(cert.clone()).unwrap();
    r.phone = "second-phone";
    r.link = PhoneRelay::new(arc_pk);
    r.arc = FakeArc {
        up: Fragmenter::new(247),
        down: Reassembler::new(),
        display: Reassembler::new(),
        transport: None,
    };
    let (init, msg1) = Initiator::start(&seed, Some(cert.encode())).unwrap();
    let got = r.uplink(Kind::Handshake, &msg1);
    let (msg3, est) = init.waits_for(WaitsFor::Turn(5)).read_msg2(&got.handshake[0], |_| true).unwrap();
    r.arc.transport = Some(est.transport);
    r.uplink(Kind::Handshake, &msg3)
}

#[test]
fn a_screen_shown_meanwhile_comes_with_the_phone() {
    let (_, mut r, _) = sealed_rig(json!({}));
    refresh(&mut r, Some(1));
    gone(&mut r);
    let text = |t: &str| json!({"id": "t", "component": "Text", "props": {"text": t}});
    assert!(show(&mut r, text("Hi")).display.is_empty());
    assert!(ping(&mut r).display[0].key);
    // The same screen as before: nothing is painted again.
    gone(&mut r);
    assert!(ping(&mut r).display.is_empty());
    // Cleared meanwhile.
    gone(&mut r);
    let got = r.run(Input::Show {
        surface: None,
        origin: Origin::Elsewhere,
        reply: None,
    });
    assert!(got.local.is_empty());
    assert_eq!(ping(&mut r).local, vec![Local::DisplayClear]);
}

/// The removal itself ends the session: with the phone here or away, and
/// whoever of the two was removed.
#[test]
fn a_removal_ends_the_session_at_once() {
    for away in [false, true] {
        for phone in [false, true] {
            let (chain, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
            talk(&mut r, 5, 60);
            if away {
                gone(&mut r);
            }
            assert_eq!(r.hub.sealed_arcs().len(), usize::from(!away));
            // Another device joined: nothing changes for this one.
            assert!(r.run(Input::DevicesChanged).events.is_empty());
            assert!(r.hub.busy());
            if phone {
                r.trust.phones_removed.lock().unwrap().push(PHONE.into());
            } else {
                revoke_arc(&r, &chain);
            }
            assert!(r.run(Input::DevicesChanged).events.is_empty());
            assert!(r.hub.sealed_arcs().is_empty() && !r.hub.busy(), "its turn is over too");
            assert!(r.run(answer(5)).events.is_empty());
            // Even if the removal were taken back, the keys are gone.
            r.trust.phones_removed.lock().unwrap().clear();
            assert!(ping(&mut r).events.is_empty());
            assert_eq!(prompts.lock().unwrap().len(), 1);
        }
    }
}

#[test]
fn a_phone_removed_while_away_does_not_come_back() {
    let (_, mut r, _) = sealed_rig(json!({}));
    gone(&mut r);
    r.trust.phones_removed.lock().unwrap().push(PHONE.into());
    assert!(ping(&mut r).events.is_empty());
    r.trust.phones_removed.lock().unwrap().clear();
    assert!(ping(&mut r).events.is_empty());
}

/// The phone slept, but arcd did not know yet: what it sent got lost.
#[test]
fn an_answer_sent_into_the_void_is_given_again() {
    let (_, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    let outs = r.hub.handle(answer(5), r.now);
    // The spoken answer ends before the connection does.
    for _ in 0..40 {
        r.now += Duration::from_millis(100);
        while let Some(next) = { r.q.lock().unwrap().pop_front() } {
            r.hub.handle(next, r.now);
        }
        r.hub.handle(Input::Tick, r.now);
    }
    assert!(!r.hub.busy());
    gone(&mut r);
    for Output::Send { to, bytes, channel } in outs {
        if channel == arc_proto::relay::Channel::Chat {
            r.run(Input::Undelivered { to, bytes });
        }
    }
    let got = ping(&mut r);
    assert_eq!(got.events.iter().filter(|e| **e == reply(5)).count(), 1, "{:?}", got.events);
    assert!(!hear_out(&mut r, got).audio.is_empty(), "nobody heard it");
}

/// Without its device list the phone may have a removal to tell: the ARC
/// starts over, and the answer is still there.
#[test]
fn a_return_that_cannot_be_checked_needs_a_handshake() {
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    let unchecked = || Input::Unchecked { from: PHONE.into() };
    // A session that wasn't left goes on.
    r.run(unchecked());
    assert!(ping(&mut r).events.contains(&Event::Pong));
    talk(&mut r, 5, 60);
    gone(&mut r);
    r.run(answer(5));
    r.run(unchecked());
    assert!(ping(&mut r).events.is_empty());
    let got = reconnect(&mut r, &chain);
    assert!(got.events.contains(&reply(5)), "{:?}", got.events);
}

/// The ARC pings while it thinks: a pong each time, and the turn goes on.
#[test]
fn a_ping_does_not_touch_the_turn() {
    let (_, mut r, prompts) = sealed_rig(json!({"agent": "silent"}));
    talk(&mut r, 5, 60);
    for _ in 0..5 {
        r.tick(Duration::from_secs(8));
        assert_eq!(ping(&mut r).events, vec![Event::Pong]);
    }
    let got = r.run(answer(5));
    assert!(got.events.contains(&reply(5)));
    assert!(!hear_out(&mut r, got).audio.is_empty());
    assert_eq!(prompts.lock().unwrap().len(), 1);
}

/// Whatever another of the user's devices sends as a handshake: what can't
/// be read as one ends no session.
#[test]
fn a_garbled_handshake_ends_no_session() {
    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    let garbled = Envelope {
        arc_pk: key32(&chain["arc"]["ed25519_pk"]),
        kind: Kind::Handshake,
        bytes: vec![7; 5],
        screen: false,
    };
    for from in [PHONE, "another-device"] {
        let (from, bytes) = (from.to_string(), garbled.encode().unwrap());
        r.run(Input::Relay { from, bytes });
        assert_eq!(ping(&mut r).events, vec![Event::Pong]);
    }
}

/// The phone was gone so shortly that arcd never noticed, and dropped the rest
/// of the question with its `talk.end`: half a question is never asked.
#[test]
fn a_question_without_its_end_is_never_asked() {
    let (_, mut r, prompts) = sealed_rig(json!({}));
    r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    speak_into(&mut r, 0, 60);
    r.tick(TALK_STALL - Duration::from_secs(1));
    // Still speaking: a long question goes on.
    speak_into(&mut r, 60, 1);
    r.tick(TALK_STALL - Duration::from_millis(1));
    assert!(r.hub.busy());
    let got = r.tick(Duration::from_millis(1));
    assert!(got.events.contains(&Event::State { s: State::Idle }), "{:?}", got.events);
    assert!(!r.hub.busy());
    // Not even if its end comes after all.
    r.seal(&Sealed::Command(Command::TalkEnd { turn: 5, frames: None }));
    r.tick(FINAL_WAIT);
    assert!(prompts.lock().unwrap().is_empty());
    // The next one is asked, and only that.
    talk(&mut r, 6, 60);
    r.tick(FINAL_WAIT);
    assert_eq!(prompts.lock().unwrap().len(), 1);
}

/// The connection dropped and came back while the person spoke: "don't merge"
/// could have become "merge". Such a question isn't asked.
#[test]
fn a_question_with_a_piece_missing_is_never_asked() {
    let none: Vec<u16> = vec![];
    let cases: [(&str, Vec<u16>, bool); 8] = [
        ("nothing missing", none, true),
        ("500 ms in the middle", (40..65).collect(), true),
        ("more in the middle", (40..66).collect(), false),
        ("the start", (0..26).collect(), false),
        ("the end", (174..200).collect(), false),
        ("500 ms of the end", (175..200).collect(), true),
        ("1 s in tiny holes", (0..200).filter(|s| s % 4 == 1).collect(), true),
        ("more in tiny holes", (0..200).filter(|s| s % 3 == 1).collect(), false),
    ];
    for (what, lost, asked) in cases {
        // AUDIO_END says how much there was; without it, the time does.
        for (audio_end, after) in [(true, false), (true, true), (false, false)] {
            let (_, mut r, prompts) = sealed_rig(json!({"flush_heard": false}));
            r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
            let mut enc = etalk_codec::Encoder::new(16_000, 24_000, None).unwrap();
            for (seq, c) in tone(320 * 200).chunks(320).enumerate() {
                let mut p = [0u8; 400];
                let n = enc.encode(c, &mut p).unwrap();
                r.now += Duration::from_millis(20);
                if !lost.contains(&(seq as u16)) {
                    r.seal(&Sealed::Audio {
                        stream: 0,
                        seq: seq as u16,
                        opus: p[..n].to_vec(),
                    });
                }
            }
            let end = Sealed::AudioEnd { stream: 0, frames: 200 };
            if audio_end && !after {
                r.seal(&end);
            }
            r.seal(&Sealed::Command(Command::TalkEnd { turn: 5, frames: None }));
            if audio_end && after {
                r.seal(&end);
            }
            let got = r.tick(SETTLE);
            assert_eq!(prompts.lock().unwrap().len(), asked as usize, "{what}, {audio_end}, {after}");
            if !asked {
                let gone = Event::Transcript {
                    turn: 5,
                    text: String::new(),
                    is_final: true,
                };
                let say = Event::Reply {
                    turn: 5,
                    text: "Didn't catch that. Please ask again.".into(),
                };
                assert_eq!(got.events, vec![gone, say, Event::State { s: State::Idle }], "{what}");
                assert!(got.audio.is_empty() && !r.hub.busy());
                // The next question is as good as any.
                talk(&mut r, 6, 60);
                r.tick(SETTLE);
                assert_eq!(prompts.lock().unwrap().len(), 1, "{what}");
            }
        }
    }
}

/// The question's end and its AUDIO_END are lost: what else comes doesn't
/// hide it. The phone sends what it held back in one go, and the AUDIO_END of
/// the last question may come after the new `talk.start`.
#[test]
fn a_lost_end_is_noticed_without_audio_end() {
    let start = Sealed::Command(Command::TalkStart { turn: 5 });
    let end = Sealed::Command(Command::TalkEnd { turn: 5, frames: None });
    let (_, mut r, prompts) = sealed_rig(json!({"flush_heard": false}));
    r.seal(&start);
    speak_into(&mut r, 0, 150);
    r.seal(&end);
    r.tick(SETTLE);
    assert!(prompts.lock().unwrap().is_empty() && !r.hub.busy());

    let (_, mut r, prompts) = sealed_rig(json!({"flush_heard": false}));
    r.seal(&start);
    r.seal(&Sealed::AudioEnd { stream: 0, frames: 60 });
    for from in [0, 50] {
        speak_into(&mut r, from, 50);
        r.now += Duration::from_secs(1);
    }
    r.now += Duration::from_secs(1);
    r.seal(&end);
    r.tick(SETTLE);
    assert!(prompts.lock().unwrap().is_empty() && !r.hub.busy());
}

/// Amendments 28: the number in `talk.end` names its question and wins over
/// every AUDIO_END, one left over from the last question too.
#[test]
fn the_number_in_talk_end_wins() {
    let audio_end = |frames| Some(Sealed::AudioEnd { stream: 0, frames });
    for (frames, other, asked) in [
        (60, None, true),
        (60, audio_end(200), true),
        (85, None, true),
        (86, None, false),
        (86, audio_end(60), false),
    ] {
        let (_, mut r, prompts) = sealed_rig(json!({"flush_heard": false}));
        r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
        speak_into(&mut r, 0, 60);
        if let Some(other) = &other {
            r.seal(other);
        }
        // The times say nothing then.
        r.now += Duration::from_secs(2);
        r.seal(&Sealed::Command(Command::TalkEnd { turn: 5, frames: Some(frames) }));
        r.tick(SETTLE);
        assert_eq!(prompts.lock().unwrap().len(), asked as usize, "{frames}, {other:?}");
    }
    // The key was only tapped: nothing was said, and nothing is missing.
    let (_, mut r, prompts) = sealed_rig(json!({"flush_heard": false}));
    r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    r.now += Duration::from_secs(1);
    r.seal(&Sealed::Command(Command::TalkEnd { turn: 5, frames: Some(0) }));
    assert_eq!(r.tick(FINAL_WAIT).events, vec![Event::State { s: State::Idle }]);
    assert!(prompts.lock().unwrap().is_empty());
}

/// A setting changed while the computer was away: the phone tells it again
/// when it is back, before the ARC says anything, and no handshake is needed.
#[test]
fn settings_count_before_the_arc_is_heard_again() {
    let (_, mut r, _) = sealed_rig(json!({}));
    gone(&mut r);
    settings(
        &mut r,
        arc_proto::local::Settings {
            lang: Some("de".into()),
            ..Default::default()
        },
    );
    talk(&mut r, 5, 60);
    assert_eq!(r.speech_log.lock().unwrap()[0], "begin de");
}

/// #AOS-5: an app's screen is drawn like any other; a tap and the orange key
/// go to the apps thread, and the key is never heard as a question.
#[test]
fn an_apps_screen_sends_its_presses_to_the_app() {
    use app_host::Press;
    use backend_arc::apps::{Ask, Told};
    use eui_core::catalog::{A2UI_VERSION, CORE_MICRO_CATALOG_ID};

    let (chain, mut r, prompts) = sealed_rig(json!({}));
    let arc = key32(&chain["arc"]["ed25519_pk"]);
    let (tx, asks) = flume::unbounded();
    r.hub = r.hub.with_apps(tx);
    let screen = |save: bool| {
        let mut children = vec![json!("plus")];
        let mut components = vec![json!({"id": "plus", "component": "Button", "label": "Plus",
            "on": {"press": {"event": {"name": "plus"}}}})];
        if save {
            children.push(json!("save"));
            components.push(json!({"id": "save", "component": "Button", "label": "Save",
                "on": {"press": {"functionCall": {"@call": "actions_save", "args": {"day": "2026-12-29"}}}}}));
        }
        components.push(json!({"id": "root", "component": "Stack", "children": children}));
        let messages = vec![json!({"version": A2UI_VERSION, "createSurface": {
            "surfaceId": "app", "catalogId": CORE_MICRO_CATALOG_ID, "components": components, "dataModel": {}}})];
        Input::Apps(Told::Screen { arc, messages, fresh: true, repeat: Vec::new(), private: false })
    };
    let pressed = || match asks.try_recv() {
        Ok(Ask::Press { arc: from, press, .. }) => {
            assert_eq!(from, arc);
            press
        }
        other => panic!("no press: {:?}", other.is_ok()),
    };

    assert!(!r.run(screen(true)).display.is_empty());
    let (surface, els, frame) = table(&refresh(&mut r, Some(1)));
    assert_eq!(els.len(), 2);
    assert_eq!(acks(&tap(&mut r, surface, frame, els[0])), vec![(surface, frame, els[0], true)]);
    assert_eq!(pressed(), Press::Event("plus".into()));

    // The key presses the button that runs an action, not the first one.
    talk(&mut r, 5, 20);
    let args = json!({"day": "2026-12-29"});
    assert_eq!(pressed(), Press::Call { name: "actions_save".into(), args });
    assert!(asks.is_empty());

    // No such button: the app decides.
    r.run(screen(false));
    talk(&mut r, 6, 20);
    assert!(matches!(asks.try_recv(), Ok(Ask::Key { arc: from }) if from == arc));
    assert!(asks.is_empty());
    assert!(prompts.lock().unwrap().is_empty(), "the agent hears nothing of it");
    assert!(r.speech_log.lock().unwrap().is_empty(), "the key isn't speech");
}

/// What this program logs, all of it: every test's.
struct Logged(Mutex<String>);

static LOGGED: Logged = Logged(Mutex::new(String::new()));

impl log::Log for Logged {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        self.0.lock().unwrap().push_str(&format!("{}\n", record.args()));
    }
    fn flush(&self) {}
}

/// #AOS-5: Email's screen goes sealed to its one ARC and nowhere else: not to
/// one that takes it unsealed, not into the live feed, the log, a file, or an
/// answer to the agent.
#[test]
fn a_private_screen_goes_nowhere_else() {
    use app_host::Press;
    use backend_arc::apps::{Ask, Told};

    log::set_logger(&LOGGED).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    const SECRET: &str = "Quarterly zebra";
    let chain = fixture("fixtures/registry/chain.json");
    let arc = key32(&chain["arc"]["ed25519_pk"]);
    let screen = |fresh: bool, text: &str| {
        let messages = vec![json!({"version": "1.0", "updateComponents": {"surfaceId": "app", "components": [
            {"id": "root", "component": "Stack", "align": "center", "children": ["mail"]},
            {"id": "mail", "component": "Button", "label": text, "on": {"press": {"event": {"name": "n1"}}}}]}})];
        Input::Apps(Told::Screen { arc, messages, fresh, repeat: Vec::new(), private: true })
    };
    let drawn = |got: &Got| got.display.iter().any(|m| format!("{m:?}").contains("zebra"));
    for sealed in [true, false] {
        let (mut r, init, msg1) = rig(&chain, Arc::default(), &script(), false);
        if sealed {
            handshake_msg3(&mut r, &chain, init.sealed_screens(), &msg1, None);
        } else {
            handshake(&mut r, &chain, init, &msg1);
        }
        let (tx, asks) = flume::unbounded();
        r.hub = r.hub.with_apps(tx);
        // The phone follows the live feed.
        let feed = backend_arc::publisher::encode(&json!({"t": "subscribe", "since": 0}));
        let sent = |r: &mut Rig, input: Input| {
            let outs = r.hub.handle(input, r.now);
            let (feed, rest): (Vec<Output>, Vec<Output>) = outs.into_iter().partition(|Output::Send { bytes, .. }| backend_arc::publisher::is_feed(bytes));
            let feed: String = feed.iter().map(|Output::Send { bytes, .. }| String::from_utf8_lossy(bytes).into_owned()).collect();
            (feed, r.deliver(rest))
        };
        sent(&mut r, Input::Relay { from: PHONE.into(), bytes: feed });

        let (feed, got) = sent(&mut r, screen(true, SECRET));
        assert!(!feed.contains("zebra"));
        if !sealed {
            assert!(got.display.is_empty(), "it would travel unsealed");
            assert_eq!(asks.try_iter().collect::<Vec<_>>(), [Ask::Displaced]);
            assert!(refresh(&mut r, Some(1)).display.is_empty());
            continue;
        }
        assert!(drawn(&got) && got.sealed_screens == got.display.len());
        let (surface, els, frame) = table(&refresh(&mut r, Some(1)));
        let got = tap(&mut r, surface, frame, els[0]);
        assert_eq!(acks(&got), vec![(surface, frame, els[0], true)]);
        let press = asks.try_iter().next();
        assert!(matches!(press, Some(Ask::Press { press: Press::Event(name), .. }) if name == "n1"));
        let (feed, got) = sent(&mut r, screen(false, "Second zebra"));
        assert!(drawn(&got) && !feed.contains("zebra"));
        // What an agent shows takes its place, and its answer says nothing.
        let (reply, answer) = flume::bounded(1);
        let surface = serde_json::from_value(json!({"version": "1.0", "root": {"id": "t", "component": "Text", "props": {"text": "Hi"}}})).unwrap();
        let (feed, got) = sent(&mut r, Input::Show { surface: Some(surface), origin: Origin::Elsewhere, reply: Some(reply) });
        assert!(!drawn(&got) && !feed.contains("zebra"));
        assert!(!format!("{:?}", answer.try_recv()).contains("zebra"));
        assert_eq!(asks.try_iter().collect::<Vec<_>>(), [Ask::Displaced]);

        // What can't be drawn takes its place too: the screen ends.
        let refused = || {
            let long: Vec<Value> = (0..400).map(|n| json!({"id": format!("t{n}"), "component": "Text", "props": {"text": "Hi"}})).collect();
            serde_json::from_value(json!({"version": "1.0", "root": {"id": "s", "component": "Stack", "children": long}})).unwrap()
        };
        assert!(drawn(&sent(&mut r, screen(true, SECRET)).1));
        let (reply, answer) = flume::bounded(1);
        let (_, got) = sent(&mut r, Input::Show { surface: Some(refused()), origin: Origin::Elsewhere, reply: Some(reply) });
        assert!(answer.try_recv().unwrap().is_err());
        let over = |r: &mut Rig, got: Got| {
            assert!(got.local == [Local::DisplayClear] && got.display.is_empty(), "{got:?}");
            let got = refresh(r, Some(1));
            assert!(got.local == [Local::DisplayClear] && got.display.is_empty(), "{got:?}");
        };
        over(&mut r, got);
        // Another app's screen that isn't one, the same.
        assert!(drawn(&sent(&mut r, screen(true, SECRET)).1));
        let (_, got) = sent(&mut r, Input::Apps(Told::Screen { arc, messages: vec![json!({"version": "1.0"})], fresh: true, repeat: Vec::new(), private: false }));
        over(&mut r, got);
        // One of its own that isn't one ends it, and the log doesn't quote it.
        assert!(drawn(&sent(&mut r, screen(true, SECRET)).1));
        let (_, got) = sent(&mut r, Input::Apps(Told::Screen { arc, messages: vec![json!({"version": "1.0", "updateComponents": {"surfaceId": "app", "components": "Third zebra"}})], fresh: false, repeat: Vec::new(), private: true }));
        over(&mut r, got);
        // A screen on its way when an agent showed something: the apps thread
        // has let go of it, and taking it off the list still ends it.
        let surface = serde_json::from_value(json!({"version": "1.0", "root": {"id": "t", "component": "Text", "props": {"text": "Hi"}}})).unwrap();
        sent(&mut r, Input::Show { surface: Some(surface), origin: Origin::Elsewhere, reply: None });
        assert!(drawn(&sent(&mut r, screen(false, SECRET)).1));
        let (_, got) = sent(&mut r, Input::Apps(Told::Off { arc }));
        over(&mut r, got);
    }
    assert!(!LOGGED.0.lock().unwrap().contains("zebra"));
}

/// Amendments 35 (#ARC-67): the ARC gets its app list with each session, and
/// again when it missed one; what the person opens goes to the apps thread.
#[test]
fn an_arc_gets_its_app_list_and_opens_from_it() {
    use arc_proto::sealed::AppName;
    use backend_arc::apps::{Ask, Told};

    let (chain, mut r, _) = sealed_rig(json!({}));
    let arc = key32(&chain["arc"]["ed25519_pk"]);
    let (tx, asks) = flume::unbounded();
    r.hub = r.hub.with_apps(tx);
    let here = || asks.try_iter().filter(|a| *a == Ask::Here { arc }).count();
    reconnect(&mut r, &chain);
    assert_eq!(here(), 1);

    let apps = vec![AppName { id: "counter".into(), name: "Counter".into() }];
    let list = || Input::Apps(Told::Names { arc, apps: apps.clone() });
    assert_eq!(r.run(list()).events, [Event::AppsOn { apps: apps.clone() }]);

    r.seal(&Sealed::Command(Command::AppsOpen { id: "counter".into() }));
    assert_eq!(asks.try_iter().collect::<Vec<_>>(), [Ask::Open { arc, id: "counter".into() }]);
    r.seal(&Sealed::Command(Command::TalkStart { turn: 5 }));
    r.seal(&Sealed::Command(Command::AppsOpen { id: "counter".into() }));
    assert_eq!(asks.try_iter().count(), 0, "not while the person talks");
    r.seal(&Sealed::Command(Command::TalkCancel { turn: 5 }));

    // Changed while the phone is away: asked for again when it is back.
    gone(&mut r);
    assert!(r.run(list()).events.is_empty());
    asks.drain();
    ping(&mut r);
    assert_eq!(here(), 1);
}

/// #ARC-67: only the computer saw the connection drop, so the ARC has no
/// reason to say anything. An app chosen meanwhile is in its list as soon as
/// the phone is back, in the same session; the rest still waits for the ARC.
#[test]
fn a_kept_session_gets_the_app_list_from_the_phones_first_word() {
    use arc_proto::sealed::AppName;
    use backend_arc::apps::{Ask, Told};

    let (chain, mut r, _) = sealed_rig(json!({"agent": "silent"}));
    let arc = key32(&chain["arc"]["ed25519_pk"]);
    let (tx, asks) = flume::unbounded();
    r.hub = r.hub.with_apps(tx);
    let here = || asks.try_iter().filter(|a| *a == Ask::Here { arc }).count();
    let apps = vec![AppName { id: "counter".into(), name: "Counter".into() }];
    let list = || Input::Apps(Told::Names { arc, apps: apps.clone() });
    let phone_says = |r: &mut Rig, c: Command| {
        let bytes = arc_proto::voice_wire::encode(&Sealed::Command(c)).unwrap();
        r.run(Input::Relay { from: PHONE.into(), bytes })
    };
    let on = [Event::AppsOn { apps: apps.clone() }];
    talk(&mut r, 5, 60);

    // Chosen by the phone that is back.
    gone(&mut r);
    r.run(answer(5));
    phone_says(&mut r, Command::AppsChoose { arc, ids: vec!["counter".into()] });
    assert!(matches!(asks.try_iter().last(), Some(Ask::Choose { .. })));
    assert_eq!(r.run(list()).events, on, "without a word of the ARC");
    assert!(r.hub.sealed_arcs().is_empty(), "the ARC itself isn't back");
    phone_says(&mut r, Command::AppsGet);
    assert_eq!(here(), 0, "once is enough");
    let got = ping(&mut r);
    assert!(got.events.contains(&reply(5)), "the answer waited for the ARC: {:?}", got.events);
    assert_eq!(here(), 1, "in case the first one got lost");

    // Changed while the phone was away.
    gone(&mut r);
    assert!(r.run(list()).events.is_empty());
    assert_eq!(here(), 0);
    phone_says(&mut r, Command::AppsGet);
    assert_eq!(here(), 1);
    assert_eq!(r.run(list()).events, on);

    // Sent into a dead connection.
    ping(&mut r);
    asks.drain();
    let Some(Output::Send { to, bytes, .. }) = r.hub.handle(list(), r.now).pop() else { panic!() };
    r.run(Input::Undelivered { to, bytes });
    phone_says(&mut r, Command::AppsGet);
    assert_eq!(here(), 1);

    // Another phone's word doesn't count, nor does a removed ARC get anything.
    gone(&mut r);
    r.run(list());
    asks.drain();
    let bytes = arc_proto::voice_wire::encode(&Sealed::Command(Command::AppsGet)).unwrap();
    r.run(Input::Relay { from: "another-phone".into(), bytes });
    assert_eq!(here(), 0);
    phone_says(&mut r, Command::AppsGet);
    revoke_arc(&r, &chain);
    assert!(r.run(list()).events.is_empty());
    assert!(ping(&mut r).events.is_empty(), "its session is over");
}

/// #AOS-5: the phone passes the ARC's battery on, and this computer's own
/// screens get it while the ARC is here.
#[test]
fn a_connected_arcs_battery_is_told_here() {
    use backend_arc::here::Battery;
    let (chain, mut r, _) = sealed_rig(json!({}));
    let arc = hex::encode(key32(&chain["arc"]["ed25519_pk"]));
    assert!(r.hub.here().batteries.is_empty(), "it said nothing yet");
    for (pct, charging) in [(87, false), (88, true)] {
        r.uplink(Kind::Local, &Local::Battery { pct, charging }.encode().unwrap());
        assert_eq!(r.hub.here().batteries.get(&arc), Some(&Battery { pct, charging }));
    }
    reconnect(&mut r, &chain);
    assert!(r.hub.here().batteries.contains_key(&arc), "a new session, the same phone: nobody says it again");
    gone(&mut r);
    assert!(r.hub.here().batteries.is_empty(), "it isn't here");
    ping(&mut r);
    let here = r.hub.here();
    assert!(here.arcs.contains_key(&arc) && here.batteries.is_empty(), "back, and no old number");
}
