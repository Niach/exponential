//! #EDE-322 (PR C): Ctrl+Alt+Delete ([`ede_protocol::prompt::arm_chord`])
//! is the compositor's, always: its press and its release reach no client,
//! on any path (the person's keyboard, the bindings path, an agent's
//! driven keys, a space's desk). Only from a real device does it do
//! anything:
//!
//! - a sealed prompt has the keyboard (consent, the share chooser, a secret
//!   prompt, the polkit agent's): it is armed. The prompt asks
//!   `sealed_armed` on its own channel; until then it takes no answer;
//! - no sealed prompt has it: the compositor draws "No eDE prompt is open"
//!   itself for [`NOTICE_FOR`] above everything but the cursor, so a person
//!   facing a look-alike learns it is one; the shell (a client the
//!   compositor made) is told, for a screen reader;
//! - the lock: nothing (it is exempt: a lock client is the compositor's by
//!   ext-session-lock, nothing else draws while it is up).
//!
//! A virtual (uinput) device's, a driven or a bindings path's chord is
//! swallowed and does nothing else. A host or hypervisor that takes the
//! chord itself (VirtualBox, a VNC or RDP window) never passes it: such a
//! window's own "Send Ctrl+Alt+Del" does (the prompts say so).

use std::time::{Duration, Instant};

use smithay::{
    backend::renderer::{element::texture::TextureRenderElement, ImportMem, Renderer},
    input::keyboard::{FilterResult, ModifiersState},
    output::Output,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::{protocol::wl_surface::WlSurface, Resource},
    },
    utils::{Logical, Point},
};

use crate::{
    desk::DeskId,
    input::Action,
    state::Ede,
    text::{self, colour, Canvas, TextureCache},
};

/// How long the "no prompt" notice shows.
pub const NOTICE_FOR: Duration = Duration::from_secs(2);

const NOTICE_W: i32 = 360;
const NOTICE_H: i32 = 56;

#[derive(Default)]
pub struct Arm {
    /// The key being handled comes from a driven or the bindings path.
    pub driven: bool,
    /// The key being handled comes from a virtual device (the udev
    /// backend's [`crate::virtual_input`]).
    pub virtual_event: bool,
    /// The chord's keys that went down on a desk, swallowed until they
    /// come up.
    down: Vec<(DeskId, u32)>,
    /// Sealed prompts armed: their channel and the surface that had the
    /// keyboard (a new prompt of the polkit agent is a new surface).
    armed: Vec<(u64, WlSurface)>,
    /// The notice shows since.
    pub notice: Option<Instant>,
    cache: TextureCache,
    said_not_real: bool,
}

impl Arm {
    /// The key at hand came from a real device.
    pub fn from_device(&self) -> bool {
        !self.driven && !self.virtual_event
    }

    /// Whether `key` (raw xkb, evdev + 8) going `pressed` on `desk` with
    /// `mods` is the chord's: kept from every client.
    pub fn keeps(&mut self, desk: DeskId, key: u32, mods: &ModifiersState, pressed: bool) -> Option<bool> {
        let evdev = key.saturating_sub(8);
        if pressed && ede_protocol::prompt::arm_chord::is(evdev, mods.ctrl, mods.alt, mods.shift, mods.logo) {
            if !self.down.contains(&(desk, key)) {
                self.down.push((desk, key));
            }
            return Some(true);
        }
        if !pressed {
            if let Some(i) = self.down.iter().position(|d| *d == (desk, key)) {
                self.down.remove(i);
                return Some(false);
            }
        }
        None
    }

    /// Is the prompt on channel `conn` armed?
    pub fn armed(&self, conn: u64) -> bool {
        self.armed.iter().any(|(c, s)| *c == conn && s.is_alive())
    }
}

/// [`Arm::keeps`] as a keyboard filter's answer: the press runs the
/// chord's action, the release nothing; neither reaches a client.
pub fn filter(ede: &mut Ede, desk: DeskId, key: u32, mods: &ModifiersState, pressed: bool) -> Option<FilterResult<Action>> {
    ede.arm.keeps(desk, key, mods, pressed).map(|press| FilterResult::Intercept(if press { Action::ArmChord } else { Action::Hotkey }))
}

impl Ede {
    /// The chord went down (kept from every client): arm the sealed prompt
    /// that has the keyboard, or say none is open.
    pub fn arm_chord(&mut self) {
        if !self.arm.from_device() {
            if !std::mem::replace(&mut self.arm.said_not_real, true) {
                tracing::info!("Ctrl+Alt+Delete from a virtual device or a driven path: kept from every client, arms nothing");
            }
            return;
        }
        if self.is_locked() {
            return;
        }
        let target = self.sealed_prompt_with_keyboard().map(|layer| layer.wl_surface().clone());
        if let Some(surface) = target {
            if let Some(conn) = surface.client().and_then(|client| self.sealed_conn_of_client(&client)) {
                self.arm.armed.retain(|(_, s)| s.is_alive());
                self.arm.armed.push((conn, surface));
                tracing::info!(conn, "the person's Ctrl+Alt+Delete armed the sealed prompt that has the keyboard");
                return;
            }
        }
        tracing::info!("the person's Ctrl+Alt+Delete: no sealed prompt has the keyboard");
        self.arm.notice = Some(Instant::now());
        self.render_hint = true;
        self.emit(ede_protocol::events::ARM_NOTICE, serde_json::json!({"text": ede_protocol::prompt::arm_chord::NO_PROMPT}));
        let _ = self.loop_handle.insert_source(Timer::from_duration(NOTICE_FOR + Duration::from_millis(20)), |_, _, ede| {
            ede.render_hint = true;
            TimeoutAction::Drop
        });
    }

    /// `sealed_armed` on connection `conn`: only a sealed prompt's own.
    pub fn sealed_armed(&self, conn: u64) -> Result<bool, ede_protocol::Failure> {
        if !self.is_sealed_prompt_conn(conn) {
            tracing::warn!(conn, "sealed_armed from a connection that is no sealed prompt's");
            return Err(ede_protocol::Failure::new(ede_protocol::ErrorCode::Forbidden, "only a sealed prompt asks whether it is armed"));
        }
        Ok(self.arm.armed(conn))
    }

    /// The channel of the sealed prompt behind Wayland client `client`: a
    /// prompt the compositor started (consent, the share chooser, a secret
    /// prompt) or the polkit agent it runs as a helper.
    pub(crate) fn sealed_conn_of_client(&self, client: &smithay::reexports::wayland_server::Client) -> Option<u64> {
        if let Some(p) = self.prompts.open.iter().find(|p| p.client.as_ref() == Some(client)) {
            return Some(p.conn);
        }
        if let Some(p) = self.secret.open.as_ref().filter(|p| p.client.as_ref() == Some(client)) {
            return Some(p.conn);
        }
        if crate::sealed::made_for(client) != Some(crate::helpers::Kind::Sealed) {
            return None;
        }
        let pid = crate::state::client_pid(&self.display_handle, client);
        self.helpers.running.iter().find(|r| pid != 0 && r.child.as_ref().map(|c| c.id()) == Some(pid)).and_then(|r| r.conn)
    }

    /// Is `conn` a sealed prompt's channel?
    pub(crate) fn is_sealed_prompt_conn(&self, conn: u64) -> bool {
        self.prompts.open.iter().any(|p| p.conn == conn)
            || self.secret.open.as_ref().is_some_and(|p| p.conn == conn)
            || self.helpers.running.iter().any(|r| r.conn == Some(conn) && matches!(r.spec.wayland, Some(crate::helpers::Wayland::AtStart(crate::helpers::Kind::Sealed))))
    }

    /// The "no prompt" notice, centred on `output`, while it shows.
    pub fn arm_notice_elements<R>(&mut self, renderer: &mut R, output: &Output) -> Vec<TextureRenderElement<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if self.arm.notice.is_none_or(|since| since.elapsed() >= NOTICE_FOR) || self.is_locked() {
            self.arm.notice = self.arm.notice.filter(|since| since.elapsed() < NOTICE_FOR);
            return vec![];
        }
        let Some(geo) = self.desk.space.output_geometry(output) else { return vec![] };
        let scale = output.current_scale().fractional_scale();
        let at: Point<i32, Logical> = ((geo.size.w - NOTICE_W) / 2, (geo.size.h - NOTICE_H) / 2).into();
        let element = self.arm.cache.element(renderer, text::key_of(&scale.to_bits()), (NOTICE_W, NOTICE_H).into(), at.to_f64().to_physical(scale), || draw_notice(scale));
        element.into_iter().collect()
    }
}

/// The notice: a card with one line, in the compositor's own drawing.
pub fn draw_notice(scale: f64) -> Canvas {
    let s = scale.max(0.5) as f32;
    let (w, h) = ((NOTICE_W as f32 * s).round() as u32, (NOTICE_H as f32 * s).round() as u32);
    let mut c = Canvas::new(w, h);
    c.fill_rect(0, 0, w as i32, h as i32, colour::BORDER_ON_CARD);
    let b = s.round().max(1.0) as i32;
    c.fill_rect(b, b, w as i32 - 2 * b, h as i32 - 2 * b, colour::CARD);
    let line = ede_protocol::prompt::arm_chord::NO_PROMPT;
    let size = 16.0 * s;
    let x = (w as f32 - text::measure(line, size)) / 2.0;
    let y = (h as f32 - size) / 2.0 + text::ascent(size);
    text::draw(&mut c, x, y, line, size, colour::FOREGROUND);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctrl_alt() -> ModifiersState {
        let mut m = ModifiersState::default();
        m.ctrl = true;
        m.alt = true;
        m
    }

    #[test]
    fn the_chord_and_its_release_are_kept_other_keys_are_not() {
        let mut arm = Arm::default();
        let delete = 111 + 8;
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ctrl_alt(), true), Some(true));
        // Released after Ctrl and Alt went up: still kept.
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ModifiersState::default(), false), Some(false));
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ModifiersState::default(), true), None, "Delete alone is the app's");
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ModifiersState::default(), false), None);
        assert_eq!(arm.keeps(DeskId::PERSON, 83 + 8, &ctrl_alt(), true), Some(true), "the keypad's Delete");
        let mut shifted = ctrl_alt();
        shifted.shift = true;
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &shifted, true), None, "no Shift");
    }

    #[test]
    fn the_notice_draws() {
        assert_eq!(draw_notice(1.0).width, NOTICE_W as u32);
        assert_eq!(draw_notice(2.0).height, (NOTICE_H * 2) as u32);
    }
}
