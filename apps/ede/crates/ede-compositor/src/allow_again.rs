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

/// A button counts only after its place and root stood unchanged and
/// visible this long (the sealed prompts' arming rule) ...
pub const STEADY: std::time::Duration = std::time::Duration::from_millis(500);
/// At most this many places are kept (one per chat; the shell's tray has
/// far fewer stopped rows than this).
pub const MAX_PLACES: usize = 32;
/// ... and only after the person's own device carried the pointer this
/// far (logical px) since anything else last moved it or the button
/// stood anew (a hand resting on the mouse is no aim) ...
pub const TRAVEL: f64 = 32.0;
/// ... and only at most this big (logical px).
pub const MAX_WIDTH: i32 = 320;
pub const MAX_HEIGHT: i32 = 48;

/// One stopped chat's button: where the shell put it (popup-local) and
/// since when it stands there, visible, unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub root: SessionId,
    pub rect: Rectangle<i32, Logical>,
    pub since: Instant,
}

/// The shell's places for "Allow again" and what the person's own pointer
/// did on them (#EDE-341's review: only the person's real device arms a
/// button; nothing else that moves the pointer does).
#[derive(Default)]
pub struct AllowAgain {
    pub places: Vec<Place>,
    /// The tray popup's global rect when the places were last steady
    /// (a move or a resize re-arms them all).
    pub popup: Option<Rectangle<i32, Logical>>,
    /// The motion under way comes from the person's own device (set only
    /// around the backend's own motion events).
    pub real_now: bool,
    /// The button the person's REAL motion entered after it stood steady,
    /// and no other motion moved the pointer since.
    pub armed: Option<SessionId>,
    /// How far the person's own device carried the pointer since anything
    /// else moved it or the places stood anew ([`TRAVEL`]).
    pub travel: f64,
    /// The press under way on an armed button: (root, button, still good).
    pub pressed: Option<(SessionId, u32, bool)>,
    pub cache: RefCell<Vec<TextureCache>>,
    /// The roots whose button was shown at the last steadiness check: one
    /// shown now that was not stands anew.
    pub visible: Vec<SessionId>,
    /// When each button was first DRAWN where it is now (root and global
    /// rect), by the frames that drew it: a button counts only [`STEADY`]
    /// after the person could first see it, however long its place was
    /// kept before (no frame, no count; one gone from a frame starts over).
    pub drawn: RefCell<Vec<(SessionId, Rectangle<i32, Logical>, Instant)>>,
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

    /// #EDE-340: the screen could not be seen (a VT switch away or back,
    /// a suspend): every button stands anew and nothing stays armed.
    pub fn allow_again_unseen(&mut self) {
        let aa = &mut self.screen_run.allow_again;
        let now = Instant::now();
        for p in &mut aa.places {
            p.since = now;
        }
        aa.armed = None;
        aa.travel = 0.0;
        if let Some(p) = aa.pressed.as_mut() {
            p.2 = false;
        }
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
    /// rows' button, at most [`MAX_WIDTH`] x [`MAX_HEIGHT`], one per chat
    /// (its first). They are kept as told: one is DRAWN (and counts) only
    /// while its chat is stopped and it lies inside the open tray popup
    /// (`allow_again_shown`), so a place told before the popup was
    /// mapped here, or before the grants service's holds came after a
    /// restart, shows as soon as both hold (the shell does not tell an
    /// unchanged place again). A place that changed (or is new), or that
    /// comes into view, stands anew: it counts only [`STEADY`] later, after
    /// the person's real motion entered it.
    pub(crate) fn place_allow_again(&mut self, places: Vec<AllowAgainPlace>) {
        let found = tray_popup(self);
        // The popup as the shell measured it: a later move or resize re-arms.
        let at = found.map(|(_, origin, r)| Rectangle::new(origin, r.size));
        let now = Instant::now();
        let mut kept: Vec<Place> = Vec::new();
        for p in places {
            let rect = Rectangle::new((p.x, p.y).into(), (p.width, p.height).into());
            let fits = p.width > 0 && p.height > 0 && p.width <= MAX_WIDTH && p.height <= MAX_HEIGHT;
            if !fits || kept.len() >= MAX_PLACES || kept.iter().any(|k| k.root == p.session) {
                continue;
            }
            let since = self.screen_run.allow_again.places.iter().find(|o| o.root == p.session && o.rect == rect).map_or(now, |o| o.since);
            kept.push(Place { root: p.session, rect, since });
        }
        let aa = &mut self.screen_run.allow_again;
        // The popup as it is now: one not seen like this before (reopened,
        // moved, resized, or the first) makes every place stand anew.
        if aa.popup != at {
            aa.popup = at;
            for k in &mut kept {
                k.since = now;
            }
            aa.armed = None;
            aa.travel = 0.0;
        }
        if aa.armed.as_ref().is_some_and(|r| !kept.iter().any(|k| &k.root == r && k.since < now)) {
            aa.armed = None;
        }
        if kept != aa.places {
            aa.places = kept;
            self.render_hint = true;
        }
        self.allow_again_steady(now);
    }

    /// The buttons drawn now, in global logical coordinates: none while the
    /// lock is up, the tray popup is shut or a fullscreen window covers it.
    fn allow_again_rects(&self) -> Vec<(SessionId, Rectangle<i32, Logical>)> {
        self.allow_again_shown().map(|(origin, list)| list.into_iter().map(|p| (p.root, Rectangle::new(origin + p.rect.loc, p.rect.size))).collect()).unwrap_or_default()
    }

    /// The popup's global origin and the places shown in it now.
    fn allow_again_shown(&self) -> Option<(Point<i32, Logical>, Vec<Place>)> {
        if self.is_locked() || self.screen_run.allow_again.places.is_empty() {
            return None;
        }
        let (_, origin, inside) = tray_popup(self)?;
        // Under a fullscreen window the popup is not drawn: nor is this.
        if self.desk.space.outputs().any(|o| self.fullscreen_on(o).is_some() && self.desk.space.output_geometry(o).is_some_and(|g| g.contains(origin))) {
            return None;
        }
        let stopped = self.screen_stopped();
        Some((origin, self.screen_run.allow_again.places.iter().filter(|p| stopped.contains(&p.root) && inside.contains_rect(p.rect)).cloned().collect()))
    }

    /// The steadiness of the places: one not shown, or a popup that moved
    /// or changed its size, stands anew from `now`.
    ///
    /// Called on the person's motion and buttons, and at every change of
    /// what can show (the rows: a Stop, the grants service's holds; the
    /// lock and the unlock), so a place kept while it could not show never
    /// ages: one shown now that was not at the last check stands anew,
    /// disarmed, its travel counted afresh.
    pub(crate) fn allow_again_steady(&mut self, now: Instant) {
        let shown = self.allow_again_shown();
        let popup = shown.as_ref().and_then(|_| tray_popup(self)).map(|(_, origin, inside)| Rectangle::new(origin, inside.size));
        let visible: Vec<SessionId> = shown.as_ref().map(|(_, l)| l.iter().map(|p| p.root.clone()).collect()).unwrap_or_default();
        let aa = &mut self.screen_run.allow_again;
        aa.drawn.borrow_mut().retain(|(root, _, _)| visible.contains(root));
        if popup != aa.popup || shown.is_none() {
            aa.popup = popup;
            for p in &mut aa.places {
                p.since = now;
            }
            aa.armed = None;
            aa.travel = 0.0;
            aa.visible = visible;
            return;
        }
        let came: Vec<SessionId> = visible.iter().filter(|r| !aa.visible.contains(r)).cloned().collect();
        for p in aa.places.iter_mut().filter(|p| !visible.contains(&p.root) || came.contains(&p.root)) {
            p.since = now;
        }
        if !came.is_empty() {
            aa.armed = None;
            aa.travel = 0.0;
        }
        aa.visible = visible;
    }

    /// Every motion of the person's pointer, after it moved from `from`
    /// (its new place is the seat's): only the person's real device arms
    /// a button it ENTERS once the button stood steady; anything else that
    /// moves the pointer (an agent driving the desk, the `input` op's
    /// person path, a warp) disarms and spoils a press under way.
    pub(crate) fn allow_again_motion(&mut self, from: Point<f64, Logical>) {
        if self.screen_run.allow_again.places.is_empty() && self.screen_run.allow_again.pressed.is_none() {
            return;
        }
        let now = Instant::now();
        self.allow_again_steady(now);
        let at = self.desk.seat.get_pointer().unwrap().current_location();
        let real = self.screen_run.allow_again.real_now;
        let steady: Vec<(SessionId, Rectangle<i32, Logical>)> = self.allow_again_shown().map(|(origin, l)| l.into_iter().map(|p| (p.since, p.root, Rectangle::new(origin + p.rect.loc, p.rect.size))).filter(|(since, root, r)| self.allow_again_standing(*since, root, *r, now)).map(|(_, root, r)| (root, r)).collect()).unwrap_or_default();
        let aa = &mut self.screen_run.allow_again;
        if !real {
            aa.armed = None;
            aa.travel = 0.0;
            if let Some(p) = aa.pressed.as_mut() {
                p.2 = false;
            }
            return;
        }
        aa.travel += ((at.x - from.x).powi(2) + (at.y - from.y).powi(2)).sqrt();
        let far = aa.travel >= TRAVEL;
        let entered = steady.iter().find(|(_, r)| far && r.to_f64().contains(at) && !r.to_f64().contains(from)).map(|(s, _)| s.clone());
        let still = aa.armed.as_ref().is_some_and(|armed| steady.iter().any(|(s, r)| s == armed && r.to_f64().contains(at)));
        if entered.is_some() {
            aa.armed = entered;
        } else if !still {
            aa.armed = None;
        }
    }

    /// #EDE-340: a button of the person's REAL seat (the backend's own
    /// event; never the `input` op, virtual input or an agent's seat).
    /// `true` = it is taken here: a press on the button the person's real
    /// motion armed, and its release. The release allows that chat again
    /// only if nothing but the person moved the pointer in between, it is
    /// still on that button, and no hold or lock came up.
    pub fn allow_again_button(&mut self, button: u32, pressed: bool) -> bool {
        let now = Instant::now();
        self.allow_again_steady(now);
        let at = self.desk.seat.get_pointer().unwrap().current_location();
        let under = self.allow_again_shown().and_then(|(origin, l)| l.into_iter().map(|p| (p.since, p.root, Rectangle::new(origin + p.rect.loc, p.rect.size))).find(|(since, root, r)| self.allow_again_standing(*since, root, *r, now) && r.to_f64().contains(at)).map(|(_, root, _)| root));
        if pressed {
            if self.person_input_held() || self.is_locked() || self.screen_run.allow_again.pressed.is_some() {
                return false;
            }
            let Some(root) = under.filter(|r| self.screen_run.allow_again.armed.as_ref() == Some(r)) else { return false };
            self.screen_run.allow_again.pressed = Some((root, button, true));
            return true;
        }
        let Some((root, _, good)) = self.screen_run.allow_again.pressed.take_if(|(_, b, _)| *b == button) else { return false };
        let armed = self.screen_run.allow_again.armed.as_ref() == Some(&root);
        if good && armed && under.as_ref() == Some(&root) && !self.is_locked() && !self.person_input_held() {
            tracing::info!(root = %root, "the person allowed the chat again (the tray's Allow again, their own seat)");
            self.screen_allow_again(root.as_str());
            self.screen_run.allow_again.places.retain(|p| p.root != root);
            self.screen_run.allow_again.armed = None;
            self.screen_runs_changed();
            self.render_hint = true;
        }
        true
    }

    /// #EDE-340: the buttons on `output` (output-local), above the tray
    /// popup; none in a capture (the popup is black there).
    /// A shown button counts: its place stood [`STEADY`] and a frame drew
    /// it where it is at least that long ago.
    fn allow_again_standing(&self, since: Instant, root: &SessionId, rect: Rectangle<i32, Logical>, now: Instant) -> bool {
        now.duration_since(since) >= STEADY && self.screen_run.allow_again.drawn.borrow().iter().any(|(a, b, at)| a == root && *b == rect && now.duration_since(*at) >= STEADY)
    }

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
        let all = self.allow_again_rects();
        // The buttons this frame draws: one new here (or moved) starts its
        // half second now; one no longer drawn is forgotten.
        {
            let now = Instant::now();
            let mut drawn = self.screen_run.allow_again.drawn.borrow_mut();
            drawn.retain(|(root, r, _)| all.iter().any(|(a, b)| a == root && b == r));
            for (root, r) in &all {
                if !drawn.iter().any(|(a, b, _)| a == root && b == r) {
                    drawn.push((root.clone(), *r, now));
                }
            }
        }
        let rects: Vec<_> = all.into_iter().filter(|(_, r)| out.overlaps(*r)).collect();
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
