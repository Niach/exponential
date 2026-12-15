//! EXP-1858 (voice per agent c, `fixtures/voice-call.json`): SPEECH ON A
//! SERVER. The daemon is the call host of the agents that run on it,
//! headless: no microphone and no speakers, audio only over the call stream.
//!
//! WORKER. The same speech worker as the IDE (`exponential __speech-worker`,
//! `etalk::SpeechClient`; CrispASR is a pinned runtime download, nothing is
//! linked), but only while one of the member's agents runs here (`agents.list`
//! of the synced teams and the member's own Assistant, #EXP-2080; Runs on =
//! this device). It is PROBED once (no CUDA
//! driver = nothing downloads, `speech` missing at once; else the voice
//! downloads, loads and warms up), then exits: an idle server holds no GPU
//! memory. A ring brings it up again (the ring hides the load) and it exits
//! `serverIdleMs` after the last call.
//!
//! DOCTOR. The `speech` row (device-doctor.json) is the desktop's: ok once a
//! voice answered, off while it downloads, missing without a usable GPU,
//! error once it failed to load (or crashed [`MAX_CRASHES`] times in a row).
//! None while no agent runs here (callers then fall back, `callTarget`).
//!
//! CALL. A `call_ring` on the control socket: `voice.callHostTicket`
//! (naming this device) → `steer::call_host::connect`; the worker listens
//! (`Call`, remote) to the caller's stream; every `Said` goes into the
//! member's conversation with the agent (`sessions.send`, sealed with the
//! conversation's key); the agent's replies (the daemon's synced messages)
//! are spoken (`Speak`) and stream back (`SpeechAudio`). #EXP-1992: the call
//! itself runs on `etalk::call::host` (`hostCases`), the desktop app's call
//! host too: this file hands it the worker's, the link's and the server's
//! events and does what it answers; the rings, the probe, the idle exit, the
//! reply watch's reads and the network are this daemon's.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use coding::device_doctor::SpeechState;
use coding::sealing::{self, NewRootSeal, SealError};
use etalk::call::host::{CallHost, HostEffect, HostInput, HostReport, HostStart};
use etalk::call::{call_ring_random, VOICE_CALL};
use etalk::voice::{reply_to_speak, VoiceContext, VoiceMessage};

/// #EDE-69: a failed send is tried again this often, after this long
/// (doubling): a web deploy's 502, a timeout.
const SEND_RETRIES: u32 = 3;
const SEND_BACKOFF: Duration = Duration::from_millis(700);

/// #EDE-69: the voice's downloads go this long after the last agent moved
/// away (a quick move back downloads nothing again).
const FREE_AFTER: Duration = Duration::from_secs(60 * 60);
const FREE_RETRY: Duration = Duration::from_secs(60);

/// Crashes in a row before the voice is given up (the desktop's rule).
const MAX_CRASHES: u32 = 3;
/// How often the agents that run here are re-read.
const AGENTS_EVERY: Duration = Duration::from_secs(60);
/// The loop's tick (timers, the reply poll).
const TICK: Duration = Duration::from_millis(100);
/// The probe's call: it only fetches and loads the recognizer.
const PROBE_CALL: &str = "probe";
/// How often a running call looks for the agent's reply.
const REPLY_POLL: Duration = Duration::from_millis(300);

/// One agent that runs on this device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostedAgent {
    pub id: String,
    pub team_id: String,
}

/// The worker as the host drives it (`etalk::SpeechClient`; tests record).
pub trait Speech: Send {
    fn prepare(&self, voice: etalk::VoiceChoice);
    fn call(&self, id: &str, language: &str);
    /// EXP-1859: [`Self::call`] as a TURN call: the stream is heard as one
    /// wake turn that drops `phrase`.
    fn call_turn(&self, id: &str, language: &str, phrase: &str);
    fn call_audio(&self, id: &str, pcm: &[i16]);
    /// #EXP-1941: `ms` of the caller's audio were lost before the next audio.
    fn call_lost(&self, id: &str, ms: u32);
    fn call_mute(&self, id: &str, muted: bool);
    fn speak(&self, id: &str, text: &str);
    fn stop(&self);
    fn hangup(&self, id: &str);
    fn shutdown(&self);
    /// #EDE-69: no agent runs here any more: free the voice's downloads
    /// (GBs). `false` = the worker still runs: ask again.
    fn free(&self) -> bool;
    /// #EXP-2248: the running worker skips its download backoffs.
    fn retry(&self) {}
}

impl Speech for etalk::SpeechClient {
    fn prepare(&self, voice: etalk::VoiceChoice) {
        etalk::SpeechClient::prepare(self, voice);
    }
    fn call(&self, id: &str, language: &str) {
        // Remote: the audio comes only as CallAudio; a server never rings.
        etalk::SpeechClient::call(self, id, language, true, 0);
    }
    fn call_turn(&self, id: &str, language: &str, phrase: &str) {
        etalk::SpeechClient::call_for(self, id, language, true, 0, Some(phrase.to_string()));
    }
    fn call_audio(&self, id: &str, pcm: &[i16]) {
        etalk::SpeechClient::call_audio(self, id, pcm);
    }
    fn call_lost(&self, id: &str, ms: u32) {
        etalk::SpeechClient::call_lost(self, id, ms);
    }
    fn call_mute(&self, id: &str, muted: bool) {
        etalk::SpeechClient::call_mute(self, id, muted);
    }
    fn speak(&self, id: &str, text: &str) {
        etalk::SpeechClient::speak(self, id, text);
    }
    fn stop(&self) {
        etalk::SpeechClient::stop(self);
    }
    fn hangup(&self, id: &str) {
        etalk::SpeechClient::hangup(self, id);
    }
    fn shutdown(&self) {
        etalk::SpeechClient::shutdown(self);
    }
    fn free(&self) -> bool {
        self.free_unhosted()
    }
    fn retry(&self) {
        etalk::SpeechClient::retry(self);
    }
}

/// The caller's side of a call (`steer::call_host::CallHost`; tests record).
pub trait Link: Send {
    fn send_event(&self, event: serde_json::Value);
    fn send_speech(&self, pcm: Vec<i16>, rate: u32);
    fn flush(&self);
    fn end(&self);
}

impl Link for steer::call_host::CallHost {
    fn send_event(&self, event: serde_json::Value) {
        steer::call_host::CallHost::send_event(self, event);
    }
    fn send_speech(&self, pcm: Vec<i16>, rate: u32) {
        steer::call_host::CallHost::send_speech(self, pcm, rate);
    }
    fn flush(&self) {
        steer::call_host::CallHost::flush(self);
    }
    fn end(&self) {
        steer::call_host::CallHost::end(self);
    }
}

/// A ring the network side answered: the link is up and the call knows
/// whose voice it speaks with and where its words go.
pub struct Answered {
    pub call_id: String,
    pub agent: HostedAgent,
    pub link: Box<dyn Link>,
    /// The agent's own voice (its language, a local clip and its transcript).
    pub voice: etalk::VoiceChoice,
    /// The member's conversation with the agent (None = the first send makes
    /// it; #EXP-1941: a sealed call's key source resolves it, and may create
    /// it: [`Input::Root`] brings it).
    pub root: Option<String>,
    /// #EXP-1961: the call's own session (a child of `root`): utterances go
    /// there and its replies are spoken; None = the old path (the chat).
    /// #EXP-1981: a sealed call asks for it once [`Input::Root`] came.
    pub session: Option<String>,
}

/// #EXP-1982: a ring this host joins only to fail it (the caller's toast,
/// `code`), never listening: the `failed` goes once the caller is on the
/// line, then the hang-up.
pub struct Refused {
    pub call_id: String,
    pub link: Box<dyn Link>,
    pub code: &'static str,
}

/// What the network side made of a ring.
pub enum Answer {
    Call(Answered),
    Refuse(Refused),
}

/// What the host's loop reacts to.
pub enum Input {
    Agents(Vec<HostedAgent>),
    Settings(etalk::voice::VoiceSettings),
    Ring { call_id: String, agent_id: String },
    /// EXP-1859: a ring with `mode: turn`: a one-turn call that drops `phrase`.
    TurnRing { call_id: String, agent_id: String, phrase: String },
    Answered(Answered),
    /// #EXP-1982: a ring joined only to fail it.
    Refused(Refused),
    /// The network side gave up on a ring (logged, nothing to step).
    Unanswered { call_id: String },
    Worker(etalk::Event),
    Link { call_id: String, event: steer::call_host::CallHostEvent },
    /// A send answered: the conversation it went to.
    Sent { call_id: String, session_id: String },
    /// #EXP-1941: a sealed call's key source adopted this root (a first
    /// call's chat exists from here on): the first utterance goes into it.
    Root { call_id: String, root: String },
    /// #EXP-1981: `voice.callSession` answered a sealed call (asked once its
    /// root came; None = no call session: the chat takes the call).
    Session { call_id: String, session: Option<String> },
    /// #EXP-2120: an utterance could not be sealed (nothing left this
    /// device), #EXP-1982: the server refused it for good, or #EDE-69: it
    /// failed every try: its words are not stored, the call ends.
    Unstored { call_id: String },
    /// #EXP-2248: the owner's Retry on a failed model: probe again now.
    Retry,
    Stop,
}

/// What the host asks of the network (a thread each; tests record).
pub trait Net: Send {
    /// Answer `call_id`: the host ticket, the agent's voice, its conversation.
    fn answer(&self, call_id: String, agent_id: String);
    /// EXP-1859: [`Self::answer`] for a TURN call: no call session is asked for.
    fn answer_turn(&self, call_id: String, agent_id: String) {
        self.answer(call_id, agent_id);
    }
    /// Send `text` to the agent (`root` = its conversation, None = new;
    /// #EXP-1961 `session` = the call's own session, sealed with `root`'s key).
    /// EXP-1859: `key` = a turn call's one message (`turn_message_id`).
    fn send(&self, call_id: String, agent: HostedAgent, root: Option<String>, session: Option<String>, text: String, key: Option<String>);
    /// #EXP-1981: ask `voice.callSession` for a sealed call once its key
    /// source adopted the root; the answer comes back as [`Input::Session`].
    fn ask_call_session(&self, call_id: String, agent_id: String);
    /// #EXP-1961: the hang-up of a call with its own session.
    /// EXP-2110: `report` = what the host knows of the end.
    fn call_ended(&self, session: String, report: Option<HostReport>);
    /// The rows of `root` (opened), for the reply watch: EXP-1930 only those
    /// created at or after `since` (None = all, once at the answer).
    fn messages(&self, root: &str, since: Option<&str>) -> Vec<domain::rows::MessageRow>;
    /// #EDE-69: the agent works on `session` now (None = not synced here).
    fn working(&self, session: &str) -> Option<bool>;
}

/// The voice's state as the doctor reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Download {
    #[default]
    Idle,
    Running,
    /// EXP-1930: not up YET (a slow warm-up): probed again, never NoGpu.
    Slow,
    Failed,
    /// Crashed [`MAX_CRASHES`] times in a row: given up until a restart.
    Unavailable,
}

/// The `speech` row (None = no row): pure, the desktop's `speech_row`.
fn speech_row(hosting: bool, download: &Download, voices: Option<&[String]>) -> Option<SpeechState> {
    if !hosting {
        return None;
    }
    match download {
        Download::Unavailable => return Some(SpeechState::Failed),
        Download::Running | Download::Slow => return Some(SpeechState::Downloading),
        // EXP-1930: nothing stays loaded on a server: a voice that failed to
        // load is failed whatever answered before, until a probe answers.
        Download::Failed => return Some(SpeechState::Failed),
        _ => {}
    }
    Some(if voices?.is_empty() { SpeechState::NoGpu } else { SpeechState::Ready })
}

/// The running call: the call host and this daemon's share of it.
struct Call {
    call_id: String,
    agent: HostedAgent,
    link: Box<dyn Link>,
    language: String,
    /// #EXP-1992: the call itself (the worker's call id is its `id`).
    host: CallHost,
    root: Option<String>,
    /// Rows already looked at, and the instant older ones are history.
    seen: HashSet<String>,
    armed_at: String,
    polled: Instant,
}

/// The host: pure state + the worker, the link and the network behind
/// traits; [`spawn`] runs it on its own thread.
pub struct Host {
    speech: Box<dyn Speech>,
    net: Box<dyn Net>,
    agents: Vec<HostedAgent>,
    settings: etalk::voice::VoiceSettings,
    download: Download,
    /// #EXP-2248: the worker's sentence of the last failed download.
    download_error: Option<String>,
    /// #EXP-2308: the worker's reason for no usable GPU (the doctor's detail).
    no_gpu_reason: Option<String>,
    /// The languages the worker last reported (None = not yet).
    voices: Option<Vec<String>>,
    /// A worker runs (spawned by a request, not exited since).
    up: bool,
    /// The probe's Prepare went out (once per hosting spell).
    probed: bool,
    /// The recognizer loaded once (the probe call listened).
    ears: bool,
    crashes: u32,
    /// The probe runs again then (a failed download, a crash before it answered).
    retry_at: Option<Instant>,
    retries: u32,
    last_used: Instant,
    call: Option<Call>,
    /// #EXP-1941: the ring in work (one at a time: a forged ring costs
    /// nothing while a real one is answered).
    answering: Option<String>,
    /// EXP-1859: the ring in work is a TURN call's: its wake phrase.
    turn: Option<String>,
    /// #EXP-1941: a call id is answered once.
    answered: etalk::call::AnsweredCalls,
    /// #EXP-1981: a root its key source adopted before the answer was in
    /// (the call id, the root): the call takes it at the answer.
    early_root: Option<(String, String)>,
    /// #EXP-1982: the ring being refused, and when it is hung up anyway.
    refusing: Option<(Refused, Instant)>,
    born: Instant,
    counter: u64,
    idle_after: Duration,
    /// #EDE-69: no agent runs here (told once): when the downloads go.
    unhosted: bool,
    free_at: Option<Instant>,
}

impl Host {
    pub fn new(speech: Box<dyn Speech>, net: Box<dyn Net>, now: Instant) -> Self {
        Self {
            speech,
            net,
            agents: Vec::new(),
            settings: etalk::voice::VoiceSettings::default(),
            download: Download::Idle,
            download_error: None,
            no_gpu_reason: None,
            voices: None,
            up: false,
            probed: false,
            ears: false,
            crashes: 0,
            retry_at: None,
            retries: 0,
            last_used: now,
            call: None,
            answering: None,
            turn: None,
            answered: etalk::call::AnsweredCalls::default(),
            early_root: None,
            refusing: None,
            born: now,
            counter: 0,
            idle_after: Duration::from_millis(VOICE_CALL.constants.server_idle_ms),
            unhosted: false,
            free_at: None,
        }
    }

    /// The doctor's `speech` row.
    pub fn speech_state(&self) -> Option<SpeechState> {
        speech_row(!self.agents.is_empty(), &self.download, self.voices.as_deref())
    }

    /// #EXP-2308: the row with its no-GPU reason (the doctor report's input).
    fn speech_report(&self) -> Option<(SpeechState, Option<String>)> {
        let state = self.speech_state()?;
        Some((state, (state == SpeechState::NoGpu).then(|| self.no_gpu_reason.clone()).flatten()))
    }

    fn hosting(&self) -> bool {
        !self.agents.is_empty()
    }

    /// Probe again after 30 s, doubling up to 30 min.
    fn retry_later(&mut self, now: Instant) {
        let delay = Duration::from_secs(30u64 << self.retries.min(6)).min(Duration::from_secs(30 * 60));
        self.retries += 1;
        log::info!("[voice] the voice is tried again in {} s", delay.as_secs());
        self.retry_at = Some(now + delay);
    }

    fn probe(&mut self, now: Instant) {
        self.up = true;
        // EXP-1930: a probe is use: the idle exit never kills it.
        self.last_used = now;
        self.speech.prepare(etalk::VoiceChoice { language: self.settings.language().to_string(), ..Default::default() });
    }

    /// #EXP-2248: what the Models report reads of this host.
    pub fn models_live(&self) -> etalk::device_models::Live {
        etalk::device_models::Live {
            voice: self.hosting(),
            wake: false,
            no_gpu: self.speech_state() == Some(SpeechState::NoGpu),
            failure: matches!(self.download, Download::Failed | Download::Unavailable)
                .then(|| self.download_error.clone())
                .flatten(),
        }
    }

    /// #EXP-2248: the owner's Retry: a running worker skips its backoffs; a
    /// stopped one is probed again now (a crashed-out voice gets its
    /// chances back).
    fn retry_now(&mut self, now: Instant) {
        if !self.hosting() {
            return;
        }
        log::info!("[voice] Retry: the downloads start again now");
        self.retries = 0;
        if self.download == Download::Unavailable {
            self.crashes = 0;
            self.download = Download::Failed;
        }
        if self.up {
            self.speech.retry();
        } else {
            self.retry_at = Some(now);
        }
    }

    /// A worker that speaks: rings are answered (a downloading one too).
    fn answers(&self) -> bool {
        matches!(self.speech_state(), Some(SpeechState::Ready | SpeechState::Downloading))
    }

    pub fn handle(&mut self, input: Input, now: Instant) {
        match input {
            Input::Agents(agents) => self.on_agents(agents, now),
            Input::Settings(settings) => self.settings = settings,
            Input::Ring { call_id, agent_id } => self.on_ring(call_id, agent_id, None, now),
            Input::TurnRing { call_id, agent_id, phrase } => self.on_ring(call_id, agent_id, Some(phrase), now),
            Input::Answered(answered) => self.on_answered(answered, now),
            Input::Refused(refused) => self.on_refused(refused, now),
            Input::Unstored { call_id } => self.on_unstored(&call_id, now),
            Input::Unanswered { call_id } => {
                log::info!("[voice] call {call_id}: not answered here");
                if self.answering.take_if(|answering| *answering == call_id).is_some() {
                    self.turn = None;
                }
            }
            Input::Root { call_id, root } => self.on_root(&call_id, root, now),
            Input::Session { call_id, session } => self.on_session(&call_id, session, now),
            Input::Worker(event) => self.on_worker(event, now),
            Input::Link { call_id, event } => self.on_link(&call_id, event, now),
            Input::Sent { call_id, session_id } => {
                if let Some(call) = self.call.as_mut().filter(|call| call.call_id == call_id) {
                    call.root.get_or_insert(session_id);
                }
            }
            Input::Retry => self.retry_now(now),
            Input::Stop => {
                if let Some((refused, _)) = self.refusing.take() {
                    refused.link.end();
                }
                self.call_input(HostInput::Fail { code: "dropped".into() }, now);
                self.speech.shutdown();
                self.up = false;
            }
        }
    }

    fn on_agents(&mut self, agents: Vec<HostedAgent>, now: Instant) {
        // A daemon restarted after the last agent left frees them too.
        if agents.is_empty() != self.unhosted {
            self.unhosted = agents.is_empty();
            self.free_at = self.unhosted.then(|| now + FREE_AFTER);
        }
        if agents == self.agents {
            return;
        }
        let was = self.hosting();
        if agents.is_empty() {
            log::info!("[voice] no agent runs here any more: the speech worker stops");
        } else if !was {
            log::info!("[voice] {} agent(s) run here: probing the voice", agents.len());
        }
        self.agents = agents;
        if !self.hosting() {
            self.call_input(HostInput::Fail { code: "unavailable".into() }, now);
            self.speech.shutdown();
            self.up = false;
            self.probed = false;
            self.retry_at = None;
            return;
        }
        if !self.probed {
            // The probe: download (only with a GPU driver), load, warm up;
            // the worker exits once it answered (`Voices`).
            self.probed = true;
            self.crashes = 0;
            if self.download == Download::Unavailable {
                self.download = Download::Idle;
            }
            self.probe(now);
        }
    }

    fn on_ring(&mut self, call_id: String, agent_id: String, turn: Option<String>, now: Instant) {
        if self.call.is_some() || !self.answers() {
            log::info!("[voice] call {call_id}: not answered here (busy or no voice)");
            return;
        }
        // #EXP-1941: one ring in work at a time, and one call id once.
        if let Some(answering) = self.answering.as_deref() {
            log::info!("[voice] call {call_id}: not answered here ({answering} is being answered)");
            return;
        }
        if self.answered.answered(&call_id, self.ms(now)) {
            log::warn!("[voice] call {call_id}: this call id was answered before; the ring is dropped");
            return;
        }
        self.answering = Some(call_id.clone());
        if !self.agents.iter().any(|agent| agent.id == agent_id) {
            // The list lags a Runs on move by up to a minute: the network
            // side re-reads the agent and refuses one that runs elsewhere.
            log::info!("[voice] call {call_id}: {agent_id} is not (yet) known to run here");
        }
        // EXP-1859: a turn call's ring: no call session, one turn.
        self.turn = turn;
        if self.turn.is_some() {
            self.net.answer_turn(call_id, agent_id);
        } else {
            self.net.answer(call_id, agent_id);
        }
    }

    fn ms(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.born).as_millis() as u64
    }

    /// The rows of `root` there now are history: the newest one's instant
    /// arms the reply watch (the server's clock, never this machine's).
    fn history(&self, root: &str) -> (HashSet<String>, Option<String>) {
        let mut seen = HashSet::new();
        let mut armed_at: Option<(i64, String)> = None;
        for row in self.net.messages(root, None) {
            if let Some(at) = row.created_at.as_deref().and_then(|at| etalk::voice::parse_instant(at).map(|ms| (ms, at.to_string()))) {
                if armed_at.as_ref().is_none_or(|(mark, _)| at.0 > *mark) {
                    armed_at = Some(at);
                }
            }
            seen.insert(row.id);
        }
        (seen, armed_at.map(|(_, at)| at))
    }

    /// #EXP-1941: the root a sealed call adopted, before anything is said.
    /// #EXP-1981: from here on the chat exists (a first call's too): the
    /// call's own session is asked as a clear call asks it at the answer.
    fn on_root(&mut self, call_id: &str, root: String, now: Instant) {
        if self.call.is_none() && self.answering.as_deref() == Some(call_id) {
            // Adopted before the answer was in: the call takes it then.
            self.early_root = Some((call_id.to_string(), root));
            return;
        }
        if !self.call.as_ref().is_some_and(|call| call.call_id == call_id && call.root.is_none()) {
            return;
        }
        let (seen, armed_at) = self.history(&root);
        let at = self.ms(now);
        let Some(call) = self.call.as_mut() else { return };
        call.seen.extend(seen);
        if let Some(armed_at) = armed_at {
            call.armed_at = armed_at;
        }
        call.root = Some(root);
        // EXP-1859: a turn call has no session of its own: the chat takes it.
        if call.host.session().is_none() && !call.host.session_pending() && !call.host.is_turn() {
            // Nothing to do yet: the answer comes as `Input::Session`.
            let _ = call.host.handle(HostInput::SessionAsked, at);
            let (call_id, agent_id) = (call.call_id.clone(), call.agent.id.clone());
            self.net.ask_call_session(call_id, agent_id);
        }
    }

    /// #EXP-1981: a sealed call's session answered. Its rows there now are
    /// history and the reply watch follows it, as in a clear call; None =
    /// the chat takes the call (a held `ready` goes at once). A call that
    /// ended meanwhile tells its session the hang-up.
    fn on_session(&mut self, call_id: &str, session: Option<String>, now: Instant) {
        if !self.call.as_ref().is_some_and(|call| call.call_id == call_id) {
            for effect in CallHost::session_after_end(call_id, session) {
                if let HostEffect::CallEnded { session } = effect {
                    self.net.call_ended(session, None);
                }
            }
            return;
        }
        if !self.call.as_ref().is_some_and(|call| call.host.session_pending()) {
            return;
        }
        if let Some((seen, armed_at)) = session.as_deref().map(|session| self.history(session)) {
            if let Some(call) = self.call.as_mut() {
                call.seen.extend(seen);
                if let Some(armed_at) = armed_at {
                    call.armed_at = armed_at;
                }
            }
        }
        // What was said meanwhile goes where its answer is read.
        self.call_input(HostInput::Session { session }, now);
    }

    /// #EXP-1982: a ring joined only to fail it: nothing warms up or
    /// listens; `failed` goes once the caller is on the line ([`Self::on_link`]),
    /// a caller that never joins is hung up after the relay's ring (`tick`).
    fn on_refused(&mut self, refused: Refused, now: Instant) {
        self.answering.take_if(|answering| *answering == refused.call_id);
        // It got its ticket: this call id is not answered again.
        self.answered.note(&refused.call_id, self.ms(now));
        log::warn!("[voice] call {}: refused ({}): the chat is end-to-end encrypted and this host has no key holder", refused.call_id, refused.code);
        if let Some((old, _)) = self.refusing.take() {
            old.link.end();
        }
        self.refusing = Some((refused, now + Duration::from_millis(VOICE_CALL.constants.ring_timeout_ms)));
    }

    /// #EXP-1982: the refused ring's caller is on the line (or gone).
    fn on_refusing_link(&mut self, event: steer::call_host::CallHostEvent) {
        use steer::call_host::CallHostEvent;
        match event {
            CallHostEvent::Ready => {
                if let Some((refused, _)) = self.refusing.take() {
                    refused.link.send_event(serde_json::json!({ "t": "failed", "code": refused.code }));
                    refused.link.end();
                }
            }
            CallHostEvent::Ended { .. } | CallHostEvent::Dropped(_) => self.refusing = None,
            _ => {}
        }
    }

    /// #EXP-1982: an utterance that can never be stored ends the call.
    fn on_unstored(&mut self, call_id: &str, now: Instant) {
        if self.call.as_ref().is_some_and(|call| call.call_id == call_id) {
            self.call_input(HostInput::Unstorable, now);
        }
    }

    fn on_answered(&mut self, answered: Answered, now: Instant) {
        // EXP-1859: the ring in work was a turn call's.
        let turn = if self.answering.take_if(|answering| *answering == answered.call_id).is_some() { self.turn.take() } else { None };
        // It got its ticket: this call id is not answered again.
        self.answered.note(&answered.call_id, self.ms(now));
        if self.call.is_some() {
            // EXP-1859: a turn's caller hears it itself (a reason-less end is silent).
            if turn.is_some() {
                answered.link.send_event(serde_json::json!({ "t": "failed", "code": "busy" }));
            }
            answered.link.end();
            return;
        }
        self.counter += 1;
        let id = format!("call-{}", self.counter);
        let language = if answered.voice.language.is_empty() { self.settings.language().to_string() } else { answered.voice.language.clone() };
        // The agent's own voice at once (the warm-up). #EXP-1941: the
        // worker's CALL starts at `Ready` (`on_link`), when the caller is on
        // the line: nothing is heard or said before both ends proved the key.
        self.up = true;
        self.speech.prepare(etalk::VoiceChoice { language: language.clone(), ..answered.voice });
        let (seen, armed_at) = answered.session.as_deref().or(answered.root.as_deref()).map(|root| self.history(root)).unwrap_or_default();
        // FEED-276: its clip was fetched before the answer (`clip_file`): the voice is in.
        let host = CallHost::new(HostStart {
            id,
            call_id: Some(answered.call_id.clone()),
            language: language.clone(),
            remote: true,
            random: call_ring_random(),
            device: String::new(),
            fallback: false,
            // EXP-1859: a turn call's utterance goes into the chat.
            session: answered.session.filter(|_| turn.is_none()),
            voice: etalk::call::CallVoice::None,
            turn: turn.clone(),
        });
        log::info!(
            "[voice] call {}: answered for agent {} ({language}{})",
            answered.call_id,
            answered.agent.id,
            if turn.is_some() { ", one turn" } else { "" }
        );
        self.call = Some(Call {
            call_id: answered.call_id,
            agent: answered.agent,
            link: answered.link,
            language,
            host,
            root: answered.root,
            seen,
            armed_at: armed_at.unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string()),
            polled: now,
        });
        self.last_used = now;
        if let Some((call_id, root)) = self.early_root.take() {
            self.on_root(&call_id, root, now);
        }
    }

    /// #EXP-1992: one input to the running call's host, and what it answers.
    fn call_input(&mut self, input: HostInput, now: Instant) {
        let at = self.ms(now);
        let Some(call) = self.call.as_mut() else { return };
        let effects = call.host.handle(input, at);
        self.apply(effects, now);
    }

    /// What the call's host answered, done here in order: the worker, the
    /// caller's link, the server. An ended call is gone.
    fn apply(&mut self, effects: Vec<HostEffect>, now: Instant) {
        let Some(call) = self.call.as_ref() else { return };
        for effect in effects {
            match effect {
                HostEffect::Event { event } => call.link.send_event(event),
                HostEffect::Flush => call.link.flush(),
                HostEffect::Listen { id, language, turn: Some(phrase), .. } => self.speech.call_turn(&id, &language, &phrase),
                HostEffect::Listen { id, language, .. } => self.speech.call(&id, &language),
                HostEffect::Mute { id, muted } => self.speech.call_mute(&id, muted),
                HostEffect::Speak { id, text } => self.speech.speak(&id, &text),
                HostEffect::Stop => self.speech.stop(),
                HostEffect::Hangup { id } => self.speech.hangup(&id),
                HostEffect::End => call.link.end(),
                HostEffect::Send { text, session } => {
                    let key = call.host.is_turn().then(|| etalk::call::turn_message_id(&call.call_id));
                    self.net.send(call.call_id.clone(), call.agent.clone(), call.root.clone(), session, text, key);
                }
                HostEffect::CallEnded { session } => self.net.call_ended(session, call.host.report().cloned()),
                // A server has no screen: the caller got the code.
                HostEffect::Toast { .. } => {}
            }
        }
        if call.host.ended() {
            self.call = None;
            self.last_used = now;
        }
    }

    fn on_link(&mut self, call_id: &str, event: steer::call_host::CallHostEvent, now: Instant) {
        use steer::call_host::CallHostEvent;
        if self.refusing.as_ref().is_some_and(|(refused, _)| refused.call_id == call_id) {
            return self.on_refusing_link(event);
        }
        let Some(id) = self.call.as_ref().filter(|call| call.call_id == call_id).map(|call| call.host.id().to_string()) else { return };
        match event {
            CallHostEvent::Ready => {
                log::info!("[voice] call {call_id}: the caller is on the line");
                self.call_input(HostInput::Begin, now);
            }
            CallHostEvent::Audio(pcm) => self.speech.call_audio(&id, &pcm),
            // Question 9: the worker knows where an utterance begins and ends.
            CallHostEvent::Lost { ms } => self.speech.call_lost(&id, ms),
            CallHostEvent::Mute(muted) => self.call_input(HostInput::Mute { muted }, now),
            CallHostEvent::Ended { reason } => self.call_input(HostInput::HungUp { reason }, now),
            CallHostEvent::Dropped(reason) => {
                log::warn!("[voice] call {call_id}: the stream dropped: {reason}");
                self.call_input(HostInput::Fail { code: "dropped".into() }, now);
            }
        }
    }

    fn on_worker(&mut self, event: etalk::Event, now: Instant) {
        let before = self.speech_state();
        let current = self.call.as_ref().map(|call| call.host.id().to_string());
        let call_owns = |id: &str| current.as_deref() == Some(id);
        match event {
            etalk::Event::Downloading { .. } => self.download = Download::Running,
            // Before the first `Voices` it is not spoken for yet (no flap to
            // no row); after it, it is the recognizer's download ending.
            etalk::Event::ModelReady => {
                if self.voices.is_some() && self.download == Download::Running {
                    self.download = Download::Idle;
                }
            }
            // EXP-1930: a slow warm-up (or backing off after one): the empty
            // `Voices` that follows is "not yet", never "no usable GPU".
            etalk::Event::VoiceRetry { .. } => {
                if self.download != Download::Failed {
                    self.download = Download::Slow;
                }
            }
            etalk::Event::NoGpu { reason } => {
                log::info!("[voice] no usable GPU: {reason}");
                self.no_gpu_reason = Some(reason);
            }
            etalk::Event::Voices { voices } => {
                if !voices.is_empty() {
                    self.no_gpu_reason = None;
                }
                // A failed download (or a slow warm-up) settles as no voices:
                // it is not "no GPU".
                let failed = matches!(self.download, Download::Failed | Download::Slow) && voices.is_empty();
                // EXP-1930: a call whose voice did not come up is unavailable,
                // never a mute call (a server loads its voice for the call).
                if voices.is_empty() && self.call.is_some() {
                    log::warn!("[voice] the voice did not load for the call");
                    self.call_input(HostInput::Fail { code: "unavailable".into() }, now);
                }
                if !failed {
                    self.download = Download::Idle;
                    if voices.is_empty() && self.voices.as_ref().is_none_or(|known| !known.is_empty()) {
                        log::info!("[voice] no usable GPU here: calls fall back to a desktop");
                    }
                    self.voices = Some(voices);
                    self.retries = 0;
                }
                // The probe answered. A voice here: the recognizer is
                // fetched and loaded too (a probe call), so the first ring
                // never waits for a download; then (or with no GPU at once)
                // the worker exits: an idle server holds no voice.
                let speaks = self.voices.as_ref().is_some_and(|voices| !voices.is_empty());
                if self.call.is_none() && self.up {
                    if speaks && !self.ears {
                        self.last_used = now;
                        self.speech.call(PROBE_CALL, self.settings.language());
                    } else {
                        self.speech.shutdown();
                        self.up = false;
                    }
                }
                if failed {
                    self.retry_later(now);
                }
            }
            etalk::Event::DownloadFailed { error } => {
                log::warn!("[voice] the voice download failed: {error}");
                self.download = Download::Failed;
                self.download_error = Some(error);
            }
            etalk::Event::CallListening { id } if id == PROBE_CALL => {
                self.ears = true;
                self.speech.hangup(PROBE_CALL);
                if self.call.is_none() {
                    self.speech.shutdown();
                    self.up = false;
                }
            }
            etalk::Event::ListenFailed { id, reason, detail } if id == PROBE_CALL && !matches!(reason, etalk::ListenFailure::Downloading) => {
                log::warn!("[voice] the recognizer did not load: {detail}");
                self.ears = true;
                self.speech.hangup(PROBE_CALL);
                if self.call.is_none() {
                    self.speech.shutdown();
                    self.up = false;
                }
            }
            etalk::Event::CallListening { id } if call_owns(&id) => {
                self.call_input(HostInput::Listening, now);
                // #EXP-1961: `ready` waits for the agent's opening line;
                // #EXP-1981: a sealed call's session still asked, too.
                if self.call.as_ref().is_some_and(|call| call.host.awaits_opening()) {
                    self.watch_replies(now);
                }
            }
            etalk::Event::Level { id, level, .. } if call_owns(&id) => self.call_input(HostInput::Level { level }, now),
            etalk::Event::Partial { id, text } if call_owns(&id) => self.call_input(HostInput::Partial { text }, now),
            etalk::Event::SpeechStarted { id } if call_owns(&id) => self.call_input(HostInput::SpeechStarted, now),
            etalk::Event::Said { id, text } if call_owns(&id) => self.call_input(HostInput::Said { text }, now),
            // EXP-1859: a turn call heard only the phrase.
            etalk::Event::Empty { id } if call_owns(&id) => self.call_input(HostInput::Empty, now),
            etalk::Event::SpeechAudio { pcm, rate, .. } => {
                let Some(call) = self.call.as_ref() else { return };
                if let Ok(samples) = etalk::decode_pcm(&pcm) {
                    call.link.send_speech(samples, rate);
                }
            }
            etalk::Event::Finished { id, stopped } => {
                if !stopped {
                    self.crashes = 0;
                }
                self.call_input(HostInput::Spoken { id }, now);
            }
            etalk::Event::Failed { id, error } => {
                log::warn!("[voice] not spoken: {error}");
                // EXP-1930: an opening line that cannot be spoken fails the call.
                self.call_input(HostInput::NotSpoken { id }, now);
            }
            etalk::Event::ListenFailed { reason: etalk::ListenFailure::Downloading, .. } => {}
            etalk::Event::ListenFailed { id, reason, detail } if call_owns(&id) => {
                log::warn!("[voice] the call could not listen: {detail}");
                self.call_input(HostInput::ListenFailed { reason }, now);
            }
            etalk::Event::Exited { code, signal } => {
                self.up = false;
                // #ERR-29: the dead ends are errors (GlitchTip events), their
                // text fixed so they group; the worker's crash is its own. A
                // worker that never started or was stopped with the daemon
                // has said so itself.
                if self.call.is_some() {
                    if etalk::crashed(code, signal) {
                        log::error!("[voice] the speech worker exited during a call");
                    } else {
                        log::warn!("[voice] the speech worker exited during a call");
                    }
                    self.call_input(HostInput::Fail { code: "dropped".into() }, now);
                }
                if self.download == Download::Running {
                    self.download = Download::Idle;
                }
                self.crashes += 1;
                if self.crashes >= MAX_CRASHES && self.download != Download::Unavailable {
                    log::warn!("[voice] the speech worker crashed {} times in a row; giving up until a restart", self.crashes);
                    log::error!("[voice] the speech worker kept crashing; voice given up until a restart");
                    self.download = Download::Unavailable;
                } else if self.voices.is_none() {
                    // The probe never answered: it runs again later.
                    self.retry_later(now);
                }
            }
            _ => {}
        }
        if self.speech_state() != before {
            log::info!("[voice] speech: {:?}", self.speech_state());
        }
    }

    /// The loop's tick: the call's timers (the ring, the give-up, the mic
    /// check, the opening wait), the reply watch and the idle exit.
    pub fn tick(&mut self, now: Instant) {
        if self.refusing.as_ref().is_some_and(|(_, until)| now >= *until) {
            if let Some((refused, _)) = self.refusing.take() {
                log::info!("[voice] call {}: the refused caller never joined: hung up", refused.call_id);
                refused.link.end();
            }
        }
        if self.call.is_none() && !self.up && self.hosting() && self.download != Download::Unavailable && self.retry_at.is_some_and(|at| now >= at) {
            self.retry_at = None;
            self.download = Download::Idle;
            self.probe(now);
        }
        if self.free_at.is_some_and(|at| now >= at) {
            self.free_at = (!self.speech.free()).then(|| now + FREE_RETRY);
        }
        let Some(call) = self.call.as_ref() else {
            if self.up && self.voices.is_some() && self.download != Download::Running && now.duration_since(self.last_used) >= self.idle_after {
                log::info!("[voice] idle for {} s: the speech worker exits", self.idle_after.as_secs());
                self.speech.shutdown();
                self.up = false;
            }
            return;
        };
        // #EXP-1941: the ring's clock starts when the caller is on the line
        // (`Ready`). Before it nothing may leave: a `rang` stepped then would
        // never reach a sealing caller, which would ring for ever.
        if !call.host.begun() {
            return;
        }
        self.call_input(HostInput::Tick, now);
        if self.call.as_ref().is_some_and(|call| now.duration_since(call.polled) >= REPLY_POLL) {
            self.watch_replies(now);
        }
        self.last_used = now;
    }

    /// The agent's newest new reply in the call's conversation goes to the
    /// call's host (said, or during the ring its opening line).
    fn watch_replies(&mut self, now: Instant) {
        let Some(call) = self.call.as_mut() else { return };
        call.polled = now;
        // #EXP-1981: while its session is asked, the chat's rows are not the
        // call's (a first call's chat answering its own brief).
        if call.host.session_pending() {
            return;
        }
        let Some(root) = call.host.session().map(str::to_string).or_else(|| call.root.clone()) else { return };
        // #EDE-69: a turn that ends with nothing to say: it listens again.
        let working = self.net.working(&root);
        // EXP-1930: only the call's own rows, never the whole conversation.
        let rows = self.net.messages(&root, Some(&call.armed_at));
        // #EXP-2142: a row whose key is not here yet is looked at again, never
        // taken as seen (nor its placeholder said).
        let fresh: Vec<domain::rows::MessageRow> = rows
            .into_iter()
            .filter(|row| row.body.as_deref() != Some(coding::sealing::LOCKED_TEXT) && call.seen.insert(row.id.clone()))
            .collect();
        if let Some(working) = working {
            self.call_input(HostInput::Working { working }, now);
        }
        let Some(call) = self.call.as_ref().filter(|_| !fresh.is_empty()) else { return };
        let voices: Vec<&str> = self.voices.iter().flatten().map(String::as_str).collect();
        let context = VoiceContext {
            agent_session_id: Some(&root),
            is_voice_device: true,
            voice_turn: true,
            language: &call.language,
            voices: &voices,
            armed_at: &call.armed_at,
            meeting: false,
        };
        // #EXP-2076 (chat-express.json `plainProseCases`): the call says and
        // captions an agent row's PROSE only, never an Express block's raw.
        let prose: Vec<Option<String>> = fresh.iter().map(spoken_prose).collect();
        let Some((id, text)) = reply_to_speak(
            fresh.iter().zip(&prose).map(|(row, prose)| (row.id.as_str(), VoiceMessage { body: prose.as_deref().or(row.body.as_deref()), ..message(row) })),
            &context,
        ) else {
            return;
        };
        self.call_input(HostInput::Reply { id, text }, now);
    }
}

/// #EXP-2076: an agent row's body as Voice reads it (the IDE's
/// `talk_host::spoken_prose`): its pure prose when it holds an Express block;
/// `None` = the body as it is.
fn spoken_prose(row: &domain::rows::MessageRow) -> Option<String> {
    let body = row.body.as_deref()?;
    (row.author_kind.as_deref() == Some("agent") && domain::chat_express::has_express_block(body))
        .then(|| domain::chat_express::plain_prose(body))
}

/// A synced row as the speak rule reads it.
fn message(row: &domain::rows::MessageRow) -> VoiceMessage<'_> {
    VoiceMessage {
        author_kind: row.author_kind.as_deref(),
        body: row.body.as_deref(),
        has_card: row.card.is_some(),
        author_session_id: row.author_session_id.as_deref(),
        session_id: Some(row.session_id.as_str()),
        created_at: row.created_at.as_deref(),
    }
}

// ---------------------------------------------------------------------------
// The daemon's wiring: the thread, the worker, the relay and the server.

/// What the daemon hands the host.
pub struct Deps {
    pub trpc: Arc<api::TrpcClient>,
    pub runtime: Arc<steer::SteerRuntime>,
    pub data_dir: PathBuf,
    pub device_id: String,
    /// The synced teams (the agents of each are read).
    pub teams: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    /// The synced message rows of a session (opened), created at or after
    /// the instant when one is given.
    pub messages: Arc<dyn Fn(&str, Option<&str>) -> Vec<domain::rows::MessageRow> + Send + Sync>,
    /// #EDE-69: a synced session's `busy`.
    pub working: Arc<dyn Fn(&str) -> Option<bool> + Send + Sync>,
    /// Raised when the `speech` row changed (the next beat carries it).
    pub beat_soon: Arc<AtomicBool>,
    /// #EXP-1941: this install's node: its key holder gives a sealed call
    /// its key (None = no P2P here: such a daemon advertises no `call-seal`).
    pub node: Option<steer::enet::InstallNode>,
}

/// The handle the daemon keeps: ring, settings, the doctor row, stop.
#[derive(Clone)]
pub struct VoiceHost {
    tx: flume::Sender<Input>,
    speech: Arc<Mutex<Option<(SpeechState, Option<String>)>>>,
}

impl VoiceHost {
    /// A `call_ring`; EXP-1859: `turn` = its `mode: turn` with the wake phrase.
    pub fn ring(&self, call_id: String, agent_id: String, turn: Option<String>) {
        let _ = self.tx.send(match turn {
            Some(phrase) => Input::TurnRing { call_id, agent_id, phrase },
            None => Input::Ring { call_id, agent_id },
        });
    }

    pub fn settings(&self, settings: etalk::voice::VoiceSettings) {
        let _ = self.tx.send(Input::Settings(settings));
    }

    /// The `speech` row for the next doctor report (none = no row).
    pub fn add_doctor(&self, doctor: &mut coding::device_doctor::DeviceDoctor) {
        if let Some((state, reason)) = &*self.speech.lock().unwrap_or_else(|poison| poison.into_inner()) {
            coding::device_doctor::add_speech(doctor, *state, reason.as_deref());
        }
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Input::Stop);
    }
}

struct DaemonNet {
    deps: Arc<Deps>,
    tx: flume::Sender<Input>,
}

/// What one utterance's send asks of the server and the key holder (tests
/// fake it).
trait UtteranceWire {
    /// `sessions.sendTarget`: the member's conversation with the agent now
    /// (a clear tree and a named key are noted, [`note_target`]).
    fn target(&self, agent_id: &str) -> Result<Option<String>, String>;
    /// `text` sealed with the tree's current key (created, asked for or
    /// waited for as for any writer). `ClearTree` = plaintext is its wire.
    fn seal(&self, root: &str, text: &str) -> Result<String, SealError>;
    /// A fresh tree key for the conversation the send creates.
    fn new_root(&self) -> Result<NewRootSeal, SealError>;
    /// The root a [`Self::new_root`] key keyed: its secret is kept.
    fn adopt(&self, root: &str, seal: &NewRootSeal);
    /// EXP-1859: the chat's key as the server has it: (epoch, public key).
    fn stored_key(&self, agent_id: &str) -> Option<(u32, String)>;
    fn send(&self, input: &api::sessions::SendInput) -> Result<api::sessions::SendOutput, api::ApiError>;
    /// The wait before a failed send is tried again.
    fn pause(&self, wait: Duration) {
        std::thread::sleep(wait);
    }
}

struct DaemonWire<'a>(&'a Deps);

impl UtteranceWire for DaemonWire<'_> {
    fn target(&self, agent_id: &str) -> Result<Option<String>, String> {
        let target = api::sessions::send_target(&self.0.trpc, Some(agent_id), None).map_err(|err| err.to_string())?;
        note_target(&target);
        Ok(target.root_id)
    }

    fn seal(&self, root: &str, text: &str) -> Result<String, SealError> {
        sealing::seal_body_for_tree(root, text)
    }

    fn new_root(&self) -> Result<NewRootSeal, SealError> {
        // A holder still coming up is waited for (`clearTree.holderWaitMs`).
        sealing::sealer()?;
        let node = self.0.node.as_ref().ok_or(SealError::NoService)?;
        node.new_root_seal(Some(&self.0.device_id)).map_err(SealError::NoKey)
    }

    fn adopt(&self, root: &str, seal: &NewRootSeal) {
        match sealing::service() {
            Some(service) => service.adopt(root, seal),
            None => sealing::adopt_new_root(root, seal),
        }
    }

    fn stored_key(&self, agent_id: &str) -> Option<(u32, String)> {
        let target = api::sessions::send_target(&self.0.trpc, Some(agent_id), None).ok()?;
        note_target(&target);
        Some((target.epoch?, target.public_key?))
    }

    fn send(&self, input: &api::sessions::SendInput) -> Result<api::sessions::SendOutput, api::ApiError> {
        api::sessions::send(&self.0.trpc, input)
    }
}

/// #EDE-97: a clear conversation this daemon has not synced yet.
fn note_target(target: &api::sessions::SendTarget) {
    if let Some(root) = target.root_id.as_deref().filter(|_| target.clear_tree) {
        sealing::note_clear_tree(root);
    }
}

/// One utterance as it may leave this device.
struct UtteranceSend {
    input: api::sessions::SendInput,
    /// A new conversation's key, adopted once the send names its root.
    seal: Option<NewRootSeal>,
    /// Plaintext: the wire of a clear tree, and of nothing else.
    plain: bool,
}

/// #EXP-2120 (voice-call.json `utteranceCases`, sealed-content.json
/// `clearTree.sealErrorCases`): the send of one utterance, or why it may not
/// leave. Into a known conversation it is sealed at SEND time with the
/// tree's current key; a first send (no conversation yet) takes its key
/// inline; a clear tree takes plaintext. Every other seal error is the
/// answer: there is NO plaintext fallback.
fn seal_utterance(wire: &dyn UtteranceWire, agent: &HostedAgent, root: Option<&str>, session: Option<&str>, text: &str) -> Result<UtteranceSend, SealError> {
    let Some(root) = root else {
        let seal = wire.new_root()?;
        let public = sealing::public_key_from_b64(&seal.public_key).map_err(|err| SealError::Invalid(err.to_string()))?;
        let body = enet_core::sealed::seal_body(&public, seal.epoch, text).map_err(|err| SealError::Invalid(err.to_string()))?;
        let input = api::sessions::SendInput {
            team_id: Some(agent.team_id.clone()),
            agent_id: Some(agent.id.clone()),
            text: Some(body),
            seal: Some(seal.send_seal()),
            ..Default::default()
        };
        return Ok(UtteranceSend { input, seal: Some(seal), plain: false });
    };
    let sealed = wire.seal(root, text);
    let (body, plain) = match sealed {
        Ok(body) => (body, false),
        Err(err) if sealing::seal_error_wire(&err) == sealing::SendWire::Plain => (text.to_string(), true),
        Err(err) => return Err(err),
    };
    // The call's own session is in the chat's tree: the chat's key.
    Ok(UtteranceSend { input: api::sessions::SendInput::message(session.unwrap_or(root), &body, Vec::new()), seal: None, plain })
}

/// The server refused a send for good (a 4xx that is no retry).
fn refused_for_good(err: &api::ApiError) -> bool {
    matches!(err, api::ApiError::Http { status, .. } if (400..500).contains(status) && !matches!(*status, 401 | 408 | 429))
}

/// What became of one utterance's send.
#[derive(Debug, PartialEq, Eq)]
enum Delivered {
    /// Stored in this session (the conversation, new or known).
    Sent(String),
    /// #EXP-2120: it could not be sealed (nothing left this device), or
    /// #EXP-1982: it was refused for good: the call ends.
    Unstored,
    /// Failed otherwise, [`SEND_RETRIES`] tries later (#EDE-69): the call
    /// ends, a caller never waits for an answer to words that are gone.
    Failed,
}

/// One utterance to the agent: sealed into a known conversation (`root`,
/// the call's own `session` in its tree), or into the one the server names
/// now, or with a new one's key inline. #EXP-2013: a first send the server
/// refused may have raced the chat's first message: the target is read again
/// and, named, the words go sealed into it once more before the call ends.
fn deliver_utterance(wire: &dyn UtteranceWire, call_id: &str, agent: &HostedAgent, root: Option<&str>, session: Option<&str>, text: &str, key: Option<&str>) -> Delivered {
    let mut retried = false;
    loop {
        let named = match root {
            Some(root) => Some(root.to_string()),
            None => match wire.target(&agent.id) {
                Ok(found) => found,
                Err(err) if retried => {
                    log::warn!("[voice] call {call_id}: the conversation could not be read again: {err}");
                    return Delivered::Unstored;
                }
                // Not fatal: a new conversation's key rides inline, sealed either way.
                Err(err) => {
                    log::warn!("[voice] call {call_id}: the conversation could not be read: {err}");
                    None
                }
            },
        };
        if retried && named.is_none() {
            return Delivered::Unstored;
        }
        let UtteranceSend { mut input, seal, plain } = match seal_utterance(wire, agent, named.as_deref(), session, text) {
            Ok(send) => send,
            Err(err) => {
                log::warn!("[voice] call {call_id}: the utterance was not sent: it could not be encrypted ({err}). Nothing left this device; the call ends");
                return Delivered::Unstored;
            }
        };
        // #EDE-69: a try that was stored and whose answer got lost is not
        // stored twice (the same seal, too).
        input.client_message_id = Some(key.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string));
        let mut tries = 0;
        let sent = loop {
            match wire.send(&input) {
                Err(err) if !refused_for_good(&err) && tries < SEND_RETRIES => {
                    log::warn!("[voice] call {call_id}: the send failed, tried again: {err}");
                    wire.pause(SEND_BACKOFF * (1 << tries));
                    tries += 1;
                }
                sent => break sent,
            }
        };
        let err = match sent {
            Ok(out) => {
                // EXP-1859: a keyed send may be answered with the row the other
                // end stored: the chat then has ITS key, never this one.
                let other = |seal: &NewRootSeal| {
                    key.is_some() && wire.stored_key(&agent.id).is_some_and(|(epoch, public)| epoch == seal.epoch && public != seal.public_key)
                };
                if let Some(seal) = seal.filter(|seal| !other(seal)) {
                    wire.adopt(&out.session_id, &seal);
                }
                return Delivered::Sent(out.session_id);
            }
            Err(err) => err,
        };
        if !refused_for_good(&err) || (root.is_some() && !plain) {
            log::warn!("[voice] call {call_id}: the send failed: {err}");
            return Delivered::Failed;
        }
        log::warn!("[voice] call {call_id}: the send was refused: {err}");
        if root.is_some() || retried {
            // #EXP-1982: words that can never be stored end the call.
            return Delivered::Unstored;
        }
        retried = true;
    }
}

impl DaemonNet {
    /// A ring's network half on its own thread ([`answer_ring`]).
    fn answer_ring(&self, call_id: String, agent_id: String, turn: bool) {
        let (ring, tx) = (DaemonNet { deps: Arc::clone(&self.deps), tx: self.tx.clone() }, self.tx.clone());
        let _ = std::thread::Builder::new().name("voice-answer".into()).spawn(move || {
            match answer_ring(&ring, &call_id, &agent_id, turn) {
                Ok(Answer::Call(answered)) => {
                    let _ = tx.send(Input::Answered(answered));
                }
                Ok(Answer::Refuse(refused)) => {
                    let _ = tx.send(Input::Refused(refused));
                }
                Err(err) => {
                    log::warn!("[voice] call {call_id}: {err}");
                    let _ = tx.send(Input::Unanswered { call_id });
                }
            }
        });
    }
}

impl Net for DaemonNet {
    fn answer(&self, call_id: String, agent_id: String) {
        self.answer_ring(call_id, agent_id, false);
    }

    fn answer_turn(&self, call_id: String, agent_id: String) {
        self.answer_ring(call_id, agent_id, true);
    }

    fn send(&self, call_id: String, agent: HostedAgent, root: Option<String>, session: Option<String>, text: String, key: Option<String>) {
        let (deps, tx) = (Arc::clone(&self.deps), self.tx.clone());
        let _ = std::thread::Builder::new().name("voice-send".into()).spawn(move || {
            let wire = DaemonWire(&deps);
            let input = match deliver_utterance(&wire, &call_id, &agent, root.as_deref(), session.as_deref(), &text, key.as_deref()) {
                Delivered::Sent(session_id) => Input::Sent { call_id, session_id },
                Delivered::Unstored | Delivered::Failed => Input::Unstored { call_id },
            };
            let _ = tx.send(input);
        });
    }

    fn messages(&self, root: &str, since: Option<&str>) -> Vec<domain::rows::MessageRow> {
        (self.deps.messages)(root, since)
    }

    fn working(&self, session: &str) -> Option<bool> {
        (self.deps.working)(session)
    }

    fn ask_call_session(&self, call_id: String, agent_id: String) {
        let (net, tx) = (DaemonNet { deps: Arc::clone(&self.deps), tx: self.tx.clone() }, self.tx.clone());
        let _ = std::thread::Builder::new().name("voice-session".into()).spawn(move || {
            let session = Ring::call_session(&net, &agent_id, &call_id);
            let _ = tx.send(Input::Session { call_id, session });
        });
    }

    fn call_ended(&self, session: String, report: Option<HostReport>) {
        let report = report.and_then(|report| serde_json::to_value(report).ok());
        let deps = Arc::clone(&self.deps);
        let _ = std::thread::Builder::new().name("voice-ended".into()).spawn(move || {
            if let Err(err) = api::voice::voice_call_ended(&deps.trpc, &session, report.as_ref()) {
                log::warn!("[voice] the call's end did not reach the server: {err}");
            }
        });
    }
}

/// The member's conversation with the agent as the server names it now.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chat {
    root: String,
    /// #EDE-97: a clear tree, the only one that takes plaintext.
    clear: bool,
}

/// What a ring asks of the server and the relay, in the order it is asked.
trait Ring {
    fn device_id(&self) -> &str;
    /// `voice.callHostTicket`, naming this device and the ring's agent.
    fn ticket(&self, call_id: &str, agent_id: &str) -> Result<api::voice::CallTicket, String>;
    fn agent(&self, agent_id: &str) -> Result<api::agents::Agent, String>;
    fn voice(&self, agent: &api::agents::Agent) -> etalk::VoiceChoice;
    /// The member's conversation with the agent (a clear call).
    fn chat(&self, agent_id: &str) -> Result<Option<Chat>, String>;
    /// #EXP-1982: this process has a key holder (or one is about to run):
    /// it can write into an encrypted chat.
    fn seals(&self) -> bool;
    /// #EXP-1961: the call's own session (None = the chat takes the call).
    fn call_session(&self, agent_id: &str, call_id: &str) -> Option<String>;
    /// The call host socket, in the mode the ticket names.
    fn connect(&self, call_id: &str, agent_id: &str, ticket: api::voice::CallTicket) -> Box<dyn Link>;
}

/// The ring's network half. #EXP-1941: the host ticket FIRST, naming this
/// device and the ring's agent: the relay writes the ring, and only the
/// server's answer vouches for its call id and its agent. A ring the server
/// refuses reads nothing more (no agent, no voice clip, no conversation).
/// Then the agent (it must run HERE), its voice, and the socket in the mode
/// the ticket names. A sealed call's conversation is its key source's.
#[cfg(test)]
fn answer(ring: &dyn Ring, call_id: &str, agent_id: &str) -> Result<Answer, String> {
    answer_ring(ring, call_id, agent_id, false)
}

/// [`answer`]; EXP-1859: `turn` = a turn call: it has no session of its own.
fn answer_ring(ring: &dyn Ring, call_id: &str, agent_id: &str, turn: bool) -> Result<Answer, String> {
    let ticket = ring.ticket(call_id, agent_id)?;
    let agent = ring.agent(agent_id)?;
    if agent.device_id.as_deref() != Some(ring.device_id()) {
        return Err(format!("{agent_id} does not run here"));
    }
    let voice = ring.voice(&agent);
    // A sealed call's conversation is its key source's (it may create it).
    let chat = if ticket.seal { None } else { ring.chat(agent_id)? };
    // #EXP-1982, #EXP-2120: a clear call on a host with no key holder could
    // store none of its words outside a clear tree (no chat yet included):
    // refused at the ring, never listening (the caller's toast: "{device}
    // couldn't get its voice ready").
    if !ticket.seal && !chat.as_ref().is_some_and(|chat| chat.clear) && !ring.seals() {
        return Ok(Answer::Refuse(Refused { call_id: call_id.to_string(), link: ring.connect(call_id, agent_id, ticket), code: "unavailable" }));
    }
    let root = chat.map(|chat| chat.root);
    // #EXP-1961: the call's own session, started while it rings; no chat yet
    // = the old path. #EXP-1981: a sealed call asks once its key source
    // adopted the root (`Host::on_root`).
    let session = match root.as_deref() {
        Some(_) if !turn => ring.call_session(agent_id, call_id),
        _ => None,
    };
    Ok(Answer::Call(Answered {
        call_id: call_id.to_string(),
        agent: HostedAgent { id: agent.id.clone(), team_id: agent.team_id.clone() },
        link: ring.connect(call_id, agent_id, ticket),
        voice,
        root,
        session,
    }))
}

impl Ring for DaemonNet {
    fn device_id(&self) -> &str {
        &self.deps.device_id
    }

    fn ticket(&self, call_id: &str, agent_id: &str) -> Result<api::voice::CallTicket, String> {
        // #FEED-268: how long the ring waited for its ticket (the relay
        // gives up on a ring nobody joins in `ringTimeoutMs`).
        let asked = Instant::now();
        let ticket = api::voice::voice_call_host_ticket_for(&self.deps.trpc, call_id, &self.deps.device_id, agent_id).map_err(|err| format!("the call host ticket was refused: {err}"))?;
        log::info!("[voice] call {call_id}: the host ticket came after {} ms (sealed {})", asked.elapsed().as_millis(), ticket.seal);
        Ok(ticket)
    }

    fn agent(&self, agent_id: &str) -> Result<api::agents::Agent, String> {
        api::agents::get(&self.deps.trpc, agent_id).map_err(|err| format!("the agent could not be read: {err}"))
    }

    fn voice(&self, agent: &api::agents::Agent) -> etalk::VoiceChoice {
        agent_voice(&self.deps, agent)
    }

    fn chat(&self, agent_id: &str) -> Result<Option<Chat>, String> {
        let target = api::sessions::send_target(&self.deps.trpc, Some(agent_id), None).map_err(|err| format!("the conversation could not be read: {err}"))?;
        note_target(&target);
        Ok(target.root_id.map(|root| Chat { root, clear: target.clear_tree }))
    }

    fn seals(&self) -> bool {
        !sealing::key_holder_missing()
    }

    fn call_session(&self, agent_id: &str, call_id: &str) -> Option<String> {
        match api::voice::voice_call_session(&self.deps.trpc, agent_id, Some(call_id)) {
            Ok(session) => session.map(|session| session.session_id),
            Err(err) => {
                log::info!("[voice] call {call_id}: no call session ({err}): the chat takes the call");
                None
            }
        }
    }

    fn connect(&self, call_id: &str, agent_id: &str, ticket: api::voice::CallTicket) -> Box<dyn Link> {
        let (events, id) = (self.tx.clone(), call_id.to_string());
        // Told `seal`: the sealed wire only. Its key source is this install's
        // key holder; without a node there is none and the call ends `no_key`.
        let sealing = ticket.seal.then(|| {
            let (roots, root_call) = (self.tx.clone(), call_id.to_string());
            let keys: Arc<dyn steer::call_keys::CallKeySource> = match self.deps.node.clone() {
                Some(node) => Arc::new(steer::call_keys::HostKeys {
                    ops: Arc::new(steer::call_keys::InstallKeyOps { trpc: Arc::clone(&self.deps.trpc), node }),
                    call_id: call_id.to_string(),
                    agent_id: agent_id.to_string(),
                    device_id: self.deps.device_id.clone(),
                    adopted: Some(Arc::new(move |root| {
                        let _ = roots.send(Input::Root { call_id: root_call.clone(), root });
                    })),
                }),
                None => Arc::new(steer::call_keys::FixedKeySource { key: None, delay: Duration::ZERO }),
            };
            steer::call_keys::CallSealing { call_id: call_id.to_string(), agent_id: agent_id.to_string(), device_id: self.deps.device_id.clone(), caller_target: None, keys }
        });
        Box::new(steer::call_host::connect_sealed(&self.deps.runtime, ticket.url, call_id, sealing, move |event| {
            let _ = events.send(Input::Link { call_id: id.clone(), event });
        }))
    }
}

/// #EXP-1847: the agent's own voice here: its language, its uploaded clip
/// (fetched once into `{data_dir}/voice-clips/{clipId}.wav`) with its
/// transcript; none = the built-in voice.
fn agent_voice(deps: &Deps, agent: &api::agents::Agent) -> etalk::VoiceChoice {
    let voice = domain::agent_settings::AgentVoice::from_value(agent.voice.as_ref());
    let language = voice.language.clone().filter(|language| !language.is_empty()).unwrap_or_default();
    let clip = voice.clip_id.as_deref().filter(|id| !id.is_empty()).and_then(|id| clip_file(deps, id));
    match clip {
        Some(file) => etalk::VoiceChoice { language, file: file.to_string_lossy().into_owned(), transcript: voice.transcript.unwrap_or_default() },
        None => etalk::VoiceChoice { language, ..Default::default() },
    }
}

/// The clip's local copy, fetched on first use (None = it failed: the
/// built-in voice speaks). FEED-276 (voice-call.json `hostVoice`): the
/// fetch runs before the call is joined and the worker is prepared with the
/// clip before its `Call`, so the call's `ready` includes the agent's own
/// voice; it is bounded by `hostVoice.waitMs` (under the relay's
/// `ringTimeoutMs`), after which the built-in voice speaks, logged.
fn clip_file(deps: &Deps, clip_id: &str) -> Option<PathBuf> {
    let safe = clip_id.len() <= 64 && clip_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !safe {
        return None;
    }
    let dir = deps.data_dir.join("voice-clips");
    let file = dir.join(format!("{clip_id}.wav"));
    if file.is_file() {
        return Some(file);
    }
    let fetched = deps
        .trpc
        .get_bytes_within(&format!("/api/attachments/{clip_id}"), Duration::from_millis(VOICE_CALL.host_voice.wait_ms))
        .map_err(|err| err.to_string())
        .and_then(|(bytes, _)| {
            std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
            let part = dir.join(format!("{clip_id}.wav.part"));
            std::fs::write(&part, &bytes).map_err(|err| err.to_string())?;
            std::fs::rename(&part, &file).map_err(|err| err.to_string())
        });
    match fetched {
        Ok(()) => Some(file),
        Err(err) => {
            log::warn!("[voice] voice clip {clip_id} could not be fetched; the built-in voice speaks: {err}");
            None
        }
    }
}

/// The agents whose Runs on is this device: the synced teams' and the
/// member's own Assistant.
fn hosted_agents(trpc: &api::TrpcClient, teams: &[String], device_id: &str) -> Option<Vec<HostedAgent>> {
    hosted_from(
        teams,
        device_id,
        |team_id| api::agents::list(trpc, team_id),
        || own_assistant(|| api::voice::voice_assistant_id(trpc), |id| api::agents::get(trpc, id)),
    )
}

/// The member's own Assistant, READ only (#EXP-2080): `voice.get` names it
/// and `agents.get` reads it. Never `agents.ensureAssistant`: that creates
/// one on first use, and a daemon is never the client that creates a
/// member's Assistant (NEW-99: its device is a desktop). None yet = `None`:
/// nothing is asked further, nothing is hosted.
fn own_assistant(
    named: impl Fn() -> Result<Option<String>, api::ApiError>,
    get: impl Fn(&str) -> Result<api::agents::Agent, api::ApiError>,
) -> Result<Option<api::agents::Agent>, api::ApiError> {
    match named()? {
        Some(id) => get(&id).map(Some),
        None => Ok(None),
    }
}

/// The agents that run on `device_id` as the server names them: every synced
/// team's list, and the member's own Assistant (#EXP-2080: after the move,
/// #EXP-1984, it lives in their personal team, never a synced one, and no
/// team's list names it; before the move it is a row of a team's list too:
/// one entry per agent). `None` = a read did not reach the server (the last
/// answer stands). A server that REFUSES the Assistant ask, or answers it
/// in a shape this build cannot read (an older one), hosts the teams' agents
/// as before.
fn hosted_from(
    teams: &[String],
    device_id: &str,
    list: impl Fn(&str) -> Result<Vec<api::agents::Agent>, api::ApiError>,
    assistant: impl Fn() -> Result<Option<api::agents::Agent>, api::ApiError>,
) -> Option<Vec<HostedAgent>> {
    let mut hosted = Vec::new();
    for team_id in teams {
        hosted.extend(hosted_of(&list(team_id).ok()?, device_id));
    }
    match assistant() {
        Ok(assistant) => hosted.extend(hosted_of(assistant.as_slice(), device_id)),
        Err(api::ApiError::Transport { .. } | api::ApiError::Unauthorized | api::ApiError::UpgradeRequired) => return None,
        Err(err) => log::debug!("[voice] the Assistant was not named ({err}): the teams' agents only"),
    }
    hosted.sort_by(|a, b| a.id.cmp(&b.id));
    hosted.dedup_by(|a, b| a.id == b.id);
    Some(hosted)
}

/// Pure: the agents among `agents` that run on `device_id`.
fn hosted_of(agents: &[api::agents::Agent], device_id: &str) -> Vec<HostedAgent> {
    agents
        .iter()
        .filter(|agent| agent.device_id.as_deref() == Some(device_id))
        .map(|agent| HostedAgent { id: agent.id.clone(), team_id: agent.team_id.clone() })
        .collect()
}

/// Start the host on its own thread. The worker is this executable
/// (`__speech-worker`); nothing runs until an agent runs here.
pub fn spawn(deps: Deps) -> Option<VoiceHost> {
    let exe = std::env::current_exe().ok()?;
    let deps = Arc::new(deps);
    let (tx, rx) = flume::unbounded::<Input>();
    let events = tx.clone();
    let client = etalk::SpeechClient::new(exe, deps.data_dir.clone(), move |event| {
        let _ = events.send(Input::Worker(event));
    });
    let net = DaemonNet { deps: Arc::clone(&deps), tx: tx.clone() };
    let speech = Arc::new(Mutex::new(None));
    let handle = VoiceHost { tx: tx.clone(), speech: Arc::clone(&speech) };
    let agents_tx = tx.clone();
    let agents_deps = Arc::clone(&deps);
    let stopped = Arc::new(AtomicBool::new(false));
    let agents_stopped = Arc::clone(&stopped);
    // The agents that run here, read off the loop (a request per team, and
    // the Assistant's two reads).
    let _ = std::thread::Builder::new().name("voice-agents".into()).spawn(move || {
        while !agents_stopped.load(Ordering::SeqCst) {
            if let Some(agents) = hosted_agents(&agents_deps.trpc, &(agents_deps.teams)(), &agents_deps.device_id) {
                if agents_tx.send(Input::Agents(agents)).is_err() {
                    break;
                }
            }
            let until = Instant::now() + AGENTS_EVERY;
            while Instant::now() < until && !agents_stopped.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
    let beat_soon = Arc::clone(&deps.beat_soon);
    // #EXP-2248: a Models Retry reaches the loop (only while it hosts).
    let retry_tx = tx.clone();
    etalk::device_models::set_retry(move || {
        if !etalk::device_models::live().voice {
            return Err("Voice is off on this device, so it downloads nothing.".into());
        }
        retry_tx.send(Input::Retry).map_err(|_| "The voice host stopped.".to_string())
    });
    std::thread::Builder::new()
        .name("voice-host".into())
        .spawn(move || {
            let mut host = Host::new(Box::new(client), Box::new(net), Instant::now());
            loop {
                match rx.recv_timeout(TICK) {
                    Ok(Input::Stop) => {
                        host.handle(Input::Stop, Instant::now());
                        stopped.store(true, Ordering::SeqCst);
                        break;
                    }
                    Ok(input) => host.handle(input, Instant::now()),
                    Err(flume::RecvTimeoutError::Timeout) => {}
                    Err(flume::RecvTimeoutError::Disconnected) => break,
                }
                host.tick(Instant::now());
                // #EXP-2248: the Models report's live half (a change beats).
                let live = host.models_live();
                if etalk::device_models::live() != live {
                    etalk::device_models::set_live(live);
                    beat_soon.store(true, Ordering::SeqCst);
                }
                let state = host.speech_report();
                let mut shown = speech.lock().unwrap_or_else(|poison| poison.into_inner());
                if *shown != state {
                    *shown = state;
                    beat_soon.store(true, Ordering::SeqCst);
                }
            }
        })
        .ok()?;
    Some(handle)
}

#[cfg(test)]
mod tests;
