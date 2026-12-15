//! #EDE-322 (review K2): the keyboard path of a press-kind prompt (consent,
//! the share chooser, the secret approval), one implementation for all
//! three, kept free of the toolkit so every rule is tested here.
//!
//! - **A quiet keyboard arms it.** No key counts until the keyboard was
//!   quiet (no press, release or repeat) for [`QUIET`] once the prompt is
//!   on screen; any key before that restarts the second. A key held as the
//!   prompt appears, its repeats and its release are such keys.
//! - **The first Tab comes after that.** Tab from nothing focused lands on
//!   the first button (Deny: the declining buttons come first), Shift+Tab
//!   from nothing on the declining button; the order never wraps.
//! - **An allowing Enter** is a fresh press (no repeat), plain or the
//!   keypad's, no modifier, at least [`AFTER_TAB`] after the Tab that
//!   focused that button. Enter on the declining button declines at once.
//!   Escape declines any time. Space and every other key reach nothing.
//!
//! [`Gate::armed`] is THE "is this prompt armed for the keyboard?" (a
//! reserved arm key, if that is decided, goes there).

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

/// How long the keyboard is quiet before a press-kind prompt takes it.
pub const QUIET: Duration = Duration::from_secs(1);

/// An allowing Enter counts this long after the Tab that focused it.
pub const AFTER_TAB: Duration = Duration::from_millis(500);

/// The buttons that decline (Escape's).
pub const DECLINING: [&str; 3] = ["deny", "refuse", "cancel"];

/// The buttons that allow something.
pub const ALLOWING: [&str; 6] = ["allow", "ok", "once", "session", "standing", "accept"];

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

#[derive(Debug, Default)]
pub struct Gate {
    shown: Option<Instant>,
    last_key: Option<Instant>,
    armed: bool,
    down: HashSet<String>,
    tabbed: Option<Instant>,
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

    /// Any key event (a modifier, a release): the quiet second restarts.
    pub fn event(&mut self, now: Instant) {
        self.armed(now);
        self.last_key = Some(now);
    }

    /// A key went up.
    pub fn up(&mut self, key: &str, now: Instant) {
        self.down.remove(key);
        self.event(now);
    }

    /// A key went down (or repeats), `focus` focused: what to do.
    pub fn down(&mut self, key: &str, mods: Mods, focus: Focus, now: Instant) -> Verdict {
        let armed = self.armed(now);
        self.last_key = Some(now);
        let repeat = !self.down.insert(key.to_string());
        if key == "escape" {
            return Verdict::Decline;
        }
        if !armed || repeat {
            return Verdict::Stop;
        }
        match key {
            "tab" if !mods.other => {
                self.tabbed = Some(now);
                match (focus, mods.shift) {
                    (Focus::Nothing, true) => Verdict::FocusDeclining,
                    (_, back) => Verdict::Step { back },
                }
            }
            "enter" | "kp_enter" | "keypadenter" if mods == Mods::default() => match focus {
                Focus::Declining => Verdict::Decline,
                Focus::Allowing if self.tabbed.is_some_and(|t| now.saturating_duration_since(t) >= AFTER_TAB) => Verdict::Allow,
                Focus::Other => Verdict::Pass,
                _ => Verdict::Stop,
            },
            _ => Verdict::Stop,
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
        p.key("tab", PLAIN, 1600);
        assert_eq!(p.focus(), Focus::Allowing);
        p.key("tab", PLAIN, 1900);
        assert_eq!(p.at, Some(1), "no wrap");
        p.key("enter", PLAIN, 2600);
        assert_eq!(p.answer, Some("allow"));
        // Keypad Enter is Enter.
        let mut p = Prompt::new(&APPROVE);
        typed(&mut p, &[("tab", PLAIN), ("tab", PLAIN)], 1100, 4);
        p.key("kp_enter", PLAIN, 2200);
        assert_eq!(p.answer, Some("once"));
    }

    #[test]
    fn enter_too_soon_after_the_tab_answers_nothing() {
        let mut p = Prompt::new(&CONSENT);
        p.key("tab", PLAIN, 1200);
        p.key("tab", PLAIN, 1500);
        p.key("enter", PLAIN, 1800);
        assert_eq!(p.answer, None);
        p.key("enter", PLAIN, 2100);
        assert_eq!(p.answer, Some("allow"), "a later fresh Enter still counts");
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
            p.key("tab", SHIFT, 1400);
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
