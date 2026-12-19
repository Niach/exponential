//! #EXP-2818 (Voice listening): what this process, the app that HEARS the
//! person, tells the desktop about listening, and what it does with the
//! desktop's answer (`screen-memory.json` VOICE LISTENING).
//!
//! The desktop keeps the state per hearing app it recognises (the signed
//! app, or the app it started itself). A build it does not take for one (a
//! developer's, an unsigned one) is an UNDECLARED sender: its "not
//! listening" is still a closing event every time, its "listening" is
//! refused, and nothing it says lasts. For such a sender only the person's
//! own Mute and the other closing events are said, once each; nothing is
//! said again on a timer (each repeated "not listening" would be a new
//! closing event), and the refusal is nothing the person did, so nothing is
//! shown for it. The turns this process hosts are closed by its own latch
//! either way ([`crate::voice_over`]).

/// The desktop's answer to one say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// Taken.
    Taken,
    /// No desktop here keeps it (none, or one from before it did).
    Nothing,
    /// The desktop does not take this process for a hearing app (its
    /// Forbidden): why.
    Forbidden(String),
    /// It could not be told: why.
    Failed(String),
}

/// The wire to the desktop.
pub(crate) trait Wire {
    /// One say, and the number of the connection it went out on (a new
    /// number = a new connection: the desktop restarted, the line broke,
    /// another desktop).
    fn say(&mut self, listening: bool) -> (Said, u64);
    /// The number the next say would go out on, WITHOUT saying anything: it
    /// changes when the desktop behind the held connection is gone.
    fn connection(&mut self) -> u64;
}

/// What the app last said, where, and whether the desktop there takes it
/// for a hearing app.
#[derive(Debug, Default)]
pub(crate) struct Hearing {
    /// The standing state: `Some(false)` = the person muted.
    state: Option<bool>,
    /// The connection the standing state was last said on.
    said_on: Option<u64>,
    /// The connection a "listening" of this process was TAKEN on: there the
    /// desktop takes it for a hearing app, and the same state said twice
    /// changes nothing. A "not listening" proves nothing (the desktop takes
    /// it from anyone), so after one on a new connection this is unknown.
    declared: Option<u64>,
    /// The connection a "listening" was refused on (Forbidden): there this
    /// process is an undeclared sender. Set by nothing else.
    refused: Option<u64>,
    /// A desktop answered at all: there is one to say things again to.
    pub(crate) reached: bool,
}

impl Hearing {
    fn say(&mut self, wire: &mut dyn Wire, listening: bool) -> Result<(), String> {
        let (said, connection) = wire.say(listening);
        match said {
            Said::Taken => {
                self.reached = true;
                self.said_on = Some(connection);
                if listening {
                    self.declared = Some(connection);
                    self.refused = None;
                } else if self.declared != Some(connection) {
                    self.declared = None;
                }
                Ok(())
            }
            Said::Nothing => {
                self.said_on = Some(connection);
                Ok(())
            }
            // Only a refused "listening" says this process is no hearing
            // app there; a refused "not listening" is a failure to show.
            Said::Forbidden(why) if listening => {
                self.reached = true;
                self.said_on = Some(connection);
                self.declared = None;
                if self.refused != Some(connection) {
                    log::info!("[voice] the desktop does not take this app for the one that hears the person ({why}): its Mute closes what runs and does not last there");
                }
                self.refused = Some(connection);
                Ok(())
            }
            Said::Forbidden(why) | Said::Failed(why) => Err(why),
        }
    }

    /// The tray's Mute changed. `Err` = the desktop could not be told (the
    /// caller shows it). Muted, the one "not listening" is said every time,
    /// undeclared or not: the closing event is all the desktop gives an
    /// undeclared sender.
    pub(crate) fn muted(&mut self, wire: &mut dyn Wire, muted: bool) -> Result<(), String> {
        self.state = Some(!muted);
        self.say(wire, !muted)
    }

    /// A closing event that is not Mute: "not listening", then "listening"
    /// again unless the person muted (or the desktop refuses this process
    /// that word on this connection anyway).
    pub(crate) fn closing(&mut self, wire: &mut dyn Wire) -> Result<(), String> {
        self.say(wire, false)?;
        if self.state != Some(false) && (self.refused.is_none() || self.refused != self.said_on) {
            self.state = Some(true);
            self.say(wire, true)?;
        }
        Ok(())
    }

    /// The timer. The standing state is said again
    /// - ONCE on every new connection (the desktop restarted, or another
    ///   one answers now): a desktop that takes the app must learn a Mute
    ///   that stands, whatever the old one said of this process; and
    /// - on a connection where the desktop takes this process for a hearing
    ///   app, every time (the same state twice changes nothing there, and a
    ///   line that broke is found).
    /// Never twice on one connection for a sender not known to be declared:
    /// each repeated "not listening" would be a new closing event.
    pub(crate) fn again(&mut self, wire: &mut dyn Wire) -> Result<(), String> {
        let Some(listening) = self.state else { return Ok(()) };
        let connection = wire.connection();
        if self.said_on != Some(connection) || self.declared == Some(connection) {
            return self.say(wire, listening);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A desktop: what it answers a "listening", and everything it was told.
    struct Desk {
        listening: Said,
        told: Vec<bool>,
        connection: u64,
    }

    impl Wire for Desk {
        fn say(&mut self, listening: bool) -> (Said, u64) {
            self.told.push(listening);
            (if listening { self.listening.clone() } else { Said::Taken }, self.connection)
        }

        fn connection(&mut self) -> u64 {
            self.connection
        }
    }

    fn desk(listening: Said) -> Desk {
        Desk { listening, told: Vec::new(), connection: 1 }
    }

    /// A declared app: Mute lasts and is said again on the timer; a closing
    /// event is "not listening" and at once "listening" again.
    #[test]
    fn a_declared_app_says_its_state_again_and_pulses_a_closing_event() {
        let (mut hearing, mut desk) = (Hearing::default(), desk(Said::Taken));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert!(desk.told.is_empty(), "nothing said yet: nothing to say again");
        assert_eq!(hearing.closing(&mut desk), Ok(()));
        assert_eq!(desk.told, [false, true], "a closing event before anything else: it only moves the generation");
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        assert_eq!(hearing.closing(&mut desk), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told[2..], [true, false, true, true]);
        assert_eq!(hearing.muted(&mut desk, true), Ok(()));
        assert_eq!(hearing.closing(&mut desk), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told[6..], [false, false, false], "muted: Mute, a closing event and the timer all say not listening, never listening");
    }

    /// The desktop refuses this process "listening" (Forbidden): nothing is
    /// shown, nothing is said again on the timer, and the person's Mute
    /// still says its one "not listening" each time.
    #[test]
    fn an_undeclared_sender_shows_nothing_says_nothing_again_and_still_mutes() {
        let (mut hearing, mut desk) = (Hearing::default(), desk(Said::Forbidden("only the signed Exponential app says it listens".into())));
        assert_eq!(hearing.muted(&mut desk, true), Ok(()));
        assert_eq!(hearing.muted(&mut desk, false), Ok(()), "a refused unmute is nothing the person did: not shown");
        assert_eq!(desk.told, [false, true]);
        // The timer says nothing, neither value, however often it fires.
        for _ in 0..3 {
            assert_eq!(hearing.again(&mut desk), Ok(()));
        }
        assert_eq!(desk.told, [false, true]);
        // Mute again, and again: one "not listening" each, no timer after.
        assert_eq!(hearing.muted(&mut desk, true), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        assert_eq!(hearing.muted(&mut desk, true), Ok(()));
        assert_eq!(desk.told, [false, true, false, true, false], "each Mute is said once; each unmute asks once and is refused quietly");
        // A closing event: its one "not listening", nothing after it.
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        let before = desk.told.len();
        assert_eq!(hearing.closing(&mut desk), Ok(()));
        assert_eq!(desk.told[before..], [false]);
    }

    /// A Mute that stands reaches a NEW desktop: the app was refused on
    /// connection 1 and the person muted; then the desktop restarts (or
    /// another one answers) and would take the app. The timer says the Mute
    /// once on the new connection, although it is quiet on the old one, and
    /// not again until the desktop is known to take the app.
    #[test]
    fn a_standing_mute_is_said_once_on_a_new_connection() {
        let (mut hearing, mut desk) = (Hearing::default(), desk(Said::Forbidden("no".into())));
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        assert_eq!(hearing.muted(&mut desk, true), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told, [true, false], "refused on connection 1: the timer is quiet there");
        desk.connection = 2;
        desk.listening = Said::Taken;
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told, [true, false, false], "the new desktop hears the Mute");
        for _ in 0..3 {
            assert_eq!(hearing.again(&mut desk), Ok(()));
        }
        assert_eq!(desk.told.len(), 3, "once: a not-listening proves nothing about this sender");
        // Unmuted there, the app is taken: from then on the timer speaks.
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told[3..], [true, true]);
        // And a listening state reaches a new connection the same way.
        desk.connection = 3;
        desk.listening = Said::Forbidden("no".into());
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told[5..], [true], "asked once on connection 3, refused, quiet again");
    }

    /// Only the Forbidden answer to a "listening" makes a sender undeclared:
    /// a transport error is shown and the timer goes on; a new connection
    /// asks again; an accepted "listening" ends it.
    #[test]
    fn only_a_forbidden_listening_sets_it_and_a_new_connection_asks_again() {
        let (mut hearing, mut desk) = (Hearing::default(), desk(Said::Failed("eDE: broken pipe".into())));
        assert_eq!(hearing.muted(&mut desk, false), Err("eDE: broken pipe".to_string()), "a failure is shown");
        assert_eq!(hearing.again(&mut desk), Err("eDE: broken pipe".to_string()), "and tried again on the timer");
        desk.listening = Said::Forbidden("no".into());
        assert_eq!(hearing.again(&mut desk), Ok(()));
        let told = desk.told.len();
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told.len(), told, "undeclared now: the timer is quiet");
        // An accepted "listening" ends it: the timer says the state again.
        desk.listening = Said::Taken;
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        assert_eq!(hearing.again(&mut desk), Ok(()));
        assert_eq!(desk.told[told..], [true, true], "declared: the timer says the state again");
        // A "not listening" proves nothing: a fresh app that mutes first is
        // not known to be declared, so the timer does not repeat it.
        let (mut fresh, mut other) = (Hearing::default(), Desk { listening: Said::Taken, told: Vec::new(), connection: 1 });
        assert_eq!(fresh.muted(&mut other, true), Ok(()));
        assert_eq!(fresh.again(&mut other), Ok(()));
        assert_eq!(other.told, [false], "said once, not again");
        // A desktop that keeps none of it: nothing shown, nothing latched.
        let mut hearing = Hearing::default();
        desk.listening = Said::Nothing;
        assert_eq!(hearing.muted(&mut desk, false), Ok(()));
        assert!(!hearing.reached);
    }
}
