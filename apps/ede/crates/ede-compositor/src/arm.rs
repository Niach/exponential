//! #EDE-322 (PR C): Ctrl+Alt+Delete ([`ede_protocol::prompt::arm_chord`])
//! is the compositor's, always: its press and its release reach no client,
//! on any path (the person's keyboard, the bindings path, an agent's
//! driven keys, a space's desk). It is taken before the seat's keyboard
//! records it, so no client hears of it later either (a `wl_keyboard`
//! bound afterwards is told the keys held, and Delete is not among them).
//! With Shift or Super too it is kept the same, and arms nothing (review
//! N3).
//!
//! A device's chord (not a driven or a bindings path's: those do nothing
//! else) always gets one line the compositor draws itself above
//! everything, at the top of the screen, for [`NOTICE_FOR`] (review N1;
//! another chord starts it again). Ctrl and Alt alone reach clients, so a
//! look-alike can imitate a prompt's own "Ready": this line is what to
//! read.
//!
//! - the lock (the compositor's, ext-session-lock): "Locked by Exponential
//!   Desktop", above the lock surface;
//! - a sealed prompt has the keyboard and the device may arm it: it is
//!   armed ("Exponential Desktop prompt armed: <kind>"); the prompt asks
//!   `sealed_armed` on its own channel and until then takes no answer.
//!   Review C1: a TYPED prompt (polkit, the secret password) is armed by
//!   any keyboard that may type into it, a virtual one too (a remapper's
//!   is the person's only keyboard, and the secret is the answer); a PRESS
//!   prompt (consent, the share chooser, a secret approval) only by a real
//!   device or one root's policy trusts ([`crate::virtual_input`]; a
//!   device `writable_devices_as_virtual` names counts as virtual) - an
//!   untrusted virtual keyboard's chord there says so instead;
//! - otherwise: "This is not an Exponential Desktop prompt. Do not type a
//!   password here." (review N2); the shell, and only the shell, is told
//!   for a screen reader.
//!
//! A host or hypervisor that takes the chord itself (VirtualBox, a VNC or
//! RDP window) never passes it: such a window's own "Send Ctrl+Alt+Del"
//! does (the prompts say so).

use std::time::{Duration, Instant};

use ede_protocol::prompt::arm_chord::{self, ArmedKind};
use smithay::{
    backend::renderer::{element::texture::TextureRenderElement, ImportMem, Renderer},
    input::keyboard::ModifiersState,
    output::Output,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::{protocol::wl_surface::WlSurface, Resource},
    },
    utils::{Logical, Point},
};

use crate::{
    desk::DeskId,
    state::Ede,
    text::{self, colour, Canvas, TextureCache},
};

/// How long a line shows (review N2).
pub const NOTICE_FOR: Duration = Duration::from_secs(4);

/// The line's height and its distance from the output's top, logical.
const NOTICE_H: i32 = 44;
const NOTICE_TOP: i32 = 24;
const NOTICE_PAD: i32 = 24;
const NOTICE_SIZE: f32 = 15.0;

/// Where the key at hand comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A device on a bus (not one root's policy treats as virtual).
    Real,
    /// A virtual (uinput) device, or a writable one root's policy treats
    /// as virtual; `trusted` = root's policy names it where the person
    /// cannot make devices.
    Virtual { trusted: bool },
    /// The bindings path, an agent's driven keys.
    Driven,
}

impl Source {
    /// Review C1: may a chord from here arm a prompt of `kind`?
    pub fn arms(self, kind: ArmedKind) -> bool {
        match self {
            Source::Driven => false,
            Source::Real => true,
            Source::Virtual { trusted } => trusted || kind.typed(),
        }
    }
}

/// What [`Arm::keeps`] kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// The chord went down; `exact` = without Shift or Super (only that
    /// arms).
    Press { exact: bool },
    /// Its key came up.
    Release,
}

/// The line on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub since: Instant,
    pub text: String,
    /// Drawn over the lock (and only there).
    pub locked: bool,
    /// Review L1: a positive line's prompt surface: the line lives only
    /// while it is alive and holds the keyboard ([`Ede::arm_notice_check`]).
    pub armed: Option<WlSurface>,
    /// Made by a chord from a real device (review L1: a real device's
    /// negative line is not replaced by a virtual device's line).
    pub real: bool,
    /// Drawn in the warning style (a virtual keyboard armed it).
    pub warning: bool,
}

impl Notice {
    /// A negative line (nothing armed) from a real device.
    fn real_negative(&self) -> bool {
        self.real && self.armed.is_none() && !self.locked && !self.warning
    }
}

#[derive(Default)]
pub struct Arm {
    /// The key being handled comes from a driven or the bindings path.
    pub driven: bool,
    /// The key being handled comes from a virtual device (the udev
    /// backend's [`crate::virtual_input`]): whether it is trusted.
    pub virtual_event: Option<bool>,
    /// The chord's keys that went down on a desk, kept until they come up.
    down: Vec<(DeskId, u32)>,
    /// Sealed prompts armed: their channel and the surface that had the
    /// keyboard (a new prompt of the polkit agent is a new surface).
    armed: Vec<(u64, WlSurface)>,
    /// The line, while it shows.
    pub notice: Option<Notice>,
    cache: TextureCache,
    said_not_real: bool,
}

impl Arm {
    /// Where the key at hand comes from.
    pub fn source(&self) -> Source {
        match (self.driven, self.virtual_event) {
            (true, _) => Source::Driven,
            (false, Some(trusted)) => Source::Virtual { trusted },
            (false, None) => Source::Real,
        }
    }

    /// Whether `key` (raw xkb, evdev + 8) going `pressed` on `desk` with
    /// `mods` (the seat's, before this key) is the chord's: kept from every
    /// client, before the seat's keyboard sees it.
    pub fn keeps(&mut self, desk: DeskId, key: u32, mods: &ModifiersState, pressed: bool) -> Option<Kept> {
        let evdev = key.saturating_sub(8);
        if pressed && arm_chord::is_near(evdev, mods.ctrl, mods.alt) {
            if !self.down.contains(&(desk, key)) {
                self.down.push((desk, key));
            }
            return Some(Kept::Press { exact: arm_chord::is(evdev, mods.ctrl, mods.alt, mods.shift, mods.logo) });
        }
        if !pressed {
            if let Some(i) = self.down.iter().position(|d| *d == (desk, key)) {
                self.down.remove(i);
                return Some(Kept::Release);
            }
        }
        None
    }

    /// No prompt is armed any more (they moved on the screen): each asks
    /// again (`sealed_armed`) and takes nothing until the next chord. A
    /// line that still names an armed one goes.
    pub fn disarm(&mut self) {
        self.armed.clear();
        if self.notice.as_ref().is_some_and(|n| n.armed.is_some()) {
            self.notice = None;
        }
    }

    /// Is the prompt on channel `conn` armed?
    pub fn armed(&self, conn: u64) -> bool {
        self.armed.iter().any(|(c, s)| *c == conn && s.is_alive())
    }
}

impl Ede {
    /// The person's (or a space's) key `key` went `pressed`, before the
    /// seat's keyboard takes it: true = it is the chord's, kept (and its
    /// press handled).
    pub(crate) fn arm_keeps(&mut self, desk: DeskId, key: u32, mods: &ModifiersState, pressed: bool) -> bool {
        match self.arm.keeps(desk, key, mods, pressed) {
            None => false,
            Some(Kept::Release) => true,
            Some(Kept::Press { exact }) => {
                if desk == DeskId::PERSON {
                    self.arm_chord(exact);
                }
                true
            }
        }
    }

    /// The chord went down on the person's desk (kept from every client):
    /// arm the sealed prompt that has the keyboard, or say what is on
    /// screen.
    pub fn arm_chord(&mut self, exact: bool) {
        let source = self.arm.source();
        if source == Source::Driven {
            if !std::mem::replace(&mut self.arm.said_not_real, true) {
                tracing::info!("Ctrl+Alt+Delete from a driven or the bindings path: kept from every client, arms nothing");
            }
            return;
        }
        if self.is_locked() {
            self.arm_notice(arm_chord::LOCKED.to_string(), true, None);
            return;
        }
        if exact {
            let target = self.sealed_prompt_with_keyboard().map(|layer| layer.wl_surface().clone());
            let found = target.and_then(|surface| surface.client().and_then(|client| self.sealed_conn_of_client(&client)).map(|(conn, kind)| (conn, kind, surface)));
            if let Some((conn, kind, surface)) = found {
                if source.arms(kind) {
                    self.arm.armed.retain(|(_, s)| s.is_alive());
                    self.arm.armed.push((conn, surface.clone()));
                    tracing::info!(conn, ?kind, ?source, "Ctrl+Alt+Delete armed the sealed prompt that has the keyboard");
                    // Review L1: a virtual keyboard's chord never draws the
                    // plain positive line.
                    let text = if source == Source::Real { kind.line() } else { kind.virtual_line() };
                    self.arm_notice(text, false, Some(surface));
                } else {
                    tracing::info!(conn, ?kind, "a virtual keyboard's Ctrl+Alt+Delete: a press prompt arms only from a real or a trusted device");
                    self.arm_notice(arm_chord::NOT_ARMED_VIRTUAL.to_string(), false, None);
                }
                return;
            }
        }
        tracing::info!(exact, ?source, "Ctrl+Alt+Delete: no sealed prompt has the keyboard, or Shift or Super was held");
        self.arm_notice(arm_chord::NOT_A_PROMPT.to_string(), false, None);
    }

    /// Review C1: a virtual device's chord that never reached the seat
    /// (its keys are dropped while a press prompt is up).
    pub fn arm_chord_dropped(&mut self) {
        if self.is_locked() {
            self.arm_notice(arm_chord::LOCKED.to_string(), true, None);
            return;
        }
        tracing::info!("a virtual keyboard's Ctrl+Alt+Delete over a press prompt: not armed");
        self.arm_notice(arm_chord::NOT_ARMED_VIRTUAL.to_string(), false, None);
    }

    /// Shows `text` for [`NOTICE_FOR`] from now (`armed`: the prompt
    /// surface a positive line names); the shell hears it (not over the
    /// lock). Review L1: a real device's negative line that shows is not
    /// replaced by a virtual device's line.
    fn arm_notice(&mut self, text: String, locked: bool, armed: Option<WlSurface>) {
        let real = self.arm.source() == Source::Real;
        self.arm_notice_check();
        if !real && self.arm.notice.as_ref().is_some_and(|n| n.real_negative() && n.since.elapsed() < NOTICE_FOR) {
            tracing::info!("a virtual device's Ctrl+Alt+Delete line does not replace the real device's negative line");
            return;
        }
        let warning = !real && (armed.is_some() || text == arm_chord::NOT_ARMED_VIRTUAL);
        self.show_notice(Notice { since: Instant::now(), text, locked, armed, real, warning });
    }

    /// Puts `notice` up (the shell hears it, not over the lock).
    fn show_notice(&mut self, notice: Notice) {
        if !notice.locked {
            self.emit_to_shell(ede_protocol::events::ARM_NOTICE, serde_json::json!({"text": notice.text}));
        }
        self.arm.notice = Some(notice);
        self.render_hint = true;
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

    /// The channel of the sealed prompt behind Wayland client `client`, and
    /// what it is: a prompt the compositor started (consent, the share
    /// chooser, a secret prompt) or the polkit agent it runs as a helper.
    pub(crate) fn sealed_conn_of_client(&self, client: &smithay::reexports::wayland_server::Client) -> Option<(u64, ArmedKind)> {
        if let Some(p) = self.prompts.open.iter().find(|p| p.client.as_ref() == Some(client)) {
            let kind = match p.prompt {
                ede_protocol::prompt::SealedPrompt::Consent => ArmedKind::Consent,
                ede_protocol::prompt::SealedPrompt::Share => ArmedKind::Share,
                ede_protocol::prompt::SealedPrompt::ScreenRun => ArmedKind::ScreenRun,
            };
            return Some((p.conn, kind));
        }
        if let Some(p) = self.secret.open.as_ref().filter(|p| p.client.as_ref() == Some(client)) {
            let kind = match p.kind {
                ede_protocol::secret::PromptKind::Approve => ArmedKind::SecretApprove,
                ede_protocol::secret::PromptKind::Password => ArmedKind::SecretPassword,
            };
            return Some((p.conn, kind));
        }
        if crate::sealed::made_for(client) != Some(crate::helpers::Kind::Sealed) {
            return None;
        }
        let pid = crate::state::client_pid(&self.display_handle, client);
        // The polkit agent is the one sealed helper.
        self.helpers.running.iter().find(|r| pid != 0 && r.spec.name == crate::helpers::POLKIT && r.child.as_ref().map(|c| c.id()) == Some(pid)).and_then(|r| r.conn).map(|conn| (conn, ArmedKind::Polkit))
    }

    /// Is `conn` a sealed prompt's channel?
    pub(crate) fn is_sealed_prompt_conn(&self, conn: u64) -> bool {
        self.prompts.open.iter().any(|p| p.conn == conn)
            || self.secret.open.as_ref().is_some_and(|p| p.conn == conn)
            || self.helpers.running.iter().any(|r| r.conn == Some(conn) && matches!(r.spec.wayland, Some(crate::helpers::Wayland::AtStart(crate::helpers::Kind::Sealed))))
    }

    /// The line, at the top of `output`, while it shows: `locked` = the
    /// scene drawn is the lock's (a line made over the lock shows only
    /// there, and one made before it never over it).
    pub fn arm_notice_elements<R>(&mut self, renderer: &mut R, output: &Output, locked: bool) -> Vec<TextureRenderElement<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Clone + 'static,
    {
        self.arm_notice_check();
        self.arm.notice = self.arm.notice.take().filter(|n| n.since.elapsed() < NOTICE_FOR);
        let Some(notice) = self.arm.notice.as_ref().filter(|n| n.locked == locked) else { return vec![] };
        let Some(geo) = self.desk.space.output_geometry(output) else { return vec![] };
        let scale = output.current_scale().fractional_scale();
        let w = notice_width(&notice.text);
        let at: Point<i32, Logical> = ((geo.size.w - w) / 2, NOTICE_TOP).into();
        let (text, warning) = (notice.text.clone(), notice.warning);
        let element = self.arm.cache.element(renderer, text::key_of(&(scale.to_bits(), &text, warning)), (w, NOTICE_H).into(), at.to_f64().to_physical(scale), || draw_line(&text, scale, warning));
        element.into_iter().collect()
    }

    /// Review L1: a positive line lives only while its prompt surface is
    /// alive and holds the keyboard; the moment it does not, "The
    /// Exponential Desktop prompt closed. Do not type a password here."
    /// replaces it for [`NOTICE_FOR`] from then. Checked before every
    /// frame of the line and before a new line.
    pub fn arm_notice_check(&mut self) {
        let Some(surface) = self.arm.notice.as_ref().filter(|n| n.since.elapsed() < NOTICE_FOR).and_then(|n| n.armed.clone()) else { return };
        let holds = surface.is_alive() && self.sealed_prompt_with_keyboard().is_some_and(|l| *l.wl_surface() == surface);
        if holds {
            return;
        }
        tracing::info!("the armed prompt closed or lost the keyboard while its line showed: the closed line instead");
        let real = self.arm.notice.as_ref().is_some_and(|n| n.real);
        self.show_notice(Notice { since: Instant::now(), text: arm_chord::CLOSED.to_string(), locked: false, armed: None, real, warning: false });
    }
}

/// The line's width for `line`, logical.
pub fn notice_width(line: &str) -> i32 {
    text::measure(line, NOTICE_SIZE).ceil() as i32 + 2 * NOTICE_PAD
}

/// The line: a card with `line`, in the compositor's own drawing.
pub fn draw_notice(line: &str, scale: f64) -> Canvas {
    draw_line(line, scale, false)
}

/// [`draw_notice`]; `warning` = the warning style (review L1: a virtual
/// keyboard armed it): a destructive border and words.
pub fn draw_line(line: &str, scale: f64, warning: bool) -> Canvas {
    let s = scale.max(0.5) as f32;
    let (w, h) = ((notice_width(line) as f32 * s).round() as u32, (NOTICE_H as f32 * s).round() as u32);
    let mut c = Canvas::new(w, h);
    c.fill_rect(0, 0, w as i32, h as i32, if warning { colour::DESTRUCTIVE } else { colour::BORDER_ON_CARD });
    let b = if warning { (2.0 * s).round().max(2.0) as i32 } else { s.round().max(1.0) as i32 };
    c.fill_rect(b, b, w as i32 - 2 * b, h as i32 - 2 * b, colour::CARD);
    let size = NOTICE_SIZE * s;
    let x = (w as f32 - text::measure(line, size)) / 2.0;
    let y = (h as f32 - size) / 2.0 + text::ascent(size);
    text::draw(&mut c, x, y, line, size, if warning { colour::DESTRUCTIVE } else { colour::FOREGROUND });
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
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ctrl_alt(), true), Some(Kept::Press { exact: true }));
        // Released after Ctrl and Alt went up: still kept.
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ModifiersState::default(), false), Some(Kept::Release));
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ModifiersState::default(), true), None, "Delete alone is the app's");
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &ModifiersState::default(), false), None);
        assert_eq!(arm.keeps(DeskId::PERSON, 83 + 8, &ctrl_alt(), true), Some(Kept::Press { exact: true }), "the keypad's Delete");
        let mut shifted = ctrl_alt();
        shifted.shift = true;
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &shifted, true), Some(Kept::Press { exact: false }), "review N3: kept, arms nothing");
        let mut sup = ctrl_alt();
        sup.logo = true;
        assert_eq!(arm.keeps(DeskId::PERSON, delete, &sup, true), Some(Kept::Press { exact: false }));
    }

    /// Review C1, per cell: a typed prompt is armed by any keyboard that
    /// types into it; a press prompt by a real or a trusted device; a
    /// driven path arms nothing.
    #[test]
    fn what_arms_what() {
        let typed = [ArmedKind::Polkit, ArmedKind::SecretPassword];
        let press = [ArmedKind::Consent, ArmedKind::Share, ArmedKind::SecretApprove, ArmedKind::ScreenRun];
        for kind in typed {
            assert!(Source::Real.arms(kind));
            assert!(Source::Virtual { trusted: true }.arms(kind));
            assert!(Source::Virtual { trusted: false }.arms(kind), "{kind:?}: a remapper's keyboard types the secret");
            assert!(!Source::Driven.arms(kind));
        }
        for kind in press {
            assert!(Source::Real.arms(kind));
            assert!(Source::Virtual { trusted: true }.arms(kind));
            assert!(!Source::Virtual { trusted: false }.arms(kind), "{kind:?}");
            assert!(!Source::Driven.arms(kind));
        }
        let mut arm = Arm::default();
        assert_eq!(arm.source(), Source::Real);
        arm.virtual_event = Some(false);
        assert_eq!(arm.source(), Source::Virtual { trusted: false });
        arm.driven = true;
        assert_eq!(arm.source(), Source::Driven);
    }

    #[test]
    fn the_line_draws_as_wide_as_its_words() {
        let short = draw_notice(arm_chord::LOCKED, 1.0);
        let long = draw_notice(arm_chord::NOT_A_PROMPT, 1.0);
        assert_eq!(short.width, notice_width(arm_chord::LOCKED) as u32);
        assert!(long.width > short.width);
        assert_eq!(draw_notice(arm_chord::LOCKED, 2.0).height, (NOTICE_H * 2) as u32);
    }
}
