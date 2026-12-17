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
    /// Speech listens to `turn` now ([`SpeechEvent::Listening`]): it gets
    /// the sound it could not take before.
    fn listening(&mut self, _turn: u32) {}
    /// The ARC released the button: flush the open utterance.
    fn finish(&mut self, turn: u32);
    /// Say `text` for `turn` (into its call) as `how`; audio comes as
    /// [`SpeechEvent::Audio`], then [`SpeechEvent::Spoken`].
    fn speak(&mut self, turn: u32, text: &str, how: &SpeakAs);
    /// Drop `turn`: no more events for it (a cancel, a barge-in).
    fn end(&mut self, turn: u32);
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
    /// Speech listens to `turn`'s call: the recognizer is loaded (a model
    /// download waited for). Until then nothing of the turn is heard.
    Listening { turn: u32 },
    /// `turn`'s reply was spoken to the end (or could not be).
    Spoken { turn: u32 },
    /// Speech can't run here (no GPU, a failed download): replies are
    /// text only; `reason` goes to the doctor. `deaf` = it can't hear
    /// either (the recognizer failed, the worker ended).
    Unavailable { reason: String, deaf: bool },
}

/// Delivers speech (and agent) events to the hub, from any thread.
pub type Emit<E> = Arc<dyn Fn(E) + Send + Sync>;

/// Silence pushed after `talk.end` so the recognizer closes the utterance.
const FLUSH_MS: usize = 800;

/// etalk's speech worker.
pub struct EtalkSpeech {
    client: etalk::SpeechClient,
    /// The voice prepared last (a new one is prepared before a reply).
    prepared: Option<etalk::VoiceChoice>,
    /// The worker died: the next one has no voice prepared.
    died: Arc<AtomicBool>,
    /// Call id → turn, shared with the worker's event callback.
    calls: Arc<Mutex<HashMap<String, u32>>>,
    /// The turn the recognizer does not listen to yet, and its sound so far:
    /// the worker drops a call's audio until it listens (#ARC-40).
    held: Option<(u32, Vec<i16>)>,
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
        let progress = DownloadProgress::new(progress);
        let died: Arc<AtomicBool> = Arc::default();
        let dead = died.clone();
        let client = etalk::SpeechClient::new(exe, data_dir, move |event| {
            progress.on(&event);
            if matches!(event, etalk::Event::Exited { .. }) {
                dead.store(true, Ordering::SeqCst);
            }
            if let Some(e) = map_event(event) {
                emit(e);
            }
        });
        let choice = first.choice();
        client.prepare(choice.clone());
        EtalkSpeech {
            client,
            prepared: Some(choice),
            died,
            calls,
            held: None,
        }
    }
}

/// The worker's download progress in `<store>/download.json`, for
/// `arcd doctor` (another process): `{received, total, at}` (bytes, unix s),
/// at most once a second; gone once a model is ready.
pub const DOWNLOAD_FILE: &str = "download.json";

struct DownloadProgress {
    path: PathBuf,
    last: Mutex<Option<std::time::Instant>>,
}

impl DownloadProgress {
    fn new(dir: &std::path::Path) -> Self {
        DownloadProgress {
            path: dir.join(DOWNLOAD_FILE),
            last: Mutex::new(None),
        }
    }

    fn on(&self, event: &etalk::Event) {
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
            etalk::Event::ModelReady | etalk::Event::CallListening { .. } => {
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
        E::Finished { id, .. } | E::Failed { id, .. } => SpeechEvent::Spoken { turn: turn_of(&id)? },
        E::SpeechStarted { id } | E::Partial { id, .. } => SpeechEvent::Open { turn: call_turn(&id)? },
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
        self.client.call(id, hint.code(), true, 0);
        self.held = Some((turn, Vec::new()));
    }

    fn audio(&mut self, turn: u32, pcm: &[i16]) {
        match &mut self.held {
            Some((t, held)) if *t == turn => {
                let room = MAX_HELD.saturating_sub(held.len());
                held.extend_from_slice(&pcm[..pcm.len().min(room)]);
            }
            _ => self.client.call_audio(call_id(turn), pcm),
        }
    }

    fn listening(&mut self, turn: u32) {
        if let Some((_, held)) = self.held.take_if(|(t, _)| *t == turn) {
            // In pieces: one request stays small.
            for piece in held.chunks(crate::audio::RATE as usize / 2) {
                self.client.call_audio(call_id(turn), piece);
            }
        }
    }

    fn finish(&mut self, turn: u32) {
        let silence = vec![0i16; crate::audio::RATE as usize * FLUSH_MS / 1000];
        self.audio(turn, &silence);
    }

    fn speak(&mut self, turn: u32, text: &str, how: &SpeakAs) {
        // Mute the call's intake so the reply is not heard as the user.
        self.client.call_mute(call_id(turn), true);
        // The worker speaks a Speak right behind a Prepare in the voice it
        // prepared (etalk-engine `coalesce`); the same voice again is free.
        let choice = how.choice();
        if self.died.swap(false, Ordering::SeqCst) || self.prepared.as_ref() != Some(&choice) {
            self.client.prepare(choice.clone());
            self.prepared = Some(choice);
        }
        self.client.speak(reply_id(turn), text);
    }

    fn end(&mut self, turn: u32) {
        self.held.take_if(|(t, _)| *t == turn);
        let id = call_id(turn);
        if self.calls.lock().unwrap().remove(&id).is_some() {
            self.client.hangup(id);
        }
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
    fn finish(&mut self, _turn: u32) {}
    fn speak(&mut self, turn: u32, _text: &str, _how: &SpeakAs) {
        (self.emit)(SpeechEvent::Spoken { turn });
    }
    fn end(&mut self, _turn: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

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
