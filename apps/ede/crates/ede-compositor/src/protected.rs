//! Protected surfaces: the lock screen, polkit/keyring/password prompts and
//! denylisted apps (password managers, banking; `[protected] app_ids`) are
//! never captured, lent or driven. The compositor enforces it, not the agent
//! (plan v5, #NEW-106):
//!
//! - captured: [`crate::backend::capture_elements`] draws them solid black,
//!   and a locked session black altogether;
//! - lent: [`Ede::may_lend`] is false;
//! - driven: [`Ede::drive_key`] / [`Ede::drive_pointer_motion`] /
//!   [`Ede::drive_pointer_button`] (the agent input path) refuse them, the
//!   virtual-keyboard protocol cannot type into them, input methods lose
//!   their keyboard grab and text-input stays off on them.
//!
//! A window is protected when its app id (X11: WM_CLASS) or its process's
//! executable name is on the list. Spoofing an id only hides an app from
//! capture; it never unprotects one.

use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    desktop::{find_popup_root_surface, Window},
    input::{keyboard::Keycode, pointer::AxisFrame},
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    utils::{Logical, Point},
    wayland::{compositor::get_parent, seat::WaylandFocus},
};

use crate::{desk::DeskId, state::Ede};

/// Protected out of the box (case-insensitive): polkit agents, keyring and
/// pinentry prompts, ssh askpass, password managers.
pub const BUILTIN: &[&str] = &[
    "polkit-gnome-authentication-agent-1",
    "polkit-mate-authentication-agent-1",
    "polkit-kde-authentication-agent-1",
    "org.kde.polkit-kde-authentication-agent-1",
    "xfce-polkit",
    "polkit-xfce-authentication-agent-1",
    "lxpolkit",
    "gcr-prompter",
    "org.gnome.keyring.SystemPrompter",
    "pinentry",
    "pinentry-gnome3",
    "pinentry-gtk-2",
    "pinentry-qt",
    "ssh-askpass",
    "ksshaskpass",
    "org.keepassxc.KeePassXC",
    "keepassxc",
    "1password",
    "bitwarden",
    "com.bitwarden.desktop",
    "org.gnome.World.Secrets",
    "org.gnome.seahorse.Application",
    "seahorse",
];

/// Why driving input was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The session is locked.
    Locked,
    /// The target is a protected surface.
    Protected,
}

/// What the agent path has down, per connection (#EDE-73): let go when the
/// connection closes, and its release is never refused.
#[derive(Debug, Default)]
pub struct Driven {
    pub(crate) keys: Vec<(u64, Keycode)>,
    pub(crate) buttons: Vec<(u64, u32)>,
}

impl Driven {
    pub(crate) fn has_key(&self, keycode: Keycode) -> bool {
        self.keys.iter().any(|(_, k)| *k == keycode)
    }
}

/// The process a window's client is (an X11 window's `_NET_WM_PID`).
pub fn window_pid(ede: &Ede, window: &Window) -> Option<u32> {
    #[cfg(feature = "xwayland")]
    if let Some(x11) = window.x11_surface() {
        return x11.pid();
    }
    let toplevel = window.toplevel()?;
    ede.display_handle.get_client(toplevel.wl_surface().id()).ok().map(|c| crate::state::client_pid(&ede.display_handle, &c)).filter(|pid| *pid != 0)
}

/// The identities a window answers to: app id or WM_CLASS, and the process's
/// executable name.
pub fn window_ids(ede: &Ede, window: &Window) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(toplevel) = window.toplevel() {
        let app_id = smithay::wayland::compositor::with_states(toplevel.wl_surface(), |s| {
            s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())
        });
        ids.extend(app_id);
    }
    #[cfg(feature = "xwayland")]
    if let Some(x11) = window.x11_surface() {
        ids.push(x11.class());
        ids.push(x11.instance());
    }
    let pid = window_pid(ede, window);
    if let Some(exe) = pid.and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok()) {
        ids.extend(exe.file_name().map(|n| n.to_string_lossy().into_owned()));
    }
    ids.retain(|id| !id.is_empty());
    ids
}

impl Ede {
    pub fn is_protected_window(&self, window: &Window) -> bool {
        let ids = window_ids(self, window);
        let listed = |id: &String| BUILTIN.iter().copied().chain(self.config.protected.app_ids.iter().map(String::as_str)).any(|p| p.eq_ignore_ascii_case(id));
        ids.iter().any(listed)
    }

    /// Any surface: a lock surface, or part of a protected window (its
    /// subsurfaces and popups included).
    pub fn is_protected_surface(&self, surface: &WlSurface) -> bool {
        if self.is_lock_surface(surface) || self.is_sealed_surface(surface) {
            return true;
        }
        let root = self.toplevel_root(surface);
        // A space's protected windows count too: black in its capture, never driven.
        let in_a_space = || self.spaces.iter().flat_map(|s| s.desk.space.elements()).any(|w| w.wl_surface().is_some_and(|s| *s == root) && self.is_protected_window(w));
        self.is_lock_surface(&root) || self.window_for_surface(&root).is_some_and(|w| self.is_protected_window(&w)) || in_a_space()
    }

    /// The toplevel a surface belongs to, through subsurfaces and popups.
    fn toplevel_root(&self, surface: &WlSurface) -> WlSurface {
        let climb = |s: &WlSurface| {
            let mut root = s.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            root
        };
        let mut root = climb(surface);
        if let Some(popup) = self.popups.find_popup(&root) {
            if let Ok(top) = find_popup_root_surface(&popup) {
                root = climb(&top);
            }
        }
        root
    }

    /// The keyboard goes to a protected surface (or the lock screen): no
    /// input method, no virtual keyboard, no agent keys.
    pub fn keyboard_focus_protected(&self, desk: DeskId) -> bool {
        self.desk_locked(desk) || self.desk(desk).seat.get_keyboard().and_then(|k| k.current_focus()).is_some_and(|s| self.is_protected_surface(&s))
    }

    /// May `window` be lent to another seat (an agent's space)? #EDE-352:
    /// never the shell's space view window (a space's pixels).
    pub fn may_lend(&self, window: &Window) -> bool {
        !self.is_locked() && !self.is_protected_window(window) && !self.is_space_view_window(window)
    }

    /// May a capture show `window`? (Protected ones are drawn black.)
    pub fn may_capture(&self, window: &Window) -> bool {
        self.may_lend(window)
    }

    /// A key from an agent (or any synthetic source) to the focused surface.
    /// Compositor bindings never fire from it, and it does not count as the
    /// person being active. The release of a key it has down always lands.
    pub fn drive_key(&mut self, desk: DeskId, keycode: Keycode, state: KeyState, time: u32, bindings: bool) -> Result<(), Refused> {
        if state == KeyState::Released && self.desk(desk).driven.has_key(keycode) {
            self.key_on(desk, keycode, state, time, bindings);
            return Ok(());
        }
        if self.desk_locked(desk) {
            return Err(Refused::Locked);
        }
        if self.keyboard_focus_protected(desk) {
            return Err(Refused::Protected);
        }
        self.key_on(desk, keycode, state, time, bindings);
        Ok(())
    }

    pub fn drive_pointer_motion(&mut self, desk: DeskId, pos: Point<f64, Logical>, time: u32) -> Result<(), Refused> {
        self.may_drive_at(desk, pos)?;
        self.pointer_motion_on(desk, pos, time);
        Ok(())
    }

    pub fn drive_pointer_button(&mut self, desk: DeskId, button: u32, state: ButtonState, time: u32) -> Result<(), Refused> {
        let pos = self.desk(desk).seat.get_pointer().unwrap().current_location();
        if state == ButtonState::Pressed || !self.desk(desk).driven.buttons.iter().any(|(_, b)| *b == button) {
            self.may_drive_at(desk, pos)?;
        }
        self.pointer_button_on(desk, button, state, time);
        Ok(())
    }

    /// After `conn` drove the seat: the keys that went down since `before`
    /// are its own; what is no longer down is nobody's.
    pub(crate) fn note_driven(&mut self, desk: DeskId, conn: u64, before: &std::collections::HashSet<Keycode>) {
        let down = self.desk(desk).seat.get_keyboard().unwrap().pressed_keys();
        let driven = &mut self.desk_mut(desk).driven;
        driven.keys.retain(|(_, k)| down.contains(k));
        driven.keys.extend(down.difference(before).map(|k| (conn, *k)));
    }

    /// `conn` went: what it pressed is let go, wherever the focus is now.
    pub(crate) fn release_driven(&mut self, desk: DeskId, conn: u64) {
        self.release_driven_of(desk, Some(conn));
    }

    /// `None` = every connection's: the last hold ended (#EDE-80).
    pub(crate) fn release_driven_of(&mut self, desk: DeskId, conn: Option<u64>) {
        let time = crate::ipc::now_ms() as u32;
        let (keys, kept) = std::mem::take(&mut self.desk_mut(desk).driven.keys).into_iter().partition::<Vec<_>, _>(|(c, _)| conn.is_none_or(|conn| *c == conn));
        self.desk_mut(desk).driven.keys = kept;
        let (buttons, kept) = std::mem::take(&mut self.desk_mut(desk).driven.buttons).into_iter().partition::<Vec<_>, _>(|(c, _)| conn.is_none_or(|conn| *c == conn));
        self.desk_mut(desk).driven.buttons = kept;
        let down = self.desk(desk).seat.get_keyboard().unwrap().pressed_keys();
        for (_, key) in keys.iter().rev().filter(|(_, k)| down.contains(k)) {
            self.key_on(desk, *key, KeyState::Released, time, false);
        }
        if let Some(layout) = self.desk_mut(desk).keysyms.forget(&keys) {
            self.swap_layout(desk, layout);
        }
        for (_, button) in buttons {
            self.pointer_button_on(desk, button, ButtonState::Released, time);
        }
    }

    /// Scrolls where the pointer is: smooth (`v120` = None) or wheel clicks.
    pub fn drive_pointer_axis(&mut self, desk: DeskId, (dx, dy): (f64, f64), v120: Option<(i32, i32)>, time: u32) -> Result<(), Refused> {
        let pos = self.desk(desk).seat.get_pointer().unwrap().current_location();
        self.may_drive_at(desk, pos)?;
        let source = if v120.is_some() { AxisSource::Wheel } else { AxisSource::Continuous };
        let mut frame = AxisFrame::new(smithay::backend::input::InputTime::from_millis(time)).source(source);
        for (axis, value, discrete) in [(Axis::Horizontal, dx, v120.map(|v| v.0)), (Axis::Vertical, dy, v120.map(|v| v.1))] {
            if value != 0.0 {
                frame = frame.value(axis, value);
                if let Some(d) = discrete {
                    frame = frame.v120(axis, d);
                }
            }
        }
        let pointer = self.desk(desk).seat.get_pointer().unwrap();
        pointer.axis(self, frame);
        pointer.frame(self);
        Ok(())
    }

    fn may_drive_at(&self, desk: DeskId, pos: Point<f64, Logical>) -> Result<(), Refused> {
        if self.desk_locked(desk) {
            return Err(Refused::Locked);
        }
        if self.protected_at(desk, pos) {
            return Err(Refused::Protected);
        }
        Ok(())
    }

    /// A protected surface is under `pos`, or the bar or resize band eDE
    /// draws around a protected window (#EDE-69: its buttons close, move and
    /// resize it). Only the person's desk has frames.
    pub(crate) fn protected_at(&self, desk: DeskId, pos: Point<f64, Logical>) -> bool {
        match self.surface_under_on(desk, pos) {
            Some((surface, _)) => self.is_protected_surface(&surface),
            None => desk == DeskId::PERSON && self.frame_under(pos).is_some_and(|(window, _)| self.is_protected_window(&window)),
        }
    }

    /// Before a key reaches anyone: an input method holding the keyboard
    /// loses it while a protected surface (or the lock) has focus, so it
    /// never reads a password. It grabs again when its next text field
    /// activates it.
    pub(crate) fn release_ime_grab_if_protected(&mut self) {
        use smithay::wayland::input_method::InputMethodSeat;
        let keyboard = self.desk.seat.get_keyboard().unwrap();
        if keyboard.is_grabbed() && self.desk.seat.input_method().keyboard_grabbed() && self.keyboard_focus_protected(DeskId::PERSON) {
            keyboard.unset_grab(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BUILTIN;

    #[test]
    fn the_builtin_list_covers_the_prompts_ede_starts() {
        // packaging/ede-polkit-agent runs one of these.
        for agent in ["polkit-gnome-authentication-agent-1", "polkit-mate-authentication-agent-1", "gcr-prompter"] {
            assert!(BUILTIN.contains(&agent), "{agent}");
        }
    }
}
