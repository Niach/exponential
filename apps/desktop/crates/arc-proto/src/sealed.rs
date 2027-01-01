//! What a transport message carries: `type u8 | body`.
//!
//! - `0x01` AUDIO `stream u8 | seq u16 LE | Opus frame` (16 kHz mono, 20 ms;
//!   ARC → endpoint streams 0x00-0x7F, endpoint → ARC 0x80-0xFF)
//! - `0x02` AUDIO_END `stream u8 | frames u16 LE`
//! - `0x10` COMMAND (ARC → endpoint), CBOR map, [`Command`]
//! - `0x11` EVENT (endpoint → ARC), CBOR map, [`Event`]
//! - `0x12` PAIR (phone → ARC, amendments 11): `proof[32]`
//!   ([`crate::pairing::proof`]), the first transport message of a session
//!   started from a scanned QR
//! - `0x13` SCREEN (endpoint → ARC, amendments 31): one DISPLAY message, only
//!   to an ARC that said so
//!   ([`crate::noise::HandshakePayload::sealed_screens`])
//!
//! Unknown types and unknown `"t"` values decode to `Unknown` and are
//! ignored, not errors. AUDIO and AUDIO_END travel in SEALED_AUDIO link
//! frames ([`Sealed::link_kind`]).

use ciborium::Value;

use crate::cbor::{self, entry, text, uint};
use crate::frame::Kind;
use crate::{Error, Result};

pub const TYPE_AUDIO: u8 = 0x01;
pub const TYPE_AUDIO_END: u8 = 0x02;
pub const TYPE_COMMAND: u8 = 0x10;
pub const TYPE_EVENT: u8 = 0x11;
pub const TYPE_PAIR: u8 = 0x12;
pub const TYPE_SCREEN: u8 = 0x13;
/// The longest DISPLAY message that still fits a link message once sealed.
pub const MAX_SCREEN: usize = crate::frame::MAX_MESSAGE - crate::transport::OVERHEAD - 1;
/// The last ARC → endpoint (mic) stream id; higher ids are endpoint → ARC (TTS).
pub const MAX_UPLINK_STREAM: u8 = 0x7f;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sealed {
    Audio {
        stream: u8,
        seq: u16,
        opus: Vec<u8>,
    },
    AudioEnd {
        stream: u8,
        frames: u16,
    },
    Command(Command),
    Event(Event),
    /// Scan to connect: the proof that this phone saw the ARC's QR.
    Pair {
        proof: [u8; crate::pairing::PROOF_LEN],
    },
    /// Part of a screen: a DISPLAY message, at most [`MAX_SCREEN`] bytes.
    Screen(Vec<u8>),
    /// A type this version doesn't know: ignore it.
    Unknown(u8),
}

impl Sealed {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut v = Vec::new();
        match self {
            Sealed::Audio { stream, seq, opus } => {
                v.extend_from_slice(&[TYPE_AUDIO, *stream]);
                v.extend_from_slice(&seq.to_le_bytes());
                v.extend_from_slice(opus);
            }
            Sealed::AudioEnd { stream, frames } => {
                v.extend_from_slice(&[TYPE_AUDIO_END, *stream]);
                v.extend_from_slice(&frames.to_le_bytes());
            }
            Sealed::Command(c) => {
                v.push(TYPE_COMMAND);
                v.extend_from_slice(&cbor::to_bytes(&c.to_value()?));
            }
            Sealed::Event(e) => {
                v.push(TYPE_EVENT);
                v.extend_from_slice(&cbor::to_bytes(&e.to_value()?));
            }
            Sealed::Pair { proof } => {
                v.push(TYPE_PAIR);
                v.extend_from_slice(proof);
            }
            Sealed::Screen(message) => {
                if message.len() > MAX_SCREEN {
                    return Err(Error::TooLarge(message.len()));
                }
                v.push(TYPE_SCREEN);
                v.extend_from_slice(message);
            }
            Sealed::Unknown(_) => return Err(Error::Malformed("unknown type")),
        }
        Ok(v)
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let (&ty, body) = b.split_first().ok_or(Error::Malformed("sealed plaintext"))?;
        Ok(match ty {
            TYPE_AUDIO => {
                if body.len() < 3 {
                    return Err(Error::Malformed("audio"));
                }
                Sealed::Audio {
                    stream: body[0],
                    seq: u16::from_le_bytes([body[1], body[2]]),
                    opus: body[3..].to_vec(),
                }
            }
            TYPE_AUDIO_END => {
                if body.len() < 3 {
                    return Err(Error::Malformed("audio end"));
                }
                Sealed::AudioEnd {
                    stream: body[0],
                    frames: u16::from_le_bytes([body[1], body[2]]),
                }
            }
            TYPE_COMMAND => Sealed::Command(Command::from_value(&cbor::from_bytes(body, "command")?)?),
            TYPE_EVENT => Sealed::Event(Event::from_value(&cbor::from_bytes(body, "event")?)?),
            TYPE_PAIR => Sealed::Pair {
                proof: body.try_into().map_err(|_| Error::Malformed("pair"))?,
            },
            TYPE_SCREEN => Sealed::Screen(body.to_vec()),
            t => Sealed::Unknown(t),
        })
    }

    /// The link frame kind that carries this plaintext: SEALED_AUDIO for
    /// AUDIO/AUDIO_END (eNet `call`), SEALED otherwise (eNet `chat`).
    pub fn link_kind(&self) -> Kind {
        match self {
            Sealed::Audio { .. } | Sealed::AudioEnd { .. } => Kind::SealedAudio,
            _ => Kind::Sealed,
        }
    }
}

/// ARC → endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `talk.start {turn}`: push-to-talk pressed; mic audio follows.
    TalkStart { turn: u32 },
    /// `talk.end {turn}`: released; the turn's audio is complete.
    /// `frames` (amendments 28) = how many mic packets it has.
    TalkEnd { turn: u32, frames: Option<u16> },
    /// `talk.cancel {turn}`.
    TalkCancel { turn: u32 },
    /// `ask.answer {ask, option, turn?}`: `option` indexes the ask's `options`.
    AskAnswer {
        ask: String,
        option: u32,
        turn: Option<u32>,
    },
    /// `ping`.
    Ping,
    /// #ARC-20 `voice.new {wizard, lang}`: start the voice wizard (`wizard`
    /// allocated by the ARC, `lang` = `de` | `en`).
    VoiceNew { wizard: u32, lang: String },
    /// `voice.rec.start {wizard, line}`: line `line` (0-based) is being read;
    /// mic AUDIO on [`VOICE_STREAM`] follows (seq from 0). Again for the
    /// same line = a re-take that replaces it.
    VoiceRecStart { wizard: u32, line: u32 },
    /// `voice.rec.end {wizard, line}`: the take is complete.
    VoiceRecEnd { wizard: u32, line: u32 },
    /// `voice.make {wizard}`: every line is read; make the voice.
    VoiceMake { wizard: u32 },
    /// `voice.cancel {wizard}`: drop it; the endpoint deletes every take.
    VoiceCancel { wizard: u32 },
    /// `voice.preview {voice}`: say a short line in that voice (TTS
    /// streams as a reply's, no `reply` EVENT).
    VoicePreview { voice: String },
    /// Amendments 14, phone → endpoint only ([`crate::voice_wire`]):
    /// `voices.get {}`, answered with `voices`.
    VoicesGet,
    /// `voice.rename {voice, name}` (`name` ≤ [`MAX_VOICE_NAME`] B).
    VoiceRename { voice: String, name: String },
    /// `voice.delete {voice}`: here and on the user's other computers.
    VoiceDelete { voice: String },
    /// Amendments 18 (#ARC-61), phone → endpoint only: a computer that only
    /// listens. `listen.check {}`, answered with `listen.info`.
    ListenCheck,
    /// `listen.start {listen, lang}`: hear one turn (`listen` picked by the
    /// phone, `lang` = the ARC's setting, `auto` | `de` | `en`). Answered
    /// with `listen.ready`, then the sound comes as `listen.audio`.
    ListenStart { listen: u32, lang: String },
    /// `listen.audio {listen, seq, opus: [bytes]}`: the next mic packets
    /// (Opus as the ARC's, 16 kHz / 20 ms), `seq` = the first one's number
    /// (from 0, wraps). At most [`MAX_LISTEN_PACKETS`].
    ListenAudio { listen: u32, seq: u16, opus: Vec<Vec<u8>> },
    /// `listen.end {listen}`: the audio is complete; the final text is due.
    ListenEnd { listen: u32 },
    /// `listen.cancel {listen}`: drop it; nothing more comes for it.
    ListenCancel { listen: u32 },
    /// Amendments 21 (#ARC-63), phone → endpoint only: who answers on this
    /// computer. `agent.get {}`, answered with `agent.info`.
    AgentGet,
    /// `agent.use {who, account?, model?}`: `exponential` | `claude` | `codex`
    /// answers from now on, also while its sign-in is missing. Answered with
    /// `agent.info`. Amendments 24 (#ARC-44), only with `claude` or `codex`:
    /// `account` = the login's id in the computer's account store, `model` =
    /// one of that CLI's models; left out = as picked before.
    AgentUse {
        who: String,
        account: Option<String>,
        model: Option<String>,
    },
    /// Amendments 26 (#ARC-44), phone → endpoint only: sign this computer in
    /// to Exponential. `agent.link {}`, answered with `agent.link.info`.
    AgentLink,
    /// `agent.link.cancel {}`: the phone that asked no longer wants it.
    AgentLinkCancel,
    /// Amendments 23 (#ARC-67), phone → endpoint only: the user's apps on
    /// this computer. `apps.get {}`, answered with `apps.info`.
    AppsGet,
    /// `apps.show {id, arc}`: the computer shows app `id` on the ARC with
    /// ed25519 key `arc`. Answered with `apps.info`.
    AppsShow { id: String, arc: [u8; 32] },
    /// `apps.hide {id, arc}`: it stops. Answered with `apps.info`.
    AppsHide { id: String, arc: [u8; 32] },
    /// Amendments 35 (#ARC-67), phone → endpoint only: `apps.choose {arc,
    /// ids}`: the apps in that ARC's own list, in this order; none = an empty
    /// list. At most [`MAX_LISTED_APPS`]. Answered with `apps.info`.
    AppsChoose { arc: [u8; 32], ids: Vec<String> },
    /// Amendments 35, ARC → endpoint: `apps.open {id}`, the person picked an
    /// app of the last [`Event::AppsOn`].
    AppsOpen { id: String },
    /// Amendments 38 (#ARC-67), phone → endpoint only: `devices.changed {}`,
    /// the user's device list changed on this phone. The endpoint fetches it.
    DevicesChanged,
    /// Amendments 39 (#ARC-134), phone → endpoint only: `pictures.web {on,
    /// at}`, "Load pictures from the web" as the person set it on this phone at
    /// `at` (unix seconds). The newest counts; never told = off.
    PicturesWeb { on: bool, at: u64 },
    /// Amendments 40 (#ARC-3), phone → endpoint only: `agent.sign_in {id, who,
    /// account?}`, sign `claude` or `codex` in on this computer. `id` = made up
    /// by the phone, at most [`MAX_SIGN_IN_ID`]; the same one again starts
    /// nothing. `account` = the login to renew, left out = another one.
    /// Answered with `agent.sign_in.info`.
    AgentSignIn {
        id: String,
        who: String,
        account: Option<String>,
    },
    /// `agent.sign_in.code {id, code}`: what the sign-in's page showed the
    /// person. `code` is never logged.
    AgentSignInCode { id: String, code: String },
    /// `agent.sign_in.cancel {id}`: the person gave up.
    AgentSignInCancel { id: String },
    /// Amendments 15 `display.tap {surface, frame, el}`: a tap on element
    /// `el` of the surface's input table; `frame` = the last one presented.
    /// Without one (amendments 17) the tap is checked against the current
    /// table. `n` (amendments 36) = the ARC's number for this tap; the same
    /// `surface` and `n` again is the same tap, sent once more.
    DisplayTap { surface: u32, frame: Option<u16>, el: u16, n: Option<u32> },
    /// `display.close {surface}`: the person left the surface.
    DisplayClose { surface: u32 },
    /// `pic.get {id, off, n}` (amendments 34, #ARC-134): up to `n` parts of
    /// picture `id` from byte `off` on; `id` = the IMAGE op's `pic`. As sent:
    /// a missing `n` is read as 1, [`pic_parts`] says how many it gets.
    PicGet { id: u32, off: u32, n: u32 },
    /// `pic.bad {id}` (amendments 34): the picture didn't work there. The
    /// description takes its place, for the rest of the session.
    PicBad { id: u32 },
    /// An unknown `"t"`: ignore it.
    Unknown(String),
}

/// The mic stream of the voice wizard's takes (talk turns use 0x00).
pub const VOICE_STREAM: u8 = 0x01;
/// The mic stream of a talk turn.
pub const TALK_STREAM: u8 = 0x00;
/// The most packets in one `listen.audio` (1 s), and a packet's size.
pub const MAX_LISTEN_PACKETS: usize = 50;
pub const MAX_LISTEN_PACKET: usize = 400;
/// The most parts one `pic.get` gets (amendments 34).
pub const MAX_PIC_PARTS: u32 = 8;
/// The most bytes in one `pic.part`, and in a whole picture (amendments 34).
pub const MAX_PIC_PART: usize = 960;
pub const MAX_PIC: usize = 48 * 1024;
/// The most options in one `agent.info`.
pub const MAX_AGENT_OPTIONS: usize = 8;
/// The caps on `agent.sign_in`'s `id` and on its page's address (bytes).
pub const MAX_SIGN_IN_ID: usize = 64;
pub const MAX_SIGN_IN_URL: usize = 4000;
/// The most apps in one `apps.info`.
pub const MAX_APPS: usize = 32;
/// The most apps in an ARC's own list (`apps.choose`, `apps.on`), and the
/// caps on an id and on a name there (bytes).
pub const MAX_LISTED_APPS: usize = 16;
pub const MAX_APP_ID: usize = 64;
pub const MAX_APP_NAME: usize = 60;
/// The most voices a `voices` list carries.
pub const MAX_VOICES: usize = 16;
/// The cap on a voice's name and a wizard line (bytes).
pub const MAX_VOICE_NAME: usize = 40;
pub const MAX_VOICE_LINE: usize = 120;
/// The cap on a `voice.sample` clip: 10 s of 16 kHz mono 16-bit WAV.
pub const MAX_VOICE_SAMPLE: usize = 44 + 10 * 16_000 * 2;

/// One of `agent.info`'s options: `{who, state, code?}`. `state` = `ready` |
/// `starting` | `sign_in` | `approve` | `agent_sign_in`; `code` only with
/// `approve`: what the person compares on both devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentOption {
    pub who: String,
    pub state: String,
    pub code: Option<String>,
}

/// One of `apps.on`'s apps: `{id, name}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppName {
    pub id: String,
    pub name: String,
}

/// One of `apps.info`'s apps: `{id, name, about?, team, state, arc?, on?}`.
/// `about` = one line on what it does, from the app. `state` =
/// `available` | `showing`; `arc` = the ed25519 key of the ARC it shows on,
/// only while `showing`. `on` (amendments 35) = the ARCs whose own list it is
/// in, empty for none; `None` = the computer is older and keeps no such list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppItem {
    pub id: String,
    pub name: String,
    pub about: Option<String>,
    pub team: String,
    pub state: String,
    pub arc: Option<[u8; 32]>,
    pub on: Option<Vec<[u8; 32]>>,
}

/// One row of `voices`: `{id, name, lang}` (`lang` = the language the
/// voice was recorded in; every voice speaks both).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceItem {
    pub id: String,
    pub name: String,
    pub lang: String,
}

/// `s` of `state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Idle,
    Listening,
    Thinking,
    Speaking,
    /// A value this version doesn't know.
    Other(String),
}

impl State {
    pub fn as_str(&self) -> &str {
        match self {
            State::Idle => "idle",
            State::Listening => "listening",
            State::Thinking => "thinking",
            State::Speaking => "speaking",
            State::Other(s) => s,
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "idle" => State::Idle,
            "listening" => State::Listening,
            "thinking" => State::Thinking,
            "speaking" => State::Speaking,
            s => State::Other(s.to_owned()),
        }
    }
}

/// `notify.priority`: uint 0 low, 1 normal, 2 high.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low,
    Normal,
    High,
    /// A value this version doesn't know.
    Other(u64),
}

impl Priority {
    pub fn to_u64(self) -> u64 {
        match self {
            Priority::Low => 0,
            Priority::Normal => 1,
            Priority::High => 2,
            Priority::Other(n) => n,
        }
    }

    pub fn from_u64(n: u64) -> Self {
        match n {
            0 => Priority::Low,
            1 => Priority::Normal,
            2 => Priority::High,
            n => Priority::Other(n),
        }
    }
}

/// Endpoint → ARC. Every text field is ≤ 1000 B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `state {s}`.
    State { s: State },
    /// `reply {turn, text}`.
    Reply { turn: u32, text: String },
    /// `ask {ask, text, options[]}`.
    Ask {
        ask: String,
        text: String,
        options: Vec<String>,
    },
    /// Amendments 37 (#ARC-135) `ask.done {ask}`: that question is no longer
    /// open (answered elsewhere, withdrawn or declined).
    AskDone { ask: String },
    /// Amendments 37 `asks.open {asks[]}`: all questions still open for this
    /// ARC, before any of them is sent again; it takes away every other one.
    AsksOpen { asks: Vec<String> },
    /// `notify {title?, text, priority}`.
    Notify {
        title: Option<String>,
        text: String,
        priority: Priority,
    },
    /// `pong`.
    Pong,
    /// `transcript {turn, text, final}`: live speech-to-text of the user's
    /// own turn; the last one has `final: true`.
    Transcript { turn: u32, text: String, is_final: bool },
    /// `glance {g, items[]}`: `g` = `tasks` | `ci` (others are ignored by
    /// the ARC); replaces the previous glance of the same `g`. At most
    /// [`MAX_GLANCE_ITEMS`] items, every text ≤ [`MAX_GLANCE_TEXT`] B.
    Glance { g: String, items: Vec<GlanceItem> },
    /// #ARC-20 `voices {items[], default}`: the user's voices on the
    /// endpoint (`builtin` first), after the handshake and on every change.
    /// At most [`MAX_VOICES`]; `default` = the endpoint's default id.
    Voices { items: Vec<VoiceItem>, default: String },
    /// `voice.lines {wizard, lang, lines[]}`: what to read aloud, in order
    /// (each ≤ [`MAX_VOICE_LINE`] B).
    VoiceLines {
        wizard: u32,
        lang: String,
        lines: Vec<String>,
    },
    /// `voice.take {wizard, line, ok, reason?}`: a take checked; `reason`
    /// (with `ok: false`) = `quiet` | `loud` | `short` | `long` | `empty`.
    VoiceTake {
        wizard: u32,
        line: u32,
        ok: bool,
        reason: Option<String>,
    },
    /// `voice.making {wizard}`: making the voice.
    VoiceMaking { wizard: u32 },
    /// `voice.done {wizard, voice, name}`: the new voice; a `voices` follows.
    VoiceDone { wizard: u32, voice: String, name: String },
    /// `voice.failed {wizard, reason}`: `takes` | `busy` | `unavailable` |
    /// `error`. The wizard is over; every take is deleted.
    VoiceFailed { wizard: u32, reason: String },
    /// Amendments 14, endpoint → phone only: `voice.sample {voice, wav}`,
    /// the answer to `voice.preview` (16 kHz mono 16-bit WAV, ≤
    /// [`MAX_VOICE_SAMPLE`] B), played on the phone.
    VoiceSample { voice: String, wav: Vec<u8> },
    /// `voice.error {op, voice, reason}`: `op` = `list` | `rename` | `delete` |
    /// `preview`, `reason` = `unknown` | `builtin` | `name` | `busy` |
    /// `unavailable`.
    VoiceError { op: String, voice: String, reason: String },
    /// Amendments 18 (#ARC-61), endpoint → phone only: `listen.info {state}`,
    /// `state` = `ready` | `loading` | `unavailable`.
    ListenInfo { state: String },
    /// `listen.ready {listen}`: send the audio.
    ListenReady { listen: u32 },
    /// `listen.text {listen, text, final}`: the words so far (cumulative);
    /// the last one has `final: true`, also when nothing was heard (empty).
    ListenText { listen: u32, text: String, is_final: bool },
    /// `listen.error {listen, reason}`: over, unheard. `busy` | `loading` |
    /// `unavailable` | `unknown` (no such turn here) | `timeout` (no sound
    /// for 10 s) | `error`.
    ListenError { listen: u32, reason: String },
    /// Amendments 21 (#ARC-63), endpoint → phone only: `agent.info {who,
    /// voice, progress?, options[], account?, model?, key, keeps?}`. `who` answers now (empty = nobody
    /// chosen); `voice` = `ready` | `loading` | `unavailable`; `progress` =
    /// the percent of its download, only while `loading`. At most [`MAX_AGENT_OPTIONS`].
    /// Sent again when something changes. Amendments 24 (#ARC-44): `account`
    /// and `model` = what is picked for `who`; `key` = the public half of the
    /// computer's local device key, `None` only from a computer before 24.
    /// Amendments 27 (#ARC-94): `keeps` = it keeps the ARC's session while
    /// the phone is away; missing = `false`. Information only.
    AgentInfo {
        who: String,
        voice: String,
        progress: Option<u8>,
        options: Vec<AgentOption>,
        account: Option<String>,
        model: Option<String>,
        key: Option<[u8; 32]>,
        keeps: bool,
    },
    /// Amendments 26 (#ARC-44), endpoint → phone only: `agent.link.info
    /// {state, server?, code?}`, at once and again on every change. `state` =
    /// `confirm` | `done` | `already` | `local` | `failed`; `server` and
    /// `code` only with `confirm`: the code to approve, and where. `code` is
    /// never logged.
    AgentLinkInfo {
        state: String,
        server: Option<String>,
        code: Option<String>,
    },
    /// Amendments 40 (#ARC-3), endpoint → phone only: `agent.sign_in.info
    /// {id, state, url?, code?, reason?}`, to the phone that started `id`, at
    /// once and again on every change. `state` = `starting` | `page` |
    /// `checking` | `done` | `failed`. `url` and `code` only with `page`: where
    /// the person signs in, and what they type there. `reason` only with
    /// `failed`. `url` and `code` are never logged.
    AgentSignInInfo {
        id: String,
        state: String,
        url: Option<String>,
        code: Option<String>,
        reason: Option<String>,
    },
    /// Amendments 23 (#ARC-67), endpoint → phone only: `apps.info
    /// {signedIn, apps[]}`, at once for `apps.*` and again when something
    /// changes. `signedIn: false` = the computer has no Exponential sign-in;
    /// `apps` is empty then. At most [`MAX_APPS`].
    AppsInfo { signed_in: bool, apps: Vec<AppItem> },
    /// Amendments 35 (#ARC-67), endpoint → ARC: `apps.on {apps[]}`, the
    /// computer's apps in the ARC's own list, always all of them, in order.
    /// At most [`MAX_LISTED_APPS`].
    AppsOn { apps: Vec<AppName> },
    /// Amendments 15 `display.ack {surface, frame, el, ok}`: the answer to
    /// `display.tap` with its fields; `ok: false` = dropped as stale.
    DisplayAck {
        surface: u32,
        frame: u16,
        el: u16,
        ok: bool,
        n: Option<u32>,
    },
    /// `pic.part {id, size, off, d}` (amendments 34): bytes `off..` of a
    /// picture of `size` bytes, the answer to a `pic.get`.
    PicPart { id: u32, size: u32, off: u32, d: Vec<u8> },
    /// `pic.none {id}` (amendments 34): there is no such picture (any more).
    PicNone { id: u32 },
    /// Amendments 39 (#ARC-134), endpoint → phone: `pictures.web {on, at}`, the
    /// choice this computer keeps ([`Command::PicturesWeb`]). Never told = not
    /// sent.
    PicturesWeb { on: bool, at: u64 },
    /// An unknown `"t"`: ignore it.
    Unknown(String),
}

/// The most items a `glance` carries.
pub const MAX_GLANCE_ITEMS: usize = 8;
/// The cap on every text field of a `glance`.
pub const MAX_GLANCE_TEXT: usize = 120;

/// One row of a `glance`: `{title, state, meta?}`. `state`: tasks `todo` |
/// `doing` | `done`; ci `running` | `passed` | `failed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlanceItem {
    pub title: String,
    pub state: String,
    pub meta: Option<String>,
}

fn glance_text(s: &str) -> Result<Value> {
    if s.len() > MAX_GLANCE_TEXT {
        return Err(Error::TooLarge(s.len()));
    }
    Ok(text(s))
}

fn glance_field(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<Option<String>> {
    match cbor::get(m, k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(s)) if s.len() <= MAX_GLANCE_TEXT => Ok(Some(s.clone())),
        Some(Value::Text(s)) => Err(Error::TooLarge(s.len())),
        Some(_) => Err(Error::Malformed(what)),
    }
}

fn t_of<'a>(m: &'a [(Value, Value)], what: &'static str) -> Result<&'a str> {
    cbor::get(m, "t").and_then(Value::as_text).ok_or(Error::Malformed(what))
}

fn u32_field(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<u32> {
    u32::try_from(cbor::req_uint(m, k, what)?).map_err(|_| Error::Malformed(what))
}

/// `n` (amendments 36): only a missing one is none; a bad one is an error.
fn tap_number(m: &[(Value, Value)], what: &'static str) -> Result<Option<u32>> {
    cbor::get(m, "n").map(|_| u32_field(m, "n", what)).transpose()
}

fn u16_field(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<u16> {
    u16::try_from(cbor::req_uint(m, k, what)?).map_err(|_| Error::Malformed(what))
}

fn checked(s: &str) -> Result<Value> {
    cbor::check_text(s)?;
    Ok(text(s))
}

impl Command {
    /// The `"t"` value.
    pub fn t(&self) -> &str {
        match self {
            Command::TalkStart { .. } => "talk.start",
            Command::TalkEnd { .. } => "talk.end",
            Command::TalkCancel { .. } => "talk.cancel",
            Command::AskAnswer { .. } => "ask.answer",
            Command::Ping => "ping",
            Command::VoiceNew { .. } => "voice.new",
            Command::VoiceRecStart { .. } => "voice.rec.start",
            Command::VoiceRecEnd { .. } => "voice.rec.end",
            Command::VoiceMake { .. } => "voice.make",
            Command::VoiceCancel { .. } => "voice.cancel",
            Command::VoicePreview { .. } => "voice.preview",
            Command::VoicesGet => "voices.get",
            Command::VoiceRename { .. } => "voice.rename",
            Command::VoiceDelete { .. } => "voice.delete",
            Command::ListenCheck => "listen.check",
            Command::ListenStart { .. } => "listen.start",
            Command::ListenAudio { .. } => "listen.audio",
            Command::ListenEnd { .. } => "listen.end",
            Command::ListenCancel { .. } => "listen.cancel",
            Command::AgentGet => "agent.get",
            Command::AgentUse { .. } => "agent.use",
            Command::AgentLink => "agent.link",
            Command::AgentLinkCancel => "agent.link.cancel",
            Command::AppsGet => "apps.get",
            Command::AppsShow { .. } => "apps.show",
            Command::AppsHide { .. } => "apps.hide",
            Command::AppsChoose { .. } => "apps.choose",
            Command::AppsOpen { .. } => "apps.open",
            Command::DevicesChanged => "devices.changed",
            Command::PicturesWeb { .. } => "pictures.web",
            Command::AgentSignIn { .. } => "agent.sign_in",
            Command::AgentSignInCode { .. } => "agent.sign_in.code",
            Command::AgentSignInCancel { .. } => "agent.sign_in.cancel",
            Command::DisplayTap { .. } => "display.tap",
            Command::DisplayClose { .. } => "display.close",
            Command::PicGet { .. } => "pic.get",
            Command::PicBad { .. } => "pic.bad",
            Command::Unknown(t) => t,
        }
    }

    pub fn to_value(&self) -> Result<Value> {
        let mut m = vec![entry("t", text(self.t()))];
        match self {
            Command::TalkStart { turn } | Command::TalkCancel { turn } => {
                m.push(entry("turn", uint(*turn as u64)));
            }
            Command::TalkEnd { turn, frames } => {
                m.push(entry("turn", uint(*turn as u64)));
                if let Some(frames) = frames {
                    m.push(entry("frames", uint(*frames as u64)));
                }
            }
            Command::AskAnswer { ask, option, turn } => {
                m.push(entry("ask", checked(ask)?));
                m.push(entry("option", uint(*option as u64)));
                if let Some(turn) = turn {
                    m.push(entry("turn", uint(*turn as u64)));
                }
            }
            Command::Ping => {}
            Command::VoiceNew { wizard, lang } => {
                m.push(entry("wizard", uint(*wizard as u64)));
                m.push(entry("lang", checked(lang)?));
            }
            Command::VoiceRecStart { wizard, line } | Command::VoiceRecEnd { wizard, line } => {
                m.push(entry("wizard", uint(*wizard as u64)));
                m.push(entry("line", uint(*line as u64)));
            }
            Command::VoiceMake { wizard } | Command::VoiceCancel { wizard } => {
                m.push(entry("wizard", uint(*wizard as u64)));
            }
            Command::VoicePreview { voice } | Command::VoiceDelete { voice } => m.push(entry("voice", checked(voice)?)),
            Command::VoicesGet => {}
            Command::VoiceRename { voice, name } => {
                m.push(entry("voice", checked(voice)?));
                m.push(entry("name", capped(name, MAX_VOICE_NAME)?));
            }
            Command::ListenCheck
            | Command::AgentGet
            | Command::AgentLink
            | Command::AgentLinkCancel
            | Command::AppsGet
            | Command::DevicesChanged => {}
            Command::PicturesWeb { on, at } => {
                m.push(entry("on", Value::Bool(*on)));
                m.push(entry("at", uint(*at)));
            }
            Command::AgentSignIn { id, who, account } => {
                m.push(entry("id", capped(id, MAX_SIGN_IN_ID)?));
                m.push(entry("who", checked(who)?));
                if let Some(account) = account {
                    m.push(entry("account", checked(account)?));
                }
            }
            Command::AgentSignInCode { id, code } => {
                m.push(entry("id", capped(id, MAX_SIGN_IN_ID)?));
                m.push(entry("code", checked(code)?));
            }
            Command::AgentSignInCancel { id } => m.push(entry("id", capped(id, MAX_SIGN_IN_ID)?)),
            Command::AppsShow { id, arc } | Command::AppsHide { id, arc } => {
                m.push(entry("id", checked(id)?));
                m.push(entry("arc", Value::Bytes(arc.to_vec())));
            }
            Command::AppsChoose { arc, ids } => {
                listed(ids.len())?;
                let ids = ids.iter().map(|id| capped(id, MAX_APP_ID)).collect::<Result<_>>()?;
                m.push(entry("arc", Value::Bytes(arc.to_vec())));
                m.push(entry("ids", Value::Array(ids)));
            }
            Command::AppsOpen { id } => m.push(entry("id", capped(id, MAX_APP_ID)?)),
            Command::AgentUse { who, account, model } => {
                m.push(entry("who", checked(who)?));
                if let Some(account) = account {
                    m.push(entry("account", checked(account)?));
                }
                if let Some(model) = model {
                    m.push(entry("model", checked(model)?));
                }
            }
            Command::ListenStart { listen, lang } => {
                m.push(entry("listen", uint(*listen as u64)));
                m.push(entry("lang", checked(lang)?));
            }
            Command::ListenAudio { listen, seq, opus } => {
                listen_packets(opus.iter().map(Vec::len))?;
                m.push(entry("listen", uint(*listen as u64)));
                m.push(entry("seq", uint(*seq as u64)));
                let packets = opus.iter().map(|p| Value::Bytes(p.clone())).collect();
                m.push(entry("opus", Value::Array(packets)));
            }
            Command::ListenEnd { listen } | Command::ListenCancel { listen } => {
                m.push(entry("listen", uint(*listen as u64)));
            }
            Command::DisplayTap { surface, frame, el, n } => {
                m.push(entry("surface", uint(*surface as u64)));
                if let Some(frame) = frame {
                    m.push(entry("frame", uint(*frame as u64)));
                }
                m.push(entry("el", uint(*el as u64)));
                if let Some(n) = n {
                    m.push(entry("n", uint(*n as u64)));
                }
            }
            Command::DisplayClose { surface } => m.push(entry("surface", uint(*surface as u64))),
            Command::PicGet { id, off, n } => {
                m.push(entry("id", uint(*id as u64)));
                m.push(entry("off", uint(*off as u64)));
                m.push(entry("n", uint(*n as u64)));
            }
            Command::PicBad { id } => m.push(entry("id", uint(*id as u64))),
            Command::Unknown(_) => return Err(Error::Malformed("unknown command")),
        }
        Ok(Value::Map(m))
    }

    pub fn from_value(v: &Value) -> Result<Self> {
        const W: &str = "command";
        let m = cbor::map(v, W)?;
        Ok(match t_of(m, W)? {
            "talk.start" => Command::TalkStart {
                turn: u32_field(m, "turn", W)?,
            },
            "talk.end" => Command::TalkEnd {
                turn: u32_field(m, "turn", W)?,
                // A number that is none must not cost the turn its end.
                frames: cbor::opt_uint(m, "frames", W)
                    .ok()
                    .flatten()
                    .and_then(|n| u16::try_from(n).ok()),
            },
            "talk.cancel" => Command::TalkCancel {
                turn: u32_field(m, "turn", W)?,
            },
            "ask.answer" => Command::AskAnswer {
                ask: cbor::req_text(m, "ask", W)?,
                option: u32_field(m, "option", W)?,
                turn: cbor::opt_uint(m, "turn", W)?
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| Error::Malformed(W))?,
            },
            "ping" => Command::Ping,
            "voice.new" => Command::VoiceNew {
                wizard: u32_field(m, "wizard", W)?,
                lang: cbor::req_text(m, "lang", W)?,
            },
            "voice.rec.start" => Command::VoiceRecStart {
                wizard: u32_field(m, "wizard", W)?,
                line: u32_field(m, "line", W)?,
            },
            "voice.rec.end" => Command::VoiceRecEnd {
                wizard: u32_field(m, "wizard", W)?,
                line: u32_field(m, "line", W)?,
            },
            "voice.make" => Command::VoiceMake {
                wizard: u32_field(m, "wizard", W)?,
            },
            "voice.cancel" => Command::VoiceCancel {
                wizard: u32_field(m, "wizard", W)?,
            },
            "voice.preview" => Command::VoicePreview {
                voice: cbor::req_text(m, "voice", W)?,
            },
            "voices.get" => Command::VoicesGet,
            "voice.rename" => Command::VoiceRename {
                voice: cbor::req_text(m, "voice", W)?,
                name: capped_field(m, "name", MAX_VOICE_NAME, W)?,
            },
            "voice.delete" => Command::VoiceDelete {
                voice: cbor::req_text(m, "voice", W)?,
            },
            "listen.check" => Command::ListenCheck,
            "listen.start" => Command::ListenStart {
                listen: u32_field(m, "listen", W)?,
                lang: cbor::req_text(m, "lang", W)?,
            },
            "listen.audio" => {
                let Some(Value::Array(a)) = cbor::get(m, "opus") else {
                    return Err(Error::Malformed(W));
                };
                let opus = a
                    .iter()
                    .map(|p| match p {
                        Value::Bytes(b) => Ok(b.clone()),
                        _ => Err(Error::Malformed(W)),
                    })
                    .collect::<Result<Vec<_>>>()?;
                listen_packets(opus.iter().map(Vec::len))?;
                Command::ListenAudio {
                    listen: u32_field(m, "listen", W)?,
                    seq: u16_field(m, "seq", W)?,
                    opus,
                }
            }
            "listen.end" => Command::ListenEnd {
                listen: u32_field(m, "listen", W)?,
            },
            "listen.cancel" => Command::ListenCancel {
                listen: u32_field(m, "listen", W)?,
            },
            "agent.get" => Command::AgentGet,
            "agent.use" => Command::AgentUse {
                who: cbor::req_text(m, "who", W)?,
                account: cbor::opt_text(m, "account", W)?,
                model: cbor::opt_text(m, "model", W)?,
            },
            "agent.link" => Command::AgentLink,
            "agent.link.cancel" => Command::AgentLinkCancel,
            "apps.get" => Command::AppsGet,
            t @ ("apps.show" | "apps.hide") => {
                let id = cbor::req_text(m, "id", W)?;
                let arc = cbor::key32(cbor::get(m, "arc").ok_or(Error::Malformed(W))?, W)?;
                match t {
                    "apps.show" => Command::AppsShow { id, arc },
                    _ => Command::AppsHide { id, arc },
                }
            }
            "apps.choose" => {
                let ids = array(m, "ids", W)?;
                listed(ids.len())?;
                Command::AppsChoose {
                    arc: cbor::key32(cbor::get(m, "arc").ok_or(Error::Malformed(W))?, W)?,
                    ids: ids
                        .iter()
                        .map(|id| match id {
                            Value::Text(id) if id.len() <= MAX_APP_ID => Ok(id.clone()),
                            Value::Text(id) => Err(Error::TooLarge(id.len())),
                            _ => Err(Error::Malformed(W)),
                        })
                        .collect::<Result<_>>()?,
                }
            }
            "apps.open" => Command::AppsOpen {
                id: capped_field(m, "id", MAX_APP_ID, W)?,
            },
            "devices.changed" => Command::DevicesChanged,
            "pictures.web" => Command::PicturesWeb {
                on: cbor::req_bool(m, "on", W)?,
                at: cbor::req_uint(m, "at", W)?,
            },
            "agent.sign_in" => Command::AgentSignIn {
                id: capped_field(m, "id", MAX_SIGN_IN_ID, W)?,
                who: cbor::req_text(m, "who", W)?,
                account: cbor::opt_text(m, "account", W)?,
            },
            "agent.sign_in.code" => Command::AgentSignInCode {
                id: capped_field(m, "id", MAX_SIGN_IN_ID, W)?,
                code: cbor::req_text(m, "code", W)?,
            },
            "agent.sign_in.cancel" => Command::AgentSignInCancel {
                id: capped_field(m, "id", MAX_SIGN_IN_ID, W)?,
            },
            "display.tap" => Command::DisplayTap {
                surface: u32_field(m, "surface", W)?,
                // Only a missing one is none; a bad one is an error.
                frame: match cbor::get(m, "frame") {
                    None => None,
                    Some(_) => Some(u16_field(m, "frame", W)?),
                },
                el: u16_field(m, "el", W)?,
                n: tap_number(m, W)?,
            },
            "display.close" => Command::DisplayClose {
                surface: u32_field(m, "surface", W)?,
            },
            "pic.get" => Command::PicGet {
                id: u32_field(m, "id", W)?,
                off: u32_field(m, "off", W)?,
                // Any larger number means the most there is.
                n: cbor::opt_uint(m, "n", W)?.map_or(1, |n| u32::try_from(n).unwrap_or(u32::MAX)),
            },
            "pic.bad" => Command::PicBad {
                id: u32_field(m, "id", W)?,
            },
            t => Command::Unknown(t.to_owned()),
        })
    }
}

/// The list of texts under `key`.
fn texts(m: &[(Value, Value)], key: &str, what: &'static str) -> Result<Vec<String>> {
    let Some(Value::Array(a)) = cbor::get(m, key) else {
        return Err(Error::Malformed(what));
    };
    a.iter()
        .map(|t| match t {
            Value::Text(s) if s.len() <= cbor::MAX_TEXT => Ok(s.clone()),
            Value::Text(s) => Err(Error::TooLarge(s.len())),
            _ => Err(Error::Malformed(what)),
        })
        .collect()
}

impl Event {
    /// The `"t"` value.
    pub fn t(&self) -> &str {
        match self {
            Event::State { .. } => "state",
            Event::Reply { .. } => "reply",
            Event::Ask { .. } => "ask",
            Event::AskDone { .. } => "ask.done",
            Event::AsksOpen { .. } => "asks.open",
            Event::Notify { .. } => "notify",
            Event::Pong => "pong",
            Event::Transcript { .. } => "transcript",
            Event::Glance { .. } => "glance",
            Event::Voices { .. } => "voices",
            Event::VoiceLines { .. } => "voice.lines",
            Event::VoiceTake { .. } => "voice.take",
            Event::VoiceMaking { .. } => "voice.making",
            Event::VoiceDone { .. } => "voice.done",
            Event::VoiceFailed { .. } => "voice.failed",
            Event::VoiceSample { .. } => "voice.sample",
            Event::VoiceError { .. } => "voice.error",
            Event::ListenInfo { .. } => "listen.info",
            Event::ListenReady { .. } => "listen.ready",
            Event::ListenText { .. } => "listen.text",
            Event::ListenError { .. } => "listen.error",
            Event::AgentInfo { .. } => "agent.info",
            Event::AgentLinkInfo { .. } => "agent.link.info",
            Event::AgentSignInInfo { .. } => "agent.sign_in.info",
            Event::AppsInfo { .. } => "apps.info",
            Event::AppsOn { .. } => "apps.on",
            Event::DisplayAck { .. } => "display.ack",
            Event::PicPart { .. } => "pic.part",
            Event::PicNone { .. } => "pic.none",
            Event::PicturesWeb { .. } => "pictures.web",
            Event::Unknown(t) => t,
        }
    }

    pub fn to_value(&self) -> Result<Value> {
        let mut m = vec![entry("t", text(self.t()))];
        match self {
            Event::State { s } => m.push(entry("s", checked(s.as_str())?)),
            Event::Reply { turn, text: t } => {
                m.push(entry("turn", uint(*turn as u64)));
                m.push(entry("text", checked(t)?));
            }
            Event::Ask { ask, text: t, options } => {
                m.push(entry("ask", checked(ask)?));
                m.push(entry("text", checked(t)?));
                m.push(entry(
                    "options",
                    Value::Array(options.iter().map(|o| checked(o)).collect::<Result<_>>()?),
                ));
            }
            Event::AskDone { ask } => m.push(entry("ask", checked(ask)?)),
            Event::AsksOpen { asks } => m.push(entry(
                "asks",
                Value::Array(asks.iter().map(|a| checked(a)).collect::<Result<_>>()?),
            )),
            Event::Notify {
                title,
                text: t,
                priority,
            } => {
                if let Some(title) = title {
                    m.push(entry("title", checked(title)?));
                }
                m.push(entry("text", checked(t)?));
                m.push(entry("priority", uint(priority.to_u64())));
            }
            Event::Pong => {}
            Event::Transcript {
                turn,
                text: t,
                is_final,
            } => {
                m.push(entry("turn", uint(*turn as u64)));
                m.push(entry("text", checked(t)?));
                m.push(entry("final", Value::Bool(*is_final)));
            }
            Event::Glance { g, items } => {
                if items.len() > MAX_GLANCE_ITEMS {
                    return Err(Error::TooLarge(items.len()));
                }
                m.push(entry("g", glance_text(g)?));
                let items = items
                    .iter()
                    .map(|i| {
                        let mut e = vec![
                            entry("title", glance_text(&i.title)?),
                            entry("state", glance_text(&i.state)?),
                        ];
                        if let Some(meta) = &i.meta {
                            e.push(entry("meta", glance_text(meta)?));
                        }
                        Ok(Value::Map(e))
                    })
                    .collect::<Result<_>>()?;
                m.push(entry("items", Value::Array(items)));
            }
            Event::Voices { items, default } => {
                if items.len() > MAX_VOICES {
                    return Err(Error::TooLarge(items.len()));
                }
                let items = items
                    .iter()
                    .map(|v| {
                        Ok(Value::Map(vec![
                            entry("id", checked(&v.id)?),
                            entry("name", capped(&v.name, MAX_VOICE_NAME)?),
                            entry("lang", checked(&v.lang)?),
                        ]))
                    })
                    .collect::<Result<_>>()?;
                m.push(entry("items", Value::Array(items)));
                m.push(entry("default", checked(default)?));
            }
            Event::VoiceLines { wizard, lang, lines } => {
                m.push(entry("wizard", uint(*wizard as u64)));
                m.push(entry("lang", checked(lang)?));
                m.push(entry(
                    "lines",
                    Value::Array(lines.iter().map(|l| capped(l, MAX_VOICE_LINE)).collect::<Result<_>>()?),
                ));
            }
            Event::VoiceTake {
                wizard,
                line,
                ok,
                reason,
            } => {
                m.push(entry("wizard", uint(*wizard as u64)));
                m.push(entry("line", uint(*line as u64)));
                m.push(entry("ok", Value::Bool(*ok)));
                if let Some(r) = reason {
                    m.push(entry("reason", checked(r)?));
                }
            }
            Event::VoiceMaking { wizard } => m.push(entry("wizard", uint(*wizard as u64))),
            Event::VoiceDone { wizard, voice, name } => {
                m.push(entry("wizard", uint(*wizard as u64)));
                m.push(entry("voice", checked(voice)?));
                m.push(entry("name", capped(name, MAX_VOICE_NAME)?));
            }
            Event::VoiceFailed { wizard, reason } => {
                m.push(entry("wizard", uint(*wizard as u64)));
                m.push(entry("reason", checked(reason)?));
            }
            Event::VoiceSample { voice, wav } => {
                if wav.len() > MAX_VOICE_SAMPLE {
                    return Err(Error::TooLarge(wav.len()));
                }
                m.push(entry("voice", checked(voice)?));
                m.push(entry("wav", Value::Bytes(wav.clone())));
            }
            Event::VoiceError { op, voice, reason } => {
                m.push(entry("op", checked(op)?));
                m.push(entry("voice", checked(voice)?));
                m.push(entry("reason", checked(reason)?));
            }
            Event::ListenInfo { state } => m.push(entry("state", checked(state)?)),
            Event::ListenReady { listen } => m.push(entry("listen", uint(*listen as u64))),
            Event::ListenText {
                listen,
                text: t,
                is_final,
            } => {
                m.push(entry("listen", uint(*listen as u64)));
                m.push(entry("text", checked(t)?));
                m.push(entry("final", Value::Bool(*is_final)));
            }
            Event::ListenError { listen, reason } => {
                m.push(entry("listen", uint(*listen as u64)));
                m.push(entry("reason", checked(reason)?));
            }
            Event::AgentInfo {
                who,
                voice,
                progress,
                options,
                account,
                model,
                key,
                keeps,
            } => {
                if options.len() > MAX_AGENT_OPTIONS {
                    return Err(Error::TooLarge(options.len()));
                }
                let options = options
                    .iter()
                    .map(|o| {
                        let mut m = vec![entry("who", checked(&o.who)?), entry("state", checked(&o.state)?)];
                        if let Some(code) = &o.code {
                            m.push(entry("code", checked(code)?));
                        }
                        Ok(Value::Map(m))
                    })
                    .collect::<Result<_>>()?;
                m.push(entry("who", checked(who)?));
                m.push(entry("voice", checked(voice)?));
                if let Some(progress) = progress {
                    m.push(entry("progress", uint(u64::from((*progress).min(100)))));
                }
                m.push(entry("options", Value::Array(options)));
                if let Some(account) = account {
                    m.push(entry("account", checked(account)?));
                }
                if let Some(model) = model {
                    m.push(entry("model", checked(model)?));
                }
                if let Some(key) = key {
                    m.push(entry("key", Value::Bytes(key.to_vec())));
                }
                if *keeps {
                    m.push(entry("keeps", Value::Bool(true)));
                }
            }
            Event::AgentLinkInfo { state, server, code } => {
                m.push(entry("state", checked(state)?));
                if let Some(server) = server {
                    m.push(entry("server", checked(server)?));
                }
                if let Some(code) = code {
                    m.push(entry("code", checked(code)?));
                }
            }
            Event::AgentSignInInfo { id, state, url, code, reason } => {
                m.push(entry("id", capped(id, MAX_SIGN_IN_ID)?));
                m.push(entry("state", checked(state)?));
                if let Some(url) = url {
                    m.push(entry("url", capped(url, MAX_SIGN_IN_URL)?));
                }
                if let Some(code) = code {
                    m.push(entry("code", checked(code)?));
                }
                if let Some(reason) = reason {
                    m.push(entry("reason", checked(reason)?));
                }
            }
            Event::AppsInfo { signed_in, apps } => {
                if apps.len() > MAX_APPS {
                    return Err(Error::TooLarge(apps.len()));
                }
                let apps = apps
                    .iter()
                    .map(|a| {
                        let mut m = vec![
                            entry("id", checked(&a.id)?),
                            entry("name", checked(&a.name)?),
                            entry("team", checked(&a.team)?),
                            entry("state", checked(&a.state)?),
                        ];
                        if let Some(about) = &a.about {
                            m.push(entry("about", checked(about)?));
                        }
                        if let Some(arc) = &a.arc {
                            m.push(entry("arc", Value::Bytes(arc.to_vec())));
                        }
                        if let Some(on) = &a.on {
                            let on = on.iter().map(|arc| Value::Bytes(arc.to_vec())).collect();
                            m.push(entry("on", Value::Array(on)));
                        }
                        Ok(Value::Map(m))
                    })
                    .collect::<Result<_>>()?;
                m.push(entry("signedIn", Value::Bool(*signed_in)));
                m.push(entry("apps", Value::Array(apps)));
            }
            Event::AppsOn { apps } => {
                listed(apps.len())?;
                let apps = apps
                    .iter()
                    .map(|a| {
                        Ok(Value::Map(vec![
                            entry("id", capped(&a.id, MAX_APP_ID)?),
                            entry("name", capped(&a.name, MAX_APP_NAME)?),
                        ]))
                    })
                    .collect::<Result<_>>()?;
                m.push(entry("apps", Value::Array(apps)));
            }
            Event::DisplayAck { surface, frame, el, ok, n } => {
                m.push(entry("surface", uint(*surface as u64)));
                m.push(entry("frame", uint(*frame as u64)));
                m.push(entry("el", uint(*el as u64)));
                m.push(entry("ok", Value::Bool(*ok)));
                if let Some(n) = n {
                    m.push(entry("n", uint(*n as u64)));
                }
            }
            Event::PicPart { id, size, off, d } => {
                pic_part(*size, *off, d.len())?;
                m.push(entry("id", uint(*id as u64)));
                m.push(entry("size", uint(*size as u64)));
                m.push(entry("off", uint(*off as u64)));
                m.push(entry("d", Value::Bytes(d.clone())));
            }
            Event::PicNone { id } => m.push(entry("id", uint(*id as u64))),
            Event::PicturesWeb { on, at } => {
                m.push(entry("on", Value::Bool(*on)));
                m.push(entry("at", uint(*at)));
            }
            Event::Unknown(_) => return Err(Error::Malformed("unknown event")),
        }
        Ok(Value::Map(m))
    }

    pub fn from_value(v: &Value) -> Result<Self> {
        const W: &str = "event";
        let m = cbor::map(v, W)?;
        Ok(match t_of(m, W)? {
            "state" => Event::State {
                s: State::parse(&cbor::req_text(m, "s", W)?),
            },
            "reply" => Event::Reply {
                turn: u32_field(m, "turn", W)?,
                text: cbor::req_text(m, "text", W)?,
            },
            "ask" => {
                Event::Ask {
                    ask: cbor::req_text(m, "ask", W)?,
                    text: cbor::req_text(m, "text", W)?,
                    options: texts(m, "options", W)?,
                }
            }
            "ask.done" => Event::AskDone {
                ask: cbor::req_text(m, "ask", W)?,
            },
            "asks.open" => Event::AsksOpen {
                asks: texts(m, "asks", W)?,
            },
            "notify" => Event::Notify {
                title: cbor::opt_text(m, "title", W)?,
                text: cbor::req_text(m, "text", W)?,
                priority: Priority::from_u64(cbor::req_uint(m, "priority", W)?),
            },
            "pong" => Event::Pong,
            "transcript" => Event::Transcript {
                turn: u32_field(m, "turn", W)?,
                text: cbor::req_text(m, "text", W)?,
                is_final: cbor::req_bool(m, "final", W)?,
            },
            "glance" => {
                let items = match cbor::get(m, "items") {
                    Some(Value::Array(a)) if a.len() <= MAX_GLANCE_ITEMS => a
                        .iter()
                        .map(|i| {
                            let im = cbor::map(i, W)?;
                            Ok(GlanceItem {
                                title: glance_field(im, "title", W)?.ok_or(Error::Malformed(W))?,
                                state: glance_field(im, "state", W)?.ok_or(Error::Malformed(W))?,
                                meta: glance_field(im, "meta", W)?,
                            })
                        })
                        .collect::<Result<_>>()?,
                    Some(Value::Array(a)) => return Err(Error::TooLarge(a.len())),
                    _ => return Err(Error::Malformed(W)),
                };
                Event::Glance {
                    g: glance_field(m, "g", W)?.ok_or(Error::Malformed(W))?,
                    items,
                }
            }
            "voices" => {
                let items = match cbor::get(m, "items") {
                    Some(Value::Array(a)) if a.len() <= MAX_VOICES => a
                        .iter()
                        .map(|i| {
                            let im = cbor::map(i, W)?;
                            Ok(VoiceItem {
                                id: cbor::req_text(im, "id", W)?,
                                name: capped_field(im, "name", MAX_VOICE_NAME, W)?,
                                lang: cbor::req_text(im, "lang", W)?,
                            })
                        })
                        .collect::<Result<_>>()?,
                    Some(Value::Array(a)) => return Err(Error::TooLarge(a.len())),
                    _ => return Err(Error::Malformed(W)),
                };
                Event::Voices {
                    items,
                    default: cbor::req_text(m, "default", W)?,
                }
            }
            "voice.lines" => Event::VoiceLines {
                wizard: u32_field(m, "wizard", W)?,
                lang: cbor::req_text(m, "lang", W)?,
                lines: match cbor::get(m, "lines") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .map(|l| match l {
                            Value::Text(s) if s.len() <= MAX_VOICE_LINE => Ok(s.clone()),
                            Value::Text(s) => Err(Error::TooLarge(s.len())),
                            _ => Err(Error::Malformed(W)),
                        })
                        .collect::<Result<_>>()?,
                    _ => return Err(Error::Malformed(W)),
                },
            },
            "voice.take" => Event::VoiceTake {
                wizard: u32_field(m, "wizard", W)?,
                line: u32_field(m, "line", W)?,
                ok: cbor::req_bool(m, "ok", W)?,
                reason: cbor::opt_text(m, "reason", W)?,
            },
            "voice.making" => Event::VoiceMaking {
                wizard: u32_field(m, "wizard", W)?,
            },
            "voice.done" => Event::VoiceDone {
                wizard: u32_field(m, "wizard", W)?,
                voice: cbor::req_text(m, "voice", W)?,
                name: capped_field(m, "name", MAX_VOICE_NAME, W)?,
            },
            "voice.failed" => Event::VoiceFailed {
                wizard: u32_field(m, "wizard", W)?,
                reason: cbor::req_text(m, "reason", W)?,
            },
            "voice.sample" => Event::VoiceSample {
                voice: cbor::req_text(m, "voice", W)?,
                wav: match cbor::get(m, "wav") {
                    Some(Value::Bytes(b)) if b.len() <= MAX_VOICE_SAMPLE => b.clone(),
                    Some(Value::Bytes(b)) => return Err(Error::TooLarge(b.len())),
                    _ => return Err(Error::Malformed(W)),
                },
            },
            "voice.error" => Event::VoiceError {
                op: cbor::req_text(m, "op", W)?,
                voice: cbor::req_text(m, "voice", W)?,
                reason: cbor::req_text(m, "reason", W)?,
            },
            "listen.info" => Event::ListenInfo {
                state: cbor::req_text(m, "state", W)?,
            },
            "listen.ready" => Event::ListenReady {
                listen: u32_field(m, "listen", W)?,
            },
            "listen.text" => Event::ListenText {
                listen: u32_field(m, "listen", W)?,
                text: cbor::req_text(m, "text", W)?,
                is_final: cbor::req_bool(m, "final", W)?,
            },
            "listen.error" => Event::ListenError {
                listen: u32_field(m, "listen", W)?,
                reason: cbor::req_text(m, "reason", W)?,
            },
            "agent.info" => {
                let options = match cbor::get(m, "options") {
                    Some(Value::Array(a)) if a.len() <= MAX_AGENT_OPTIONS => a
                        .iter()
                        .map(|o| {
                            let om = cbor::map(o, W)?;
                            Ok(AgentOption {
                                who: cbor::req_text(om, "who", W)?,
                                state: cbor::req_text(om, "state", W)?,
                                code: cbor::opt_text(om, "code", W)?,
                            })
                        })
                        .collect::<Result<_>>()?,
                    Some(Value::Array(a)) => return Err(Error::TooLarge(a.len())),
                    _ => return Err(Error::Malformed(W)),
                };
                Event::AgentInfo {
                    who: cbor::req_text(m, "who", W)?,
                    voice: cbor::req_text(m, "voice", W)?,
                    progress: cbor::opt_uint(m, "progress", W)?.map(|p| p.min(100) as u8),
                    options,
                    account: cbor::opt_text(m, "account", W)?,
                    model: cbor::opt_text(m, "model", W)?,
                    key: match cbor::get(m, "key") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(cbor::key32(v, W)?),
                    },
                    keeps: cbor::opt_bool(m, "keeps", W)?,
                }
            }
            "agent.link.info" => Event::AgentLinkInfo {
                state: cbor::req_text(m, "state", W)?,
                server: cbor::opt_text(m, "server", W)?,
                code: cbor::opt_text(m, "code", W)?,
            },
            "agent.sign_in.info" => Event::AgentSignInInfo {
                id: capped_field(m, "id", MAX_SIGN_IN_ID, W)?,
                state: cbor::req_text(m, "state", W)?,
                url: match cbor::get(m, "url") {
                    None => None,
                    Some(_) => Some(capped_field(m, "url", MAX_SIGN_IN_URL, W)?),
                },
                code: cbor::opt_text(m, "code", W)?,
                reason: cbor::opt_text(m, "reason", W)?,
            },
            "apps.info" => {
                let apps = match cbor::get(m, "apps") {
                    Some(Value::Array(a)) if a.len() <= MAX_APPS => a
                        .iter()
                        .map(|a| {
                            let am = cbor::map(a, W)?;
                            Ok(AppItem {
                                id: cbor::req_text(am, "id", W)?,
                                name: cbor::req_text(am, "name", W)?,
                                about: cbor::opt_text(am, "about", W)?,
                                team: cbor::req_text(am, "team", W)?,
                                state: cbor::req_text(am, "state", W)?,
                                arc: match cbor::get(am, "arc") {
                                    None | Some(Value::Null) => None,
                                    Some(v) => Some(cbor::key32(v, W)?),
                                },
                                on: match cbor::get(am, "on") {
                                    None | Some(Value::Null) => None,
                                    Some(Value::Array(on)) => Some(on.iter().map(|arc| cbor::key32(arc, W)).collect::<Result<_>>()?),
                                    Some(_) => return Err(Error::Malformed(W)),
                                },
                            })
                        })
                        .collect::<Result<_>>()?,
                    Some(Value::Array(a)) => return Err(Error::TooLarge(a.len())),
                    _ => return Err(Error::Malformed(W)),
                };
                Event::AppsInfo {
                    signed_in: cbor::req_bool(m, "signedIn", W)?,
                    apps,
                }
            }
            "apps.on" => {
                let apps = array(m, "apps", W)?;
                listed(apps.len())?;
                Event::AppsOn {
                    apps: apps
                        .iter()
                        .map(|a| {
                            let am = cbor::map(a, W)?;
                            Ok(AppName {
                                id: capped_field(am, "id", MAX_APP_ID, W)?,
                                name: capped_field(am, "name", MAX_APP_NAME, W)?,
                            })
                        })
                        .collect::<Result<_>>()?,
                }
            }
            "display.ack" => Event::DisplayAck {
                surface: u32_field(m, "surface", W)?,
                frame: u16_field(m, "frame", W)?,
                el: u16_field(m, "el", W)?,
                ok: cbor::req_bool(m, "ok", W)?,
                n: tap_number(m, W)?,
            },
            "pic.part" => {
                let (size, off) = (u32_field(m, "size", W)?, u32_field(m, "off", W)?);
                let Some(Value::Bytes(d)) = cbor::get(m, "d") else {
                    return Err(Error::Malformed(W));
                };
                pic_part(size, off, d.len())?;
                Event::PicPart {
                    id: u32_field(m, "id", W)?,
                    size,
                    off,
                    d: d.clone(),
                }
            }
            "pic.none" => Event::PicNone {
                id: u32_field(m, "id", W)?,
            },
            "pictures.web" => Event::PicturesWeb {
                on: cbor::req_bool(m, "on", W)?,
                at: cbor::req_uint(m, "at", W)?,
            },
            t => Event::Unknown(t.to_owned()),
        })
    }
}

/// How many parts a `pic.get` with this `n` gets: 1 to [`MAX_PIC_PARTS`].
pub fn pic_parts(n: u32) -> u32 {
    n.clamp(1, MAX_PIC_PARTS)
}

/// Checks a `pic.part`: inside its picture, and exactly 960 B unless it is the
/// picture's last one.
fn pic_part(size: u32, off: u32, len: usize) -> Result<()> {
    if len > MAX_PIC_PART {
        return Err(Error::TooLarge(len));
    }
    if size as usize > MAX_PIC {
        return Err(Error::TooLarge(size as usize));
    }
    let end = u64::from(off) + len as u64;
    if len == 0 || end > u64::from(size) || (len < MAX_PIC_PART && end < u64::from(size)) {
        return Err(Error::Malformed("pic.part"));
    }
    Ok(())
}

/// Checks the packets of a `listen.audio` by their sizes.
fn listen_packets(sizes: impl ExactSizeIterator<Item = usize>) -> Result<()> {
    if sizes.len() > MAX_LISTEN_PACKETS {
        return Err(Error::TooLarge(sizes.len()));
    }
    for size in sizes {
        if size > MAX_LISTEN_PACKET {
            return Err(Error::TooLarge(size));
        }
    }
    Ok(())
}

/// Checks the length of an ARC's own app list.
fn listed(n: usize) -> Result<()> {
    match n <= MAX_LISTED_APPS {
        true => Ok(()),
        false => Err(Error::TooLarge(n)),
    }
}

fn array<'a>(m: &'a [(Value, Value)], k: &str, what: &'static str) -> Result<&'a [Value]> {
    match cbor::get(m, k) {
        Some(Value::Array(a)) => Ok(a),
        _ => Err(Error::Malformed(what)),
    }
}

fn capped(s: &str, max: usize) -> Result<Value> {
    if s.len() > max {
        return Err(Error::TooLarge(s.len()));
    }
    Ok(text(s))
}

fn capped_field(m: &[(Value, Value)], k: &str, max: usize, what: &'static str) -> Result<String> {
    match cbor::get(m, k) {
        Some(Value::Text(s)) if s.len() <= max => Ok(s.clone()),
        Some(Value::Text(s)) => Err(Error::TooLarge(s.len())),
        _ => Err(Error::Malformed(what)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Amendments 34: `n` may be missing, 0 or too large, never something else.
    #[test]
    fn how_many_parts_a_pic_get_gets() {
        let get = |n: Option<Value>| {
            let mut m = vec![entry("t", text("pic.get")), entry("id", uint(1)), entry("off", uint(960))];
            m.extend(n.map(|n| entry("n", n)));
            Command::from_value(&Value::Map(m)).map(|c| match c {
                Command::PicGet { id: 1, off: 960, n } => pic_parts(n),
                c => panic!("{c:?}"),
            })
        };
        for (n, parts) in [(None, 1), (Some(0), 1), (Some(1), 1), (Some(8), 8), (Some(9), 8), (Some(u64::MAX), 8)] {
            assert_eq!(get(n.map(uint)).unwrap(), parts, "{n:?}");
        }
        assert!(get(Some(text("8"))).is_err());
        assert!(get(Some(Value::Integer((-1).into()))).is_err());
    }

    /// Amendments 34: a part is never empty, larger than 960 B, shorter unless
    /// it is the last one, outside its picture, or of a picture over 48 KB.
    #[test]
    fn a_part_stays_inside_its_picture() {
        let part = |size: u32, off: u32, len: usize| Event::PicPart {
            id: 1,
            size,
            off,
            d: vec![7; len],
        };
        for ok in [part(1, 0, 1), part(960, 0, 960), part(MAX_PIC as u32, MAX_PIC as u32 - 5, 5)] {
            let bytes = Sealed::Event(ok.clone()).encode().unwrap();
            assert_eq!(Sealed::decode(&bytes).unwrap(), Sealed::Event(ok));
        }
        for (size, off, len) in [
            (10, 0, 0),
            (10, 10, 1),
            (10, 8, 3),
            // Short, and not the last one.
            (10, 0, 9),
            (2000, 960, 959),
            (10, u32::MAX, 1),
            (2000, 0, 961),
            (MAX_PIC as u32 + 1, 0, 960),
        ] {
            assert!(part(size, off, len).to_value().is_err());
            let m = vec![
                entry("t", text("pic.part")),
                entry("id", uint(1)),
                entry("size", uint(size.into())),
                entry("off", uint(off.into())),
                entry("d", Value::Bytes(vec![7; len])),
            ];
            assert!(Event::from_value(&Value::Map(m)).is_err());
        }
    }

    /// Amendments 17: only `frame` may be missing, and a bad one is an error.
    #[test]
    fn a_tap_may_come_without_a_frame() {
        let decode = |keys: &[(&str, Value)]| {
            let mut m = vec![entry("t", text("display.tap"))];
            m.extend(keys.iter().map(|(k, v)| entry(k, v.clone())));
            let mut b = vec![TYPE_COMMAND];
            b.extend(cbor::to_bytes(&Value::Map(m)));
            (Sealed::decode(&b), b)
        };
        let (surface, el) = (("surface", uint(7)), ("el", uint(2)));
        let (got, bytes) = decode(&[surface.clone(), el.clone()]);
        let got = got.unwrap();
        assert_eq!(
            got,
            Sealed::Command(Command::DisplayTap {
                surface: 7,
                frame: None,
                el: 2,
                n: None
            })
        );
        assert_eq!(got.encode().unwrap(), bytes);
        for bad in [uint(65_536), text("1"), Value::Null] {
            assert!(decode(&[surface.clone(), ("frame", bad), el.clone()]).0.is_err());
        }
        assert!(decode(&[surface, ("frame", uint(1))]).0.is_err());
        assert!(decode(&[("frame", uint(1)), el]).0.is_err());
    }

    #[test]
    fn unknowns_are_ignored() {
        assert_eq!(Sealed::decode(&[0x7e, 1, 2]).unwrap(), Sealed::Unknown(0x7e));
        let mut b = vec![TYPE_EVENT];
        b.extend(cbor::to_bytes(&Value::Map(vec![
            entry("t", text("dance")),
            entry("x", uint(1)),
        ])));
        assert_eq!(
            Sealed::decode(&b).unwrap(),
            Sealed::Event(Event::Unknown("dance".into()))
        );
    }

    /// Amendments 26 both ways: one side is always older for a while.
    #[test]
    fn agent_link_between_old_and_new() {
        // To an older endpoint `agent.link` is what `agent.dance` is here:
        // ignored, never an error.
        for t in ["agent.dance", "agent.link.dance"] {
            let v = Value::Map(vec![entry("t", text(t))]);
            assert_eq!(Command::from_value(&v).unwrap(), Command::Unknown(t.into()));
            assert_eq!(Event::from_value(&v).unwrap(), Event::Unknown(t.into()));
        }
        // A newer side adds keys and states.
        let v = Value::Map(vec![entry("later", uint(1)), entry("t", text("agent.link"))]);
        assert_eq!(Command::from_value(&v).unwrap(), Command::AgentLink);
        let v = Value::Map(vec![entry("t", text("agent.link.info")), entry("later", uint(1)), entry("state", text("resting"))]);
        let info = Event::AgentLinkInfo { state: "resting".into(), server: None, code: None };
        assert_eq!(Event::from_value(&v).unwrap(), info);
    }

    /// Amendments 35: the caps hold on both sides, and the fullest list fits
    /// in one message.
    #[test]
    fn an_arcs_app_list_is_capped() {
        let app = |id: usize, name: usize| AppName { id: "i".repeat(id), name: "n".repeat(name) };
        let on = |apps: Vec<AppName>| Sealed::Event(Event::AppsOn { apps });
        let full = on(vec![app(MAX_APP_ID, MAX_APP_NAME); MAX_LISTED_APPS]);
        let bytes = full.encode().unwrap();
        assert!(bytes.len() < 3 * 1024, "{}", bytes.len());
        assert_eq!(Sealed::decode(&bytes).unwrap(), full);
        for bad in [vec![app(1, 1); MAX_LISTED_APPS + 1], vec![app(MAX_APP_ID + 1, 1)], vec![app(1, MAX_APP_NAME + 1)]] {
            assert!(matches!(on(bad).encode(), Err(Error::TooLarge(_))));
        }
        let decode = |t: &str, key: &str, value: Value| {
            let v = Value::Map(vec![entry("t", text(t)), entry("arc", Value::Bytes(vec![7; 32])), entry(key, value)]);
            (Command::from_value(&v), Event::from_value(&v))
        };
        let many = Value::Array(vec![text("a"); MAX_LISTED_APPS + 1]);
        let long = text(&"a".repeat(MAX_APP_ID + 1));
        for (t, key, value) in [("apps.choose", "ids", many), ("apps.choose", "ids", Value::Array(vec![long.clone()])), ("apps.open", "id", long)] {
            assert!(matches!(decode(t, key, value).0, Err(Error::TooLarge(_))), "{t}");
        }
        let long = Value::Map(vec![entry("id", text("a")), entry("name", text(&"a".repeat(MAX_APP_NAME + 1)))]);
        for apps in [vec![long.clone()], vec![long; MAX_LISTED_APPS + 1]] {
            assert!(matches!(decode("apps.on", "apps", Value::Array(apps)).1, Err(Error::TooLarge(_))));
        }
        assert!(decode("apps.choose", "ids", text("a")).0.is_err());
        assert!(decode("apps.choose", "ids", Value::Array(vec![uint(1)])).0.is_err());
    }

    #[test]
    fn any_key_order_and_extra_keys() {
        let v = Value::Map(vec![
            entry("turn", uint(7)),
            entry("zz", Value::Null),
            entry("t", text("talk.end")),
        ]);
        assert_eq!(Command::from_value(&v).unwrap(), Command::TalkEnd { turn: 7, frames: None });
        for (frames, read) in [(uint(170), Some(170)), (uint(70_000), None), (text("170"), None)] {
            let v = Value::Map(vec![entry("t", text("talk.end")), entry("turn", uint(7)), entry("frames", frames)]);
            assert_eq!(Command::from_value(&v).unwrap(), Command::TalkEnd { turn: 7, frames: read });
        }
    }

    #[test]
    fn text_cap() {
        let e = Event::Reply {
            turn: 1,
            text: "x".repeat(1001),
        };
        assert_eq!(Sealed::Event(e).encode(), Err(Error::TooLarge(1001)));
    }
}
