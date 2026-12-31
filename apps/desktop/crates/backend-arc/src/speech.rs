//! Speech for a voice turn: STT of the ARC's mic, TTS of the reply.
//!
//! [`Speech`] is what the [`crate::hub::Hub`] drives; its answers come back
//! as [`SpeechEvent`]s on the hub's input. [`EtalkSpeech`] is etalk's
//! speech worker (the host binary re-run as `__speech-worker`, CrispASR and
//! the voice as pinned runtime downloads) in its remote-call mode: the mic
//! goes in as call audio, every finished utterance comes back as `Said`,
//! the reply is spoken into the same call and streams back as
//! `SpeechAudio`. Nothing plays or records on this machine.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_voice::Lang;

/// How a reply is spoken (#ARC-19): its language and the voice cloned for
/// it (`None` = etalk's built-in voice of the language).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakAs {
    pub lang: Lang,
    pub voice: Option<VoiceRef>,
}

/// A stored voice's reference clip (absolute path) and its exact words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRef {
    pub wav: PathBuf,
    pub text: String,
}

impl SpeakAs {
    fn choice(&self) -> etalk::VoiceChoice {
        etalk::VoiceChoice {
            language: self.lang.code().to_string(),
            file: self
                .voice
                .as_ref()
                .map(|v| v.wav.to_string_lossy().into_owned())
                .unwrap_or_default(),
            transcript: self.voice.as_ref().map(|v| v.text.clone()).unwrap_or_default(),
        }
    }
}

/// What the hub asks of speech. Calls never block.
pub trait Speech: Send {
    /// Whether this machine has a recognizer at all.
    fn hears(&self) -> bool {
        true
    }
    /// A turn starts: open a recognizer for its audio; `hint` = the
    /// language it is most likely in (the recognizer hears both).
    fn begin(&mut self, turn: u32, hint: Lang);
    /// 16 kHz mono mic PCM of `turn`.
    fn audio(&mut self, turn: u32, pcm: &[i16]);
    /// Whether the last answer was spoken, for `arcd doctor`: why not, or
    /// `None` = to its end.
    fn told(&mut self, _unspoken: Option<&str>) {}
    /// Speech listens to `turn` now ([`SpeechEvent::Listening`]): it gets
    /// the sound it could not take before.
    fn listening(&mut self, _turn: u32) {}
    /// The ARC released the button: flush the open utterance, then say
    /// [`SpeechEvent::Flushed`].
    fn finish(&mut self, turn: u32);
    /// Say `text` for `turn` (into its call) as `how`; audio comes as
    /// [`SpeechEvent::Audio`], then [`SpeechEvent::Spoken`] or
    /// [`SpeechEvent::Unspoken`].
    fn speak(&mut self, turn: u32, text: &str, how: &SpeakAs);
    /// Drop `turn`: no more events for it (a cancel, a barge-in).
    fn end(&mut self, turn: u32);
    /// Whether what listening needs is on this computer already; `false` =
    /// the first thing to do is to fetch it.
    fn fetched(&self) -> bool {
        true
    }
    /// The next [`Self::begin`] tries again whatever failed before.
    fn retry(&mut self) {}
    /// Tell this computer's own screens that it can't hear, and why; `None`
    /// = it can, or may again. (The reason also goes to paired devices that
    /// subscribe to `speech`.)
    fn deaf(&mut self, _why: Option<&str>) {}
    /// The person asked there to try again, since [`Self::deaf`].
    fn asked_again(&self) -> bool {
        false
    }
}

/// What speech answers.
#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    /// One finished utterance of `turn`'s mic (several per turn possible).
    Heard { turn: u32, text: String },
    /// Reply audio of `turn` at `rate`.
    Audio { turn: u32, pcm: Vec<i16>, rate: u32 },
    /// An utterance of `turn`'s mic is open: speech started, not said yet.
    Open { turn: u32 },
    /// All of `turn`'s sound up to [`Speech::finish`] is heard: no more words
    /// of it come.
    Flushed { turn: u32 },
    /// Speech listens to `turn`'s call: the recognizer is loaded (a model
    /// download waited for). Until then nothing of the turn is heard.
    Listening { turn: u32 },
    /// `turn`'s reply was spoken to the end (or could not be).
    Spoken { turn: u32 },
    /// A download of what speech needs makes progress.
    Coming,
    /// Speech can't run here (no GPU, a failed download): replies are
    /// text only; `reason` goes to the doctor. `deaf` = it can't hear
    /// either (the recognizer failed, the worker ended).
    Unavailable { reason: String, deaf: bool },
    /// #ARC-46: `turn`'s reply was not spoken, or broke off, and why. The ARC
    /// has it as text.
    Unspoken { turn: u32, why: String },
}

/// Delivers speech (and agent) events to the hub, from any thread.
pub type Emit<E> = Arc<dyn Fn(E) + Send + Sync>;

/// Silence pushed after `talk.end` so the recognizer closes the utterance.
const FLUSH_MS: usize = 800;

/// etalk's speech worker.
pub struct EtalkSpeech {
    client: etalk::SpeechClient,
    emit: Emit<SpeechEvent>,
    /// The voice to warm up with.
    first: etalk::VoiceChoice,
    /// [`UNSPOKEN_FILE`].
    unspoken: PathBuf,
    /// The voice prepared last (a new one is prepared before a reply);
    /// `None` = not yet: a first download is the recognizer's, the voice's
    /// follows once it hears.
    prepared: Option<etalk::VoiceChoice>,
    /// The worker died: the next one has no voice prepared.
    died: Arc<AtomicBool>,
    bring_up: Arc<Mutex<BringUp>>,
    /// Call id → turn, shared with the worker's event callback.
    calls: Arc<Mutex<HashMap<String, u32>>>,
    /// The turn the recognizer does not listen to yet, and its sound so far:
    /// the worker drops a call's audio until it listens (#ARC-40). `true` =
    /// it is all of it.
    held: Option<(u32, Vec<i16>, bool)>,
    machine_dir: PathBuf,
    /// [`DEAF_FILE`] of this backend, and whether it was written.
    deaf: PathBuf,
    told: bool,
    /// A part of Windows was missing when it was written.
    lacks: bool,
}

/// Whether bringing the voice up ends the worker, and hearing with it (a
/// graphics card that lacks an operation, a virtual one for example).
#[derive(Default)]
struct BringUp {
    /// The worker was asked for the voice and hasn't answered yet.
    asked: bool,
    /// Workers in a row that ended so, and the last one's end.
    crashes: u32,
    last: Option<Instant>,
}

/// After [`VOICE_CRASHES`] the voice is left alone this long.
const VOICE_PAUSE: Duration = Duration::from_secs(3600);
/// One crash may be bad luck (no graphics memory for a moment).
const VOICE_CRASHES: u32 = 2;

impl BringUp {
    fn on(&mut self, event: &etalk::Event, now: Instant) {
        match event {
            etalk::Event::Voices { voices } => {
                self.asked = false;
                if !voices.is_empty() {
                    self.crashes = 0;
                }
            }
            etalk::Event::SpeechAudio { .. } => (self.asked, self.crashes) = (false, 0),
            etalk::Event::Exited { .. } if std::mem::take(&mut self.asked) => {
                self.crashes += 1;
                self.last = Some(now);
                if self.crashes >= VOICE_CRASHES {
                    log::warn!("arc: the voice ends the speech worker; answers are text for now");
                }
            }
            _ => {}
        }
    }

    fn paused(&self, now: Instant) -> bool {
        self.crashes >= VOICE_CRASHES && self.last.is_some_and(|at| now.saturating_duration_since(at) < VOICE_PAUSE)
    }
}

/// The most sound kept for a recognizer that still loads.
const MAX_HELD: usize = crate::audio::RATE as usize * 60;

fn call_id(turn: u32) -> String {
    format!("arc-turn-{turn}")
}

fn reply_id(turn: u32) -> String {
    format!("arc-reply-{turn}")
}

/// The turn of a call id (never a reply's).
fn call_turn(id: &str) -> Option<u32> {
    id.strip_prefix("arc-turn-")?.parse().ok()
}

fn turn_of(id: &str) -> Option<u32> {
    id.strip_prefix("arc-turn-")
        .or_else(|| id.strip_prefix("arc-reply-"))?
        .parse()
        .ok()
}

impl EtalkSpeech {
    /// `exe` = this binary (it must answer `__speech-worker`); `data_dir`
    /// keeps the models (in `talk/`, shared with every voice feature of the
    /// machine); `progress` = the dir [`DOWNLOAD_FILE`] goes to; `first` =
    /// the voice to warm up with.
    pub fn new(exe: PathBuf, data_dir: PathBuf, progress: &std::path::Path, first: &SpeakAs, emit: Emit<SpeechEvent>) -> Self {
        let calls: Arc<Mutex<HashMap<String, u32>>> = Arc::default();
        let deaf = progress.join(DEAF_FILE);
        let unspoken = progress.join(UNSPOKEN_FILE);
        let _ = std::fs::remove_file(&unspoken);
        // What an earlier start found out is not this one's.
        let _ = std::fs::remove_file(&deaf);
        let machine_dir = data_dir.clone();
        let progress = DownloadProgress::new(progress);
        let died: Arc<AtomicBool> = Arc::default();
        let failed: Mutex<Option<String>> = Mutex::default();
        let dead = died.clone();
        let bring_up: Arc<Mutex<BringUp>> = Arc::default();
        let comes = bring_up.clone();
        let told = emit.clone();
        let client = etalk::SpeechClient::new(exe, data_dir, move |event| {
            if progress.on(&event) {
                told(SpeechEvent::Coming);
            }
            comes.lock().unwrap().on(&event, Instant::now());
            if matches!(event, etalk::Event::Exited { .. }) {
                dead.store(true, Ordering::SeqCst);
            }
            if let etalk::Event::DownloadFailed { error } = &event {
                *failed.lock().unwrap() = Some(error.clone());
            }
            let event = match event {
                // Between two tries the worker says only that it waits.
                etalk::Event::ListenFailed { id, reason: etalk::ListenFailure::Unavailable, detail } => {
                    let detail = failed.lock().unwrap().clone().unwrap_or(detail);
                    etalk::Event::ListenFailed { id, reason: etalk::ListenFailure::Unavailable, detail }
                }
                etalk::Event::ModelReady => {
                    *failed.lock().unwrap() = None;
                    etalk::Event::ModelReady
                }
                event => event,
            };
            if let Some(e) = map_event(event) {
                told(e);
            }
        });
        let mut speech = EtalkSpeech {
            client,
            emit,
            first: first.choice(),
            prepared: None,
            died,
            bring_up,
            calls,
            held: None,
            machine_dir,
            deaf,
            unspoken,
            told: false,
            lacks: false,
        };
        if speech.fetched() {
            speech.prepare(None);
        }
        speech
    }

    /// Prepares `voice` (`None` = the one so far), unless the worker has it.
    fn prepare(&mut self, voice: Option<etalk::VoiceChoice>) {
        if self.bring_up.lock().unwrap().paused(Instant::now()) {
            return;
        }
        let voice = voice.or_else(|| self.prepared.clone()).unwrap_or_else(|| self.first.clone());
        if self.died.swap(false, Ordering::SeqCst) || self.prepared.as_ref() != Some(&voice) {
            self.bring_up.lock().unwrap().asked = true;
            self.client.prepare(voice.clone());
            self.prepared = Some(voice);
        }
    }

    /// Whether replies can be spoken soon (one waits while the voice loads):
    /// until it is fetched they are text.
    fn has_voice(&self) -> bool {
        !self.bring_up.lock().unwrap().paused(Instant::now()) && etalk_crispasr::voice_on_disk(&self.machine_dir)
    }
}

/// The worker's download progress in `<store>/download.json`, for
/// `arcd doctor` (another process): `{received, total, at}` (bytes, unix s),
/// at most once a second; gone once a model is ready.
pub const DOWNLOAD_FILE: &str = "download.json";

/// `<store>/room.json` = `{need}` ("2.5 GB") while a download waits for free
/// space on this computer.
pub const ROOM_FILE: &str = "room.json";

/// `<store>/deaf.json` = `{why}` while this computer can't hear: what it
/// needs could not be fetched or loaded. Removing it asks to try again.
pub const DEAF_FILE: &str = "deaf.json";

/// `<store>/unspoken.json` = `{why}` while the last answer was only text, or
/// broke off.
pub const UNSPOKEN_FILE: &str = "unspoken.json";

struct DownloadProgress {
    path: PathBuf,
    room: PathBuf,
    last: Mutex<Option<std::time::Instant>>,
    /// The bytes of the last report; `None` = no download runs.
    received: Mutex<Option<u64>>,
}

impl DownloadProgress {
    fn new(dir: &std::path::Path) -> Self {
        let room = dir.join(ROOM_FILE);
        let _ = std::fs::remove_file(&room);
        DownloadProgress {
            path: dir.join(DOWNLOAD_FILE),
            room,
            last: Mutex::new(None),
            received: Mutex::new(None),
        }
    }

    /// `true` = a download got further. Its first report is what was on disk
    /// before, which a download that can't start says too.
    fn on(&self, event: &etalk::Event) -> bool {
        let further = match event {
            etalk::Event::Downloading { received, .. } => {
                self.received.lock().unwrap().replace(*received).is_some_and(|before| *received > before)
            }
            etalk::Event::DownloadFailed { .. } | etalk::Event::ModelReady | etalk::Event::Exited { .. } => {
                *self.received.lock().unwrap() = None;
                false
            }
            _ => false,
        };
        self.write(event);
        further
    }

    fn write(&self, event: &etalk::Event) {
        match event {
            etalk::Event::DownloadFailed { error } => {
                if let Some(need) = etalk::room_needed(error) {
                    let _ = std::fs::write(&self.room, serde_json::json!({ "need": need }).to_string());
                }
            }
            etalk::Event::Downloading { received, total } if received < total => _ = std::fs::remove_file(&self.room),
            etalk::Event::ModelReady => _ = std::fs::remove_file(&self.room),
            _ => {}
        }
        match event {
            etalk::Event::Downloading { received, total } => {
                let mut last = self.last.lock().unwrap();
                if last.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1)) && received < total {
                    return;
                }
                *last = Some(std::time::Instant::now());
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let body = serde_json::json!({ "received": received, "total": total, "at": at });
                let _ = std::fs::write(&self.path, body.to_string());
            }
            etalk::Event::ModelReady | etalk::Event::CallListening { .. } | etalk::Event::DownloadFailed { .. } => {
                let _ = std::fs::remove_file(&self.path);
            }
            _ => {}
        }
    }
}

fn map_event(event: etalk::Event) -> Option<SpeechEvent> {
    use etalk::Event as E;
    Some(match event {
        E::Said { id, text } => SpeechEvent::Heard {
            turn: turn_of(&id)?,
            text,
        },
        E::SpeechAudio { id, pcm, rate } => SpeechEvent::Audio {
            turn: turn_of(&id)?,
            pcm: etalk::decode_pcm(&pcm).ok()?,
            rate,
        },
        E::Finished { id, .. } => SpeechEvent::Spoken { turn: turn_of(&id)? },
        E::Failed { id, error } => SpeechEvent::Unspoken { turn: turn_of(&id)?, why: error },
        E::SpeechStarted { id } | E::Partial { id, .. } => SpeechEvent::Open { turn: call_turn(&id)? },
        E::CallFlushed { id } => SpeechEvent::Flushed { turn: call_turn(&id)? },
        E::CallListening { id } => SpeechEvent::Listening { turn: call_turn(&id)? },
        E::NoGpu { reason } => SpeechEvent::Unavailable { reason, deaf: false },
        E::DownloadFailed { error } => SpeechEvent::Unavailable {
            reason: error,
            deaf: false,
        },
        E::ListenFailed { detail, .. } => SpeechEvent::Unavailable {
            reason: detail,
            deaf: true,
        },
        E::Exited { code, signal } => SpeechEvent::Unavailable {
            reason: format!("speech worker ended ({})", etalk::crash_cause(code, signal)),
            deaf: true,
        },
        _ => return None,
    })
}

impl Speech for EtalkSpeech {
    fn begin(&mut self, turn: u32, hint: Lang) {
        let id = call_id(turn);
        self.calls.lock().unwrap().insert(id.clone(), turn);
        // Never waits for the voice: that one comes up beside it.
        self.client.hear(id, hint.code());
        self.held = Some((turn, Vec::new(), false));
    }

    fn audio(&mut self, turn: u32, pcm: &[i16]) {
        match &mut self.held {
            Some((t, held, _)) if *t == turn => {
                let room = MAX_HELD.saturating_sub(held.len());
                held.extend_from_slice(&pcm[..pcm.len().min(room)]);
            }
            _ => self.client.call_audio(call_id(turn), pcm),
        }
    }

    fn listening(&mut self, turn: u32) {
        self.prepare(None);
        if let Some((_, held, all)) = self.held.take_if(|(t, ..)| *t == turn) {
            // In pieces: one request stays small.
            for piece in held.chunks(crate::audio::RATE as usize / 2) {
                self.client.call_audio(call_id(turn), piece);
            }
            if all {
                self.client.call_flush(call_id(turn));
            }
        }
    }

    fn finish(&mut self, turn: u32) {
        let silence = vec![0i16; crate::audio::RATE as usize * FLUSH_MS / 1000];
        self.audio(turn, &silence);
        match &mut self.held {
            Some((t, _, all)) if *t == turn => *all = true,
            _ => self.client.call_flush(call_id(turn)),
        }
    }

    fn speak(&mut self, turn: u32, text: &str, how: &SpeakAs) {
        // Mute the call's intake so the reply is not heard as the user.
        self.client.call_mute(call_id(turn), true);
        // The worker speaks a Speak right behind a Prepare in the voice it
        // prepared (etalk-engine `coalesce`); the same voice again is free.
        self.prepare(Some(how.choice()));
        if self.has_voice() {
            self.client.speak(reply_id(turn), text);
        } else {
            (self.emit)(SpeechEvent::Spoken { turn });
        }
    }

    fn end(&mut self, turn: u32) {
        self.held.take_if(|(t, ..)| *t == turn);
        let id = call_id(turn);
        if self.calls.lock().unwrap().remove(&id).is_some() {
            self.client.hangup(id);
        }
    }

    fn fetched(&self) -> bool {
        etalk_crispasr::hearing_on_disk(&self.machine_dir)
    }

    fn retry(&mut self) {
        self.client.retry();
    }

    fn deaf(&mut self, why: Option<&str>) {
        self.told = false;
        self.lacks = why.is_some() && etalk_crispasr::windows_parts::missing().is_some();
        let done = match why {
            Some(why) => std::fs::write(&self.deaf, serde_json::json!({ "why": why }).to_string()),
            None if self.deaf.exists() => std::fs::remove_file(&self.deaf),
            None => Ok(()),
        };
        match done {
            Ok(()) => self.told = why.is_some(),
            Err(e) => log::warn!("arc: {}: {e}", self.deaf.display()),
        }
    }

    fn told(&mut self, unspoken: Option<&str>) {
        let done = match unspoken {
            Some(why) => std::fs::write(&self.unspoken, serde_json::json!({ "why": why }).to_string()),
            None if self.unspoken.exists() => std::fs::remove_file(&self.unspoken),
            None => Ok(()),
        };
        if let Err(e) = done {
            log::warn!("arc: {}: {e}", self.unspoken.display());
        }
    }

    fn asked_again(&self) -> bool {
        if self.lacks && etalk_crispasr::windows_parts::missing().is_none() {
            // What was missing is there now: nobody has to ask.
            let _ = std::fs::remove_file(&self.deaf);
        }
        self.told && !self.deaf.exists()
    }
}

impl Drop for EtalkSpeech {
    fn drop(&mut self) {
        self.client.shutdown();
    }
}

/// No speech on this machine: nothing is heard, replies are text only.
pub struct NoSpeech {
    emit: Emit<SpeechEvent>,
}

impl NoSpeech {
    pub fn new(emit: Emit<SpeechEvent>) -> Self {
        NoSpeech { emit }
    }
}

impl Speech for NoSpeech {
    fn hears(&self) -> bool {
        false
    }
    // Nothing to wait for: a turn ends as "nothing heard", never "getting ready".
    fn begin(&mut self, turn: u32, _hint: Lang) {
        (self.emit)(SpeechEvent::Listening { turn });
    }
    fn audio(&mut self, _turn: u32, _pcm: &[i16]) {}
    fn finish(&mut self, turn: u32) {
        (self.emit)(SpeechEvent::Flushed { turn });
    }
    fn speak(&mut self, turn: u32, _text: &str, _how: &SpeakAs) {
        (self.emit)(SpeechEvent::Spoken { turn });
    }
    fn end(&mut self, _turn: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_that_ends_the_worker_is_left_alone() {
        let now = Instant::now();
        let mut voice = BringUp::default();
        let ended = etalk::Event::Exited { code: None, signal: Some(6) };
        let up = etalk::Event::Voices { voices: vec!["en".into()] };
        // Something else ended it.
        voice.on(&ended, now);
        voice.on(&ended, now);
        assert!(!voice.paused(now));
        for paused in [false, true] {
            voice.asked = true;
            voice.on(&ended, now);
            assert_eq!(voice.paused(now), paused);
        }
        let later = now + VOICE_PAUSE;
        assert!(!voice.paused(later));
        voice.asked = true;
        voice.on(&ended, later);
        assert!(voice.paused(later), "one more try, then it rests again");
        voice.on(&up, later);
        assert!(!voice.paused(later));
        // Known unavailable: a later end isn't the voice's.
        voice.asked = true;
        voice.on(&etalk::Event::Voices { voices: Vec::new() }, later);
        assert!(!voice.asked);
    }

    #[test]
    fn worker_events_map_to_turns() {
        let said = etalk::Event::Said {
            id: "arc-turn-7".into(),
            text: "hi".into(),
        };
        assert_eq!(
            map_event(said),
            Some(SpeechEvent::Heard {
                turn: 7,
                text: "hi".into()
            })
        );
        let audio = etalk::Event::SpeechAudio {
            id: "arc-reply-7".into(),
            pcm: etalk::encode_pcm(&[1, 2]),
            rate: 24_000,
        };
        assert_eq!(
            map_event(audio),
            Some(SpeechEvent::Audio {
                turn: 7,
                pcm: vec![1, 2],
                rate: 24_000
            })
        );
        let done = etalk::Event::Finished {
            id: "arc-reply-7".into(),
            stopped: false,
        };
        assert_eq!(map_event(done), Some(SpeechEvent::Spoken { turn: 7 }));
        let started = etalk::Event::SpeechStarted {
            id: "arc-turn-7".into(),
        };
        assert_eq!(map_event(started), Some(SpeechEvent::Open { turn: 7 }));
        let listening = etalk::Event::CallListening {
            id: "arc-turn-7".into(),
        };
        assert_eq!(map_event(listening), Some(SpeechEvent::Listening { turn: 7 }));
        let flushed = etalk::Event::CallFlushed { id: "arc-turn-7".into() };
        assert_eq!(map_event(flushed), Some(SpeechEvent::Flushed { turn: 7 }));
        // A reply's id is never a call's.
        let not_a_call = etalk::Event::CallListening {
            id: "arc-reply-7".into(),
        };
        assert_eq!(map_event(not_a_call), None);
        assert_eq!(
            map_event(etalk::Event::Said {
                id: "other".into(),
                text: "x".into()
            }),
            None
        );
    }
}
