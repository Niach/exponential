//! A `pic.get` on its way (amendments 34): which part of the picture's file is
//! next. When it goes out is the host's to say: speech goes first.

use std::time::{Duration, Instant};

use arc_proto::sealed::{pic_parts, Event, MAX_PIC_PART};

/// What is left of a `pic.get`.
pub struct Asked {
    id: u32,
    off: u32,
    /// Parts still to send, at least 1.
    parts: u32,
    /// When it came, or its last part went out.
    since: Instant,
    /// One of its parts went out.
    begun: bool,
}

/// What a request gets next.
pub enum Part {
    /// This `pic.part`, and what is left of the request.
    Next(Event, Option<Asked>),
    /// Nothing more: another screen came in between, which isn't the
    /// picture's fault.
    Over,
    /// This `pic.none`; its description takes its place
    /// ([`crate::Display::picture_none`]).
    None(Event),
}

impl Asked {
    /// `pic.get {id, off, n}`, just in. An ARC has one at a time: it replaces
    /// the one before.
    pub fn new(id: u32, off: u32, n: u32, now: Instant) -> Self {
        Asked {
            id,
            off,
            parts: pic_parts(n),
            since: now,
            begun: false,
        }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    /// Whether the next part goes out, if each waits for `pause`.
    pub fn due(&self, pause: Duration, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= pause
    }

    /// The next part of `file`, what [`crate::Display::picture`] has for it
    /// now.
    pub fn part(self, file: Option<&[u8]>, now: Instant) -> Part {
        let part = file.and_then(|file| {
            let left = file.get(self.off as usize..).filter(|left| !left.is_empty())?;
            // Always a full one, except the file's last.
            Some((file.len() as u32, left[..left.len().min(MAX_PIC_PART)].to_vec()))
        });
        let Asked { id, off, .. } = self;
        match part {
            Some((size, d)) => {
                let next = off + d.len() as u32;
                let rest = (self.parts > 1 && next < size).then_some(Asked {
                    id,
                    off: next,
                    parts: self.parts - 1,
                    since: now,
                    begun: true,
                });
                Part::Next(Event::PicPart { id, size, off, d }, rest)
            }
            None if self.begun => Part::Over,
            None => Part::None(Event::PicNone { id }),
        }
    }
}
