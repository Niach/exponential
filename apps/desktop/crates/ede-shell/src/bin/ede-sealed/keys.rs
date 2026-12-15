//! #EDE-322 (review K2): the keyboard path of a press-kind prompt (consent,
//! the share chooser, the secret approval), one implementation for all
//! three, kept free of the toolkit so every rule is tested here.
//!
//! - **A quiet keyboard arms it.** No key counts until the keyboard was
//!   quiet (no press, release, repeat or modifier change) for [`QUIET`]
//!   once the prompt is on screen; any key before that restarts the
//!   second. A key held as the prompt appears, its repeats and its release
//!   are such keys, except a key held unchanged for [`STUCK`]: its repeats
//!   are ignored, so a stuck key never leaves the keyboard path dead.
//! - **Armed, only Tab, Shift+Tab and the answering Enter keep it armed**
//!   (re-check K2 a). Any other key, a repeat, or an Enter that answers
//!   nothing clears the focus and disarms: a fresh quiet second is needed.
//! - **The first Tab comes after that.** Tab from nothing focused lands on
//!   the first button (Deny: the declining buttons come first), Shift+Tab
//!   from nothing on the declining button; the order never wraps.
//! - **An allowing Enter** is a fresh press (no repeat), plain or the
//!   keypad's, no modifier, the NEXT key event after the release of the
//!   Tab that focused that button (re-check K2 b; a modifier's release in
//!   between is no key), at least [`AFTER_TAB`] after that Tab's press,
//!   and EVERY Tab since arming came at least [`AFTER_TAB`] after the one
//!   before it (a quicker Tab disarms): the focus rested on each stop (a
//!   shell's quick Tab Tab never reaches an allowing button). Enter on the
//!   declining button declines at once. Escape declines any time.
//!
//! [`Gate::armed`] is THE "is this prompt armed for the keyboard?" (a
//! reserved arm key, if that is decided, goes there).

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// How long the keyboard is quiet before a press-kind prompt takes it.
pub const QUIET: Duration = Duration::from_secs(1);

/// An allowing Enter counts this long after the Tab that focused it, and
/// that Tab this long after the Tab before it.
pub const AFTER_TAB: Duration = Duration::from_millis(500);

/// A key held unchanged this long is stuck: its repeats are no key.
pub const STUCK: Duration = Duration::from_secs(5);

/// A key's next down this soon after its last is its repeat (the
/// toolkit's repeat delay is well below it).
const REPEAT_GAP: Duration = Duration::from_secs(1);

/// The buttons that decline (Escape's).
pub const DECLINING: [&str; 3] = ["deny", "refuse", "cancel"];

/// The buttons that allow something.
pub const ALLOWING: [&str; 6] = ["allow", "ok", "once", "session", "standing", "accept"];

/// Modifier keys by name (a release of one is no key between a Tab and
/// its Enter).
const MODIFIERS: [&str; 12] = ["shift", "control", "ctrl", "alt", "super", "platform", "function", "fn", "meta", "capslock", "altgr", "hyper"];

/// What is focused, by what it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Nothing,
    Declining,
    Allowing,
    /// A pick, a switch: answers nothing.
    Other,
}

impl Focus {
    pub fn of(id: Option<&str>) -> Focus {
        match id {
            None => Focus::Nothing,
            Some(id) if DECLINING.contains(&id) => Focus::Declining,
            Some(id) if ALLOWING.contains(&id) => Focus::Allowing,
            Some(_) => Focus::Other,
        }
    }
}

/// A key's modifiers, as far as the gate cares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    /// Control, Alt, Super or Fn.
    pub other: bool,
}

/// What to do with a key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing happens.
    Stop,
    /// Nothing happens; the focus clears (the prompt disarmed).
    Disarm,
    /// The prompt declines (Escape, Enter on the declining button).
    Decline,
    /// Focus the declining button (Shift+Tab from nothing focused).
    FocusDeclining,
    /// One focus step, no wrap.
    Step { back: bool },
    /// The focused allowing button is pressed: the person's own Enter.
    Allow,
    /// The toolkit takes it (Enter on a pick or a switch).
    Pass,
}

/// The Tab that moved the focus last.
#[derive(Clone, Copy, Debug)]
struct Tabbed {
    at: Instant,
    /// It came [`AFTER_TAB`] or more after the Tab before it.
    rested: bool,
    /// It went up, and nothing came since.
    released: bool,
}

#[derive(Debug, Default)]
pub struct Gate {
    shown: Option<Instant>,
    last_key: Option<Instant>,
    armed: bool,
    /// Keys down: since when, and their last press or repeat.
    down: HashMap<String, (Instant, Instant)>,
    tabbed: Option<Tabbed>,
    /// The last Tab's press (for `rested`), cleared by a disarm.
    last_tab: Option<Instant>,
}

impl Gate {
    /// The prompt is on screen (its first frame).
    pub fn shown(&mut self, now: Instant) {
        self.shown.get_or_insert(now);
    }

    /// Is the prompt armed for the keyboard at `now`? (Before the key at
    /// `now` is counted.)
    pub fn armed(&mut self, now: Instant) -> bool {
        if !self.armed {
            if let Some(shown) = self.shown {
                let since = self.last_key.map_or(shown, |k| k.max(shown));
                self.armed = now.saturating_duration_since(since) >= QUIET;
            }
        }
        self.armed
    }

    fn disarm(&mut self) -> Verdict {
        self.armed = false;
        self.tabbed = None;
        self.last_tab = None;
        Verdict::Disarm
    }

    /// A modifier changed (`held`: one is down now): the quiet second
    /// restarts; a modifier pressed between a Tab and its Enter breaks
    /// the pair, one released does not.
    pub fn modifiers(&mut self, held: bool, now: Instant) {
        self.armed(now);
        self.last_key = Some(now);
        if held {
            self.tabbed = None;
        }
    }

    /// Any other key event: the quiet second restarts.
    pub fn event(&mut self, now: Instant) {
        self.armed(now);
        self.last_key = Some(now);
        self.tabbed = None;
    }

    /// A key went up.
    pub fn up(&mut self, key: &str, now: Instant) {
        self.down.remove(key);
        self.armed(now);
        self.last_key = Some(now);
        self.tabbed = match self.tabbed {
            Some(t) if key == "tab" && !t.released => Some(Tabbed { released: true, ..t }),
            t if MODIFIERS.contains(&key) => t,
            _ => None,
        };
    }

    /// A key went down (or repeats), `focus` focused: what to do.
    pub fn down(&mut self, key: &str, mods: Mods, focus: Focus, now: Instant) -> Verdict {
        if key == "escape" {
            self.last_key = Some(now);
            return Verdict::Decline;
        }
        // A repeat: the key is down and repeated (or went down) within
        // [`REPEAT_GAP`]; a press after a release the prompt never saw is a
        // fresh one.
        let (pressed, repeat) = match self.down.get(key).copied() {
            Some((first, last)) if now.saturating_duration_since(last) < REPEAT_GAP => (first, true),
            _ => (now, false),
        };
        self.down.insert(key.to_string(), (pressed, now));
        // Re-check K2 d: a key stuck down is no key at all.
        if repeat && now.saturating_duration_since(pressed) >= STUCK {
            return Verdict::Stop;
        }
        let armed = self.armed(now);
        self.last_key = Some(now);
        let tabbed = self.tabbed.take();
        if !armed {
            return Verdict::Stop;
        }
        if repeat {
            return self.disarm();
        }
        match key {
            "tab" if !mods.other => {
                // Re-check 2: every Tab since arming rests on the stop
                // before it; a quick one disarms.
                let rested = self.last_tab.is_none_or(|t| now.saturating_duration_since(t) >= AFTER_TAB);
                if !rested {
                    return self.disarm();
                }
                self.last_tab = Some(now);
                self.tabbed = Some(Tabbed { at: now, rested, released: false });
                match (focus, mods.shift) {
                    (Focus::Nothing, true) => Verdict::FocusDeclining,
                    (_, back) => Verdict::Step { back },
                }
            }
            "enter" | "kp_enter" | "keypadenter" if mods == Mods::default() => match focus {
                Focus::Declining => Verdict::Decline,
                Focus::Allowing if tabbed.is_some_and(|t| t.released && t.rested && now.saturating_duration_since(t.at) >= AFTER_TAB) => Verdict::Allow,
                Focus::Other => Verdict::Pass,
                _ => self.disarm(),
            },
            _ => self.disarm(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT: Mods = Mods { shift: true, other: false };
    const CTRL: Mods = Mods { shift: false, other: true };
    const PLAIN: Mods = Mods { shift: false, other: false };

    /// A prompt whose buttons are Deny, Allow (consent) or Deny, Allow
    /// once, Allow for this session (approval): the focus the gate's
    /// verdicts leave, as the eUI order moves it (no wrap).
    struct Prompt {
        gate: Gate,
        order: Vec<&'static str>,
        at: Option<usize>,
        t0: Instant,
        answer: Option<&'static str>,
    }

    impl Prompt {
        fn new(order: &[&'static str]) -> Prompt {
            let t0 = Instant::now();
            let mut gate = Gate::default();
            gate.shown(t0);
            Prompt { gate, order: order.to_vec(), at: None, t0, answer: None }
        }

        fn focus(&self) -> Focus {
            Focus::of(self.at.map(|i| self.order[i]))
        }

        /// Key `key` pressed at `ms` and released 50 ms later.
        fn key(&mut self, key: &str, mods: Mods, ms: u64) {
            let now = self.t0 + Duration::from_millis(ms);
            let v = self.gate.down(key, mods, self.focus(), now);
            self.apply(v);
            self.gate.up(key, now + Duration::from_millis(50));
        }

        fn apply(&mut self, v: Verdict) {
            match v {
                Verdict::Decline => self.answer = self.answer.or(Some("deny")),
                Verdict::Allow => self.answer = self.answer.or(Some(self.order[self.at.unwrap()])),
                Verdict::FocusDeclining => self.at = self.order.iter().position(|b| DECLINING.contains(b)),
                Verdict::Step { back } => {
                    self.at = match (self.at, back) {
                        (None, false) => Some(0),
                        (None, true) => Some(self.order.len() - 1),
                        (Some(i), true) => Some(i.saturating_sub(1)),
                        (Some(i), false) => Some((i + 1).min(self.order.len() - 1)),
                    }
                }
                Verdict::Disarm => self.at = None,
                Verdict::Stop | Verdict::Pass => {}
            }
        }
    }

    const CONSENT: [&str; 2] = ["deny", "allow"];
    const APPROVE: [&str; 3] = ["deny", "once", "session"];
    const SHARE: [&str; 4] = ["output:1", "control", "cancel", "ok"];

    /// Keys at a steady `per_s`, from `start` ms.
    fn typed(p: &mut Prompt, keys: &[(&str, Mods)], start: u64, per_s: u64) {
        for (i, (k, m)) in keys.iter().enumerate() {
            p.key(k, *m, start + i as u64 * 1000 / per_s);
        }
    }

    #[test]
    fn the_reviewers_sequences_answer_nothing_or_deny() {
        // Consent Tab, Tab, Enter at a typist's pace after 700 ms.
        let mut p = Prompt::new(&CONSENT);
        typed(&mut p, &[("tab", PLAIN), ("tab", PLAIN), ("enter", PLAIN)], 800, 8);
        assert_eq!(p.answer, None);
        // Shift+Tab, Enter (one key wrapped to the last button).
        for order in [&CONSENT[..], &APPROVE[..], &SHARE[..]] {
            let mut p = Prompt::new(order);
            p.key("tab", SHIFT, 1500);
            p.key("enter", PLAIN, 2200);
            assert!(p.answer.is_none() || p.answer == Some("deny"), "{order:?}: {:?}", p.answer);
        }
        // Tab held across the arming second (repeats at 30/s), then Enter.
        let mut p = Prompt::new(&CONSENT);
        let now = p.t0 + Duration::from_millis(300);
        let v = p.gate.down("tab", PLAIN, p.focus(), now);
        p.apply(v);
        for i in 1..60 {
            let v = p.gate.down("tab", PLAIN, p.focus(), now + Duration::from_millis(i * 33));
            p.apply(v);
        }
        p.gate.up("tab", now + Duration::from_millis(2000));
        p.key("enter", PLAIN, 2300);
        assert_eq!(p.answer, None);
        // Keypad, Shift and Ctrl Enter on Allow, after a proper Tab.
        for mods in [SHIFT, CTRL] {
            let mut p = Prompt::new(&CONSENT);
            p.key("tab", PLAIN, 1200);
            p.key("tab", PLAIN, 1500);
            p.key("enter", mods, 2400);
            assert_eq!(p.answer, None, "{mods:?}");
        }
        // Re-raised under a stream "a b Tab Tab Enter" at 8 keys/s.
        for _ in 0..10 {
            let mut p = Prompt::new(&CONSENT);
            let stream: Vec<(&str, Mods)> = ["a", "space", "b", "tab", "tab", "enter"].iter().cycle().take(60).map(|k| (*k, PLAIN)).collect();
            typed(&mut p, &stream, 0, 8);
            assert_eq!(p.answer, None);
        }
        // A key held as it appears: its release never arms anything early.
        let mut p = Prompt::new(&CONSENT);
        p.gate.up("enter", p.t0 + Duration::from_millis(600));
        p.key("tab", PLAIN, 1300);
        p.key("tab", PLAIN, 1500);
        p.key("enter", PLAIN, 2100);
        assert_eq!(p.answer, None, "the first Tab came before a quiet second");
    }

    #[test]
    fn a_deliberate_sequence_answers() {
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        assert_eq!(p.focus(), Focus::Declining, "Tab reaches Deny first");
        p.key("tab", PLAIN, 1800);
        assert_eq!(p.focus(), Focus::Allowing);
        p.key("tab", PLAIN, 2400);
        assert_eq!(p.at, Some(1), "no wrap");
        p.key("enter", PLAIN, 3000);
        assert_eq!(p.answer, Some("allow"));
        // Keypad Enter is Enter.
        let mut p = Prompt::new(&APPROVE);
        typed(&mut p, &[("tab", PLAIN), ("tab", PLAIN)], 1100, 2);
        p.key("kp_enter", PLAIN, 2200);
        assert_eq!(p.answer, Some("once"));
    }

    #[test]
    fn enter_too_soon_after_the_tab_disarms() {
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        p.key("tab", PLAIN, 1800);
        p.key("enter", PLAIN, 2100);
        assert_eq!(p.answer, None);
        assert_eq!(p.focus(), Focus::Nothing, "the focus cleared");
        p.key("enter", PLAIN, 2800);
        assert_eq!(p.answer, None, "a later Enter needs a quiet second and a Tab again");
        p.key("tab", PLAIN, 4000);
        p.key("tab", PLAIN, 4600);
        p.key("enter", PLAIN, 5200);
        assert_eq!(p.answer, Some("allow"));
    }

    /// Re-check K2: the reviewer's sequences after one reading pause.
    #[test]
    fn a_pause_then_shell_typing_answers_nothing() {
        let k = |ks: &[&'static str]| -> Vec<(&'static str, Mods)> { ks.iter().map(|k| (*k, PLAIN)).collect() };
        // 1 s pause, `cd fo<Tab><Tab>o/ba<Enter>` at 8 keys/s.
        for order in [&CONSENT[..], &APPROVE[..]] {
            let mut p = Prompt::new(order);
            typed(&mut p, &k(&["c", "d", "space", "f", "o", "tab", "tab", "o", "slash", "b", "a", "enter"]), 1000, 8);
            assert_eq!(p.answer, None, "{order:?}");
        }
        // 1 s pause, Tab Tab Tab (slowly, each resting), two letters, Enter.
        let mut p = Prompt::new(&APPROVE);
        for (key, ms) in [("tab", 1000), ("tab", 1600), ("tab", 2200), ("x", 2400), ("y", 2500), ("enter", 3100)] {
            p.key(key, PLAIN, ms);
        }
        assert_eq!(p.answer, None);
        assert_eq!(p.focus(), Focus::Nothing);
        // `ls` Enter, 1.2 s pause, Tab Tab at 8 keys/s, 0.6 s, Enter.
        for order in [&CONSENT[..], &APPROVE[..]] {
            let mut p = Prompt::new(order);
            typed(&mut p, &k(&["l", "s", "enter"]), 0, 8);
            typed(&mut p, &k(&["tab", "tab"]), 1450, 8);
            p.key("enter", PLAIN, 2175);
            assert_eq!(p.answer, None, "{order:?}: a quick Tab Tab never rests on Deny");
        }
    }

    /// Re-check 2: a quick Tab anywhere since arming disarms, not only the
    /// last one before Enter.
    #[test]
    fn every_tab_since_arming_rests() {
        // Approve: quick Tab, Tab, then 0.6 s, Tab, 0.6 s, Enter.
        let mut p = Prompt::new(&APPROVE);
        for (key, ms) in [("tab", 1100), ("tab", 1225), ("tab", 1825), ("enter", 2425)] {
            p.key(key, PLAIN, ms);
        }
        assert_eq!(p.answer, None, "Approve: {:?}", p.at);
        // The chooser: Tab ×3 quick, 0.6 s, Tab, 0.6 s, Enter.
        let mut p = Prompt::new(&SHARE);
        for (key, ms) in [("tab", 1100), ("tab", 1225), ("tab", 1350), ("tab", 1950), ("enter", 2550)] {
            p.key(key, PLAIN, ms);
        }
        assert_eq!(p.answer, None, "Share: {:?}", p.at);
        // Resting on each stop answers.
        let mut p = Prompt::new(&APPROVE);
        for (key, ms) in [("tab", 1100), ("tab", 1700), ("tab", 2300), ("enter", 2900)] {
            p.key(key, PLAIN, ms);
        }
        assert_eq!(p.answer, Some("session"));
    }

    /// Re-check K2 b: the allowing Enter is the next key event after the
    /// release of the Tab that focused its button.
    #[test]
    fn nothing_comes_between_the_tab_and_its_enter() {
        // Enter while the Tab is still down.
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        let tab = p.t0 + Duration::from_millis(1800);
        let v = p.gate.down("tab", PLAIN, p.focus(), tab);
        p.apply(v);
        let v = p.gate.down("enter", PLAIN, p.focus(), tab + Duration::from_millis(600));
        p.apply(v);
        assert_eq!(p.answer, None);
        // A modifier pressed in between.
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        p.key("tab", PLAIN, 1800);
        p.gate.modifiers(true, p.t0 + Duration::from_millis(2000));
        p.gate.modifiers(false, p.t0 + Duration::from_millis(2100));
        p.key("enter", PLAIN, 2400);
        assert_eq!(p.answer, None);
        // Another key's release in between.
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        p.key("tab", PLAIN, 1800);
        p.gate.up("x", p.t0 + Duration::from_millis(2000));
        p.key("enter", PLAIN, 2400);
        assert_eq!(p.answer, None);
        // Shift+Tab back onto an allowing button; Shift released after Tab.
        let mut p = Prompt::new(&APPROVE);
        for ms in [1000, 1600, 2200] {
            p.key("tab", PLAIN, ms);
        }
        p.gate.modifiers(true, p.t0 + Duration::from_millis(2700));
        p.key("tab", SHIFT, 2800);
        p.gate.modifiers(false, p.t0 + Duration::from_millis(2900));
        p.key("enter", PLAIN, 3400);
        assert_eq!(p.answer, Some("once"));
    }

    /// A release the prompt never saw makes no later press a repeat.
    #[test]
    fn a_lost_release_sticks_nothing() {
        let mut p = Prompt::new(&CONSENT);
        let v = p.gate.down("enter", PLAIN, p.focus(), p.t0 + Duration::from_millis(200));
        p.apply(v);
        p.key("tab", PLAIN, 1300);
        p.key("tab", PLAIN, 1900);
        p.key("enter", PLAIN, 2500);
        assert_eq!(p.answer, Some("allow"));
    }

    /// Re-check K2 d: a key stuck down never leaves the keyboard path dead.
    #[test]
    fn a_stuck_key_stops_counting_after_five_seconds() {
        let mut p = Prompt::new(&CONSENT);
        let stuck = |p: &mut Prompt, from: u64, to: u64| {
            let mut ms = from;
            while ms < to {
                let v = p.gate.down("a", PLAIN, p.focus(), p.t0 + Duration::from_millis(ms));
                p.apply(v);
                ms += 33;
            }
        };
        stuck(&mut p, 0, 5600);
        p.key("tab", PLAIN, 5600);
        assert_eq!(p.focus(), Focus::Nothing, "not yet: the key counted until 5 s");
        stuck(&mut p, 5600, 6700);
        p.key("tab", PLAIN, 6700);
        stuck(&mut p, 6760, 7300);
        assert_eq!(p.focus(), Focus::Declining, "armed: the stuck key's repeats are no key");
        let v = p.gate.down("tab", PLAIN, p.focus(), p.t0 + Duration::from_millis(7300));
        p.apply(v);
        p.gate.up("tab", p.t0 + Duration::from_millis(7350));
        p.key("enter", PLAIN, 7900);
        assert_eq!(p.answer, Some("allow"));
    }

    #[test]
    fn shift_tab_from_nothing_lands_on_the_declining_button_and_enter_declines() {
        for order in [&CONSENT[..], &APPROVE[..], &SHARE[..]] {
            let mut p = Prompt::new(order);
            p.key("tab", SHIFT, 1200);
            assert_eq!(p.focus(), Focus::Declining, "{order:?}");
            p.key("enter", PLAIN, 1300);
            assert_eq!(p.answer, Some("deny"), "{order:?}: Enter on the declining button answers at once");
        }
        // Shift+Tab never wraps past the first stop to the widest choice.
        for order in [&CONSENT[..], &APPROVE[..]] {
            let mut p = Prompt::new(order);
            p.key("tab", PLAIN, 1200);
            p.key("tab", SHIFT, 1800);
            assert_eq!(p.focus(), Focus::Declining, "{order:?}");
        }
    }

    #[test]
    fn escape_declines_any_time_and_space_never_presses() {
        let mut p = Prompt::new(&CONSENT);
        p.key("escape", PLAIN, 100);
        assert_eq!(p.answer, Some("deny"));
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        p.key("tab", PLAIN, 1500);
        p.key("space", PLAIN, 2200);
        assert_eq!(p.answer, None);
    }
}
