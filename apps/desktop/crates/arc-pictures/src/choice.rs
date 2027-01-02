//! "Load pictures from the web" as the person set it, and when (amendments 39,
//! `pictures.web`). One setting for a person's phones and computers: the newest
//! choice counts, and the phones and computers tell each other.

/// A choice. Nobody made one = there is none, and that is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub on: bool,
    /// In unix seconds, by the clock of whoever keeps it.
    pub at: u64,
}

/// On a phone: the person moves the switch.
pub fn set(had: Option<Choice>, on: bool, now: u64) -> Choice {
    // Always newer than the last one, whatever the clock did meanwhile.
    Choice {
        on,
        at: had.map_or(now, |had| now.max(had.at.saturating_add(1))),
    }
}

/// On a phone: a computer said what it has.
pub fn told(had: Option<Choice>, says: Choice) -> Choice {
    let Some(had) = had else { return says };
    match says.at.cmp(&had.at) {
        std::cmp::Ordering::Greater => says,
        std::cmp::Ordering::Equal => Choice { on: had.on && says.on, ..had },
        // The same choice, with the computer's time: this phone's clock was
        // ahead, and said again it must not look new.
        std::cmp::Ordering::Less if says.on == had.on => says,
        // The phone's newer one is on its way.
        std::cmp::Ordering::Less => had,
    }
}

/// How far quick presses can get ahead of the clock, a second each.
const QUICK: u64 = 10;

/// On a computer: what it has, and the last one from a clock that is ahead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub choice: Option<Choice>,
    /// As it was said: said again, it is no new one.
    pub ahead: Option<Choice>,
}

impl Kept {
    /// A phone says `new`. `true` = taken.
    pub fn take(&mut self, new: Choice, now: u64) -> bool {
        let ahead = new.at > now;
        if ahead && self.ahead == Some(new) {
            return false;
        }
        let at = match self.choice {
            None => new.at.min(now),
            Some(had) => {
                let near = had.at <= now.saturating_add(QUICK);
                let next = if near { now.max(had.at.saturating_add(1)) } else { now };
                if ahead {
                    // Made just now, as far as anybody can tell.
                    next
                } else if had.at > now {
                    // The computer's own clock may have been ahead then, so
                    // nobody knows which is newer. Off is never lost over that.
                    if new.on || (near && !had.on) {
                        return false;
                    }
                    next
                } else if new.at > had.at || (new.at == had.at && had.on && !new.on) {
                    new.at
                } else {
                    return false;
                }
            }
        };
        self.choice = Some(Choice { on: new.on, at });
        if ahead {
            self.ahead = Some(new);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn on(at: u64) -> Choice {
        Choice { on: true, at }
    }

    fn off(at: u64) -> Choice {
        Choice { on: false, at }
    }

    /// What a computer says back after `phone` told it `choice`.
    fn says(computer: &mut Kept, choice: Choice, now: u64) -> Choice {
        computer.take(choice, now);
        computer.choice.unwrap()
    }

    #[test]
    fn the_newest_counts_and_off_wins_a_tie() {
        let mut c = Kept::default();
        assert!(c.take(on(100), NOW));
        assert!(!c.take(on(100), NOW), "said again");
        assert!(c.take(off(100), NOW));
        assert!(!c.take(on(100), NOW) && !c.take(on(99), NOW));
        assert!(c.take(on(200), NOW));
        assert_eq!(c.choice, Some(on(200)));
    }

    /// The phone that is ahead says its old "on" again and again.
    #[test]
    fn an_old_choice_from_a_clock_that_is_ahead_undoes_nothing() {
        for hears_back in [true, false] {
            let mut c = Kept::default();
            let mut phone = set(None, true, NOW + 9999);
            let back = says(&mut c, phone, NOW);
            assert_eq!(back, on(NOW));
            if hears_back {
                phone = told(Some(phone), back);
                assert_eq!(phone, on(NOW));
            }
            assert!(c.take(off(NOW + 10), NOW + 10), "the other phone");
            assert!(!c.take(phone, NOW + 20), "it connects again");
            let back = c.choice.unwrap();
            assert_eq!(back, off(NOW + 10));
            if hears_back {
                phone = told(Some(phone), back);
                assert_eq!(phone, off(NOW + 10));
            }
            // And its next one counts.
            let next = set(Some(phone), !back.on, NOW + 9999 + 30);
            assert!(c.take(next, NOW + 30) && c.choice.unwrap().on);
        }
    }

    /// The computer's clock was ahead and was put right.
    #[test]
    fn off_counts_after_the_computers_clock_was_put_right() {
        let mut c = Kept::default();
        assert!(c.take(on(NOW), NOW + 5000));
        // The phone is ahead of even that, so the computer's time is kept.
        assert!(c.take(on(NOW + 9999), NOW + 5000));
        assert_eq!(c.choice, Some(on(NOW + 5000)));
        // A second later, as a message takes.
        assert!(c.take(off(NOW + 99), NOW + 100));
        assert_eq!(c.choice, Some(off(NOW + 100)));
        assert!(c.take(on(NOW + 200), NOW + 200), "and then everything as usual");
    }

    #[test]
    fn a_phone_takes_what_is_newer() {
        assert_eq!(told(None, on(5)), on(5), "never touched there");
        assert_eq!(told(Some(off(5)), on(6)), on(6));
        assert_eq!(told(Some(off(5)), on(5)), off(5));
        assert_eq!(told(Some(on(5)), off(5)), off(5));
        assert_eq!(told(Some(off(7)), on(6)), off(7));
        assert_eq!(set(Some(on(50)), false, 40), off(51), "its clock went back");
        // Quick presses, all within a second, in order.
        let (mut c, mut had) = (Kept::default(), None);
        for i in 0..6 {
            let new = set(had, i % 2 == 0, NOW);
            had = Some(new);
            assert!(c.take(new, NOW), "{i}");
            assert_eq!(c.choice.unwrap().on, i % 2 == 0);
            had = Some(told(had, c.choice.unwrap()));
            assert_eq!(had.unwrap().on, i % 2 == 0);
        }
    }
}
