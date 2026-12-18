//! #EDE-340 (once per app, Stop per chat; #EDE-327 note 45a3babc): the
//! computer-use tray's permissions group, the compositor's half.
//!
//! - **Rows** ([`ede_protocol::Request::ListScreenRows`], the shell's
//!   alone): the registered runs ([`Ede::screen_run_infos`]), the chats
//!   that READ without a run, and the stopped chats.
//! - **Reads**: a chat's read is known here only by the per-read check
//!   (`screen_run_holds`): every `allowed` answer for `screenMemoryRead` or
//!   `voiceScreenRead` records (root, permission, now). The frames
//!   themselves never pass through the compositor (#297: Screen memory
//!   lives in the app), so a check not followed by a read still shows a
//!   row: the error is toward showing. A read keeps its row for
//!   [`ede_protocol::READ_SHOWN_SECS`] after the newest; a withdrawal and a
//!   restart forget it.
//! - **Stopped**: the grants service's holds of this login, by root (a
//!   Stop on any row holds the chat's tree for all three permissions,
//!   [`Ede::screen_run_taken_back`]); they outlast a compositor restart and
//!   end only at logout or at "Allow again".
//! - **Allow again** is drawn HERE, Tier A like the window frames' buttons
//!   ([`crate::text`]): over each stopped row of the shell's tray popup
//!   (the popup the shell named [`ede_protocol::SPACE_TRAY_NAMESPACE`],
//!   [`crate::popup_namespace`]), at the place the shell left for it
//!   ([`ede_protocol::Request::PlaceAllowAgain`]: only within that popup,
//!   only for a stopped chat). ONLY a press and release of the person's
//!   real seat on it counts ([`Ede::allow_again_button`], called from the
//!   backend's own input events, never from the `input` op, virtual input
//!   or an agent's seat), and never while the lock is up or an agent holds
//!   the person's input. No op releases a hold. It is black in captures
//!   with the popup (never drawn into a redacted frame).

use std::{cell::RefCell, time::Instant};

use ede_protocol::{AllowAgainPlace, Permission, ScreenReadInfo, ScreenRows, SessionId, READ_SHOWN_SECS};
use smithay::{
    backend::renderer::{element::texture::TextureRenderElement, ImportMem, Renderer},
    desktop::{layer_map_for_output, PopupKind, PopupManager},
    utils::{Logical, Point, Rectangle},
    wayland::compositor::with_states,
};

use crate::{
    state::Ede,
    text::{self, colour, Canvas, TextureCache},
};

/// The button's words: `copy.allowAgain` of `packages/uicore/fixtures/spaces.json`
/// (a test reads the fixture).
pub const LABEL: &str = "Allow again";
const TEXT_SIZE: f32 = 13.0;
const RADIUS: f32 = 8.0;

/// A chat's newest read without a run.
#[derive(Debug, Clone)]
pub struct Read {
    pub root: SessionId,
    pub permission: Permission,
    pub at: Instant,
    /// The wall clock then (epoch ms).
    pub wall: i64,
}

/// The shell's places for "Allow again" and the press under way.
#[derive(Default)]
pub struct AllowAgain {
    /// (root, place in the tray popup's surface coordinates).
    pub places: Vec<(SessionId, Rectangle<i32, Logical>)>,
    /// The root whose button the person's real button went down on.
    pub pressed: Option<(SessionId, u32)>,
    pub cache: RefCell<Vec<TextureCache>>,
}

impl std::fmt::Debug for AllowAgain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AllowAgain").field("places", &self.places).field("pressed", &self.pressed).finish()
    }
}

fn wall_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// A read's time as the tray shows it: cut to the minute.
fn minute(ms: i64) -> i64 {
    ms / 60_000 * 60_000
}

/// The shell's tray popup (named by the shell itself) and its surface
/// origin in global logical coordinates.
fn tray_popup(state: &Ede) -> Option<(PopupKind, Point<i32, Logical>, Rectangle<i32, Logical>)> {
    for output in state.desk.space.outputs() {
        let Some(out) = state.desk.space.output_geometry(output) else { continue };
        let layers = layer_map_for_output(output);
        for l in layers.layers() {
            let Some(geo) = layers.layer_geometry(l) else { continue };
            for (popup, location) in PopupManager::popups_for_surface(l.wl_surface()) {
                let named = with_states(popup.wl_surface(), |s| s.data_map.get::<crate::popup_namespace::PopupName>().is_some_and(|n| n.space_list && n.namespace == ede_protocol::SPACE_TRAY_NAMESPACE));
                if named {
                    let origin = out.loc + geo.loc + location - popup.geometry().loc;
                    let size = smithay::desktop::utils::bbox_from_surface_tree(popup.wl_surface(), (0, 0)).size;
                    return Some((popup, origin, Rectangle::new((0, 0).into(), size)));
                }
            }
        }
    }
    None
}

impl Ede {
    /// #EDE-340: an `allowed` answer of the per-read check for `root`'s
    /// chat under `permission` (a read): its row, kept 2 minutes after the
    /// newest. The app's own capturer is no chat and never comes here.
    pub(crate) fn screen_read_seen(&mut self, root: &SessionId, permission: Permission) {
        if permission == Permission::ComputerUse {
            return;
        }
        let (now, wall) = (Instant::now(), wall_ms());
        self.screen_reads_prune(now);
        match self.screen_run.reads.iter_mut().find(|r| &r.root == root) {
            Some(r) => {
                r.permission = permission;
                r.at = now;
                r.wall = wall;
            }
            None => self.screen_run.reads.push(Read { root: root.clone(), permission, at: now, wall }),
        }
        // Its expiry is told too (the rows compare by the minute, so a
        // read in the same minute tells nothing).
        let _ = self.loop_handle.insert_source(smithay::reexports::calloop::timer::Timer::from_duration(std::time::Duration::from_secs(READ_SHOWN_SECS) + std::time::Duration::from_millis(500)), |_, _, ede| {
            ede.screen_reads_prune(Instant::now());
            ede.screen_runs_changed();
            smithay::reexports::calloop::timer::TimeoutAction::Drop
        });
        self.screen_runs_changed();
    }

    fn screen_reads_prune(&mut self, now: Instant) {
        self.screen_run.reads.retain(|r| now.duration_since(r.at).as_secs() < READ_SHOWN_SECS);
    }

    /// #EDE-340: the reads of `permission` are forgotten (the person
    /// switched it off in Settings).
    pub(crate) fn screen_reads_forget(&mut self, permission: Permission) {
        self.screen_run.reads.retain(|r| r.permission != permission);
        self.screen_runs_changed();
    }

    /// Tests only: every read happened `secs` earlier.
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn screen_reads_age(&mut self, secs: u64) {
        for r in &mut self.screen_run.reads {
            r.at = r.at.checked_sub(std::time::Duration::from_secs(secs)).unwrap_or(r.at);
        }
        self.screen_reads_prune(Instant::now());
        self.screen_runs_changed();
    }

    /// The stopped chats' roots (this login's holds, any permission).
    pub(crate) fn screen_stopped(&self) -> Vec<SessionId> {
        self.ipc.consent.grants.held_roots().into_iter().filter_map(|r| SessionId::new(r.as_str()).ok()).collect()
    }

    /// #EDE-340 (`list_screen_rows`): the tray's permissions group.
    pub fn screen_rows(&self) -> ScreenRows {
        let now = Instant::now();
        let stopped = self.screen_stopped();
        let reads = self
            .screen_run
            .reads
            .iter()
            .filter(|r| now.duration_since(r.at).as_secs() < READ_SHOWN_SECS && !stopped.contains(&r.root))
            .map(|r| ScreenReadInfo { session: r.root.clone(), permission: r.permission, at: minute(r.wall) })
            .collect();
        ScreenRows { runs: self.screen_run_infos(), reads, stopped }
    }

    /// #EDE-340: a read's root is known (a row's Stop may name it).
    pub(crate) fn screen_read_known(&self, root: &SessionId) -> bool {
        self.screen_run.reads.iter().any(|r| &r.root == root)
    }

    /// #EDE-340 (`place_allow_again`): the shell's places for the stopped
    /// rows' button. Only for a stopped chat, inside the open tray popup.
    pub(crate) fn place_allow_again(&mut self, places: Vec<AllowAgainPlace>) {
        let stopped = self.screen_stopped();
        let popup = tray_popup(self).map(|(_, _, r)| r);
        let kept: Vec<(SessionId, Rectangle<i32, Logical>)> = places
            .into_iter()
            .filter(|p| stopped.contains(&p.session) && p.width > 0 && p.height > 0)
            .map(|p| (p.session, Rectangle::new((p.x, p.y).into(), (p.width, p.height).into())))
            .filter(|(_, r)| popup.is_some_and(|inside| inside.contains_rect(*r)))
            .collect();
        if kept != self.screen_run.allow_again.places {
            self.screen_run.allow_again.places = kept;
            self.render_hint = true;
        }
    }

    /// The buttons in force now, in global logical coordinates: none
    /// while the lock is up or the tray popup is shut.
    fn allow_again_rects(&self) -> Vec<(SessionId, Rectangle<i32, Logical>)> {
        if self.is_locked() || self.screen_run.allow_again.places.is_empty() {
            return vec![];
        }
        let Some((_, origin, inside)) = tray_popup(self) else { return vec![] };
        // Under a fullscreen window the popup is not drawn: nor is this.
        let covered = self.desk.space.outputs().any(|o| self.fullscreen_on(o).is_some() && self.desk.space.output_geometry(o).is_some_and(|g| g.contains(origin)));
        if covered {
            return vec![];
        }
        let stopped = self.screen_stopped();
        self.screen_run.allow_again.places.iter().filter(|(s, r)| stopped.contains(s) && inside.contains_rect(*r)).map(|(s, r)| (s.clone(), Rectangle::new(origin + r.loc, r.size))).collect()
    }

    /// #EDE-340: a button of the person's REAL seat (the backend's own
    /// event; never the `input` op, virtual input or an agent's seat).
    /// `true` = it was on "Allow again" and is taken here: a press there
    /// arms it, the release on the same button allows that chat again.
    pub fn allow_again_button(&mut self, button: u32, pressed: bool) -> bool {
        let at = self.desk.seat.get_pointer().unwrap().current_location();
        let under = self.allow_again_rects().into_iter().find(|(_, r)| r.to_f64().contains(at)).map(|(s, _)| s);
        if pressed {
            // Held by an agent or locked: the person's press is not taken.
            if self.person_input_held() || self.is_locked() {
                return false;
            }
            let Some(root) = under else { return false };
            self.screen_run.allow_again.pressed = Some((root, button));
            return true;
        }
        let Some((root, held)) = self.screen_run.allow_again.pressed.take_if(|(_, b)| *b == button) else { return false };
        let _ = held;
        if under.as_ref() == Some(&root) && !self.is_locked() {
            tracing::info!(root = %root, "the person allowed the chat again (the tray's Allow again, their own seat)");
            self.screen_allow_again(root.as_str());
            self.screen_run.allow_again.places.retain(|(s, _)| s != &root);
            self.screen_runs_changed();
            self.render_hint = true;
        }
        true
    }

    /// #EDE-340: the buttons on `output` (output-local), above the tray
    /// popup; none in a capture (the popup is black there).
    pub fn allow_again_elements<R>(&self, renderer: &mut R, output: &smithay::output::Output, redact: bool) -> Vec<TextureRenderElement<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if redact {
            return vec![];
        }
        let Some(out) = self.desk.space.output_geometry(output) else { return vec![] };
        let scale = output.current_scale().fractional_scale();
        let rects: Vec<_> = self.allow_again_rects().into_iter().filter(|(_, r)| out.overlaps(*r)).collect();
        let mut caches = self.screen_run.allow_again.cache.borrow_mut();
        caches.resize_with(rects.len(), TextureCache::default);
        let mut elements = Vec::new();
        for ((_, r), cache) in rects.iter().zip(caches.iter_mut()) {
            let at: Point<i32, Logical> = (r.loc.x - out.loc.x, r.loc.y - out.loc.y).into();
            let (w, h) = (r.size.w, r.size.h);
            if let Some(e) = cache.element(renderer, text::key_of(&(LABEL, w, h, scale.to_bits())), (w, h).into(), at.to_f64().to_physical(scale), || draw_button(w, h, scale)) {
                elements.push(e);
            }
        }
        elements
    }
}

/// The button: the secondary surface, rounded, its label centred.
fn draw_button(width: i32, height: i32, scale: f64) -> Canvas {
    let s = scale.max(0.5) as f32;
    let (w, h) = (((width as f32) * s).round().max(1.0) as u32, ((height as f32) * s).round().max(1.0) as u32);
    let mut c = Canvas::new(w, h);
    let r = (RADIUS * s).min(h as f32 / 2.0);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = px.clamp(r, w as f32 - r);
            let cy = py.clamp(r, h as f32 - r);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let coverage = (r - d + 0.5).clamp(0.0, 1.0);
            if coverage > 0.0 {
                c.blend(x, y, colour::SECONDARY, (coverage * 255.0) as u8);
            }
        }
    }
    let size = TEXT_SIZE * s;
    let tw = text::measure(LABEL, size);
    text::draw(&mut c, ((w as f32 - tw) / 2.0).max(0.0), h as f32 / 2.0 + text::ascent(size) / 2.0 - 1.0 * s, LABEL, size, colour::FOREGROUND);
    c
}

#[cfg(test)]
mod tests {
    /// The button's words are the fixture's (`copy.allowAgain`).
    #[test]
    fn the_label_is_the_fixtures() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/uicore/fixtures/spaces.json")).unwrap();
        assert_eq!(fixture["copy"]["allowAgain"].as_str(), Some(super::LABEL));
    }
}
