//! The endpoint's core: one value, driven by [`Input`]s, answering with
//! [`Output`]s (messages for phones). No I/O and no threads of its own: the
//! worker ([`crate::worker`]) feeds it from eNet, speech, the agent and the
//! tools, and a test feeds it a simulated phone.
//!
//! A voice turn (`docs/arcd.md`):
//!
//! ```text
//! talk.start {turn}  → state listening; speech.begin
//! AUDIO 0x00…        → Opus → 16 kHz PCM → speech (each utterance it hears:
//!                      transcript {final: false})
//! talk.end {turn}    → flush; closed once speech heard all of it (SETTLE at
//!                      least, HEAR_WAIT at most, `state thinking` meanwhile;
//!                      no words: FINAL_WAIT, then idle):
//!                      transcript {final: true}, state thinking, agent.prompt
//!                      (speech still loads: the question is held LOAD_HOLD
//!                      at most, `state thinking` meanwhile; then, or while
//!                      it still downloads: notify "Getting ready…", idle)
//! agent reply        → reply {turn, text}; speech.speak
//! TTS audio          → state speaking, AUDIO 0x80+ (paced), AUDIO_END
//!                    → state idle
//! talk.cancel        → drop it all, state idle
//! ```
//!
//! The phone goes away ([`Input::PeerGone`], amendments 27; [`away`]): the
//! ARC's session is kept and nothing is sent. The turn works on, its answer
//! waits as text. The ARC's next message through that phone goes on with all
//! of it, once the phone and the ARC are found to be still the user's.

mod away;
pub mod listen;
mod pictures;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_core::bridge::Surface;
use arc_proto::frame::Kind;
use arc_proto::local::{Local, Screen};
use arc_proto::noise::WaitsFor;
use arc_proto::relay::{Channel, Envelope};
use arc_proto::sealed::{Command, Event, Priority, Sealed, State, VoiceItem, TALK_STREAM, VOICE_STREAM};
use eagent::wire::ActivityEvent;
use eui_core::surface::OutEvent;
use serde_json::json;

use crate::accounts::Moved;
use crate::agent::{Agent, AgentEvent};
use crate::audio::{MicIn, TtsOut, TTS_STREAM_BASE};
use crate::modules::{clip, Modules};
use crate::publisher::{self, Publisher};
use crate::session::{hex, ArcSession, Me, SessionError, Step, Trust};
use crate::speech::{SpeakAs, Speech, SpeechEvent, VoiceRef};
use crate::trouble::Trouble;
use away::{Answer, Missed, Question, Stamp};
use arc_display::{tap_text, Display, Origin};
use arc_voice::{Lang, Setting};

/// How long speech may take after `talk.end` until it heard the whole question
/// ([`SpeechEvent::Flushed`]): without a graphics card a long one takes seconds.
pub const HEAR_WAIT: Duration = Duration::from_secs(15);
/// A question with no words in it is over this long after `talk.end`: its last
/// sound may still be on the way.
pub const FINAL_WAIT: Duration = Duration::from_millis(2500);
/// After `talk.end` with every utterance already said (none open): the grace
/// for events still on their way before the transcript closes.
pub const SETTLE: Duration = Duration::from_millis(300);
/// The same wait while the recognizer loads, or its memory comes back after a
/// long rest: the whole question is held here (#ARC-40), so it is answered
/// late instead of asked for again. Not while its files still download.
pub const LOAD_HOLD: Duration = Duration::from_secs(20);
/// A question closes this long after its end, whatever is still heard of it.
pub const HOLD_MAX: Duration = Duration::from_secs(40);
/// Speech that listens this long after `talk.start` has the sound so far come
/// to it in one go: more words may follow the first ones.
const LATE: Duration = Duration::from_secs(1);
/// Speech goes out up to 3 s ahead, 150 packets at once, on a connection of its
/// own. The `state idle` after it can arrive first and moves the ARC's replay
/// window (64 messages) past them: the answer's first words are dropped
/// (#ARC-103). So after an answer of [`BURST`] packets or more it waits this
/// long; nothing else does.
pub const IDLE_WAIT: Duration = Duration::from_millis(300);
const BURST: u16 = 60;
/// While the agent works: `state thinking` this often, so the ARC knows the
/// turn is alive (the phone's beat).
pub const THINKING_BEAT: Duration = Duration::from_secs(3);
/// An agent that shows no sign of work this long after the prompt is given
/// up: the CLI retries a dead connection for minutes without a word (#ARC-40).
pub const FIRST_SIGN: Duration = Duration::from_secs(45);
/// The same once it has shown one: a long command says nothing meanwhile.
pub const SILENCE: Duration = Duration::from_secs(300);
/// How many strangers are named in the log.
const MAX_IGNORED: usize = 64;
/// Speech that gives no sound this long is not waited for: the ARC has the
/// reply's text already.
pub const SPEECH_STALL: Duration = Duration::from_secs(60);
/// A question of which nothing comes this long is over, unasked. The ARC sends
/// a frame every 20 ms while its key is down, and its phone drops a turn whose
/// frames waited longer than 8 s: that turn's `talk.end` never comes.
pub const TALK_STALL: Duration = Duration::from_secs(10);
/// What the ARC shows for a question too much of which is missing (the phone's
/// words for one it did not understand, `NOT_HEARD_TEXT`): it is never asked.
fn not_heard(lang: Lang) -> &'static str {
    match lang {
        Lang::De => "Das habe ich nicht verstanden. Bitte frag noch einmal.",
        _ => "Didn't catch that. Please ask again.",
    }
}
/// What the ARC shows when speech could not listen yet (its models still
/// download or load): plain words, nothing technical.
pub const NOT_READY: &str = "Getting ready. Try again in a moment.";
/// What the ARC shows for a question this computer can't hear, and nothing
/// that is still loading will change that.
pub fn cannot_hear(lang: Lang) -> &'static str {
    match lang {
        Lang::De => "Dieser Computer kann noch nicht hören. Öffne ARC auf ihm.",
        _ => "This computer can't hear yet. Open ARC on it.",
    }
}
pub use away::{KEEP_ANSWER, KEEP_SESSION, SPEAK_WITHIN};
/// The cap on every text field of an EVENT.
pub const MAX_TEXT: usize = 1000;

/// What reaches the hub.
pub enum Input {
    /// A chat message or call frame from a phone (`from` = its endpoint id).
    Relay {
        from: String,
        bytes: Vec<u8>,
    },
    /// A phone's connection closed.
    PeerGone {
        from: String,
    },
    /// A chat message `to` a phone did not arrive ([`crate::outbox`]).
    Undelivered {
        to: String,
        bytes: Vec<u8>,
    },
    /// The user's device list changed: a phone or an ARC may be removed.
    DevicesChanged,
    /// Who is signed in to Exponential on this computer changed (the user ids).
    Account(Vec<String>),
    /// A phone came back but its device list could not be had: whether it
    /// or an ARC was removed is not known.
    Unchecked {
        from: String,
    },
    Speech(SpeechEvent),
    Agent(AgentEvent),
    /// The show tool: a surface, or `None` to clear. The answer goes to
    /// `reply` (the tool's text, or why not).
    Show {
        surface: Option<Surface>,
        /// Who drew it: what its pictures may name.
        origin: Origin,
        reply: Option<flume::Sender<Result<String, String>>>,
    },
    /// A module changed (`tasks` | `ci`): send its glance.
    Glance {
        g: &'static str,
    },
    /// `agent.info` for these phones ([`crate::answers::watch`]).
    AgentInfo {
        to: Vec<String>,
        event: Event,
    },
    /// `agent.link.info` for this phone ([`crate::link::watch`]).
    LinkInfo {
        to: String,
        event: Event,
    },
    /// The voices here changed (a copy arrived, one was deleted or renamed
    /// elsewhere): the ARCs get the new list.
    VoicesChanged,
    /// The apps thread ([`crate::apps::watch`], #ARC-67).
    Apps(crate::apps::Told),
    /// Timers (TTS pacing, the transcript's wait, animations).
    Tick,
}

/// What the hub sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Send {
        to: String,
        channel: Channel,
        bytes: Vec<u8>,
    },
}

/// The live state of a turn, for the doctor and the feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Listening,
    /// `ended` = talk.end; `deadline` = when the transcript closes anyway;
    /// `beat` = the last `state thinking` (or the end).
    Finishing {
        ended: Instant,
        beat: Instant,
        deadline: Instant,
    },
    Thinking,
    Speaking,
}

struct Turn {
    arc: [u8; 32],
    turn: u32,
    /// The language the reply is spoken in (set when the transcript closes).
    lang: Lang,
    phase: Phase,
    mic: MicIn,
    /// A spoken turn's `talk.start`, then its last frame.
    fed: Option<Instant>,
    heard: Vec<String>,
    /// An utterance is open: speech started (or a partial came) since the
    /// last one was said.
    open: bool,
    /// Speech listens to this turn's call (its recognizer is loaded).
    listening: bool,
    /// When the turn began, and whether speech took [`LATE`] or longer to
    /// listen.
    began: Instant,
    late: bool,
    /// Speech failed during the turn: it won't listen any more.
    failed: bool,
    /// Something was heard after `talk.end`.
    said_after: bool,
    /// Speech heard all of it ([`SpeechEvent::Flushed`]).
    flushed: bool,
    tts: Option<TtsOut>,
    /// The first TTS packet went out (and `state speaking` with it).
    speaking_sent: bool,
    /// How the phone was reached while it spoke, and how often that changed.
    path: Option<&'static str>,
    path_changes: u32,
    /// Speech said the reply is done.
    spoken: bool,
    /// Since when speech owes sound: the last of it, or the start.
    voiced: Option<Instant>,
    /// The agent works on it (set when the transcript closes).
    work: Option<Work>,
    /// A voice preview (`voice.preview`), not the user's turn: the line and
    /// the voice id, spoken once speech listens; no `reply` EVENT. Also an
    /// answer said late (amendments 27), in the ARC's own voice (`None`).
    preview: Option<(String, Option<String>)>,
    /// The phone went away while it ran, and the ARC hasn't been back since.
    left: bool,
    /// The ARC made a new handshake and no longer waits for its answer: that
    /// is only shown.
    unawaited: bool,
}

/// Who asked the agent last.
#[derive(Clone, Copy)]
struct Asked {
    arc: [u8; 32],
    turn: u32,
    /// That ARC was removed since.
    over: bool,
}

impl Turn {
    /// How its speech went out: numbers only, never words.
    fn log_spoke(&self, tts: &TtsOut, how: &str) {
        let s = tts.stats();
        log::info!(
            "arc: turn {}: {how} {:.1} s in {} packets; {} gaps ({:.1} s), at most {:.1} s ahead; path {}, changed {}x; gain {:+.1} dB, limiter {:.1} dB, peak {:.1} dBFS",
            self.turn,
            s.audio.as_secs_f32(),
            s.packets,
            s.gaps,
            s.dry.as_secs_f32(),
            s.max_lead.as_secs_f32(),
            self.path.unwrap_or("unknown"),
            self.path_changes,
            s.gain,
            s.limited,
            s.peak
        );
    }

    /// Whether speech means this turn. An ARC that restarted and a second ARC
    /// count from the start again: until this turn's own call listens, words
    /// under its number are a dropped one's.
    fn hears(&self, turn: u32) -> bool {
        self.turn == turn && self.listening
    }
}

/// The agent's work on a spoken turn, as far as the ARC must know.
struct Work {
    /// The last `state thinking`.
    beat: Instant,
    /// The prompt, then the agent's last sign of work.
    sign: Instant,
    seen: bool,
    /// It waits for the person's answer to this: no hurry.
    ask: Option<String>,
}

/// Whether `a` shows the agent at work (not only the engine's bookkeeping).
fn is_work(a: &ActivityEvent) -> bool {
    use ActivityEvent as A;
    matches!(
        a,
        A::Narration { .. } | A::Thought { .. } | A::Tool { .. } | A::ToolUpdate { .. } | A::Diff { .. }
    )
}

/// The turn number of a voice preview (the ARC counts its turns from 0).
pub const PREVIEW_TURN: u32 = u32::MAX;

/// Who runs a voice wizard: an ARC (sealed EVENTs back) or, amendments 14
/// (#ARC-21), a phone app talking to us directly (`AV1` chat, its eNet id).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asker {
    Arc([u8; 32]),
    Phone(String),
}

/// The agent's turn number of a tap's event (not a turn of the ARC's).
pub const TAP_TURN: u32 = u32::MAX - 2;
/// The most tap events that wait for the agent; a tap beyond is refused.
pub const MAX_TAPS: usize = 8;
/// How long a spoken turn waits for the agent to finish a tap's event
/// before it cuts it off.
pub const TAP_WAIT: Duration = Duration::from_secs(20);

/// A tap's event for the agent that showed the surface.
struct TapEvent {
    arc: [u8; 32],
    text: String,
}

/// A voice sample a phone app asked for (`voice.preview`, amendments 14):
/// spoken like an ARC's preview, collected here and sent as one WAV.
struct SampleRun {
    phone: String,
    voice: String,
    text: String,
    lang: Lang,
    pcm: Vec<f32>,
    started: Instant,
}

/// The speech turn number of a phone's voice sample.
pub const SAMPLE_TURN: u32 = u32::MAX - 1;
/// A sample that never finished (speech down) is given up after this.
pub const SAMPLE_WAIT: Duration = Duration::from_secs(60);

/// A running voice wizard (#ARC-20): the takes live only here, in memory.
struct WizardRun {
    owner: Asker,
    id: u32,
    lang: Lang,
    takes: Vec<Option<Vec<i16>>>,
    /// The take being recorded: its line, decoder and samples.
    rec: Option<(u32, MicIn, Vec<i16>)>,
}

struct Connected {
    session: ArcSession,
    /// The phone relaying it.
    via: String,
    /// Since when that phone is away. The session is kept whole, its keys
    /// with their counters, and not used meanwhile.
    away: Option<Stamp>,
    /// `away`, but the phone has said something since: only the ARC hasn't.
    phone_back: bool,
    missed: Missed,
    /// It shows every question in full (amendments 37), as it said in its
    /// last handshake.
    whole_asks: bool,
}

/// What speech knows of one ARC (#ARC-19): its `lang` and `voice` settings
/// (amendments 12, forwarded by the phone) and the language it last spoke.
#[derive(Debug, Clone, Default)]
struct ArcSpeech {
    /// `None` until the ARC's settings arrive (the backend's own then).
    lang: Option<Setting>,
    voice: Option<String>,
    last: Option<Lang>,
}

/// The speech side of an endpoint: the user's voices here, and the
/// language setting used before an ARC sent its own.
pub struct VoiceSetup {
    pub store: arc_voice::Store,
    pub default_lang: Setting,
}

/// The endpoint.
pub struct Hub {
    me: Me,
    trust: Arc<dyn Trust>,
    arcs: HashMap<[u8; 32], Connected>,
    speech: Box<dyn Speech>,
    agent: Box<dyn Agent>,
    display: Display,
    /// The parts of pictures still to be sent ([`pictures`]).
    parts: pictures::Held,
    /// Whether a chat's screens load them (amendments 39).
    web_pictures: Option<crate::pictures::Setting>,
    /// The user's phones heard since they connected.
    phones_here: HashSet<String>,
    modules: Arc<Mutex<Modules>>,
    publisher: Publisher,
    /// Not the user's phones, but they wrote: in the log already.
    ignored: HashSet<String>,
    turn: Option<Turn>,
    out: Vec<Output>,
    /// Speech gathered before an answer plays ([`TtsOut::next_head`]).
    head: Duration,
    /// Phones whose waiting speech is of no use any more ([`Hub::take_quiet`]).
    quiet: Vec<String>,
    /// An answer's closing `state idle`: its ARC, its turn and when it goes
    /// out ([`IDLE_WAIT`]).
    idle_waits: Option<([u8; 32], u32, Instant)>,
    voice: Option<VoiceSetup>,
    speech_of: HashMap<[u8; 32], ArcSpeech>,
    wizard: Option<WizardRun>,
    /// Phone apps that asked for the voice list: they get every change.
    voice_phones: std::collections::BTreeSet<String>,
    sample: Option<SampleRun>,
    /// A turn heard for a phone (amendments 18).
    listen: listen::Listen,
    /// Tap events waiting for the agent. It gets one thing at a time, so a
    /// tap's answer is never taken for a spoken turn's.
    taps: VecDeque<TapEvent>,
    /// The ARC whose tap event the agent works on.
    tap_running: Option<[u8; 32]>,
    /// The spoken turn the agent got last, and whose it is: each ARC counts
    /// for itself.
    asked: Option<Asked>,
    /// The spoken turn waiting for that: its words, and until when.
    voice_waiting: Option<(u32, String, Instant)>,
    /// The agent runs on another login than the chosen one: said with the
    /// next spoken answer (#EXP-2806).
    moved: Option<Moved>,
    /// Who answers the phones' `agent.*` (amendments 21).
    answers: Option<flume::Sender<crate::answers::Ask>>,
    /// Who signs this computer in for the phones' `agent.link*` (amendments
    /// 26), and how that stands, for [`crate::here`].
    link: Option<crate::link::Link>,
    /// The phones' `agent.sign_in*` (amendments 40).
    sign_in: Option<crate::sign_in::SignIns>,
    link_shown: Option<crate::here::Link>,
    /// When the agent last answered a turn (unix s), for [`crate::here`].
    answered: Option<u64>,
    /// Who runs the phones' `apps.*` and the shown app (amendments 23).
    apps: Option<flume::Sender<crate::apps::Ask>>,
    /// The ARCs an app shows on: their taps, orange and blue keys go to it.
    app_on: std::collections::HashSet<[u8; 32]>,
    /// The numbered taps on the surface each ARC shows, with their acks.
    tapped: HashMap<[u8; 32], (u32, HashMap<u32, Event>)>,
    /// What each ARC last said of its battery (#AOS-5), and the phone that
    /// relayed it: forgotten with either. Only shown, the ARC doesn't sign it.
    batteries: HashMap<[u8; 32], (String, crate::here::Battery)>,
    /// The latest answers, until they are too old to give again.
    answers_of: Vec<Answer>,
    /// The agent's open questions.
    questions: Vec<Question>,
}

impl Hub {
    pub fn new(
        me: Me,
        trust: Arc<dyn Trust>,
        speech: Box<dyn Speech>,
        agent: Box<dyn Agent>,
        display: Display,
        modules: Arc<Mutex<Modules>>,
    ) -> Self {
        Hub {
            me,
            trust,
            arcs: HashMap::new(),
            speech,
            agent,
            display,
            parts: Default::default(),
            web_pictures: None,
            phones_here: HashSet::new(),
            modules,
            publisher: Publisher::default(),
            ignored: HashSet::new(),
            turn: None,
            out: Vec::new(),
            head: Duration::ZERO,
            quiet: Vec::new(),
            idle_waits: None,
            voice: None,
            speech_of: HashMap::new(),
            wizard: None,
            voice_phones: Default::default(),
            sample: None,
            listen: Default::default(),
            taps: VecDeque::new(),
            tap_running: None,
            asked: None,
            voice_waiting: None,
            answered: None,
            moved: None,
            answers: None,
            link: None,
            sign_in: None,
            link_shown: None,
            apps: None,
            app_on: Default::default(),
            tapped: Default::default(),
            batteries: HashMap::new(),
            answers_of: Vec::new(),
            questions: Vec::new(),
        }
    }

    /// The phones' `agent.*` (#ARC-63) go to `answers`; what it finds comes
    /// back as [`Input::AgentInfo`]. Without it they get no answer.
    pub fn with_answers(mut self, answers: flume::Sender<crate::answers::Ask>) -> Self {
        self.answers = Some(answers);
        self
    }

    /// The phones' `agent.link*` (#ARC-44) go to `link`; it answers with
    /// [`Input::LinkInfo`].
    pub fn with_link(mut self, link: crate::link::Link) -> Self {
        self.link = Some(link);
        self
    }

    fn ask_link(&self, phone: &str, ask: impl FnOnce(device_registry::DeviceKey) -> crate::link::Ask) {
        // `phone` is the key eNet authenticated.
        if let (Some(link), Ok(id)) = (&self.link, phone.parse::<enet_core::EndpointId>()) {
            link.ask(ask(*id.as_bytes()));
        }
    }

    /// The phones' `agent.sign_in*` go to `sign_in`; it answers with
    /// [`Input::AgentInfo`].
    pub fn with_sign_in(mut self, sign_in: crate::sign_in::SignIns) -> Self {
        self.sign_in = Some(sign_in);
        self
    }

    fn ask_sign_in(&self, phone: &str, ask: impl FnOnce(device_registry::DeviceKey) -> crate::sign_in::Ask) {
        // `phone` is the key eNet authenticated.
        if let (Some(sign_in), Ok(id)) = (&self.sign_in, phone.parse::<enet_core::EndpointId>()) {
            sign_in.ask(ask(*id.as_bytes()));
        }
    }

    /// The phones' `apps.*` and the shown app (#ARC-67) go to `apps`; it
    /// answers with [`Input::Apps`].
    pub fn with_apps(mut self, apps: flume::Sender<crate::apps::Ask>) -> Self {
        self.apps = Some(apps);
        self
    }

    /// The setting the phones' `pictures.web` changes.
    pub fn with_pictures(mut self, setting: crate::pictures::Setting) -> Self {
        self.web_pictures = Some(setting);
        self
    }

    fn ask_apps(&self, ask: crate::apps::Ask) {
        if let Some(apps) = &self.apps {
            let _ = apps.send(ask);
        }
    }

    fn ask_answers(&mut self, ask: crate::answers::Ask) {
        if matches!(ask, crate::answers::Ask::Use { .. }) {
            self.display.forget_pictures();
        }
        if let Some(answers) = &self.answers {
            let _ = answers.send(ask);
        }
    }

    /// #ARC-19: speak in the ARC's language and voice, from `setup`'s
    /// voices. Without it every reply is the built-in voice in English.
    pub fn with_voice(mut self, setup: VoiceSetup) -> Self {
        self.voice = Some(setup);
        self
    }

    fn lang_setting(&self, arc: &[u8; 32]) -> Setting {
        self.speech_of
            .get(arc)
            .and_then(|s| s.lang)
            .or(self.voice.as_ref().map(|v| v.default_lang))
            .unwrap_or_default()
    }

    /// The language the recognizer is told to expect (it hears both).
    fn hint(&self, arc: &[u8; 32]) -> Lang {
        self.lang_setting(arc)
            .fixed()
            .or(self.speech_of.get(arc).and_then(|s| s.last))
            .unwrap_or(arc_voice::lang::FALLBACK)
    }

    /// The reply's language for a turn heard as `transcript`; remembers it
    /// as the ARC's last language when the turn told it.
    fn reply_lang(&mut self, arc: [u8; 32], transcript: &str) -> Lang {
        let setting = self.lang_setting(&arc);
        let s = self.speech_of.entry(arc).or_default();
        let lang = arc_voice::spoken(setting, transcript, s.last);
        if setting.fixed().is_some() || arc_voice::detect(transcript).lang.is_some() {
            s.last = Some(lang);
        }
        lang
    }

    fn speak_as(&self, arc: &[u8; 32], lang: Lang) -> SpeakAs {
        let wanted = self.speech_of.get(arc).and_then(|s| s.voice.clone());
        self.speak_in(wanted.as_deref(), lang)
    }

    fn speak_in(&self, wanted: Option<&str>, lang: Lang) -> SpeakAs {
        let voice = self
            .voice
            .as_ref()
            .and_then(|v| v.store.resolve(wanted))
            .map(|v| VoiceRef {
                wav: v.wav,
                text: v.meta.text,
            });
        SpeakAs { lang, voice }
    }

    /// LOCAL `settings` of `arc`, forwarded by the phone (amendments 12):
    /// only `lang` and `voice` matter here.
    fn on_settings(&mut self, arc: [u8; 32], settings: &arc_proto::local::Settings) {
        let s = self.speech_of.entry(arc).or_default();
        if let Some(lang) = settings.lang.as_deref().and_then(Setting::parse) {
            s.lang = Some(lang);
        }
        if let Some(voice) = &settings.voice {
            s.voice = Some(voice.clone());
        }
        log::debug!("arc: {} speaks {:?} in voice {:?}", &hex(&arc)[..8], s.lang, s.voice);
    }

    /// Whether someone is waiting for this endpoint: a turn, a tap's answer,
    /// a voice wizard, a sample, or an answer the phone comes back for.
    pub fn busy(&self) -> bool {
        self.turn.is_some()
            || self.idle_waits.is_some()
            || self.tap_running.is_some()
            || !self.taps.is_empty()
            || self.voice_waiting.is_some()
            || self.wizard.is_some()
            || self.sample.is_some()
            || self.answers_of.iter().any(|a| a.sent.is_none())
    }

    /// Who is here, for this computer's own screens.
    pub fn here(&self) -> crate::here::Here {
        let sealed = self.arcs.iter().filter(|(_, c)| c.here());
        crate::here::Here {
            batteries: sealed.clone().filter_map(|(arc, _)| Some((crate::session::hex(arc), self.batteries.get(arc)?.1))).collect(),
            arcs: sealed.map(|(arc, c)| (crate::session::hex(arc), c.via.clone())).collect(),
            link: self.link_shown,
            answered: self.answered,
            ..Default::default()
        }
    }

    /// The ARCs with a sealed session whose phone is here now.
    pub fn sealed_arcs(&self) -> Vec<[u8; 32]> {
        self.arcs
            .iter()
            .filter(|(_, c)| c.here())
            .map(|(k, _)| *k)
            .collect()
    }

    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Output> {
        match input {
            Input::Relay { from, bytes } => self.on_relay(from, &bytes, now),
            Input::PeerGone { from } => {
                self.publisher.drop_peer(&from);
                self.voice_phones.remove(&from);
                self.phones_here.remove(&from);
                self.listen_peer_gone(&from);
                self.ask_answers(crate::answers::Ask::Gone { phone: from.clone() });
                self.ask_apps(crate::apps::Ask::Gone { phone: from.clone() });
                self.ask_link(&from, |phone| crate::link::Ask::Gone { phone });
                let me = Asker::Phone(from.clone());
                if self.wizard.take_if(|w| w.owner == me).is_some() {
                    log::info!("arc: the phone running the voice wizard left; its takes are gone");
                }
                self.phone_away(&from, now);
            }
            Input::Undelivered { to, bytes } => self.undelivered(&to, &bytes),
            Input::DevicesChanged => {
                self.check_devices();
                self.ask_apps(crate::apps::Ask::Devices);
            }
            Input::Account(accounts) => self.on_account(&accounts),
            Input::Unchecked { from } => self.drop_kept(&from),
            Input::Speech(e) => self.on_speech(e, now),
            Input::Agent(e) => self.on_agent(e, now),
            Input::Show { surface, origin, reply } => {
                let answer = self.on_show(surface, origin);
                if let Some(reply) = reply {
                    let _ = reply.send(answer);
                }
            }
            Input::Glance { g } => {
                for c in self.arcs.values_mut().filter(|c| c.away.is_some()) {
                    c.missed.modules = true;
                }
                for arc in self.sealed_arcs() {
                    self.send_glance(arc, g);
                }
            }
            Input::AgentInfo { to, event } => {
                for phone in to {
                    self.voice_event(&Asker::Phone(phone), event.clone());
                }
            }
            Input::LinkInfo { to, event } => {
                if let Event::AgentLinkInfo { state, .. } = &event {
                    match state.as_str() {
                        "confirm" => self.link_shown = Some(crate::here::Link::Confirm),
                        "failed" => self.link_shown = Some(crate::here::Link::Failed),
                        "done" | "already" => self.link_shown = None,
                        _ => {}
                    }
                }
                self.voice_event(&Asker::Phone(to), event);
            }
            Input::VoicesChanged => self.voices_changed(),
            Input::Apps(told) => self.on_apps(told, now),
            Input::Tick => self.on_tick(now),
        }
        self.feed_agent(now);
        std::mem::take(&mut self.out)
    }

    /// Since the last [`Hub::handle`] an answer ended early at these phones:
    /// its speech that hasn't left yet is dropped ([`crate::outbox`]), before
    /// anything newer is sent.
    pub fn take_quiet(&mut self) -> Vec<String> {
        std::mem::take(&mut self.quiet)
    }

    // ---- the wire ----

    fn send_env(&mut self, to: &str, env: &Envelope) {
        match env.encode() {
            Ok(bytes) => self.out.push(Output::Send {
                to: to.to_string(),
                channel: env.channel(),
                bytes,
            }),
            Err(e) => log::warn!("arc: encode envelope: {e}"),
        }
    }

    fn seal_to(&mut self, arc: [u8; 32], msg: Sealed) {
        // Nothing for a phone that is away: no counter moves meanwhile.
        let Some(c) = self.arcs.get_mut(&arc).filter(|c| c.away.is_none()) else {
            return;
        };
        match c.session.seal(&msg) {
            Ok(env) => {
                let via = c.via.clone();
                self.send_env(&via, &env);
            }
            Err(e) => log::debug!("arc: seal to {}: {e}", &hex(&arc)[..8]),
        }
    }

    fn event(&mut self, arc: [u8; 32], e: Event) {
        self.seal_to(arc, Sealed::Event(e));
    }

    fn state(&mut self, arc: [u8; 32], s: State) {
        // An idle that still waits is out of date.
        self.idle_waits.take_if(|(of, ..)| *of == arc);
        let name = s.as_str().to_string();
        self.event(arc, Event::State { s });
        self.publish("state", json!({ "s": name }));
    }

    fn publish(&mut self, t: &str, fields: serde_json::Value) {
        for (to, bytes) in self.publisher.publish(t, fields) {
            self.out.push(Output::Send {
                to,
                channel: Channel::Chat,
                bytes,
            });
        }
    }

    fn send_display(&mut self, arc: [u8; 32], messages: Vec<Vec<u8>>) {
        let Some(c) = self.arcs.get(&arc).filter(|c| c.away.is_none()) else {
            return;
        };
        if c.session.seals_screens() {
            for message in messages {
                self.seal_to(arc, Sealed::Screen(message));
            }
            return;
        }
        // An older ARC: the phone and the air between them can read it.
        if self.display.only().is_some() {
            return;
        }
        let via = c.via.clone();
        for bytes in messages {
            self.send_env(
                &via,
                &Envelope {
                    arc_pk: arc,
                    kind: Kind::Display,
                    bytes,
                    screen: false,
                },
            );
        }
    }

    fn on_relay(&mut self, from: String, bytes: &[u8], now: Instant) {
        // The live feed, commands and what an ARC sends all come through a
        // phone app: nobody else is heard, whatever it says (#ARC-87).
        if !self.trust.is_phone(&from) {
            // Removed, maybe while it was away: what it relayed is over (amendments 27).
            for arc in self.arcs_via(&from) {
                self.end_session(arc, "its phone is no phone of this user");
            }
            // Once each: nobody fills the log.
            if self.ignored.len() < MAX_IGNORED && self.ignored.insert(from.clone()) {
                log::warn!("arc: messages from {from}, which is no phone of this user: ignored");
            }
            self.phones_here.remove(&from);
            return;
        }
        if self.phones_here.insert(from.clone()) {
            self.tell_pictures(&from);
        }
        if publisher::is_feed(bytes) {
            self.phone_heard(&from);
            if let Some(req) = publisher::decode_request(bytes) {
                for b in self.publisher.request(&from, req) {
                    self.out.push(Output::Send {
                        to: from.clone(),
                        channel: Channel::Chat,
                        bytes: b,
                    });
                }
            }
            return;
        }
        if arc_proto::voice_wire::is_voice(bytes) {
            self.phone_heard(&from);
            return self.on_phone_voice(from, bytes, now);
        }
        let env = match Envelope::decode(bytes) {
            Ok(env) => env,
            Err(e) => return log::debug!("arc: not an envelope from {from}: {e}"),
        };
        let arc = env.arc_pk;
        if env.kind == Kind::Local {
            self.phone_heard(&from);
            // Amendments 7: `display.refresh` comes this way; #ARC-19: and
            // the ARC's `settings`, #AOS-5: and its `battery`, from the phone
            // that relays it.
            match Local::decode(&env.bytes) {
                Ok(Local::Settings(s)) if self.arcs.get(&arc).is_none_or(|c| c.via == from) => {
                    self.on_settings(arc, &s)
                }
                Ok(Local::Battery { pct, charging }) if self.arcs.get(&arc).is_none_or(|c| c.via == from) => {
                    self.batteries.insert(arc, (from, crate::here::Battery { pct: pct.min(100), charging }));
                }
                Ok(Local::DisplayRefresh { input, screen, icons })
                    if self
                        .arcs
                        .get(&arc)
                        .is_some_and(|c| c.via == from && c.here()) =>
                {
                    self.on_refresh(arc, input, screen, icons)
                }
                _ => {}
            }
            return;
        }
        let c = self.arcs.entry(arc).or_insert_with(|| Connected {
            session: ArcSession::new(arc),
            via: from.clone(),
            away: None,
            phone_back: false,
            missed: Missed::default(),
            whole_asks: false,
        });
        if env.kind != Kind::Handshake {
            if c.via != from {
                return log::debug!("arc: {} sealed from another phone, dropped", &hex(&arc)[..8]);
            }
            // Before the frame is used, also when the phone comes back.
            if let Err(why) = c.may_go_on(self.trust.as_ref(), now) {
                return self.end_session(arc, &why);
            }
        }
        let step = c.session.on_envelope(&self.me, self.trust.as_ref(), &env);
        // The ARC may reach us through another phone after a reconnect.
        if matches!(step, Ok(Step::Reply(_) | Step::Established { .. })) {
            c.via = from.clone();
        }
        if !c.session.is_sealed() {
            self.display.away(&arc);
        }
        match step {
            Ok(Step::None) => {}
            Ok(Step::Reply(reply)) => self.send_env(&from, &reply),
            Ok(Step::Established { waits_for, .. }) => self.on_established(arc, waits_for, now),
            Ok(Step::Opened(msg)) => {
                self.heard_from(arc, &msg, now);
                self.on_sealed(arc, msg, now)
            }
            Err(SessionError::Untrusted(why)) => {
                // Also its work, when it was removed without a session.
                self.end_session(arc, &format!("refused: {why}"));
            }
            Err(e) => log::debug!("arc: {} {:?}: {e}", &hex(&arc)[..8], env.kind),
        }
    }

    fn on_established(&mut self, arc: [u8; 32], waits_for: WaitsFor, now: Instant) {
        log::info!("arc: ARC {} sealed", &hex(&arc)[..8]);
        if let Some(c) = self.arcs.get_mut(&arc) {
            (c.away, c.missed) = (None, Missed::default());
            c.whole_asks = c.session.whole_asks();
        }
        self.idle_waits.take_if(|(of, ..)| *of == arc);
        let lost = self.new_session(arc, waits_for, now);
        self.catch_up(arc, now, lost);
        if lost {
            // The turn it waits for never got here.
            self.state(arc, State::Idle);
        }
        self.send_glance(arc, "tasks");
        self.send_glance(arc, "ci");
        self.send_voices(arc);
        self.parts.remove(&arc);
        self.ask_apps(crate::apps::Ask::Here { arc });
        let pictures = self.arcs.get(&arc).is_some_and(|c| c.session.paints_pictures());
        let key = self.display.established_with(arc, pictures);
        self.send_display(arc, key);
    }

    /// LOCAL `display.refresh`: a keyframe, or `display.clear` when there is
    /// nothing to paint, so a surface the ARC kept from before goes away
    /// (amendments 15).
    fn on_refresh(&mut self, arc: [u8; 32], input: Option<u32>, screen: Option<Screen>, icons: Option<u16>) {
        let key = self.display.refresh(arc, input, screen, icons);
        if key.is_empty() {
            self.send_clear(arc);
        } else {
            self.send_display(arc, key);
        }
    }

    fn send_clear(&mut self, arc: [u8; 32]) {
        let Some(via) = self.arcs.get(&arc).map(|c| c.via.clone()) else {
            return;
        };
        match Local::DisplayClear.encode() {
            Ok(bytes) => self.send_env(
                &via,
                &Envelope {
                    arc_pk: arc,
                    kind: Kind::Local,
                    bytes,
                    screen: false,
                },
            ),
            Err(e) => log::warn!("arc: encode display.clear: {e}"),
        }
    }

    /// The voice list to `arc`; nothing without a voice store (the plain
    /// voice turn's tests).
    fn send_voices(&mut self, arc: [u8; 32]) {
        self.send_voices_to(&Asker::Arc(arc));
    }

    fn send_voices_to(&mut self, to: &Asker) {
        if let Some(e) = self.voices_event() {
            self.voice_event(to, e);
        }
    }

    /// The voice list changed here: every sealed ARC and every phone app
    /// that asked gets it.
    fn voices_changed(&mut self) {
        for c in self.arcs.values_mut().filter(|c| c.away.is_some()) {
            c.missed.modules = true;
        }
        for arc in self.sealed_arcs() {
            self.send_voices(arc);
        }
        let phones: Vec<String> = self.voice_phones.iter().cloned().collect();
        for p in phones {
            self.send_voices_to(&Asker::Phone(p));
        }
    }

    fn voices_event(&self) -> Option<Event> {
        let v = self.voice.as_ref()?;
        let mut items = vec![VoiceItem {
            id: arc_voice::store::BUILTIN_ID.into(),
            name: arc_voice::store::BUILTIN_NAME.into(),
            lang: "auto".into(),
        }];
        items.extend(
            v.store
                .list()
                .into_iter()
                .take(arc_proto::sealed::MAX_VOICES - 1)
                .map(|v| VoiceItem {
                    id: v.meta.id,
                    name: v.meta.name,
                    lang: v.meta.lang.code().into(),
                }),
        );
        let default = v
            .store
            .default_id()
            .unwrap_or_else(|| arc_voice::store::BUILTIN_ID.into());
        Some(Event::Voices { items, default })
    }

    /// An EVENT to an ARC (sealed) or a phone app (`AV1` chat).
    fn voice_event(&mut self, to: &Asker, e: Event) {
        match to {
            Asker::Arc(arc) => self.event(*arc, e),
            Asker::Phone(phone) => match arc_proto::voice_wire::encode(&Sealed::Event(e)) {
                Ok(bytes) => self.out.push(Output::Send {
                    to: phone.clone(),
                    channel: Channel::Chat,
                    bytes,
                }),
                Err(e) => log::warn!("arc: encode voice message: {e}"),
            },
        }
    }

    // ---- a phone app's voices (amendments 14) ----

    fn on_phone_voice(&mut self, from: String, bytes: &[u8], now: Instant) {
        let msg = match arc_proto::voice_wire::decode(bytes) {
            Ok(m) => m,
            Err(e) => return log::debug!("arc: voice message from {from}: {e}"),
        };
        let me = Asker::Phone(from.clone());
        let now_s = unix_now();
        match msg {
            Sealed::Command(Command::VoicesGet) => {
                self.voice_phones.insert(from);
                if self.voice.is_some() {
                    self.send_voices_to(&me);
                } else {
                    self.voice_error(&me, "list", arc_voice::store::BUILTIN_ID, "unavailable");
                }
            }
            Sealed::Command(Command::AgentGet) => self.ask_answers(crate::answers::Ask::Get { phone: from }),
            Sealed::Command(Command::AgentLink) => self.ask_link(&from, |phone| crate::link::Ask::Link { phone }),
            Sealed::Command(Command::AgentLinkCancel) => self.ask_link(&from, |phone| crate::link::Ask::Cancel { phone }),
            Sealed::Command(Command::AppsGet) => self.ask_apps(crate::apps::Ask::Get { phone: from }),
            Sealed::Command(Command::AppsShow { id, arc }) => self.ask_apps(crate::apps::Ask::Show { phone: from, id, arc }),
            Sealed::Command(Command::AppsHide { id, arc }) => self.ask_apps(crate::apps::Ask::Hide { phone: from, id, arc }),
            Sealed::Command(Command::AgentSignIn { id, who, account }) => {
                self.ask_sign_in(&from, |phone| crate::sign_in::Ask::Start { phone, id, who, account })
            }
            Sealed::Command(Command::AgentSignInCode { id, code }) => {
                self.ask_sign_in(&from, |phone| crate::sign_in::Ask::Code { phone, id, code })
            }
            Sealed::Command(Command::AgentSignInCancel { id }) => self.ask_sign_in(&from, |phone| crate::sign_in::Ask::Cancel { phone, id }),
            Sealed::Command(Command::PicturesWeb { on, at }) => self.on_pictures_web(&from, arc_pictures::choice::Choice { on, at }, now_s),
            Sealed::Command(Command::AppsChoose { arc, ids }) => self.ask_apps(crate::apps::Ask::Choose { phone: from, arc, ids }),
            Sealed::Command(Command::AgentUse { who, account, model }) => self.ask_answers(crate::answers::Ask::Use {
                phone: from,
                who,
                account,
                model,
            }),
            Sealed::Command(Command::VoiceRename { voice, name }) => {
                self.voice_phones.insert(from);
                let Some(setup) = self.voice.as_ref() else {
                    return self.voice_error(&me, "rename", &voice, "unavailable");
                };
                if voice == arc_voice::store::BUILTIN_ID {
                    return self.voice_error(&me, "rename", &voice, "builtin");
                }
                match setup.store.rename(&voice, name.trim(), now_s) {
                    Ok(_) => {
                        log::info!("arc: voice {voice} renamed from the app");
                        self.voices_changed();
                    }
                    Err(arc_voice::store::StoreError::BadInput(_)) => self.voice_error(&me, "rename", &voice, "name"),
                    Err(e) => {
                        log::debug!("arc: rename voice {voice}: {e}");
                        self.voice_error(&me, "rename", &voice, "unknown");
                    }
                }
            }
            Sealed::Command(Command::VoiceDelete { voice }) => {
                self.voice_phones.insert(from);
                let Some(setup) = self.voice.as_ref() else {
                    return self.voice_error(&me, "delete", &voice, "unavailable");
                };
                if voice == arc_voice::store::BUILTIN_ID {
                    return self.voice_error(&me, "delete", &voice, "builtin");
                }
                if setup.store.get(&voice).is_err() {
                    return self.voice_error(&me, "delete", &voice, "unknown");
                }
                match setup.store.delete(&voice, now_s) {
                    Ok(_) => {
                        log::info!("arc: voice {voice} deleted from the app (here and on the other computers)");
                        self.voices_changed();
                    }
                    Err(e) => {
                        log::warn!("arc: delete voice {voice}: {e}");
                        self.voice_error(&me, "delete", &voice, "unknown");
                    }
                }
            }
            Sealed::Command(Command::VoicePreview { voice }) => self.start_sample(from, voice),
            Sealed::Command(
                cmd @ (Command::VoiceNew { .. }
                | Command::VoiceRecStart { .. }
                | Command::VoiceRecEnd { .. }
                | Command::VoiceMake { .. }
                | Command::VoiceCancel { .. }),
            ) => self.on_wizard(me, cmd),
            Sealed::Audio {
                stream: VOICE_STREAM,
                seq,
                opus,
            } => self.wizard_audio(&me, seq, &opus),
            Sealed::Command(cmd) => self.on_listen(from, cmd, now),
            _ => {}
        }
    }

    fn voice_error(&mut self, to: &Asker, op: &str, voice: &str, reason: &str) {
        self.voice_event(
            to,
            Event::VoiceError {
                op: op.into(),
                voice: voice.into(),
                reason: reason.into(),
            },
        );
    }

    /// `voice.preview` from a phone app: the line in that voice, as one WAV.
    fn start_sample(&mut self, phone: String, voice: String) {
        let me = Asker::Phone(phone.clone());
        if self.voice.is_none() {
            return self.voice_error(&me, "preview", &voice, "unavailable");
        }
        if self.turn.is_some() || self.sample.is_some() || self.listen.is_busy() {
            return self.voice_error(&me, "preview", &voice, "busy");
        }
        self.stop_warming();
        let lang = self
            .voice
            .as_ref()
            .and_then(|s| s.store.get(&voice).ok().map(|v| v.meta.lang).or(s.default_lang.fixed()))
            .unwrap_or(arc_voice::lang::FALLBACK);
        self.speech.begin(SAMPLE_TURN, lang);
        self.sample = Some(SampleRun {
            phone,
            voice,
            text: crate::voice_cli::preview_line(lang).to_string(),
            lang,
            pcm: Vec::new(),
            started: Instant::now(),
        });
    }

    /// Speech for the sample; `true` = it was the sample's.
    fn on_sample_speech(&mut self, e: &SpeechEvent) -> bool {
        let Some(s) = self.sample.as_mut() else { return false };
        match e {
            SpeechEvent::Listening { turn } if *turn == SAMPLE_TURN => {
                let (text, voice, lang) = (s.text.clone(), s.voice.clone(), s.lang);
                let how = self.speak_in(Some(&voice), lang);
                self.speech.speak(SAMPLE_TURN, &text, &how);
            }
            SpeechEvent::Audio { turn, pcm, rate } if *turn == SAMPLE_TURN => {
                let max = 10 * arc_voice::wizard::RATE as usize - 1;
                let f: Vec<f32> = pcm.iter().map(|x| *x as f32 / 32768.0).collect();
                s.pcm
                    .extend(arc_voice::wav::resample(&f, *rate, arc_voice::wizard::RATE));
                s.pcm.truncate(max);
            }
            SpeechEvent::Spoken { turn } | SpeechEvent::Unspoken { turn, .. } if *turn == SAMPLE_TURN => {
                let s = self.sample.take().expect("sample");
                self.speech.end(SAMPLE_TURN);
                let me = Asker::Phone(s.phone);
                // Half a sample says nothing about a voice.
                if s.pcm.is_empty() || matches!(e, SpeechEvent::Unspoken { .. }) {
                    self.voice_error(&me, "preview", &s.voice, "unavailable");
                } else {
                    let wav = arc_voice::wav::encode(arc_voice::wizard::RATE, &s.pcm);
                    self.voice_event(&me, Event::VoiceSample { voice: s.voice, wav });
                }
            }
            _ => return false,
        }
        true
    }

    fn wizard_audio(&mut self, owner: &Asker, seq: u16, frame: &[u8]) {
        if let Some((_, mic, pcm)) = self
            .wizard
            .as_mut()
            .filter(|w| w.owner == *owner)
            .and_then(|w| w.rec.as_mut())
        {
            pcm.extend(mic.push(seq, frame));
        }
    }

    // ---- the voice wizard (#ARC-20) ----

    fn wizard_failed(&mut self, to: &Asker, wizard: u32, reason: &str) {
        self.voice_event(
            to,
            Event::VoiceFailed {
                wizard,
                reason: reason.into(),
            },
        );
    }

    fn on_wizard(&mut self, owner: Asker, cmd: Command) {
        let now_s = unix_now();
        match cmd {
            Command::VoiceNew { wizard, lang } => {
                if self.voice.is_none() {
                    return self.wizard_failed(&owner, wizard, "unavailable");
                }
                if self.wizard.as_ref().is_some_and(|w| w.owner != owner) {
                    return self.wizard_failed(&owner, wizard, "busy");
                }
                let lang = Lang::parse(&lang).unwrap_or(arc_voice::lang::FALLBACK);
                let lines = arc_voice::wizard::lines(lang);
                log::info!("arc: voice wizard {wizard} started ({})", lang.code());
                self.wizard = Some(WizardRun {
                    owner: owner.clone(),
                    id: wizard,
                    lang,
                    takes: vec![None; lines.len()],
                    rec: None,
                });
                self.voice_event(
                    &owner,
                    Event::VoiceLines {
                        wizard,
                        lang: lang.code().into(),
                        lines: lines.iter().map(|l| l.to_string()).collect(),
                    },
                );
            }
            Command::VoiceRecStart { wizard, line } => {
                let Some(w) = self.wizard.as_mut().filter(|w| w.owner == owner && w.id == wizard) else {
                    return;
                };
                if line as usize >= w.takes.len() {
                    return;
                }
                match MicIn::new() {
                    Ok(mic) => w.rec = Some((line, mic, Vec::new())),
                    Err(e) => log::warn!("arc: opus decoder: {e}"),
                }
            }
            Command::VoiceRecEnd { wizard, line } => {
                let Some(w) = self.wizard.as_mut().filter(|w| w.owner == owner && w.id == wizard) else {
                    return;
                };
                let Some((l, _, pcm)) = w.rec.take().filter(|(l, _, _)| *l == line) else {
                    return;
                };
                let verdict = arc_voice::wizard::check(&pcm);
                w.takes[l as usize] = verdict.is_ok().then_some(pcm);
                log::debug!("arc: voice wizard {wizard}: line {line}: {verdict:?}");
                self.voice_event(
                    &owner,
                    Event::VoiceTake {
                        wizard,
                        line,
                        ok: verdict.is_ok(),
                        reason: verdict.err().map(|r| r.code().into()),
                    },
                );
            }
            Command::VoiceMake { wizard } => {
                let Some(w) = self.wizard.take_if(|w| w.owner == owner && w.id == wizard) else {
                    return;
                };
                self.voice_event(&owner, Event::VoiceMaking { wizard });
                let lines = arc_voice::wizard::lines(w.lang);
                let Some((clip, text)) = arc_voice::wizard::assemble(lines, &w.takes) else {
                    return self.wizard_failed(&owner, wizard, "takes");
                };
                let Some(setup) = self.voice.as_ref() else {
                    return self.wizard_failed(&owner, wizard, "unavailable");
                };
                let name = setup.store.free_name("My voice");
                match setup.store.add(&name, w.lang, &text, &clip, false, "wizard", now_s) {
                    Ok(v) => {
                        log::info!("arc: voice wizard {wizard}: made voice {}", v.meta.id);
                        self.voice_event(
                            &owner,
                            Event::VoiceDone {
                                wizard,
                                voice: v.meta.id,
                                name: v.meta.name,
                            },
                        );
                        self.voices_changed();
                    }
                    Err(e) => {
                        log::warn!("arc: voice wizard {wizard}: {e}");
                        self.wizard_failed(&owner, wizard, "error");
                    }
                }
            }
            Command::VoiceCancel { wizard } => {
                if self.wizard.take_if(|w| w.owner == owner && w.id == wizard).is_some() {
                    log::info!("arc: voice wizard {wizard} cancelled; its takes are gone");
                }
            }
            _ => {}
        }
    }

    /// `voice.preview` from an ARC: the line on its TTS streams.
    fn on_preview(&mut self, arc: [u8; 32], voice: String) {
        if self.turn.is_some() || self.sample.is_some() || self.listen.is_busy() {
            return;
        }
        self.stop_warming();
        let lang = self.hint(&arc);
        let text = crate::voice_cli::preview_line(lang).to_string();
        self.speech.begin(PREVIEW_TURN, lang);
        let mic = match MicIn::new() {
            Ok(mic) => mic,
            Err(e) => return log::warn!("arc: opus decoder: {e}"),
        };
        self.turn = Some(Turn {
            arc,
            turn: PREVIEW_TURN,
            lang,
            phase: Phase::Thinking,
            mic,
            fed: None,
            heard: vec![],
            open: false,
            listening: false,
            began: Instant::now(),
            late: false,
            failed: false,
            said_after: false,
            flushed: false,
            tts: None,
            speaking_sent: false,
            path: None,
            path_changes: 0,
            spoken: false,
            voiced: None,
            work: None,
            preview: Some((text, Some(voice))),
            left: false,
            unawaited: false,
        });
    }

    fn send_glance(&mut self, arc: [u8; 32], g: &'static str) {
        let items = {
            let m = self.modules.lock().unwrap();
            if g == "tasks" {
                m.tasks_glance()
            } else {
                m.ci_glance()
            }
        };
        self.event(
            arc,
            Event::Glance {
                g: g.to_string(),
                items,
            },
        );
    }

    // ---- a turn ----

    fn on_sealed(&mut self, arc: [u8; 32], msg: Sealed, now: Instant) {
        if matches!(msg, Sealed::Command(Command::TalkStart { .. })) {
            // Parts of a picture not sent yet: the ARC asks again later.
            self.parts.remove(&arc);
        }
        match msg {
            Sealed::Command(Command::Ping) => self.event(arc, Event::Pong),
            Sealed::Command(Command::TalkStart { turn }) if self.app_on.contains(&arc) => {
                // The orange key saves the app's screen; nothing is heard.
                log::debug!("arc: turn {turn}: the orange key on an app");
                match self.display.press_call(&arc, app_host::slot::ACTION) {
                    Some(events) => self.app_pressed(arc, events),
                    None => self.ask_apps(crate::apps::Ask::Key { arc }),
                }
                self.state(arc, State::Idle);
            }
            Sealed::Command(Command::TalkStart { turn }) => {
                if self.turn.is_some() {
                    // Barge-in: the ARC already stopped playing.
                    self.drop_turn(true);
                }
                // The last answer may have ended here and still be on its way.
                self.hush(&arc);
                // This computer's own ARC goes first.
                self.listen_fail("busy");
                self.stop_warming();
                let mut mic = match MicIn::new() {
                    Ok(mic) => mic,
                    Err(e) => return log::warn!("arc: opus decoder: {e}"),
                };
                mic.begin(now);
                log::debug!("arc: turn {turn}: talk started");
                let hint = self.hint(&arc);
                self.speech.begin(turn, hint);
                self.turn = Some(Turn {
                    arc,
                    turn,
                    lang: hint,
                    phase: Phase::Listening,
                    mic,
                    fed: Some(now),
                    heard: vec![],
                    open: false,
                    listening: false,
                    began: now,
                    late: false,
                    failed: false,
                    said_after: false,
                    flushed: false,
                    tts: None,
                    speaking_sent: false,
                    path: None,
                    path_changes: 0,
                    spoken: false,
                    voiced: None,
                    work: None,
                    preview: None,
                    left: false,
                    unawaited: false,
                });
                self.state(arc, State::Listening);
            }
            Sealed::Audio {
                stream: VOICE_STREAM,
                seq,
                opus: frame,
            } => self.wizard_audio(&Asker::Arc(arc), seq, &frame),
            Sealed::Command(Command::VoicePreview { voice }) => self.on_preview(arc, voice),
            Sealed::Command(
                cmd @ (Command::VoiceNew { .. }
                | Command::VoiceRecStart { .. }
                | Command::VoiceRecEnd { .. }
                | Command::VoiceMake { .. }
                | Command::VoiceCancel { .. }),
            ) => self.on_wizard(Asker::Arc(arc), cmd),
            Sealed::Audio {
                stream,
                seq,
                opus: frame,
            } if stream <= arc_proto::sealed::MAX_UPLINK_STREAM => {
                let Some(t) = self.turn.as_mut().filter(|t| t.arc == arc) else {
                    return;
                };
                if !matches!(t.phase, Phase::Listening | Phase::Finishing { .. }) {
                    return;
                }
                t.fed = Some(now);
                let pcm = t.mic.push_at(seq, &frame, now);
                let turn = t.turn;
                if !pcm.is_empty() {
                    self.speech.audio(turn, &pcm);
                }
            }
            Sealed::Command(Command::TalkEnd { turn, frames }) => {
                let loads = !self.cannot_hear() && self.speech.fetched();
                let Some(t) = self.turn.as_mut().filter(|t| t.arc == arc && t.turn == turn) else {
                    return;
                };
                log::debug!("arc: turn {turn}: talk ended ({} piece(s) heard so far)", t.heard.len());
                if t.phase == Phase::Listening {
                    t.mic.over(now);
                    if let Some(frames) = frames {
                        t.mic.count(frames);
                    }
                    let wait = match (t.listening, t.failed) {
                        (true, _) if t.late && t.open => LOAD_HOLD,
                        (true, _) => HEAR_WAIT,
                        (false, false) if loads => LOAD_HOLD,
                        _ => FINAL_WAIT,
                    };
                    log::debug!("arc: turn {turn}: closing in {} ms at most", wait.as_millis());
                    t.phase = Phase::Finishing {
                        ended: now,
                        beat: now,
                        deadline: now + wait,
                    };
                    self.speech.finish(turn);
                }
            }
            Sealed::Command(Command::TalkCancel { turn }) => {
                if self.turn.as_ref().is_some_and(|t| t.arc == arc && t.turn == turn) {
                    self.drop_turn(true);
                    self.state(arc, State::Idle);
                } else if self.idle_waits.is_some_and(|(of, t, _)| (of, t) == (arc, turn)) {
                    self.state(arc, State::Idle);
                }
                // Any other turn is over: an ARC repeats a cancel that may
                // be lost, and an idle now could end its next question.
            }
            Sealed::Command(Command::AskAnswer { ask, option, .. }) => {
                // A tap can cross the word that the question is over.
                if !self.questions.iter().any(|q| q.arc == arc && q.ask == ask) {
                    return log::info!("arc: an answer to a question that isn't open there; ignored");
                }
                self.publish("answer", json!({ "ask": ask, "option": option }));
                self.questions.retain(|q| q.arc != arc || q.ask != ask);
                self.ask_over(&ask, now);
                self.agent.answer(&ask, option);
            }
            Sealed::Command(Command::AppsOpen { id }) => {
                // Not over a question that is being asked.
                if !self.turn.as_ref().is_some_and(|t| t.arc == arc && t.phase == Phase::Listening) {
                    self.ask_apps(crate::apps::Ask::Open { arc, id });
                }
            }
            Sealed::Command(Command::DisplayTap { surface, frame, el, n }) => self.on_tap(arc, surface, frame, el, n),
            Sealed::Command(Command::DisplayClose { surface }) => {
                self.display.close(&arc, surface);
                if self.app_on.contains(&arc) {
                    self.ask_apps(crate::apps::Ask::Back { arc });
                }
            }
            Sealed::Command(Command::PicGet { id, off, n }) => self.on_pic_get(arc, id, off, n, now),
            Sealed::Command(Command::PicBad { id }) => self.on_pic_bad(arc, id),
            // talk.end follows, or came first, and closes the turn.
            Sealed::AudioEnd {
                stream: TALK_STREAM,
                frames,
            } => {
                if let Some(t) = self.turn.as_mut().filter(|t| t.arc == arc) {
                    t.mic.end(frames);
                }
            }
            _ => {}
        }
    }

    /// Speech of `arc` that still waits to be sent isn't wanted any more.
    fn hush(&mut self, arc: &[u8; 32]) {
        if let Some(c) = self.arcs.get(arc) {
            self.quiet.push(c.via.clone());
        }
    }

    /// Ends the current turn; `interrupt` = stop the agent's run too.
    fn drop_turn(&mut self, interrupt: bool) {
        let Some(t) = self.turn.take() else { return };
        if let Some(tts) = t.tts.as_ref().filter(|tts| tts.stats().packets > 0) {
            t.log_spoke(tts, "stopped, had sent");
        }
        self.hush(&t.arc);
        self.speech.end(t.turn);
        self.close_questions(|q| q.arc == t.arc);
        let waited = self.voice_waiting.take().is_some();
        if interrupt && !waited && matches!(t.phase, Phase::Thinking) && t.work.is_some() {
            self.agent.interrupt();
        }
    }

    /// The agent's next job: the spoken turn that waited, else a tap's event
    /// (not while a turn runs).
    fn feed_agent(&mut self, now: Instant) {
        if self.tap_running.is_some() {
            if !self.voice_waiting.as_ref().is_some_and(|(_, _, until)| now >= *until) {
                return;
            }
            log::info!("arc: a spoken turn cut off the agent's work on a tap");
            self.agent.interrupt();
            self.tap_running = None;
        }
        if let Some((turn, text, _)) = self.voice_waiting.take() {
            if let Some(w) = self.turn.as_mut().and_then(|t| t.work.as_mut()) {
                (w.sign, w.seen) = (now, false);
            }
            self.asked = self.turn.as_ref().map(|t| Asked {
                arc: t.arc,
                turn,
                over: false,
            });
            self.agent.prompt(turn, &text);
        } else if self.turn.is_none() {
            if let Some(tap) = self.taps.pop_front() {
                log::debug!("arc: agent told of a tap ({})", preview(&tap.text));
                self.tap_running = Some(tap.arc);
                self.agent.prompt(TAP_TURN, &tap.text);
            }
        }
    }

    /// `display.tap`: the ack first, then what changed on the screen, then
    /// the agent. The ack of a tap without a `frame` names the one it was
    /// checked against.
    ///
    /// Amendments 36: a tap with a number runs once. The ARC sends it again
    /// when the connection dropped before the ack, and gets the same ack.
    fn on_tap(&mut self, arc: [u8; 32], surface: u32, frame: Option<u16>, el: u16, n: Option<u32>) {
        let seen = self.tapped.get(&arc).filter(|(of, _)| *of == surface);
        if let Some(ack) = n.and_then(|n| seen?.1.get(&n)) {
            return self.event(arc, ack.clone());
        }
        let frame = frame.unwrap_or_else(|| self.display.last_frame(&arc));
        // An app's taps don't wait for the agent.
        let fired = if self.taps.len() < MAX_TAPS || self.app_on.contains(&arc) {
            self.display.tap(&arc, surface, frame, el)
        } else {
            log::warn!("arc: {MAX_TAPS} taps wait for the agent, another one refused");
            None
        };
        let ack = Event::DisplayAck { surface, frame, el, ok: fired.is_some(), n };
        // Only of the surface it shows: nobody can fill this with others.
        if let Some(n) = n.filter(|_| self.display.is_current(&arc, surface)) {
            let tapped = self.tapped.entry(arc).or_insert_with(|| (surface, Default::default()));
            if tapped.0 != surface {
                *tapped = (surface, Default::default());
            }
            tapped.1.insert(n, ack.clone());
        }
        self.event(arc, ack);
        let Some(events) = fired else { return };
        let messages = self.display.after_tap(&arc);
        self.send_display(arc, messages);
        if self.app_on.contains(&arc) {
            return self.app_pressed(arc, events);
        }
        for e in events {
            match e {
                OutEvent::Action {
                    name,
                    component_id,
                    context,
                    user_message,
                    ..
                } => self.taps.push_back(TapEvent {
                    arc,
                    text: tap_text(&component_id, &name, &context, user_message.as_deref()),
                }),
                // These need permissions an agent's surface does not have.
                OutEvent::FunctionCall { name, .. } => log::info!("arc: a tap asked for {name}, not run"),
                OutEvent::OpenUrl { .. } => log::info!("arc: a tap asked to open a link, not done"),
                _ => {}
            }
        }
    }

    /// A press on an app's screen goes to the apps thread.
    fn app_pressed(&self, arc: [u8; 32], events: Vec<OutEvent>) {
        use app_host::Press;
        for e in events {
            let press = match e {
                OutEvent::Action { name, .. } => Press::Event(name),
                OutEvent::DataChanged { path, value } => Press::Set { path, value },
                OutEvent::FunctionCall { name, args, .. } => Press::Call { name, args },
                _ => continue,
            };
            self.ask_apps(crate::apps::Ask::Press { arc, press, at: Instant::now() });
        }
    }

    /// What the agent made of a tap's event: text (a new screen is a `show`).
    fn on_tap_answer(&mut self, text: &str, now: Instant) {
        let Some(arc) = self.tap_running.take() else { return };
        self.close_questions(|q| q.arc == arc);
        let text = clip(text.trim(), MAX_TEXT);
        if text.is_empty() {
            return;
        }
        self.publish("reply", json!({ "turn": TAP_TURN, "text": text }));
        self.answer(arc, TAP_TURN, text, None, now);
    }

    fn finalize(&mut self, now: Instant) {
        let Some(t) = self.turn.as_mut() else { return };
        let text = t.heard.join(" ").trim().to_string();
        let (arc, turn) = (t.arc, t.turn);
        if t.mic.is_torn() && (t.listening || !text.is_empty()) {
            log::warn!("arc: turn {turn}: too much of it is missing; nothing was asked");
            self.drop_turn(false);
            // What was heard so far goes off the ARC's screen.
            self.event(
                arc,
                Event::Transcript {
                    turn,
                    text: String::new(),
                    is_final: true,
                },
            );
            self.publish("transcript", json!({ "turn": turn, "text": "", "final": true }));
            let say = not_heard(self.hint(&arc)).to_string();
            self.publish("reply", json!({ "turn": turn, "text": say }));
            self.answer(arc, turn, say, None, now);
            self.state(arc, State::Idle);
            return;
        }
        if text.is_empty() {
            let (listening, left, flushed) = (t.listening, t.left, t.flushed);
            self.drop_turn(false);
            if self.cannot_hear() {
                log::warn!("arc: turn {turn}: this computer can't hear; the ARC says so");
                let say = cannot_hear(self.hint(&arc)).to_string();
                self.publish("reply", json!({ "turn": turn, "text": say }));
                self.answer(arc, turn, say, None, now);
            } else if listening && !flushed {
                log::warn!("arc: turn {turn}: speech did not get through it in time; nothing was asked");
                let say = not_heard(self.hint(&arc)).to_string();
                self.publish("reply", json!({ "turn": turn, "text": say }));
                self.answer(arc, turn, say, None, now);
            } else if listening {
                log::info!("arc: turn {turn}: nothing heard, back to idle");
            } else {
                log::warn!("arc: turn {turn}: speech is not listening yet (its models are still downloading or loading); the ARC was told to try again");
                // As the phone's "No agent yet": notify, then idle, which
                // the ARC shows as a toast after its talk screen.
                if left {
                    // Its phone is away: said once it is back, not lost.
                    self.answer(arc, turn, NOT_READY.into(), None, now);
                } else {
                    self.event(
                        arc,
                        Event::Notify {
                            title: None,
                            text: NOT_READY.into(),
                            priority: Priority::Normal,
                        },
                    );
                }
            }
            self.state(arc, State::Idle);
            return;
        }
        t.phase = Phase::Thinking;
        let text = clip(&text, MAX_TEXT);
        let lang = self.reply_lang(arc, &text);
        if let Some(t) = self.turn.as_mut() {
            t.lang = lang;
            t.work = Some(Work {
                beat: now,
                sign: now,
                seen: false,
                ask: None,
            });
        }
        self.event(
            arc,
            Event::Transcript {
                turn,
                text: text.clone(),
                is_final: true,
            },
        );
        self.publish("transcript", json!({ "turn": turn, "text": text, "final": true }));
        self.state(arc, State::Thinking);
        log::debug!("arc: turn {turn}: agent prompted ({})", preview(&text));
        // The agent gets it now, or once it is done with a tap's event.
        self.voice_waiting = Some((turn, text, now + TAP_WAIT));
        self.feed_agent(now);
    }

    fn on_speech(&mut self, e: SpeechEvent, now: Instant) {
        if self.on_sample_speech(&e) || self.on_listen_speech(&e, now) {
            return;
        }
        match e {
            SpeechEvent::Heard { turn, text } => {
                let Some(t) = self.turn.as_mut().filter(|t| t.hears(turn)) else {
                    return;
                };
                log::debug!("arc: turn {turn}: heard ({}) in {:?}", preview(&text), t.phase);
                if text.trim().is_empty() {
                    return;
                }
                t.heard.push(text.trim().to_string());
                t.open = false;
                match t.phase {
                    Phase::Listening => {
                        let (arc, so_far) = (t.arc, clip(&t.heard.join(" "), MAX_TEXT));
                        self.event(
                            arc,
                            Event::Transcript {
                                turn,
                                text: so_far.clone(),
                                is_final: false,
                            },
                        );
                        self.publish("transcript", json!({ "turn": turn, "text": so_far, "final": false }));
                    }
                    // More may follow: [`SpeechEvent::Flushed`] closes it.
                    Phase::Finishing { .. } => t.said_after = true,
                    _ => {}
                }
            }
            SpeechEvent::Audio { turn, pcm, rate } => {
                let Some(t) = self
                    .turn
                    .as_mut()
                    .filter(|t| t.turn == turn && t.phase == Phase::Speaking)
                else {
                    return;
                };
                if t.tts.is_none() {
                    match TtsOut::new(TTS_STREAM_BASE | (turn % 0x80) as u8) {
                        Ok(tts) => t.tts = Some(tts.with_head(self.head)),
                        Err(e) => return log::warn!("arc: opus encoder: {e}"),
                    }
                    log::info!("arc: turn {turn}: the voice starts");
                }
                t.tts.as_mut().expect("set").push(&pcm, rate);
                t.voiced = Some(now);
                self.pump_tts(now);
            }
            SpeechEvent::Spoken { turn } => {
                let Some(t) = self
                    .turn
                    .as_mut()
                    .filter(|t| t.turn == turn && t.phase == Phase::Speaking)
                else {
                    return;
                };
                log::debug!("arc: turn {turn}: speech synthesis done");
                t.spoken = true;
                if let Some(tts) = t.tts.as_mut() {
                    tts.end();
                    self.speech.told(None);
                }
                self.pump_tts(now);
            }
            SpeechEvent::Unspoken { turn, why } => {
                let Some(t) = self
                    .turn
                    .as_mut()
                    .filter(|t| t.turn == turn && t.phase == Phase::Speaking)
                else {
                    return;
                };
                // The ARC got the whole answer as text before the first sound.
                log::warn!("arc: turn {turn}: the answer {}: {why}", if t.tts.is_some() { "broke off" } else { "is only text" });
                self.speech.told(Some(&why));
                t.spoken = true;
                if let Some(tts) = t.tts.as_mut() {
                    tts.cut();
                }
                self.pump_tts(now);
            }
            SpeechEvent::Open { turn } => {
                let Some(t) = self.turn.as_mut().filter(|t| t.hears(turn)) else {
                    return;
                };
                t.open = true;
                // A late one's (its memory is still coming back) may take longer.
                if let Phase::Finishing { ended, deadline, .. } = &mut t.phase {
                    if t.late {
                        *deadline = (*deadline).max(*ended + LOAD_HOLD).max(now + FINAL_WAIT);
                    }
                }
            }
            SpeechEvent::Flushed { turn } => {
                let Some(t) = self.turn.as_mut().filter(|t| t.hears(turn)) else {
                    return;
                };
                if let Phase::Finishing { ended, deadline, .. } = &mut t.phase {
                    t.flushed = true;
                    *deadline = if t.heard.is_empty() {
                        now.max(*ended + FINAL_WAIT)
                    } else if t.said_after {
                        now
                    } else {
                        now.max(*ended + SETTLE)
                    };
                    if *deadline == now {
                        self.finalize(now);
                    }
                }
            }
            SpeechEvent::Listening { turn } => {
                let Some(t) = self.turn.as_mut().filter(|t| t.turn == turn) else {
                    return;
                };
                t.listening = true;
                t.late = now.saturating_duration_since(t.began) >= LATE;
                self.speech.listening(turn);
                if let Some((text, voice)) = t.preview.take() {
                    t.phase = Phase::Speaking;
                    let (arc, lang) = (t.arc, t.lang);
                    let how = match voice {
                        Some(voice) => self.speak_in(Some(&voice), lang),
                        None => self.speak_as(&arc, lang),
                    };
                    self.speech.speak(turn, &text, &how);
                    return;
                }
                // It listens only now (a cold recognizer): the turn's audio is
                // still ahead of it, so the wait starts over from here.
                if let Phase::Finishing { ended, beat, .. } = t.phase {
                    let after = now.saturating_duration_since(ended).as_millis();
                    log::info!("arc: turn {turn}: speech listens {after} ms after the question's end; it was held until now");
                    t.late = true;
                    t.phase = Phase::Finishing {
                        ended,
                        beat,
                        deadline: now + HEAR_WAIT,
                    };
                }
            }
            // [`Self::on_listen_speech`]'s.
            SpeechEvent::Coming => {}
            SpeechEvent::Unavailable { reason, deaf } => {
                log::warn!("arc: speech unavailable: {reason}");
                self.publish("speech", json!({ "unavailable": reason }));
                // Without its voice (a download that failed) it still hears
                // the question.
                let asks = self.turn.as_ref().is_some_and(|t| matches!(t.phase, Phase::Listening | Phase::Finishing { .. }));
                if deaf || !asks {
                    self.speech_gone(now);
                }
            }
        }
    }

    /// Speech can't go on with the turn (its worker crashed, or went quiet):
    /// the turn ends, it never waits for sound that won't come.
    fn speech_gone(&mut self, now: Instant) {
        let Some(t) = self.turn.as_mut() else { return };
        match t.phase {
            Phase::Speaking => {
                t.spoken = true;
                if let Some(tts) = t.tts.as_mut() {
                    tts.cut();
                }
                self.pump_tts(now);
            }
            Phase::Thinking if t.preview.is_some() => {
                let arc = t.arc;
                self.drop_turn(false);
                self.state(arc, State::Idle);
            }
            // The words so far count; without any, the ARC is told to try again.
            Phase::Listening | Phase::Finishing { .. } => {
                (t.listening, t.open, t.failed) = (false, false, true);
                if let Phase::Finishing { ended, deadline, .. } = &mut t.phase {
                    *deadline = (*deadline).min(*ended + FINAL_WAIT);
                }
            }
            Phase::Thinking => {}
        }
    }

    /// Sends the TTS that is due; ends the turn once it all went out.
    fn pump_tts(&mut self, now: Instant) {
        let Some(t) = self.turn.as_mut() else { return };
        let (arc, turn) = (t.arc, t.turn);
        let due = t.tts.as_mut().map(|tts| tts.due(now)).unwrap_or_default();
        let first = !due.is_empty() && !t.speaking_sent;
        if first {
            t.speaking_sent = true;
        }
        if t.tts.is_some() {
            let path = self.arcs.get(&arc).and_then(|c| self.trust.path(&c.via));
            if path.is_some() && path != t.path {
                t.path_changes += u32::from(t.path.is_some());
                t.path = path;
            }
        }
        let finished = t.spoken && t.tts.as_ref().is_none_or(TtsOut::done);
        let burst = t.tts.as_ref().is_some_and(|tts| tts.stats().packets >= BURST);
        if first {
            log::debug!("arc: turn {turn}: first speech audio out");
            self.state(arc, State::Speaking);
        }
        for msg in due {
            self.seal_to(arc, msg);
        }
        if finished {
            if let Some((t, tts)) = self.turn.as_ref().and_then(|t| Some((t, t.tts.as_ref()?))) {
                self.head = tts.next_head();
                t.log_spoke(tts, "spoke");
            }
            self.speech.end(turn);
            self.turn = None;
            if burst {
                self.idle_waits = Some((arc, turn, now + IDLE_WAIT));
            } else {
                self.state(arc, State::Idle);
            }
        }
    }

    fn on_agent(&mut self, e: AgentEvent, now: Instant) {
        match e {
            AgentEvent::Activity(a) => {
                if self.voice_waiting.is_none() && is_work(&a) {
                    if let Some(w) = self.turn.as_mut().and_then(|t| t.work.as_mut()) {
                        (w.sign, w.seen) = (now, true);
                    }
                }
                if let Ok(v) = serde_json::to_value(&a) {
                    self.publish("activity", json!({ "event": v }));
                }
            }
            AgentEvent::Working => {
                if let Some(w) = self.turn.as_mut().and_then(|t| t.work.as_mut()) {
                    (w.sign, w.seen) = (now, true);
                }
            }
            AgentEvent::Moved(moved) => {
                self.publish("note", json!({ "text": moved.say(arc_voice::lang::FALLBACK) }));
                self.moved = Some(moved);
            }
            AgentEvent::Ask {
                ask,
                text,
                options,
                about,
                partial,
            } => {
                // Whoever asks, nobody should agree to words they didn't see
                // (#ARC-135): no other way leads to [`Self::ask`].
                let text = arc_core::whole::plain_spaces(&text);
                // The answer names the option by its place, so the agent gets
                // its own key back.
                let described = about.iter().any(|a| !a.trim().is_empty());
                let options: Vec<String> = options
                    .iter()
                    .enumerate()
                    .map(|(i, label)| crate::agent::option_row(label, about.get(i).map_or("", String::as_str)))
                    .collect();
                let mut target = self
                    .turn
                    .as_ref()
                    .map(|t| t.arc)
                    .or(self.tap_running)
                    .map(|arc| vec![arc])
                    .unwrap_or_else(|| self.sealed_arcs());
                let anyone = !target.is_empty();
                target.retain(|arc| self.shows_whole(arc, &text, &options, described));
                let shown = !target.is_empty() || !anyone && !described && arc_core::whole::whole(&text, &options);
                if partial || !shown {
                    return self.refuse(&ask, now);
                }
                self.publish("ask", json!({ "ask": ask, "text": text, "options": options }));
                if let Some(w) = self.turn.as_mut().and_then(|t| t.work.as_mut()) {
                    (w.sign, w.seen, w.ask) = (now, true, Some(ask.clone()));
                }
                for arc in target {
                    self.ask(Question {
                        arc,
                        ask: ask.clone(),
                        text: text.clone(),
                        options: options.clone(),
                        described,
                        sent: None,
                    });
                }
            }
            AgentEvent::AskDone { ask } => self.ask_over(&ask, now),
            AgentEvent::Show(surface) => {
                // Perhaps an agent on another computer.
                if let Err(e) = self.on_show(Some(surface), Origin::Elsewhere) {
                    log::warn!("arc: the answer's screen was not shown: {e}");
                }
            }
            AgentEvent::Reply { turn: TAP_TURN, text } => self.on_tap_answer(&text, now),
            AgentEvent::Failed {
                turn: TAP_TURN,
                trouble,
                error,
            } => {
                log::warn!("arc: the agent failed on a tap: {error}");
                if let Some(arc) = self.tap_running {
                    self.agent.reset();
                    let lang = self.hint(&arc);
                    self.on_tap_answer(&trouble.say(lang), now);
                }
            }
            AgentEvent::Reply { turn, text } => {
                self.answered = Some(crate::here::unix_now());
                log::debug!(
                    "arc: turn {turn}: agent replied ({}); current turn {:?}",
                    preview(&text),
                    self.turn.as_ref().map(|t| (t.turn, t.phase))
                );
                let lang = self
                    .turn
                    .as_ref()
                    .filter(|t| t.turn == turn && t.phase == Phase::Thinking)
                    .map(|t| t.lang);
                let text = match lang.and_then(|lang| Some(self.moved.take()?.say(lang))) {
                    Some(note) => format!("{note} {}", text.trim()),
                    None => text,
                };
                self.on_reply(turn, text, now)
            }
            AgentEvent::Failed { turn, trouble, error } => {
                log::debug!(
                    "arc: turn {turn}: agent failed ({error}); current turn {:?}",
                    self.turn.as_ref().map(|t| (t.turn, t.phase))
                );
                if self
                    .turn
                    .as_ref()
                    .is_some_and(|t| t.turn == turn && t.phase == Phase::Thinking)
                {
                    log::warn!("arc: the agent failed turn {turn}: {error}");
                    self.give_up(trouble, now);
                }
            }
        }
    }

    /// The agent can't answer the turn: the ARC says why, then idles.
    fn give_up(&mut self, trouble: Trouble, now: Instant) {
        let Some((turn, lang)) = self.turn.as_ref().map(|t| (t.turn, t.lang)) else {
            return;
        };
        self.agent.reset();
        self.tap_running = None;
        self.on_reply(turn, trouble.say(lang), now);
    }

    /// `state thinking` while the agent works; gives up on one that went quiet.
    fn watch_agent(&mut self, now: Instant) {
        let waiting = self.voice_waiting.is_some();
        let Some(t) = self.turn.as_mut().filter(|t| t.phase == Phase::Thinking) else {
            return;
        };
        let (arc, turn) = (t.arc, t.turn);
        let Some(w) = t.work.as_mut() else { return };
        let quiet = now.saturating_duration_since(w.sign);
        if !waiting && w.ask.is_none() && quiet >= if w.seen { SILENCE } else { FIRST_SIGN } {
            log::warn!(
                "arc: turn {turn}: the agent was quiet for {} s; given up",
                quiet.as_secs()
            );
            self.give_up(Trouble::Unreachable, now);
        } else if now.saturating_duration_since(w.beat) >= THINKING_BEAT {
            w.beat = now;
            self.state(arc, State::Thinking);
        }
    }

    fn on_reply(&mut self, turn: u32, text: String, now: Instant) {
        let Some(t) = self
            .turn
            .as_mut()
            .filter(|t| t.turn == turn && t.phase == Phase::Thinking)
        else {
            let asker = self.asked.filter(|a| a.turn == turn);
            let asking = |t: &Turn| t.turn == turn && matches!(t.phase, Phase::Listening | Phase::Finishing { .. });
            if self.turn.as_ref().is_some_and(asking) {
                // A restarted ARC counts from the start: the rest of the turn
                // this one cut off, not its answer.
                log::debug!("arc: turn {turn}: words of an older turn with its number, not shown");
                return;
            }
            // Outside a voice turn: an answered ask, or work that went on
            // after the answer. Kept for its ARC while that is away, also
            // without a session.
            let text = clip(text.trim(), MAX_TEXT);
            if !text.is_empty() {
                self.publish("reply", json!({ "turn": turn, "text": text }));
                let to: Vec<[u8; 32]> = match asker {
                    Some(a) => Some(a.arc).filter(|_| !a.over).into_iter().collect(),
                    None => self.arcs.keys().copied().collect(),
                };
                for arc in to {
                    self.answer(arc, turn, text.clone(), None, now);
                }
            }
            return;
        };
        let text = clip(text.trim(), MAX_TEXT);
        let text = if text.is_empty() { "Done.".to_string() } else { text };
        t.phase = Phase::Speaking;
        let (arc, lang, unawaited) = (t.arc, t.lang, t.unawaited);
        self.close_questions(|q| q.arc == arc);
        // Always the text: an ARC with its sound off shows only this.
        self.answer(arc, turn, text.clone(), Some(lang).filter(|_| !unawaited), now);
        self.publish("reply", json!({ "turn": turn, "text": text }));
        if !self.is_here(&arc) {
            log::info!("arc: turn {turn}: the answer waits for the phone");
            self.speech.end(turn);
            self.turn = None;
            return;
        }
        if unawaited {
            self.speech.end(turn);
            self.turn = None;
            self.state(arc, State::Idle);
            return;
        }
        log::debug!("arc: turn {turn}: speaking the reply ({})", lang.code());
        let how = self.speak_as(&arc, lang);
        self.speech.speak(turn, &text, &how);
    }

    fn on_show(&mut self, surface: Option<Surface>, origin: Origin) -> Result<String, String> {
        if !self.app_on.is_empty() {
            // The agent's screen replaces the app's.
            self.app_on.clear();
            self.ask_apps(crate::apps::Ask::Displaced);
        }
        match surface {
            Some(surface) => {
                let arcs = self.sealed_arcs();
                let frames = self.display.show_from(surface, origin, &arcs).inspect_err(|_| self.end_private())?;
                let shown = frames.len();
                log::debug!("arc: show: {shown} ARC(s) get a surface");
                for (arc, messages) in frames {
                    self.send_display(arc, messages);
                }
                self.publish("surface", json!({ "shown": shown }));
                Ok(if shown > 0 {
                    "Shown on the ARC (it stays until the next show).".into()
                } else {
                    "Kept for the ARC: it shows when the ARC connects.".into()
                })
            }
            None => {
                self.clear_screens();
                self.publish("surface", json!({ "cleared": true }));
                Ok("Cleared the ARC's screen.".into())
            }
        }
    }

    /// A private screen that nothing took the place of: its app let go of it.
    fn end_private(&mut self) {
        if self.display.only().is_some() {
            self.clear_screens();
        }
    }

    fn clear_screens(&mut self) {
        self.display.clear();
        for arc in self.sealed_arcs() {
            self.send_clear(arc);
        }
    }

    /// What the apps thread says (#ARC-67).
    fn on_apps(&mut self, told: crate::apps::Told, now: Instant) {
        use crate::apps::Told;
        match told {
            Told::Info { to, event } => {
                for phone in to {
                    self.voice_event(&Asker::Phone(phone), event.clone());
                }
            }
            Told::Names { arc, apps } => {
                if self.is_here(&arc) {
                    self.event(arc, Event::AppsOn { apps });
                } else {
                    self.names_to_kept(arc, apps, now);
                }
            }
            Told::Screen { arc, private: true, .. } if !self.arcs.get(&arc).is_some_and(|c| c.session.seals_screens()) => {
                log::warn!("arc: an app's private screen isn't for the ARC {}: it takes none sealed", &crate::session::hex(&arc)[..8]);
                self.app_on.remove(&arc);
                self.ask_apps(crate::apps::Ask::Displaced);
                self.display.clear();
                self.send_clear(arc);
            }
            Told::Screen { arc, messages, fresh, repeat, private } => {
                let surface = match arc_core::a2ui::surface_from_messages(&messages) {
                    Ok(Some(surface)) => surface,
                    Ok(None) => return self.end_private(),
                    Err(e) => {
                        // What is wrong may quote a private one.
                        let e = if private { "a private one" } else { e.as_str() };
                        log::warn!("arc: an app's screen can't be read: {e}");
                        return self.end_private();
                    }
                };
                let shown = self.app_on.contains(&arc);
                self.app_on.insert(arc);
                if shown && !fresh && self.display.only() == private.then_some(arc) {
                    match self.display.update(&surface) {
                        Ok(Some(diffs)) => {
                            for (to, messages) in diffs {
                                self.send_display(to, messages);
                            }
                            return;
                        }
                        Ok(None) => {}
                        Err(_) if private => log::warn!("arc: an app's private screen doesn't update"),
                        Err(e) => log::warn!("arc: an app's screen: {e}"),
                    }
                }
                if private {
                    match self.display.show_private(surface, arc) {
                        Ok(frames) => self.send_display(arc, frames),
                        Err(_) => {
                            log::warn!("arc: an app's private screen doesn't draw");
                            return self.end_private();
                        }
                    }
                    // What they showed before is over.
                    for other in self.sealed_arcs().into_iter().filter(|a| *a != arc) {
                        self.send_clear(other);
                    }
                    return;
                }
                match self.display.show_app(surface, repeat, &self.sealed_arcs()) {
                    Ok(frames) => {
                        for (to, messages) in frames {
                            self.send_display(to, messages);
                        }
                    }
                    Err(e) => {
                        log::warn!("arc: an app's screen doesn't draw: {e}");
                        self.end_private();
                    }
                }
            }
            Told::Off { arc } => {
                // A private screen ends also when the hub holds no app on.
                if self.app_on.remove(&arc) | (self.display.only() == Some(arc)) {
                    self.clear_screens();
                }
            }
        }
    }

    fn on_tick(&mut self, now: Instant) {
        self.forget_old(now);
        if let Some((arc, ..)) = self.idle_waits.take_if(|(.., at)| now >= *at) {
            self.state(arc, State::Idle);
        }
        if self
            .sample
            .as_ref()
            .is_some_and(|s| now.saturating_duration_since(s.started) > SAMPLE_WAIT)
        {
            let s = self.sample.take().expect("sample");
            self.speech.end(SAMPLE_TURN);
            log::warn!("arc: the voice sample for the app never finished; given up");
            self.voice_error(&Asker::Phone(s.phone), "preview", &s.voice, "unavailable");
        }
        self.listen_tick(now);
        if let Some(t) = self.turn.as_ref().filter(|t| t.phase == Phase::Listening) {
            if t.fed.is_some_and(|fed| now.saturating_duration_since(fed) >= TALK_STALL) {
                log::warn!("arc: turn {}: its end never came; nothing was asked", t.turn);
                let arc = t.arc;
                self.drop_turn(false);
                self.state(arc, State::Idle);
            }
        }
        let mut waits = None;
        if let Some(t) = self.turn.as_mut() {
            if let Phase::Finishing { ended, deadline, beat } = &mut t.phase {
                if now >= *deadline || now.saturating_duration_since(*ended) >= HOLD_MAX {
                    self.finalize(now);
                } else if now.saturating_duration_since(*beat) >= THINKING_BEAT {
                    *beat = now;
                    waits = Some(t.arc);
                }
            }
        }
        if let Some(arc) = waits {
            // The ARC gives a turn up that it hears nothing of.
            self.state(arc, State::Thinking);
        }
        self.watch_agent(now);
        if let Some(t) = self.turn.as_mut() {
            if !t.spoken && (t.phase == Phase::Speaking || t.preview.is_some()) {
                let quiet = now.saturating_duration_since(*t.voiced.get_or_insert(now));
                if quiet >= SPEECH_STALL {
                    log::warn!(
                        "arc: turn {}: speech gave no sound for {} s; given up",
                        t.turn,
                        quiet.as_secs()
                    );
                    self.speech_gone(now);
                }
            }
        }
        if self.turn.as_ref().is_some_and(|t| t.phase == Phase::Speaking) {
            self.pump_tts(now);
        }
        self.send_held_parts(now);
        for (arc, messages) in self.display.tick() {
            self.send_display(arc, messages);
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A log-safe glimpse of spoken text: its length and first few words.
fn preview(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let head = words.iter().take(5).copied().collect::<Vec<_>>().join(" ");
    let more = if words.len() > 5 { " …" } else { "" };
    format!("{} chars: \"{head}{more}\"", text.len())
}
