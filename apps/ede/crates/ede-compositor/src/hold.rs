//! #EDE-23: the person's input held out while an agent drives the seat
//! (`ede-protocol` `hold_input`, ePilot's foreground lock). While any
//! connection holds it, the person's keys, pointer and wheel reach no
//! window; agent input (`drive_key` and friends) still lands. Their Esc
//! ends every hold and tells the holders ([`events::INPUT_ESCAPE`]). A
//! holder that disconnects lets go, so a crashed agent never leaves the
//! person locked out. The session lock screen always gets their input, and
//! so does a protected surface that has the keyboard (a password prompt the
//! agent's own command raised, #EDE-69): the agent is refused there, so only
//! the person can answer it. Esc still ends the hold.
//!
//! A hold starts on a clean seat: what the person has down is released
//! first. Releases of keys and buttons they pressed under the lock still
//! go through, so nothing stays stuck down. It ends on a clean seat too
//! (#EDE-80): the last hold's end releases what every agent has down.

use ede_protocol::{events, Envelope, InputEvent, Message, EVENT_SOURCE};
use smithay::{
    backend::input::{ButtonState, KeyState},
    input::keyboard::Keycode,
    utils::{Logical, Point},
};

use crate::{desk::DeskId, state::Ede};

/// xkb's keycode for Esc (evdev `KEY_ESC` 1 + 8).
pub const ESC: u32 = 9;

#[derive(Debug, Default)]
pub struct Hold {
    /// Connection ids holding the person's input.
    pub holders: Vec<u64>,
    /// Buttons the person has down (their releases always pass).
    buttons: Vec<u32>,
}

impl Ede {
    /// The person's input reaches no window right now.
    pub fn person_input_held(&self) -> bool {
        !self.desk.hold.holders.is_empty() && !self.is_locked()
    }

    /// The person answers a protected prompt that has the keyboard, hold or
    /// not (#EDE-69).
    fn person_answers_prompt(&self) -> bool {
        self.keyboard_focus_protected(DeskId::PERSON)
    }

    /// The person's button or wheel reaches what is under their pointer: no
    /// hold, or the prompt they answer is there.
    pub(crate) fn person_presses(&self) -> bool {
        let at = self.desk.seat.get_pointer().unwrap().current_location();
        !self.person_input_held() || (self.person_answers_prompt() && self.protected_at(DeskId::PERSON, at))
    }

    pub(crate) fn hold_input(&mut self, desk: DeskId, conn: u64) {
        if self.desk(desk).hold.holders.contains(&conn) {
            return;
        }
        self.desk_mut(desk).hold.holders.push(conn);
        if self.desk(desk).hold.holders.len() == 1 && !self.desk_locked(desk) {
            self.release_person_input();
            // A remote person's keys (the portal's) are driven ones (#EDE-69).
            self.release_driven_of(desk, None);
        }
    }

    /// A hold starts on a clean seat (#EDE-73): the keys and buttons the
    /// person has down are released (a drag ends), so they never merge with
    /// the agent's input. The release is not their act (#EDE-80): no
    /// binding or hotkey runs, an open switcher is cancelled; only a global
    /// shortcut they hold is told its key went up.
    fn release_person_input(&mut self) {
        self.typing_aids_held();
        let keys = self.desk.seat.get_keyboard().unwrap().pressed_keys().into_iter().filter(|k| !self.desk.driven.has_key(*k)).collect();
        self.let_go_of(keys);
        self.hotkeys_let_go();
        let time = crate::ipc::now_ms() as u32;
        for button in std::mem::take(&mut self.desk.hold.buttons) {
            self.pointer_button(button, ButtonState::Released, time);
        }
    }

    /// Releases `keys` of the person's, which is not their act.
    pub(crate) fn let_go_of(&mut self, mut keys: Vec<Keycode>) {
        let time = crate::ipc::now_ms() as u32;
        keys.sort_by_key(|k| k.raw());
        for key in keys {
            let shortcut = self.ipc.shortcuts.active.iter().any(|(k, ..)| *k == key.raw());
            self.key(key, KeyState::Released, time, shortcut);
        }
    }

    pub(crate) fn release_input(&mut self, desk: DeskId, conn: u64) {
        let held = !self.desk(desk).hold.holders.is_empty();
        self.desk_mut(desk).hold.holders.retain(|c| *c != conn);
        if held && self.desk(desk).hold.holders.is_empty() {
            self.release_driven_of(desk, None);
        }
    }

    /// The person's Esc during a hold: every hold ends, every holder hears it.
    fn person_escape(&mut self) {
        let holders = std::mem::take(&mut self.desk.hold.holders);
        tracing::info!("Esc: the person took their input back from {} holder(s)", holders.len());
        self.release_driven_of(DeskId::PERSON, None);
        let envelope = Envelope::new(&format!("ev-{}", self.ipc.next_event_id()), events::INPUT_ESCAPE, crate::ipc::now_ms(), EVENT_SOURCE, None, serde_json::Value::Null);
        let message = Message::Event { event: envelope };
        for conn in holders {
            self.ipc_send(conn, &message, None);
        }
    }

    /// `Input` with `person` (the RemoteDesktop portal) during a hold: it is
    /// the person's, so held out like their own devices, and their Esc ends
    /// the hold. `true` = nothing more to do. (What it had down was let go
    /// as the hold started, so no release is missed.)
    pub(crate) fn held_from_person(&mut self, event: &InputEvent) -> bool {
        if !self.person_input_held() {
            return false;
        }
        let escape = match *event {
            InputEvent::Key { key, pressed } => pressed && key + 8 == ESC,
            InputEvent::Keysym { keysym, pressed } => pressed && keysym == smithay::input::keyboard::keysyms::KEY_Escape,
            _ => false,
        };
        if escape {
            self.person_escape();
        }
        true
    }

    /// `true` = the person's key goes on to the seat.
    pub(crate) fn person_key_passes(&mut self, keycode: Keycode, state: KeyState) -> bool {
        if !self.person_input_held() {
            return true;
        }
        if state == KeyState::Pressed {
            if keycode.raw() == ESC {
                self.person_escape();
                return false;
            }
            return self.person_answers_prompt();
        }
        // Their release of a key the agent has down is not the agent's.
        !self.desk.driven.has_key(keycode) && self.desk.seat.get_keyboard().unwrap().pressed_keys().contains(&keycode)
    }

    /// A pointer button from the person's mouse.
    pub fn person_pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        let was_down = self.desk.hold.buttons.contains(&button);
        match state {
            ButtonState::Pressed if self.person_presses() => self.desk.hold.buttons.push(button),
            ButtonState::Pressed => return,
            ButtonState::Released if !was_down && self.person_input_held() => return,
            ButtonState::Released => self.desk.hold.buttons.retain(|b| *b != button),
        }
        // #EDE-366: the person's own click into a window let go of holds it again.
        if state == ButtonState::Pressed {
            let at = self.desk.seat.get_pointer().unwrap().current_location();
            let window = self.surface_under(at).and_then(|(s, _)| self.window_for_surface(&s));
            self.pointer_keep_pressed(window.as_ref());
        }
        // #EDE-246: a hot corner's click stops there, as Cinnamon's corner actor does.
        if self.hot_corners_button(button, state == ButtonState::Pressed) {
            return;
        }
        // #EDE-266: a press on a taken-over space's picture is the space's.
        if self.space_view_button(button, state, time) {
            return;
        }
        self.pointer_button(button, state, time);
        if state == ButtonState::Released {
            self.typing_aids_clicked();
        }
    }

    /// The person's pointer moved to `pos`; `false` = held, nothing moved.
    pub fn person_pointer_motion_to(&mut self, pos: Point<f64, Logical>, time: u32) -> bool {
        if self.person_input_held() && !self.person_answers_prompt() {
            return false;
        }
        // #EDE-366: a lock keeps the cursor still (the app reads relative
        // motion), a confinement or a fullscreen window keeps it in.
        self.pointer_keep_refresh();
        let Some(pos) = self.pointer_keep_target(pos) else { return true };
        // #EDE-266: over a taken-over space's view, the space's pointer moves.
        if !self.space_view_motion(self.clamp_to_outputs(pos), time) {
            self.pointer_motion_to(pos, time);
        }
        // A constraint on the surface the pointer came onto starts.
        self.pointer_keep_refresh();
        let at = self.desk.seat.get_pointer().unwrap().current_location();
        self.hot_corners_motion(at);
        true
    }
}
