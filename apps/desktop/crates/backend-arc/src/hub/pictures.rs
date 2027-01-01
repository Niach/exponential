//! The hub's side of pictures (amendments 34, #ARC-134): an ARC fetches the
//! file of a picture on its screen part by part. What is in it, and which ones
//! there are, is [`arc_display`]'s.
//!
//! Speech goes first. A request can ask for several parts, and they go out one
//! by one on the hub's tick, each behind the speech that is due then, never as
//! one burst: the first at once if the ARC isn't in a turn, the others a tick
//! apart. In a turn they are further apart ([`IN_A_TURN`], [`BEHIND_SPEECH`]): a
//! part takes the phone's Bluetooth as long as seven packets of speech. What
//! hasn't gone out when the person starts to talk is dropped.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use arc_display::parts::{Asked, Part};
use arc_pictures::choice::Choice;
use arc_proto::sealed::Event;

use super::{Hub, Phase};

/// How long each part waits while the same ARC gets speech. All eight take 4 s,
/// less than the 5 s after which the ARC asks again.
pub(super) const BEHIND_SPEECH: Duration = Duration::from_millis(500);
/// The same in the rest of a turn: the answer's speech may begin any moment and
/// must not find many parts on their way.
pub(super) const IN_A_TURN: Duration = Duration::from_millis(150);

/// Each ARC's open request.
pub(super) type Held = HashMap<[u8; 32], Asked>;

impl Hub {
    /// `pic.get`: one request at a time, so a new one replaces what waits.
    pub(super) fn on_pic_get(&mut self, arc: [u8; 32], id: u32, off: u32, n: u32, now: Instant) {
        let asked = Asked::new(id, off, n, now);
        self.parts.remove(&arc);
        if self.pause(&arc).is_zero() {
            self.send_part(arc, asked, now);
        } else {
            self.parts.insert(arc, asked);
        }
    }

    /// `pic.bad`: the description takes its place.
    pub(super) fn on_pic_bad(&mut self, arc: [u8; 32], id: u32) {
        log::info!("arc: a picture didn't work on ARC {}", &crate::session::hex(&arc)[..8]);
        self.parts.remove(&arc);
        let messages = self.display.picture_bad(arc, id);
        self.send_display(arc, messages);
    }

    /// `pictures.web` from `phone`, which hears what counts now; the others do
    /// if it is this one.
    pub(super) fn on_pictures_web(&mut self, phone: &str, choice: Choice, now_s: u64) {
        let Some(setting) = &mut self.web_pictures else { return };
        let had = setting.switch().on();
        let taken = setting.choose(choice, now_s);
        if setting.switch().on() != had {
            self.pictures_switched();
        }
        self.tell_pictures(phone);
        if taken {
            let others: Vec<String> = self.phones_here.iter().filter(|p| *p != phone).cloned().collect();
            for other in others {
                self.tell_pictures(&other);
            }
        }
    }

    /// Another account is signed in on this computer, or none.
    pub(super) fn on_account(&mut self, accounts: &[String]) {
        if self.web_pictures.as_mut().is_some_and(|s| s.signed_in(accounts)) {
            self.pictures_switched();
        }
        self.display.forget_kept_pictures();
    }

    /// Takes effect at once, both ways: what a screen has is dropped and asked
    /// for again, which the switch then allows or not.
    fn pictures_switched(&mut self) {
        let on = self.web_pictures.as_ref().is_some_and(|s| s.switch().on());
        log::info!("arc: pictures from a chat are switched {}", if on { "on" } else { "off" });
        self.display.forget_pictures();
    }

    /// The choice kept here, to a phone; nothing if there is none.
    pub(super) fn tell_pictures(&mut self, phone: &str) {
        let Some(Choice { on, at }) = self.web_pictures.as_ref().and_then(|s| s.choice()) else { return };
        if self.trust.is_phone(phone) {
            self.voice_event(&super::Asker::Phone(phone.into()), Event::PicturesWeb { on, at });
        }
    }

    /// After the speech that is due: the next part of each request that waited
    /// long enough.
    pub(super) fn send_held_parts(&mut self, now: Instant) {
        let due: Vec<[u8; 32]> = self
            .parts
            .iter()
            .filter(|(arc, asked)| asked.due(self.pause(arc), now))
            .map(|(arc, _)| *arc)
            .collect();
        for arc in due {
            let asked = self.parts.remove(&arc);
            // Its phone may have left meanwhile: the ARC asks again.
            if let Some(asked) = asked.filter(|_| self.is_here(&arc)) {
                self.send_part(arc, asked, now);
            }
        }
    }

    /// How long a part for `arc` waits now.
    fn pause(&self, arc: &[u8; 32]) -> Duration {
        match self.turn.as_ref().filter(|t| t.arc == *arc) {
            Some(t) if t.phase == Phase::Speaking => BEHIND_SPEECH,
            Some(_) => IN_A_TURN,
            None => Duration::ZERO,
        }
    }

    /// One part, and keeps what is left of the request.
    fn send_part(&mut self, arc: [u8; 32], asked: Asked, now: Instant) {
        let id = asked.id();
        match asked.part(self.display.picture(&arc, id), now) {
            Part::Next(part, rest) => {
                self.event(arc, part);
                if let Some(rest) = rest {
                    self.parts.insert(arc, rest);
                }
            }
            Part::Over => {}
            Part::None(none) => {
                self.event(arc, none);
                let messages = self.display.picture_none(arc, id);
                self.send_display(arc, messages);
            }
        }
    }
}
