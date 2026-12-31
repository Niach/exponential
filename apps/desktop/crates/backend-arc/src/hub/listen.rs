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
}

/// How long the `failures`-th failed try to hear in a row is waited after.
/// The second follows soon: a short trouble passes unnoticed.
fn try_again(failures: u32) -> Duration {
    match failures {
        0 | 1 => Duration::from_secs(5),
        n => Duration::from_secs(60 << (n - 2).min(6)).min(Duration::from_secs(3600)),
    }
}
/// How often it is looked whether the person asked to try again.
const ASKED: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Listen {
    run: Option<Run>,
    warming: Option<Warming>,
    /// Speech listened once since the start, and did not fail since.
    proven: bool,
    turns: u32,
    /// Tries to hear that failed in a row, and when the next one is due.
    failures: u32,
    due: Option<Instant>,
    /// A download of this try makes progress: it may hear soon.
    coming: bool,
    /// The phones that were told `loading` or `unavailable` and want to know
    /// when that changes.
    phones: Vec<String>,
    /// When it was last looked at [`crate::speech::Speech::asked_again`].
    looked: Option<Instant>,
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
        let state = if self.cannot_hear() { "unavailable" } else { "loading" };
        self.listen_info(vec![phone.clone()], state);
        if !self.listen.phones.contains(&phone) {
            self.listen.phones.push(phone);
        }
        // After a failure the next try has its time.
        if self.listen.failures == 0 {
            self.warm(now);
        }
    }

    /// Whether this computer can't hear: it never can, or what that needs
    /// could not be fetched or loaded, twice in a row. Until then, and while
    /// a download makes progress, it is getting ready.
    pub(super) fn cannot_hear(&self) -> bool {
        !self.speech.hears() || (self.listen.failures >= 2 && !self.listen.coming)
    }

    /// Loads the recognizer (its download first), unless speech is in use:
    /// then the next tick asks again. After a failure the worker is told not
    /// to wait any longer, once per try.
    fn warm(&mut self, now: Instant) {
        if self.listen.warming.is_some() || self.turn.is_some() || self.sample.is_some() || self.listen.is_busy() {
            return;
        }
        if self.listen.failures > 0 {
            self.speech.retry();
        }
        let turn = self.listen.next_turn();
        self.listen.warming = Some(Warming { turn, since: now });
        self.listen.due = None;
        let hint = self.listen_hint("");
        self.speech.begin(turn, hint);
    }

    /// Fetches what hearing needs before the first question does, and tries
    /// again what failed.
    fn warm_tick(&mut self, now: Instant) {
        if self.listen.proven || self.listen.warming.is_some() || !self.speech.hears() {
            return;
        }
        let look = self.listen.looked.is_none_or(|at| now.saturating_duration_since(at) >= ASKED);
        if self.listen.failures == 0 {
            let first = self.listen.looked.is_none();
            self.listen.looked = Some(now);
            if self.listen.due.is_some_and(|due| now >= due) || (first && !self.speech.fetched()) {
                // Speech may be in use: then once it no longer is.
                self.listen.due = Some(now);
                self.warm(now);
            }
            return;
        }
        if look {
            self.listen.looked = Some(now);
            if self.cannot_hear() && self.speech.asked_again() {
                self.listen.due = Some(now);
            }
        }
        if self.listen.due.is_some_and(|due| now >= due) {
            self.warm(now);
        }
    }

    /// It can't hear now. A failed try counts; the turns that fail until the
    /// next one don't.
    fn deaf(&mut self, why: &str, now: Instant) {
        self.listen.proven = false;
        let tried = self.listen.warming.take();
        if let Some(w) = &tried {
            self.speech.end(w.turn);
        }
        let counts = tried.is_some() || self.listen.failures == 0 || self.listen.coming;
        if counts {
            self.listen.coming = false;
            self.listen.failures += 1;
            self.listen.due = Some(now + try_again(self.listen.failures));
        }
        let cannot = self.cannot_hear();
        if cannot && counts {
            log::warn!("arc: this computer can't hear: {why}");
            self.speech.deaf(Some(why));
            self.listen_info(self.listen.phones.clone(), "unavailable");
        }
        self.listen_fail(if cannot { "unavailable" } else { "loading" });
    }

    /// The recognizer is needed for something else: loading goes on there.
    pub(super) fn stop_warming(&mut self) {
        if let Some(w) = self.listen.warming.take() {
            self.speech.end(w.turn);
            // Not found out yet: again once speech is free.
            self.listen.due = Some(w.since);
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
        if self.cannot_hear() {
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
        self.listen.phones.retain(|p| p != phone);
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
            SpeechEvent::Unavailable { deaf: true, reason } => {
                self.deaf(reason, now);
                return false;
            }
            SpeechEvent::Coming => {
                if self.listen.failures > 0 && !self.listen.coming {
                    self.listen.coming = true;
                    self.speech.deaf(None);
                    self.listen_info(self.listen.phones.clone(), "loading");
                }
                return true;
            }
            SpeechEvent::Unavailable { .. } => return false,
            SpeechEvent::Heard { turn, .. }
            | SpeechEvent::Audio { turn, .. }
            | SpeechEvent::Open { turn }
            | SpeechEvent::Flushed { turn }
            | SpeechEvent::Listening { turn }
            | SpeechEvent::Spoken { turn }
            | SpeechEvent::Unspoken { turn, .. } => *turn,
        };
        if matches!(e, SpeechEvent::Listening { .. }) {
            let warmed = self.listen.warming.take_if(|w| w.turn == of);
            if !self.listen.proven {
                self.listen.proven = true;
                (self.listen.failures, self.listen.due, self.listen.coming) = (0, None, false);
                self.speech.deaf(None);
                let phones = std::mem::take(&mut self.listen.phones);
                self.listen_info(phones, "ready");
            }
            if let Some(w) = warmed {
                self.speech.listening(w.turn);
                self.speech.end(w.turn);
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
        self.warm_tick(now);
        let Some(r) = self.listen.run.as_ref() else { return };
        match r.ended {
            Some(closes) if now >= closes => self.listen_close(),
            None if now.saturating_duration_since(r.last) >= LISTEN_SILENCE => self.listen_fail("timeout"),
            _ => {}
        }
    }
}
