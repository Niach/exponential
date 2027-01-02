//! The phone goes away and comes back (amendments 27, #ARC-94). iOS puts the
//! app to sleep seconds after the screen locks, and the ARC doesn't notice:
//! it goes on with the session it has.

use std::time::{Duration, Instant, SystemTime};

use arc_proto::frame::Kind;
use arc_proto::noise::WaitsFor;
use arc_proto::relay::Envelope;
use arc_proto::sealed::{AppName, Command, Event, Sealed, State};
use arc_voice::Lang;

use super::{Asker, Connected, Hub, Phase, Turn, MAX_TEXT, PREVIEW_TURN};
use crate::audio::MicIn;
use crate::session::{hex, ArcStanding, Trust};

/// How long an ARC's session is kept while its phone is away.
pub const KEEP_SESSION: Duration = Duration::from_secs(24 * 60 * 60);
/// How long an answer waits for the phone.
pub const KEEP_ANSWER: Duration = Duration::from_secs(10 * 60);
/// An answer older than this is only shown, not spoken.
pub const SPEAK_WITHIN: Duration = Duration::from_secs(60);
/// The most answers and questions kept.
const MAX_KEPT: usize = 8;

/// A moment, by both clocks: `Instant` stands still while the computer
/// sleeps, the wall clock may be set back. The longer time counts.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stamp {
    at: Instant,
    wall: SystemTime,
}

impl Stamp {
    pub(super) fn new(now: Instant) -> Self {
        Stamp {
            at: now,
            wall: SystemTime::now(),
        }
    }

    pub(super) fn age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.at)
            .max(self.wall.elapsed().unwrap_or_default())
    }
}

/// What an ARC did not get, besides answers and questions.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Missed {
    /// Glances, the voice list or the app list.
    pub modules: bool,
    /// The app list: it goes out as soon as the phone says something.
    pub apps: bool,
    /// A sent DISPLAY message or `display.clear`.
    pub screen: bool,
}

/// An answer, until it is too old to give again.
pub(super) struct Answer {
    pub arc: [u8; 32],
    pub turn: u32,
    pub text: String,
    /// The language to speak it in; `None` = it is only shown.
    pub lang: Option<Lang>,
    pub at: Stamp,
    /// The message it went out as; `None` = it waits for the phone.
    pub sent: Option<Vec<u8>>,
}

/// An open question of the agent, never answered by itself.
#[derive(Clone)]
pub(super) struct Question {
    pub arc: [u8; 32],
    pub ask: String,
    pub text: String,
    pub options: Vec<String>,
    /// The options say more than their labels, which only an ARC that shows
    /// every question in full gets.
    pub described: bool,
    /// As [`Answer::sent`].
    pub sent: Option<Vec<u8>>,
}

impl Connected {
    /// Sealed, and its phone is here.
    pub(super) fn here(&self) -> bool {
        self.session.is_sealed() && self.away.is_none()
    }

    /// Whether the session may be used (again): the phone and the ARC are
    /// still the user's, and the phone wasn't away for too long.
    pub(super) fn may_go_on(&self, trust: &dyn Trust, now: Instant) -> Result<(), String> {
        if self.away.is_some_and(|since| since.age(now) >= KEEP_SESSION) {
            return Err("the phone was away for too long".into());
        }
        self.may_stay(trust)
    }

    fn may_stay(&self, trust: &dyn Trust) -> Result<(), String> {
        if !trust.is_phone(&self.via) {
            return Err("its phone is no phone of this user".into());
        }
        self.session.trusted(trust).map_err(|e| format!("the ARC: {e}"))
    }
}

impl Turn {
    /// Everything was said, and the answer is still to come: the ARC isn't
    /// needed for it.
    fn goes_on(&self) -> bool {
        self.turn != PREVIEW_TURN
            && match self.phase {
                Phase::Finishing { .. } => true,
                Phase::Thinking => self.work.is_some(),
                _ => false,
            }
    }
}

impl Hub {
    pub(super) fn is_here(&self, arc: &[u8; 32]) -> bool {
        self.arcs.get(arc).is_some_and(Connected::here)
    }

    pub(super) fn arcs_via(&self, phone: &str) -> Vec<[u8; 32]> {
        let via = self.arcs.iter().filter(|(_, c)| c.via == phone);
        via.map(|(arc, _)| *arc).collect()
    }

    /// `phone`'s connection closed: its ARCs' sessions are kept.
    pub(super) fn phone_away(&mut self, phone: &str, now: Instant) {
        self.batteries.retain(|_, (via, _)| via != phone);
        for arc in self.arcs_via(phone) {
            let c = self.arcs.get_mut(&arc).expect("just listed");
            if c.session.is_sealed() {
                c.away.get_or_insert(Stamp::new(now));
                c.phone_back = false;
                self.display.pause(&arc);
                log::info!("arc: the phone of ARC {} is away, its session is kept", &hex(&arc)[..8]);
            } else {
                self.arcs.remove(&arc);
                self.display.away(&arc);
            }
            self.leave_turn(arc);
        }
    }

    /// `arc` made a new handshake; `waits_for` = the turn it still waits for
    /// (amendments 30, #ARC-109). An ARC that says so sends a lost cancel
    /// again, so nothing else stops the agent: the turn at work goes on, and
    /// an answer the ARC waits for goes out once more. `true` = it waits for
    /// another turn than the one at work: that one is lost.
    pub(super) fn new_session(&mut self, arc: [u8; 32], waits_for: WaitsFor, now: Instant) -> bool {
        let mut lost = false;
        if let Some(t) = self.turn.as_mut().filter(|t| t.arc == arc) {
            let awaited = waits_for == WaitsFor::Turn(t.turn);
            if t.goes_on() && (t.left || waits_for != WaitsFor::Unsaid) {
                t.left = true;
                t.unawaited = waits_for != WaitsFor::Unsaid && !awaited;
                lost = matches!(waits_for, WaitsFor::Turn(_)) && !awaited;
                if lost {
                    // It hears `idle` first, then that something still runs.
                    match (&mut t.phase, t.work.as_mut()) {
                        (Phase::Finishing { beat, .. }, _) => *beat = now,
                        (_, Some(w)) => w.beat = now,
                        _ => {}
                    }
                }
            } else if awaited {
                self.leave_turn(arc);
            } else {
                // Perhaps cancelled, and the cancel got lost.
                self.drop_turn(true);
            }
        }
        if let WaitsFor::Turn(turn) = waits_for {
            // Of the rest, only what the ARC never got, and not spoken.
            self.answers_of.retain(|a| a.arc != arc || a.turn == turn || a.sent.is_none());
            for a in self.answers_of.iter_mut().filter(|a| a.arc == arc) {
                a.sent = None;
                if a.turn != turn {
                    a.lang = None;
                }
            }
        }
        // The agent waits for the person's word, on a tap too.
        if self.tap_running == Some(arc) || self.turn.as_ref().is_some_and(|t| t.arc == arc) {
            self.questions.iter_mut().filter(|q| q.arc == arc).for_each(|q| q.sent = None);
        } else if matches!(waits_for, WaitsFor::Turn(_)) {
            self.questions.retain(|q| q.arc != arc);
        }
        lost
    }

    /// The running turn of an ARC whose phone just left.
    fn leave_turn(&mut self, arc: [u8; 32]) {
        let Some(t) = self.turn.as_mut().filter(|t| t.arc == arc) else {
            return;
        };
        if t.goes_on() {
            t.left = true;
            return;
        }
        match t.phase {
            // The person was still speaking.
            Phase::Listening => self.drop_turn(false),
            _ if t.turn == PREVIEW_TURN => self.drop_turn(false),
            // Cut off in the middle of the answer: all of it again.
            _ => {
                let (turn, lang) = (t.turn, t.lang);
                if let Some(a) = self.answers_of.iter_mut().find(|a| a.arc == arc && a.turn == turn) {
                    (a.sent, a.lang) = (None, Some(lang));
                }
                self.drop_turn(false);
            }
        }
    }

    /// `phone` said something itself: it is here, whatever its ARCs do. Their app
    /// lists don't wait for a word of the ARC (#ARC-67): the phone shows an app
    /// as on the ARC once it is chosen, and an ARC nobody uses says nothing
    /// when only this side saw the connection drop. After an absence the
    /// phone's device list came first.
    pub(super) fn phone_heard(&mut self, phone: &str) {
        let mut ask = Vec::new();
        for (arc, c) in self.arcs.iter_mut().filter(|(_, c)| c.via == phone) {
            c.phone_back = true;
            if c.session.is_sealed() && std::mem::take(&mut c.missed.apps) {
                ask.push(*arc);
            }
        }
        for arc in ask {
            self.ask_apps(crate::apps::Ask::Here { arc });
        }
    }

    /// The app list of an ARC that isn't heard since its phone was away: out
    /// when the phone is back. The rest of what it missed still waits for the
    /// ARC, and the list goes out again with it.
    pub(super) fn names_to_kept(&mut self, arc: [u8; 32], apps: Vec<AppName>, now: Instant) {
        let Some(c) = self.arcs.get_mut(&arc).filter(|c| c.session.is_sealed()) else {
            return;
        };
        c.missed.modules = true;
        if !c.phone_back {
            c.missed.apps = true;
            return;
        }
        if let Err(why) = c.may_go_on(self.trust.as_ref(), now) {
            return self.end_session(arc, &why);
        }
        match c.session.seal(&Sealed::Event(Event::AppsOn { apps })) {
            Ok(env) => {
                let via = c.via.clone();
                self.send_env(&via, &env);
            }
            Err(e) => log::debug!("arc: seal to {}: {e}", &hex(&arc)[..8]),
        }
    }

    /// Ends `arc`'s session and all that runs for it. Dropping the session
    /// wipes its keys.
    pub(super) fn end_session(&mut self, arc: [u8; 32], why: &str) {
        log::warn!("arc: the session of ARC {} is over: {why}", &hex(&arc)[..8]);
        self.arcs.remove(&arc);
        self.batteries.remove(&arc);
        self.display.away(&arc);
        // Only a short break keeps them, not an end.
        self.display.forget_kept_pictures();
        // Later words of the agent are for nobody.
        if let Some(asked) = self.asked.as_mut().filter(|a| a.arc == arc) {
            asked.over = true;
        }
        self.answers_of.retain(|a| a.arc != arc);
        self.questions.retain(|q| q.arc != arc);
        self.taps.retain(|t| t.arc != arc);
        self.wizard.take_if(|w| w.owner == Asker::Arc(arc));
        if self.turn.as_ref().is_some_and(|t| t.arc == arc) {
            self.drop_turn(true);
        }
        if self.tap_running == Some(arc) {
            self.agent.interrupt();
            self.tap_running = None;
        }
    }

    /// The device list changed: whoever was removed is out at once, also
    /// while away.
    pub(super) fn check_devices(&mut self) {
        let out: Vec<([u8; 32], String)> = self
            .arcs
            .iter()
            .filter_map(|(arc, c)| Some((*arc, c.may_stay(self.trust.as_ref()).err()?)))
            .collect();
        for (arc, why) in out {
            self.end_session(arc, &why);
        }
        // Also one that has no session now.
        if self.display.kept_pictures_for().is_some_and(|arc| self.trust.arc(&arc) != ArcStanding::Mine) {
            self.display.forget_kept_pictures();
        }
    }

    /// No kept session goes on without a fresh device list: the ARC makes a
    /// new handshake, and gets its turn and answer there.
    pub(super) fn drop_kept(&mut self, phone: &str) {
        for arc in self.arcs_via(phone) {
            if self.arcs[&arc].away.is_some() {
                log::info!("arc: the kept session of ARC {} is not used", &hex(&arc)[..8]);
                self.arcs.remove(&arc);
                self.display.away(&arc);
            }
        }
    }

    /// Ends what was kept for too long.
    pub(super) fn forget_old(&mut self, now: Instant) {
        self.answers_of.retain(|a| a.at.age(now) <= KEEP_ANSWER);
        let old = |c: &Connected| c.away.is_some_and(|since| since.age(now) >= KEEP_SESSION);
        let old: Vec<[u8; 32]> = self.arcs.iter().filter(|(_, c)| old(c)).map(|(arc, _)| *arc).collect();
        for arc in old {
            self.end_session(arc, "the phone was away for too long");
        }
    }

    /// A chat message did not get to `phone`.
    pub(super) fn undelivered(&mut self, phone: &str, bytes: &[u8]) {
        let Ok(env) = Envelope::decode(bytes) else { return };
        let Some(c) = self.arcs.get_mut(&env.arc_pk).filter(|c| c.via == phone) else {
            return;
        };
        match env.kind {
            Kind::Display | Kind::Local => c.missed.screen = true,
            _ => {
                let same = |sent: &mut Option<Vec<u8>>| {
                    if sent.as_deref() == Some(bytes) {
                        *sent = None;
                    }
                };
                self.answers_of.iter_mut().for_each(|a| same(&mut a.sent));
                self.questions.iter_mut().for_each(|q| same(&mut q.sent));
                c.missed.modules = true;
                c.missed.apps = true;
                // Sealed, a lost part of a screen looks like anything else.
                c.missed.screen |= c.session.seals_screens();
            }
        }
    }

    /// The answer to `turn`: to the ARC, or kept until its phone is back.
    pub(super) fn answer(&mut self, arc: [u8; 32], turn: u32, text: String, lang: Option<Lang>, now: Instant) {
        debug_assert!(text.len() <= MAX_TEXT);
        let sent = self.event_sent(
            arc,
            Event::Reply {
                turn,
                text: text.clone(),
            },
        );
        if self.answers_of.len() == MAX_KEPT {
            self.answers_of.remove(0);
        }
        self.answers_of.push(Answer {
            arc,
            turn,
            text,
            lang,
            at: Stamp::new(now),
            sent,
        });
    }

    /// Whether `arc` shows this question in full. An ARC that isn't known (yet
    /// or any more) counts as an older one.
    pub(super) fn shows_whole(&self, arc: &[u8; 32], text: &str, options: &[String], described: bool) -> bool {
        match self.arcs.get(arc) {
            Some(c) if c.whole_asks => arc_core::whole::whole_long(text, options),
            _ => !described && arc_core::whole::whole(text, options),
        }
    }

    /// No ARC can show `ask` in full: the agent hears that nobody saw it.
    pub(super) fn refuse(&mut self, ask: &str, now: Instant) {
        log::info!("arc: the ARC can't show all of a question; it is declined there");
        if let Some(w) = self.turn.as_mut().and_then(|t| t.work.as_mut()) {
            (w.sign, w.seen) = (now, true);
            w.ask.take_if(|a| *a == *ask);
        }
        self.agent.refuse(ask);
    }

    /// `ask` needs no answer any more: every ARC that still shows it takes it
    /// away, and the agent's own time starts now.
    pub(super) fn ask_over(&mut self, ask: &str, now: Instant) {
        self.close_questions(|q| q.ask == ask);
        if let Some(w) = self.turn.as_mut().and_then(|t| t.work.as_mut()) {
            if w.ask.take_if(|a| *a == *ask).is_some() {
                w.sign = now;
            }
        }
    }

    /// The questions `over` names are no longer open, and their ARC didn't
    /// answer them: it hears `ask.done` (amendments 37). One that is away gets
    /// [`Self::tell_open`] when it is back.
    pub(super) fn close_questions(&mut self, over: impl Fn(&Question) -> bool) {
        let (closed, open) = std::mem::take(&mut self.questions)
            .into_iter()
            .partition::<Vec<_>, _>(over);
        self.questions = open;
        for q in closed {
            if self.arcs.get(&q.arc).is_some_and(|c| c.whole_asks) {
                self.event(q.arc, Event::AskDone { ask: q.ask });
            }
        }
    }

    /// `asks.open` (amendments 37): the questions still open for `arc`, so one
    /// that was closed meanwhile goes away there. Also when there are none.
    fn tell_open(&mut self, arc: [u8; 32]) {
        if self.arcs.get(&arc).is_some_and(|c| c.whole_asks) {
            let asks = self.questions.iter().filter(|q| q.arc == arc).map(|q| q.ask.clone()).collect();
            self.event(arc, Event::AsksOpen { asks });
        }
    }

    /// The agent's question, as [`Self::answer`].
    pub(super) fn ask(&mut self, mut q: Question) {
        q.sent = self.event_sent(
            q.arc,
            Event::Ask {
                ask: q.ask.clone(),
                text: q.text.clone(),
                options: q.options.clone(),
            },
        );
        self.questions.retain(|old| (old.arc, &old.ask) != (q.arc, &q.ask));
        if self.questions.len() == MAX_KEPT {
            self.questions.remove(0);
        }
        self.questions.push(q);
    }

    /// Sends `e`; the message it went out as, `None` when the ARC isn't here.
    fn event_sent(&mut self, arc: [u8; 32], e: Event) -> Option<Vec<u8>> {
        let before = self.out.len();
        self.event(arc, e);
        self.out.get(before).map(|super::Output::Send { bytes, .. }| bytes.clone())
    }

    /// A genuine new message of `arc`: its phone is here (again), and the ARC
    /// still has the session. What it missed goes out before the message is
    /// handled.
    pub(super) fn heard_from(&mut self, arc: [u8; 32], msg: &Sealed, now: Instant) {
        if let Sealed::Command(Command::TalkStart { turn }) = msg {
            // The number is a new question's now (amendments 30).
            self.answers_of.retain(|a| (a.arc, a.turn) != (arc, *turn));
        }
        let Some(c) = self.arcs.get_mut(&arc) else { return };
        let back = c.away.take();
        let missed = std::mem::take(&mut c.missed);
        let waits = self.answers_of.iter().any(|a| a.arc == arc && a.sent.is_none())
            || self.questions.iter().any(|q| q.arc == arc && q.sent.is_none());
        if let Some(since) = back {
            log::info!("arc: ARC {} goes on after {} s", &hex(&arc)[..8], since.age(now).as_secs());
        }
        if back.is_some() || waits {
            // A new turn begins: nothing of the old one gets in its way.
            let quiet = matches!(msg, Sealed::Command(Command::TalkStart { .. }));
            self.catch_up(arc, now, quiet);
        } else if missed.modules {
            // An `ask.done` may be among what got lost.
            self.tell_open(arc);
        }
        if missed.modules {
            self.send_glance(arc, "tasks");
            self.send_glance(arc, "ci");
            self.send_voices(arc);
            self.ask_apps(crate::apps::Ask::Here { arc });
        }
        if back.is_some() || missed.screen {
            match self.display.resume(arc, missed.screen) {
                Some(messages) => self.send_display(arc, messages),
                None => self.send_clear(arc),
            }
        }
    }

    /// The answers and questions that waited for `arc`, and where its turn
    /// stands. `quiet` = only the texts.
    pub(super) fn catch_up(&mut self, arc: [u8; 32], now: Instant, quiet: bool) {
        let (waiting, rest) = std::mem::take(&mut self.answers_of)
            .into_iter()
            .partition::<Vec<_>, _>(|a| a.arc == arc && a.sent.is_none());
        self.answers_of = rest;
        let mut say = None;
        for mut a in waiting {
            let age = a.at.age(now);
            if age > KEEP_ANSWER {
                continue;
            }
            // Later words that are only shown don't silence the answer.
            if let Some(lang) = a.lang.filter(|_| !quiet && age <= SPEAK_WITHIN) {
                say = Some((a.turn, a.text.clone(), lang));
            }
            let (turn, text) = (a.turn, a.text.clone());
            a.sent = self.event_sent(arc, Event::Reply { turn, text });
            self.answers_of.push(a);
        }
        let speaks = say.is_some_and(|(turn, text, lang)| self.say_late(arc, turn, text, lang));
        let mut thinks = false;
        if let Some(t) = self.turn.as_mut().filter(|t| t.arc == arc) {
            t.left = false;
            // Said and not understood yet looks the same on the ARC.
            thinks = t.goes_on();
        }
        if thinks && !quiet {
            self.state(arc, State::Thinking);
        } else if !speaks && !quiet && self.turn.as_ref().is_none_or(|t| t.arc != arc) {
            self.state(arc, State::Idle);
        }
        let (open, rest) = std::mem::take(&mut self.questions)
            .into_iter()
            .partition::<Vec<_>, _>(|q| q.arc == arc && q.sent.is_none());
        self.questions = rest;
        // It may be another version of the ARC by now, that shows less.
        let (open, cut) = open
            .into_iter()
            .partition::<Vec<_>, _>(|q| self.shows_whole(&arc, &q.text, &q.options, q.described));
        self.questions.extend(open.iter().cloned());
        self.tell_open(arc);
        for q in open {
            self.ask(q);
        }
        for q in cut {
            if !self.questions.iter().any(|other| other.ask == q.ask) {
                self.refuse(&q.ask, now);
            }
        }
    }

    /// Speaks an answer whose turn is over. `false` = not now.
    fn say_late(&mut self, arc: [u8; 32], turn: u32, text: String, lang: Lang) -> bool {
        if self.turn.is_some() || self.sample.is_some() || self.listen.is_busy() {
            return false;
        }
        let mic = match MicIn::new() {
            Ok(mic) => mic,
            Err(e) => {
                log::warn!("arc: opus decoder: {e}");
                return false;
            }
        };
        self.stop_warming();
        self.speech.begin(turn, lang);
        self.turn = Some(Turn {
            arc,
            turn,
            lang,
            phase: Phase::Thinking,
            mic,
            fed: None,
            heard: vec![],
            open: false,
            listening: false,
            began: Instant::now(),
            late: false,
            failed: false,
            said_after: false,
            flushed: false,
            tts: None,
            speaking_sent: false,
            path: None,
            path_changes: 0,
            spoken: false,
            voiced: None,
            work: None,
            preview: Some((text, None)),
            left: false,
            unawaited: false,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_the_computer_slept_counts() {
        let now = Instant::now();
        let slept = Stamp {
            at: now,
            wall: SystemTime::now() - KEEP_SESSION,
        };
        assert!(slept.age(now) >= KEEP_SESSION);
        // A clock set back takes nothing off.
        let set_back = Stamp {
            at: now,
            wall: SystemTime::now() + KEEP_SESSION,
        };
        assert_eq!(set_back.age(now + SPEAK_WITHIN), SPEAK_WITHIN);
    }
}
