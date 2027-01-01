//! Settings › Accessibility › Typing and Mouse (`[accessibility]`, as
//! Cinnamon's): between the person's keyboard and everything else.
//!
//! - **Sticky keys**: a modifier tapped alone stays down for the next key
//!   or click; tapped twice it stays until it is tapped again. Super tapped
//!   twice is Super (the start menu).
//! - **Slow keys**: a key counts once it was held for the delay.
//! - **Bounce keys**: the same key again within the delay is the finger's.
//! - **Mouse keys**: the number pad moves and clicks the pointer while Num
//!   Lock is off.
//!
//! A sealed prompt or the lock that comes, goes or takes another's place
//! starts afresh ([`Ede::typing_aids_prompts`]): no key pressed before it
//! counts after it, and the number pad is itself while one is up. So does
//! an agent's hold of the person's input ([`crate::hold`]).
//!
//! [`Aids`] is pure: keys and the time in, keys out.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{ButtonState, InputTime, KeyState},
    input::keyboard::Keycode,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::{backend::ObjectId, Resource},
    },
    utils::IsAlive,
};

use crate::{config::Accessibility, state::Ede};

/// evdev codes.
const CTRL: [u32; 2] = [29, 97];
const SHIFT: [u32; 2] = [42, 54];
const ALT: [u32; 2] = [56, 100];
const SUPER: [u32; 2] = [125, 126];

fn is_modifier(code: u32) -> bool {
    [CTRL, SHIFT, ALT, SUPER].iter().any(|m| m.contains(&code))
}

/// A key as it goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub code: u32,
    pub pressed: bool,
}

fn key(code: u32, pressed: bool) -> Key {
    Key { code, pressed }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stuck {
    /// For the next key.
    Once,
    /// Until it is tapped again.
    Locked,
}

#[derive(Debug, Default)]
pub struct Aids {
    /// Slow keys: down, but not for long enough yet, and since when.
    waiting: Vec<(u32, Duration)>,
    /// The keys whose press went on.
    down: Vec<u32>,
    /// Bounce keys: when a key last went up.
    released: Vec<(u32, Duration)>,
    /// Sticky keys: down for the apps, up for the finger.
    stuck: Vec<(u32, Stuck)>,
    /// The modifier under the finger with nothing pressed since.
    tapped: Option<u32>,
}

impl Aids {
    /// The person's `key` at `now`.
    pub fn key(&mut self, cfg: &Accessibility, k: Key, now: Duration) -> Vec<Key> {
        if k.pressed {
            if cfg.bounce_keys && self.released.iter().any(|(c, at)| *c == k.code && now.saturating_sub(*at) < millis(cfg.bounce_delay)) {
                return Vec::new();
            }
            if cfg.slow_keys {
                self.waiting.retain(|(c, _)| *c != k.code);
                self.waiting.push((k.code, now));
                return Vec::new();
            }
            return self.accepted(cfg, k.code);
        }
        self.waiting.retain(|(c, _)| *c != k.code);
        if !self.down.contains(&k.code) {
            return Vec::new();
        }
        self.down.retain(|c| *c != k.code);
        self.released.retain(|(c, _)| *c != k.code);
        self.released.push((k.code, now));
        if cfg.sticky_keys && self.tapped == Some(k.code) {
            self.tapped = None;
            return self.tap(k.code);
        }
        vec![key(k.code, false)]
    }

    /// The next time a slow key counts.
    pub fn due(&self, cfg: &Accessibility) -> Option<Duration> {
        self.waiting.iter().map(|(_, at)| *at + millis(cfg.slow_delay)).min()
    }

    /// The slow keys that count at `now`.
    pub fn ripe(&mut self, cfg: &Accessibility, now: Duration) -> Vec<Key> {
        let (ripe, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(|(_, at)| *at + millis(cfg.slow_delay) <= now);
        self.waiting = waiting;
        ripe.into_iter().flat_map(|(code, _)| self.accepted(cfg, code)).collect()
    }

    fn accepted(&mut self, cfg: &Accessibility, code: u32) -> Vec<Key> {
        self.down.push(code);
        if !cfg.sticky_keys {
            return vec![key(code, true)];
        }
        if is_modifier(code) {
            self.tapped = Some(code);
            // It is down already.
            return if self.stuck.iter().any(|(c, _)| *c == code) { Vec::new() } else { vec![key(code, true)] };
        }
        self.tapped = None;
        let mut out = vec![key(code, true)];
        out.extend(self.used());
        out
    }

    fn tap(&mut self, code: u32) -> Vec<Key> {
        match self.stuck.iter().position(|(c, _)| *c == code) {
            None => {
                self.stuck.push((code, Stuck::Once));
                Vec::new()
            }
            Some(i) if self.stuck[i].1 == Stuck::Once && !SUPER.contains(&code) => {
                self.stuck[i].1 = Stuck::Locked;
                Vec::new()
            }
            Some(i) => {
                self.stuck.remove(i);
                vec![key(code, false)]
            }
        }
    }

    /// A key or a click took the modifiers that were down for one.
    pub fn used(&mut self) -> Vec<Key> {
        let (once, locked): (Vec<_>, Vec<_>) = std::mem::take(&mut self.stuck).into_iter().partition(|(_, s)| *s == Stuck::Once);
        self.stuck = locked;
        once.into_iter().map(|(code, _)| key(code, false)).collect()
    }

    /// Starts afresh: nothing waits, and the modifiers to let go of (those
    /// under a finger stay its). A bounce stays one.
    pub fn reset(&mut self) -> Vec<u32> {
        self.waiting.clear();
        self.tapped = None;
        std::mem::take(&mut self.stuck).into_iter().map(|(code, _)| code).filter(|c| !self.down.contains(c)).collect()
    }

    /// `code` went down through here.
    fn has(&self, code: u32) -> bool {
        self.down.contains(&code) || self.waiting.iter().any(|(c, _)| *c == code) || self.stuck.iter().any(|(c, _)| *c == code)
    }

    /// The press of `code` did not go on after all.
    fn dropped(&mut self, code: u32) {
        self.down.retain(|c| *c != code);
    }
}

fn millis(ms: u32) -> Duration {
    Duration::from_millis(ms.into())
}

// ---- mouse keys ----------------------------------------------------------------------

/// What a key of the number pad does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pad {
    Move(i32, i32),
    Click,
    DoubleClick,
    /// `0`: the button goes down and stays.
    Hold,
    /// `.`: the button that is down comes up.
    Let,
    /// `/`, `*`, `-`: the button the next click is of (evdev).
    Button(u32),
}

pub const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

pub fn pad(code: u32) -> Option<Pad> {
    Some(match code {
        71 => Pad::Move(-1, -1),
        72 => Pad::Move(0, -1),
        73 => Pad::Move(1, -1),
        75 => Pad::Move(-1, 0),
        76 => Pad::Click,
        77 => Pad::Move(1, 0),
        79 => Pad::Move(-1, 1),
        80 => Pad::Move(0, 1),
        81 => Pad::Move(1, 1),
        78 => Pad::DoubleClick,
        82 => Pad::Hold,
        83 => Pad::Let,
        98 => Pad::Button(BTN_LEFT),
        55 => Pad::Button(BTN_MIDDLE),
        74 => Pad::Button(BTN_RIGHT),
        _ => return None,
    })
}

/// Pixels a second after `held`: one step at once, then faster up to full
/// speed after a second.
pub fn pad_speed(held: Duration) -> f64 {
    const FULL: f64 = 900.0;
    const START: f64 = 60.0;
    let t = held.as_secs_f64().min(1.0);
    START + (FULL - START) * t * t
}

/// Between two steps of a pointer the number pad moves.
const STEP: Duration = Duration::from_millis(10);

pub struct TypingAids {
    aids: Aids,
    /// A timer waits for the next slow key.
    armed: bool,
    /// The number pad's keys that are down, as what they do; `None` =
    /// nothing any more, the key only has to come up.
    pad: Vec<(u32, Option<Pad>)>,
    /// A timer moves the pointer.
    moving_since: Option<Instant>,
    /// What the next click is of.
    button: u32,
    /// The button the number pad has down.
    held_button: Option<u32>,
    prompts: Prompts,
    start: Instant,
    /// The last key's own time, and when it came: the keys and clicks made
    /// here go on in the same clock.
    clock: (u32, Instant),
}

/// Which sealed prompts are up.
#[derive(Debug, Default, PartialEq, Eq)]
struct Prompts {
    locked: bool,
    /// Their channels' connections.
    conns: HashSet<u64>,
    surfaces: HashSet<ObjectId>,
}

impl Default for TypingAids {
    fn default() -> Self {
        let now = Instant::now();
        TypingAids { aids: Aids::default(), armed: false, pad: Vec::new(), moving_since: None, button: BTN_LEFT, held_button: None, prompts: Prompts::default(), start: now, clock: (0, now) }
    }
}

impl Ede {
    /// The person's key; `true` = the aids took it (and sent on what it is).
    pub(crate) fn typing_aids_key(&mut self, keycode: Keycode, state: KeyState, time: u32) -> bool {
        let k = key(keycode.raw().saturating_sub(8), state == KeyState::Pressed);
        // Whatever changed meanwhile: what went down as the pad's comes up as the pad's.
        if !k.pressed && self.pad_released(k.code) {
            return true;
        }
        let cfg = self.config.accessibility.clone();
        if !cfg.any() {
            return false;
        }
        self.typing_aids_prompts();
        if self.person_input_held() {
            // Their keys were let go as it began, and Esc is theirs at once.
            self.typing_aids.aids = Aids::default();
            return false;
        }
        self.typing_aids.clock = (time, Instant::now());
        if k.pressed && cfg.mouse_keys && self.pad_pressed(k.code) {
            return true;
        }
        if !cfg.types() {
            return false;
        }
        // It went down past the aids (before they were on, under a hold).
        if !k.pressed && !self.typing_aids.aids.has(k.code) && !self.desk.driven.has_key(keycode) && self.desk.seat.get_keyboard().unwrap().pressed_keys().contains(&keycode) {
            return false;
        }
        let now = self.typing_aids.start.elapsed();
        let keys = self.typing_aids.aids.key(&cfg, k, now);
        self.typed(keys);
        self.wait_for_slow_key();
        true
    }

    /// A reload changed `[accessibility]`: nothing stays down.
    pub(crate) fn typing_aids_changed(&mut self) {
        let up = self.typing_aids.aids.reset();
        if !up.is_empty() {
            self.let_go_of(up.into_iter().map(|code| (code + 8).into()).collect());
            self.hotkeys_let_go();
        }
        self.pad_rests();
        self.pad_button_up();
    }

    /// A hold begins: it releases everything the person has down itself.
    pub(crate) fn typing_aids_held(&mut self) {
        self.typing_aids.aids = Aids::default();
        self.typing_aids.held_button = None;
        self.pad_rests();
    }

    /// Every loop turn, and before anything here goes on: other sealed
    /// prompts than before are up, or the lock. Slow keys that wait are
    /// dropped, sticky modifiers come up, the pointer stands still and the
    /// number pad's button comes up. `true` = so it was.
    pub fn typing_aids_prompts(&mut self) -> bool {
        if !self.config.accessibility.any() {
            return false;
        }
        let now = self.prompts_up();
        if now == self.typing_aids.prompts {
            return false;
        }
        self.typing_aids.prompts = now;
        self.typing_aids_changed();
        true
    }

    fn prompts_up(&self) -> Prompts {
        if self.is_locked() {
            return Prompts { locked: true, ..Default::default() };
        }
        let on_outputs = self.desk.space.outputs().flat_map(|o| {
            let map = smithay::desktop::layer_map_for_output(o);
            let sealed: Vec<_> = map.layers().filter(|l| crate::sealed::layer_origin(l).sealed).map(|l| l.wl_surface().id()).collect();
            sealed
        });
        let waiting = self.prompts.homeless.iter().filter(|l| l.alive()).map(|l| l.wl_surface().id());
        Prompts {
            locked: false,
            conns: self.prompts.open.iter().map(|p| p.conn).chain(self.secret.open.as_ref().map(|s| s.conn)).collect(),
            surfaces: on_outputs.chain(waiting).collect(),
        }
    }

    /// The person clicked: the modifiers tapped for it come up.
    pub(crate) fn typing_aids_clicked(&mut self) {
        if self.config.accessibility.sticky_keys {
            let up = self.typing_aids.aids.used();
            self.typed(up);
        }
    }

    fn aids_time(&self) -> u32 {
        let (time, at) = self.typing_aids.clock;
        time.wrapping_add(at.elapsed().as_millis() as u32)
    }

    fn typed(&mut self, keys: Vec<Key>) {
        let mut stopped = false;
        for k in keys {
            // One before it may have opened a prompt.
            stopped |= k.pressed && self.typing_aids_prompts();
            if stopped && k.pressed {
                self.typing_aids.aids.dropped(k.code);
                continue;
            }
            let time = self.aids_time();
            self.person_key((k.code + 8).into(), if k.pressed { KeyState::Pressed } else { KeyState::Released }, time);
        }
    }

    fn wait_for_slow_key(&mut self) {
        let Some(due) = self.typing_aids.aids.due(&self.config.accessibility) else { return };
        if self.typing_aids.armed {
            return;
        }
        let wait = due.saturating_sub(self.typing_aids.start.elapsed());
        let armed = self.loop_handle.insert_source(Timer::from_duration(wait), |_, _, ede| {
            ede.typing_aids.armed = false;
            ede.typing_aids_prompts();
            let cfg = ede.config.accessibility.clone();
            let now = ede.typing_aids.start.elapsed();
            let ripe = ede.typing_aids.aids.ripe(&cfg, now);
            if !ede.person_input_held() {
                ede.render_hint = true;
                ede.typed(ripe);
            }
            ede.wait_for_slow_key();
            TimeoutAction::Drop
        });
        self.typing_aids.armed = armed.is_ok();
    }

    /// A key of the number pad goes down while Num Lock is off; over a
    /// sealed prompt it is the key it is.
    fn pad_pressed(&mut self, code: u32) -> bool {
        // Another keyboard's, or its release was lost.
        self.pad_released(code);
        let Some(pad) = pad(code).filter(|_| !self.desk.seat.get_keyboard().unwrap().modifier_state().num_lock) else { return false };
        if self.is_locked() || self.sealed_prompt_up() {
            return false;
        }
        let free = self.typing_aids.held_button.is_none();
        // A click while the button is down is none; `0` takes one over.
        let does = free || !matches!(pad, Pad::Click | Pad::DoubleClick);
        if pad == Pad::Hold {
            for (_, was) in &mut self.typing_aids.pad {
                was.take_if(|p| *p == Pad::Click);
            }
        }
        self.typing_aids.pad.push((code, does.then_some(pad)));
        match pad {
            Pad::Move(..) => self.pad_moves(),
            Pad::Click | Pad::Hold if free => self.pad_button_down(),
            Pad::DoubleClick if free => {
                for _ in 0..2 {
                    self.pad_button_down();
                    self.pad_button_up();
                }
            }
            Pad::Click | Pad::Hold | Pad::DoubleClick => {}
            Pad::Let => self.pad_button_up(),
            Pad::Button(button) => self.typing_aids.button = button,
        }
        true
    }

    /// `true` = `code` went down as the number pad's.
    fn pad_released(&mut self, code: u32) -> bool {
        let Some(at) = self.typing_aids.pad.iter().position(|(c, _)| *c == code) else { return false };
        if self.typing_aids.pad.remove(at).1 == Some(Pad::Click) {
            self.pad_button_up();
        }
        true
    }

    /// The keys of the number pad that are down do nothing any more.
    fn pad_rests(&mut self) {
        for (_, pad) in &mut self.typing_aids.pad {
            *pad = None;
        }
    }

    fn pad_button_down(&mut self) {
        // The press before may have opened a prompt.
        if self.typing_aids_prompts() {
            return;
        }
        let button = self.typing_aids.button;
        self.typing_aids.held_button = Some(button);
        let time = self.aids_time();
        self.person_pointer_button(button, ButtonState::Pressed, time);
    }

    fn pad_button_up(&mut self) {
        if let Some(button) = self.typing_aids.held_button.take() {
            let time = self.aids_time();
            self.person_pointer_button(button, ButtonState::Released, time);
        }
    }

    fn pad_moves(&mut self) {
        if self.typing_aids.moving_since.is_some() {
            return;
        }
        self.typing_aids.moving_since = Some(Instant::now());
        let armed = self.loop_handle.insert_source(Timer::immediate(), |_, _, ede| {
            ede.typing_aids_prompts();
            let (x, y) = ede.typing_aids.pad.iter().fold((0, 0), |(x, y), (_, pad)| match pad {
                Some(Pad::Move(dx, dy)) => (x + dx, y + dy),
                _ => (x, y),
            });
            let moving = ede.typing_aids.pad.iter().any(|(_, pad)| matches!(pad, Some(Pad::Move(..))));
            let Some(since) = ede.typing_aids.moving_since.filter(|_| moving) else {
                ede.typing_aids.moving_since = None;
                return TimeoutAction::Drop;
            };
            let step = pad_speed(since.elapsed()) * STEP.as_secs_f64();
            let by = (f64::from(x.signum()) * step, f64::from(y.signum()) * step).into();
            ede.render_hint = true;
            let time = InputTime::from_millis(ede.aids_time());
            ede.person_pointer_relative(by, by, time);
            TimeoutAction::ToDuration(STEP)
        });
        if armed.is_err() {
            self.typing_aids.moving_since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 30;
    const L_CTRL: u32 = 29;
    const L_SHIFT: u32 = 42;
    const L_SUPER: u32 = 125;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn feed(aids: &mut Aids, cfg: &Accessibility, keys: &[(u32, bool)]) -> Vec<Key> {
        keys.iter().flat_map(|(c, p)| aids.key(cfg, key(*c, *p), at(0))).collect()
    }

    #[test]
    fn with_nothing_on_every_key_goes_on() {
        let out = feed(&mut Aids::default(), &Accessibility::default(), &[(L_CTRL, true), (A, true), (A, false), (L_CTRL, false)]);
        assert_eq!(out, [key(L_CTRL, true), key(A, true), key(A, false), key(L_CTRL, false)]);
    }

    #[test]
    fn a_tapped_modifier_holds_for_one_key_and_twice_until_tapped_again() {
        let cfg = Accessibility { sticky_keys: true, ..Default::default() };
        let mut aids = Aids::default();
        assert_eq!(feed(&mut aids, &cfg, &[(L_CTRL, true), (L_CTRL, false)]), [key(L_CTRL, true)]);
        assert_eq!(feed(&mut aids, &cfg, &[(L_SHIFT, true), (L_SHIFT, false)]), [key(L_SHIFT, true)], "they add up");
        assert_eq!(feed(&mut aids, &cfg, &[(A, true), (A, false)]), [key(A, true), key(L_CTRL, false), key(L_SHIFT, false), key(A, false)]);
        let twice = [(L_CTRL, true), (L_CTRL, false), (L_CTRL, true), (L_CTRL, false)];
        assert_eq!(feed(&mut aids, &cfg, &twice), [key(L_CTRL, true)]);
        assert_eq!(feed(&mut aids, &cfg, &[(A, true), (A, false)]), [key(A, true), key(A, false)], "locked");
        assert_eq!(feed(&mut aids, &cfg, &[(L_CTRL, true), (L_CTRL, false)]), [key(L_CTRL, false)]);
    }

    #[test]
    fn a_held_modifier_is_itself_and_super_twice_is_super() {
        let cfg = Accessibility { sticky_keys: true, ..Default::default() };
        let mut aids = Aids::default();
        assert_eq!(feed(&mut aids, &cfg, &[(L_CTRL, true), (A, true), (A, false), (L_CTRL, false)]), [key(L_CTRL, true), key(A, true), key(A, false), key(L_CTRL, false)]);
        assert_eq!(feed(&mut aids, &cfg, &[(L_SUPER, true), (L_SUPER, false), (L_SUPER, true), (L_SUPER, false)]), [key(L_SUPER, true), key(L_SUPER, false)]);
        feed(&mut aids, &cfg, &[(L_CTRL, true), (L_CTRL, false)]);
        assert_eq!(aids.used(), [key(L_CTRL, false)], "a click takes it too");
        feed(&mut aids, &cfg, &[(L_CTRL, true), (L_CTRL, false)]);
        assert_eq!(aids.reset(), [L_CTRL]);
        assert_eq!(feed(&mut aids, &cfg, &[(L_CTRL, true), (A, true)]), [key(L_CTRL, true), key(A, true)], "none is left down");
    }

    #[test]
    fn a_fresh_start_drops_what_waits_and_keeps_what_is_held() {
        let cfg = Accessibility { sticky_keys: true, slow_keys: true, slow_delay: 300, bounce_keys: true, bounce_delay: 300, ..Default::default() };
        let mut aids = Aids::default();
        aids.key(&cfg, key(L_SHIFT, true), at(0));
        assert_eq!(aids.ripe(&cfg, at(300)), [key(L_SHIFT, true)]);
        aids.key(&cfg, key(A, true), at(310));
        assert!(aids.reset().is_empty(), "the finger is on it");
        assert!(aids.ripe(&cfg, at(700)).is_empty());
        assert!(aids.key(&cfg, key(A, false), at(710)).is_empty());
        assert_eq!(aids.key(&cfg, key(L_SHIFT, false), at(720)), [key(L_SHIFT, false)], "no tap");
        aids.reset();
        assert!(aids.key(&cfg, key(L_SHIFT, true), at(730)).is_empty());
        assert_eq!(aids.due(&cfg), None, "a bounce stays one");
    }

    #[test]
    fn a_slow_key_counts_once_it_was_held() {
        let cfg = Accessibility { slow_keys: true, slow_delay: 300, ..Default::default() };
        let mut aids = Aids::default();
        assert!(aids.key(&cfg, key(A, true), at(0)).is_empty());
        assert_eq!(aids.due(&cfg), Some(at(300)));
        assert!(aids.key(&cfg, key(A, false), at(200)).is_empty(), "a brush");
        assert!(aids.key(&cfg, key(A, true), at(1000)).is_empty());
        assert!(aids.ripe(&cfg, at(1299)).is_empty());
        assert_eq!(aids.ripe(&cfg, at(1300)), [key(A, true)]);
        assert_eq!(aids.key(&cfg, key(A, false), at(1400)), [key(A, false)]);
        assert_eq!(aids.due(&cfg), None);
    }

    #[test]
    fn a_bounced_key_is_one_key() {
        let cfg = Accessibility { bounce_keys: true, bounce_delay: 300, ..Default::default() };
        let mut aids = Aids::default();
        let mut k = |code, pressed, ms| aids.key(&cfg, key(code, pressed), at(ms)).len();
        assert_eq!([k(A, true, 0), k(A, false, 50)], [1, 1]);
        assert_eq!([k(A, true, 100), k(A, false, 120)], [0, 0]);
        assert_eq!([k(31, true, 130), k(31, false, 150)], [1, 1], "another key");
        assert_eq!([k(A, true, 400), k(A, false, 420)], [1, 1]);
    }

    #[test]
    fn the_number_pad() {
        assert_eq!([pad(72), pad(76), pad(A)], [Some(Pad::Move(0, -1)), Some(Pad::Click), None]);
        assert!(pad_speed(at(0)) < pad_speed(at(500)) && pad_speed(at(1000)) == pad_speed(at(5000)));
    }
}
