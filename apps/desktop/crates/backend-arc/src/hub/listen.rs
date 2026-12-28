//! Only listening (amendments 18, `docs/proto.md`): the user's phone is the
//! ARC's endpoint and lets this computer hear a turn for it. The sound and
//! the words stay in memory until the turn ends; neither goes to a log, the
//! live feed or the agent.

use std::time::{Duration, Instant};

use arc_proto::sealed::{Command, Event};
use arc_voice::Setting;

use super::{clip, Asker, Hub, FINAL_WAIT, MAX_TEXT, SETTLE};
use crate::audio::{MicIn, RATE};
use crate::speech::SpeechEvent;

/// The speech turn numbers of listened turns (an ARC counts its own from 0).
/// Each is another one, so that a late word of the last is not the next's.
const LISTEN_TURNS: u32 = 0xF000_0000;
/// The most sound of one turn.
const MAX_SOUND: usize = 120 * RATE as usize;
/// A turn that gets no sound this long, and no end, is dropped.
pub const LISTEN_SILENCE: Duration = Duration::from_secs(10);
/// A recognizer that takes longer than this to load (a download) can't hear
/// a turn yet; a shorter load is hidden behind the user's first words.
pub const LOAD_WAIT: Duration = Duration::from_secs(4);

struct Run {
    phone: String,
    listen: u32,
    turn: u32,
    mic: MicIn,
    sound: usize,
    heard: Vec<String>,
    /// As a voice turn's: an utterance is open; speech listens.
    open: bool,
    listening: bool,
    /// `listen.end` came: when the text closes.
    ended: Option<Instant>,
    /// The last sound.
    last: Instant,
}

/// The recognizer being loaded (its model downloaded) for a check.
struct Warming {
    turn: u32,
    since: Instant,
    /// Who was told `loading` and wants to know how it ends.
    phones: Vec<String>,
}

#[derive(Default)]
pub(super) struct Listen {
    run: Option<Run>,
    warming: Option<Warming>,
    /// Speech listened once since the start, and did not fail since.
    proven: bool,
    turns: u32,
}

impl Listen {
    pub fn is_busy(&self) -> bool {
        self.run.is_some()
    }

    fn next_turn(&mut self) -> u32 {
        self.turns = (self.turns + 1) % 0xFFFF;
        LISTEN_TURNS | self.turns
    }
}

impl Hub {
    fn listen_event(&mut self, phone: &str, e: Event) {
        self.voice_event(&Asker::Phone(phone.to_string()), e);
    }

    fn listen_error(&mut self, phone: &str, listen: u32, reason: &str) {
        log::debug!("arc: a turn the phone let us hear: {reason}");
        self.listen_event(
            phone,
            Event::ListenError {
                listen,
                reason: reason.into(),
            },
        );
    }

    fn listen_info(&mut self, phones: Vec<String>, state: &str) {
        for phone in phones {
            self.listen_event(&phone, Event::ListenInfo { state: state.into() });
        }
    }

    /// A `listen.*` command of `phone`.
    pub(super) fn on_listen(&mut self, phone: String, cmd: Command, now: Instant) {
        match cmd {
            Command::ListenCheck => self.listen_check(phone, now),
            Command::ListenStart { listen, lang } => self.listen_start(phone, listen, &lang, now),
            Command::ListenAudio { listen, seq, opus } => {
                let Some(r) = self.listen_run(&phone, listen) else {
                    return self.listen_error(&phone, listen, "unknown");
                };
                if r.ended.is_some() {
                    return;
                }
                r.last = now;
                let mut pcm = Vec::new();
                for (i, packet) in opus.iter().enumerate() {
                    pcm.extend(r.mic.push(seq.wrapping_add(i as u16), packet));
                }
                pcm.truncate(MAX_SOUND - r.sound);
                r.sound += pcm.len();
                let turn = r.turn;
                if !pcm.is_empty() {
                    self.speech.audio(turn, &pcm);
                }
            }
            Command::ListenEnd { listen } => {
                let Some(r) = self.listen_run(&phone, listen) else {
                    return self.listen_error(&phone, listen, "unknown");
                };
                if r.ended.is_some() {
                    return;
                }
                let wait = if r.open || r.heard.is_empty() {
                    FINAL_WAIT
                } else {
                    SETTLE
                };
                r.ended = Some(now + wait);
                let turn = r.turn;
                self.speech.finish(turn);
            }
            Command::ListenCancel { listen } => {
                if self.listen_run(&phone, listen).is_some() {
                    self.listen_drop();
                }
            }
            _ => {}
        }
    }

    /// The turn `listen` of `phone`, while it is heard.
    fn listen_run(&mut self, phone: &str, listen: u32) -> Option<&mut Run> {
        self.listen
            .run
            .as_mut()
            .filter(|r| r.phone == phone && r.listen == listen)
    }

    /// Whether the recognizer works here: known, or found out by loading it
    /// (which also downloads its model on a computer that never heard a turn).
    fn listen_check(&mut self, phone: String, now: Instant) {
        if !self.speech.hears() {
            return self.listen_info(vec![phone], "unavailable");
        }
        if self.listen.proven {
            return self.listen_info(vec![phone], "ready");
        }
        // At once, so that the phone knows this computer can tell.
        self.listen_info(vec![phone.clone()], "loading");
        if let Some(w) = self.listen.warming.as_mut() {
            if !w.phones.contains(&phone) {
                w.phones.push(phone);
            }
            return;
        }
        if self.turn.is_some() || self.sample.is_some() || self.listen.is_busy() {
            return;
        }
        let turn = self.listen.next_turn();
        self.listen.warming = Some(Warming {
            turn,
            since: now,
            phones: vec![phone],
        });
        let hint = self.listen_hint("");
        self.speech.begin(turn, hint);
    }

    /// The recognizer is needed for something else: loading goes on there.
    pub(super) fn stop_warming(&mut self) {
        if let Some(w) = self.listen.warming.take() {
            self.speech.end(w.turn);
        }
    }

    fn listen_hint(&self, lang: &str) -> arc_voice::Lang {
        Setting::parse(lang)
            .unwrap_or_default()
            .fixed()
            .or(self.voice.as_ref().and_then(|v| v.default_lang.fixed()))
            .unwrap_or(arc_voice::lang::FALLBACK)
    }

    fn listen_start(&mut self, phone: String, listen: u32, lang: &str, now: Instant) {
        if !self.speech.hears() {
            return self.listen_error(&phone, listen, "unavailable");
        }
        // The phone's old turn is over: it can't have two.
        if self.listen.run.as_ref().is_some_and(|r| r.phone == phone) {
            self.listen_drop();
        }
        if self.turn.is_some() || self.sample.is_some() || self.listen.is_busy() {
            return self.listen_error(&phone, listen, "busy");
        }
        if let Some(w) = &self.listen.warming {
            if now.saturating_duration_since(w.since) >= LOAD_WAIT {
                return self.listen_error(&phone, listen, "loading");
            }
        }
        self.stop_warming();
        let mic = match MicIn::new() {
            Ok(mic) => mic,
            Err(e) => {
                log::warn!("arc: opus decoder: {e}");
                return self.listen_error(&phone, listen, "error");
            }
        };
        let turn = self.listen.next_turn();
        let hint = self.listen_hint(lang);
        self.speech.begin(turn, hint);
        self.listen.run = Some(Run {
            phone: phone.clone(),
            listen,
            turn,
            mic,
            sound: 0,
            heard: vec![],
            open: false,
            listening: false,
            ended: None,
            last: now,
        });
        log::debug!("arc: hearing a turn for the phone");
        self.listen_event(&phone, Event::ListenReady { listen });
    }

    /// Drops the listened turn without a word.
    fn listen_drop(&mut self) -> Option<(String, u32)> {
        let r = self.listen.run.take()?;
        self.speech.end(r.turn);
        Some((r.phone, r.listen))
    }

    /// Ends the listened turn unheard.
    pub(super) fn listen_fail(&mut self, reason: &str) {
        if let Some((phone, listen)) = self.listen_drop() {
            self.listen_error(&phone, listen, reason);
        }
    }

    pub(super) fn listen_peer_gone(&mut self, phone: &str) {
        if let Some(w) = self.listen.warming.as_mut() {
            w.phones.retain(|p| p != phone);
        }
        if self.listen.run.as_ref().is_some_and(|r| r.phone == phone) {
            self.listen_drop();
        }
    }

    fn listen_close(&mut self) {
        let Some(r) = self.listen.run.as_ref() else { return };
        let text = clip(r.heard.join(" ").trim(), MAX_TEXT);
        if text.is_empty() && !r.listening {
            return self.listen_fail("loading");
        }
        // Its end is all here: `listen.end` waits for the last sound's ack.
        if r.mic.is_torn() {
            log::warn!("arc: too much of a turn the phone let us hear is missing");
            return self.listen_fail("error");
        }
        if let Some((phone, listen)) = self.listen_drop() {
            self.listen_event(
                &phone,
                Event::ListenText {
                    listen,
                    text,
                    is_final: true,
                },
            );
        }
    }

    /// Speech for a listened turn or a check; `true` = it was ours.
    pub(super) fn on_listen_speech(&mut self, e: &SpeechEvent, now: Instant) -> bool {
        let of = match e {
            SpeechEvent::Unavailable { deaf: true, .. } => {
                self.listen.proven = false;
                if let Some(w) = self.listen.warming.take() {
                    self.speech.end(w.turn);
                    self.listen_info(w.phones, "unavailable");
                }
                self.listen_fail("unavailable");
                return false;
            }
            SpeechEvent::Unavailable { .. } => return false,
            SpeechEvent::Heard { turn, .. }
            | SpeechEvent::Audio { turn, .. }
            | SpeechEvent::Open { turn }
            | SpeechEvent::Listening { turn }
            | SpeechEvent::Spoken { turn } => *turn,
        };
        if matches!(e, SpeechEvent::Listening { .. }) {
            self.listen.proven = true;
            if let Some(w) = self.listen.warming.take_if(|w| w.turn == of) {
                self.speech.end(w.turn);
                self.listen_info(w.phones, "ready");
                return true;
            }
        }
        let Some(r) = self.listen.run.as_mut().filter(|r| r.turn == of) else {
            // A late one of a turn that is over is nobody's.
            return (LISTEN_TURNS..LISTEN_TURNS + 0xFFFF).contains(&of);
        };
        match e {
            SpeechEvent::Heard { text, .. } if !text.trim().is_empty() => {
                r.heard.push(text.trim().to_string());
                r.open = false;
                if let Some(closes) = r.ended.as_mut() {
                    // The sound may have come in one go, with more behind it.
                    *closes = now + SETTLE;
                } else {
                    let (phone, listen) = (r.phone.clone(), r.listen);
                    let text = clip(&r.heard.join(" "), MAX_TEXT);
                    self.listen_event(
                        &phone,
                        Event::ListenText {
                            listen,
                            text,
                            is_final: false,
                        },
                    );
                }
            }
            SpeechEvent::Open { .. } => {
                r.open = true;
                if let Some(closes) = r.ended.as_mut() {
                    *closes = now + FINAL_WAIT;
                }
            }
            SpeechEvent::Listening { .. } => {
                r.listening = true;
                // All its sound is still ahead of it.
                if r.ended.is_some() {
                    r.ended = Some(now + FINAL_WAIT);
                }
                self.speech.listening(of);
            }
            _ => {}
        }
        true
    }

    pub(super) fn listen_tick(&mut self, now: Instant) {
        let Some(r) = self.listen.run.as_ref() else { return };
        match r.ended {
            Some(closes) if now >= closes => self.listen_close(),
            None if now.saturating_duration_since(r.last) >= LISTEN_SILENCE => self.listen_fail("timeout"),
            _ => {}
        }
    }
}
