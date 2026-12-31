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

use arc_proto::sealed::{pic_parts, Event, MAX_PIC_PART};

use super::{Hub, Phase};

/// How long each part waits while the same ARC gets speech. All eight take 4 s,
/// less than the 5 s after which the ARC asks again.
pub(super) const BEHIND_SPEECH: Duration = Duration::from_millis(500);
/// The same in the rest of a turn: the answer's speech may begin any moment and
/// must not find many parts on their way.
pub(super) const IN_A_TURN: Duration = Duration::from_millis(150);

/// What is left of a `pic.get`.
pub(super) struct Rest {
    id: u32,
    off: u32,
    /// Parts still to send, at least 1.
    parts: u32,
    /// When it came, or its last part went out.
    since: Instant,
    /// One of its parts went out.
    begun: bool,
}

/// Each ARC's open request.
pub(super) type Held = HashMap<[u8; 32], Rest>;

impl Hub {
    /// `pic.get`: one request at a time, so a new one replaces what waits.
    pub(super) fn on_pic_get(&mut self, arc: [u8; 32], id: u32, off: u32, n: u32, now: Instant) {
        let rest = Rest {
            id,
            off,
            parts: pic_parts(n),
            since: now,
            begun: false,
        };
        self.parts.remove(&arc);
        if self.pause(&arc).is_zero() {
            self.send_part(arc, rest, now);
        } else {
            self.parts.insert(arc, rest);
        }
    }

    /// `pic.bad`: the description takes its place.
    pub(super) fn on_pic_bad(&mut self, arc: [u8; 32], id: u32) {
        log::info!("arc: a picture didn't work on ARC {}", &crate::session::hex(&arc)[..8]);
        self.parts.remove(&arc);
        let messages = self.display.picture_bad(arc, id);
        self.send_display(arc, messages);
    }

    /// After the speech that is due: the next part of each request that waited
    /// long enough.
    pub(super) fn send_held_parts(&mut self, now: Instant) {
        let due: Vec<[u8; 32]> = self
            .parts
            .iter()
            .filter(|(arc, rest)| now.saturating_duration_since(rest.since) >= self.pause(arc))
            .map(|(arc, _)| *arc)
            .collect();
        for arc in due {
            let rest = self.parts.remove(&arc);
            // Its phone may have left meanwhile: the ARC asks again.
            if let Some(rest) = rest.filter(|_| self.is_here(&arc)) {
                self.send_part(arc, rest, now);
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
    fn send_part(&mut self, arc: [u8; 32], rest: Rest, now: Instant) {
        let Rest { id, off, .. } = rest;
        let part = self.display.picture(&arc, id).and_then(|file| {
            let left = file.get(off as usize..).filter(|left| !left.is_empty())?;
            // Always a full one, except the file's last.
            let d = left[..left.len().min(MAX_PIC_PART)].to_vec();
            Some((file.len() as u32, d))
        });
        match part {
            Some((size, d)) => {
                let next = off + d.len() as u32;
                self.event(arc, Event::PicPart { id, size, off, d });
                if rest.parts > 1 && next < size {
                    let rest = Rest {
                        id,
                        off: next,
                        parts: rest.parts - 1,
                        since: now,
                        begun: true,
                    };
                    self.parts.insert(arc, rest);
                }
            }
            // Another screen came in between: that isn't the picture's fault.
            None if rest.begun => {}
            None => {
                self.event(arc, Event::PicNone { id });
                // It won't ask for this one again: the description instead.
                let messages = self.display.picture_bad(arc, id);
                self.send_display(arc, messages);
            }
        }
    }
}
