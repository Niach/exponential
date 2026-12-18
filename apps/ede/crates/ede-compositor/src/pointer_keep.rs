//! #EDE-366: the pointer stays where a game keeps it, as on Cinnamon.
//!
//! Two things hold the person's pointer:
//! - **What the app asks** (`zwp_pointer_constraints_v1`): a lock keeps the
//!   cursor still (the app reads `zwp_relative_pointer_v1`'s unaccelerated
//!   deltas), a confinement keeps it inside a region of the surface. Xwayland
//!   turns an X11 game's confining grab and its warps into the same requests.
//!   A constraint is active only while its surface has the pointer AND its
//!   window has the keyboard; smithay ends it when the pointer leaves.
//! - **eDE's fullscreen rule**: while a fullscreen window has the keyboard,
//!   the pointer stays on that window's output, whatever the app asks.
//!
//! The person gets out with the keyboard: Alt+Tab, Super, Ctrl+Alt+Delete
//! ([`Keep::released`]), or the app leaving fullscreen. Ctrl+Alt+Delete is
//! the exit that always works (Alt+Tab and Super are bindings, off while an
//! agent holds the person's input); any copy for this rule says so.
//! The compositor never moves the cursor to a place an app chose (an
//! unlock's position hint) while the lock screen, a prompt or the chord is
//! in force, nor outside the app's own surface. Neither ever holds
//! against the lock screen, a sealed prompt (#EDE-316: polkit, consent,
//! share, a secret prompt) or the Ctrl+Alt+Delete chord: the compositor
//! drops the constraint itself ([`Ede::pointer_keep_refresh`]), and it comes
//! back only once the window has the keyboard and the pointer again (after
//! a let-go: once the person clicks into it).

use smithay::{
    desktop::Window,
    input::pointer::PointerHandle,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::{get_parent, RectangleKind, RegionAttributes},
        pointer_constraints::{with_pointer_constraint, ConstraintRemove, PointerConstraint, PointerConstraintsHandler},
    },
};

use crate::{desk::DeskId, state::{window_state, Ede}};

#[derive(Debug, Default)]
pub struct Keep {
    /// The window the person let go of with Alt+Tab, Super or
    /// Ctrl+Alt+Delete: neither its constraint nor the fullscreen rule hold
    /// it until the person's own click into it (#EDE-316 reader: no agent's
    /// click or app's focus request re-arms it).
    pub released: Option<Window>,
    /// The fullscreen window the rule holds the pointer for, so the pointer
    /// is brought onto its output once, as the rule starts.
    held: Option<Window>,
}

/// What holds the next motion of the person's pointer.
#[derive(Debug, Clone)]
pub enum Held {
    /// A lock: the cursor does not move.
    Locked,
    /// A confinement to `region` (surface-local; `None` = the whole surface
    /// of `size`) of the surface at `origin`.
    Confined { origin: Point<f64, Logical>, size: Option<smithay::utils::Size<i32, Logical>>, region: Option<RegionAttributes> },
}

/// The point of the confinement nearest `to` (all in surface-local
/// coordinates), or `None` when the region holds no point at all.
pub fn confine(to: Point<f64, Logical>, size: Option<smithay::utils::Size<i32, Logical>>, region: Option<&RegionAttributes>) -> Option<Point<f64, Logical>> {
    let bounds = size.map(|s| Rectangle::<i32, Logical>::from_size(s));
    let inside = |p: Point<f64, Logical>| {
        let q = p.to_i32_floor();
        bounds.is_none_or(|b| b.contains(q)) && region.is_none_or(|r| r.contains(q))
    };
    if inside(to) {
        return Some(to);
    }
    let clamp = |r: Rectangle<i32, Logical>| -> Point<f64, Logical> {
        // The last pixel's far edge is outside: stay a hair inside it.
        let max = |loc: i32, len: i32| (loc + len) as f64 - 1.0 / 256.0;
        (to.x.clamp(r.loc.x as f64, max(r.loc.x, r.size.w)), to.y.clamp(r.loc.y as f64, max(r.loc.y, r.size.h))).into()
    };
    let mut rects: Vec<Rectangle<i32, Logical>> = match region {
        Some(r) => r.rects.iter().filter(|(k, _)| matches!(k, RectangleKind::Add)).filter_map(|(_, r)| bounds.map_or(Some(*r), |b| r.intersection(b))).collect(),
        None => bounds.into_iter().collect(),
    };
    rects.retain(|r| r.size.w > 0 && r.size.h > 0);
    rects
        .into_iter()
        .map(clamp)
        .filter(|p| inside(*p))
        .min_by(|a, b| {
            let d = |p: &Point<f64, Logical>| (p.x - to.x).powi(2) + (p.y - to.y).powi(2);
            d(a).total_cmp(&d(b))
        })
}

fn root_of(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

impl Ede {
    /// The lock screen, a sealed or secret prompt, or an Exclusive prompt
    /// is up: nothing holds the pointer (#EDE-316).
    pub fn pointer_keep_overridden(&self) -> bool {
        self.is_locked() || self.sealed_prompt_mapped() || self.secret_prompt_up() || self.exclusive_prompt().is_some()
    }

    /// The window whose constraint and fullscreen rule may hold the
    /// pointer: the one with the person's keyboard, unless let go of.
    fn keep_window(&self) -> Option<Window> {
        if self.pointer_keep_overridden() {
            return None;
        }
        let window = self.focused_window(DeskId::PERSON)?;
        (self.pointer_keep.released.as_ref() != Some(&window)).then_some(window)
    }

    /// The output the fullscreen rule keeps the pointer on, if it holds.
    pub fn pointer_keep_output(&self) -> Option<Rectangle<i32, Logical>> {
        let window = self.keep_window()?;
        window_state(&window).fullscreen?;
        self.desk.space.outputs().find(|o| self.fullscreen_on(o).as_ref() == Some(&window)).and_then(|o| self.desk.space.output_geometry(o))
    }

    /// `surface`'s constraint may be active: its window has the keyboard.
    fn constraint_allowed(&self, surface: &WlSurface) -> bool {
        let Some(window) = self.keep_window() else { return false };
        let root = root_of(surface);
        self.window_for_surface(&root).as_ref() == Some(&window)
    }

    /// Where the person's pointer surface `surface` lies, when it is the one under the pointer.
    fn focus_origin(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let at = self.desk.seat.get_pointer()?.current_location();
        self.surface_under(at).filter(|(s, _)| s == surface).map(|(_, origin)| origin)
    }

    /// What holds the person's pointer now (an active constraint of the
    /// surface it is on).
    pub fn pointer_held(&self) -> Option<Held> {
        let pointer = self.desk.seat.get_pointer()?;
        let focus = pointer.current_focus()?;
        let kind = with_pointer_constraint(&focus, &pointer, |c| {
            let c = c.filter(|c| c.is_active())?;
            Some(match &*c {
                PointerConstraint::Locked(_) => None,
                PointerConstraint::Confined(_) => Some(c.region().cloned()),
            })
        })?;
        match kind {
            None => Some(Held::Locked),
            Some(region) => {
                let origin = self.focus_origin(&focus)?;
                let size = smithay::backend::renderer::utils::with_renderer_surface_state(&focus, |s| s.surface_size()).flatten();
                Some(Held::Confined { origin, size, region })
            }
        }
    }

    /// Where a motion of the person's pointer to `pos` ends, or `None` when
    /// it must not move (a lock).
    pub fn pointer_keep_target(&self, pos: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        let pos = match self.pointer_held() {
            Some(Held::Locked) => return None,
            Some(Held::Confined { origin, size, region }) => match confine(pos - origin, size, region.as_ref()) {
                Some(p) => p + origin,
                None => self.desk.seat.get_pointer()?.current_location(),
            },
            None => pos,
        };
        Some(match self.pointer_keep_output() {
            Some(g) => (pos.x.clamp(g.loc.x as f64, (g.loc.x + g.size.w) as f64 - 1.0), pos.y.clamp(g.loc.y as f64, (g.loc.y + g.size.h) as f64 - 1.0)).into(),
            None => pos,
        })
    }

    /// Activates or drops the constraint of the surface the person's
    /// pointer is on, and brings the pointer onto a fullscreen window's
    /// output as the rule starts. Called after every motion, focus change,
    /// key that lets go, frame, lock and sealed prompt.
    pub fn pointer_keep_refresh(&mut self) {
        let Some(pointer) = self.desk.seat.get_pointer() else { return };
        // The rule starts: the pointer comes onto the window's output once.
        let rule = self.pointer_keep_output().and_then(|g| Some((self.keep_window()?, g)));
        match rule {
            Some((window, g)) if self.pointer_keep.held.as_ref() != Some(&window) => {
                self.pointer_keep.held = Some(window);
                let at = pointer.current_location();
                if !g.to_f64().contains(at) {
                    let centre = g.loc.to_f64() + g.size.to_f64().to_point().downscale(2.0);
                    self.pointer_motion_to(centre, crate::ipc::now_ms() as u32);
                }
            }
            Some(_) => {}
            None => self.pointer_keep.held = None,
        }
        let Some(focus) = pointer.current_focus() else { return };
        let allowed = self.constraint_allowed(&focus);
        let at = pointer.current_location();
        let local = self.focus_origin(&focus).map(|o| (at - o).to_i32_floor());
        let mut hint = None;
        let dropped = with_pointer_constraint(&focus, &pointer, |c| {
            let c = c?;
            if !allowed && c.is_active() {
                if let PointerConstraint::Locked(l) = &*c {
                    hint = l.cursor_position_hint();
                }
                c.deactivate();
                return Some(());
            }
            if allowed && !c.is_active() && local.is_some_and(|p| c.region().is_none_or(|r| r.contains(p))) {
                c.activate();
            }
            None
        });
        if dropped.is_some() {
            // The cursor shows where the game drew it.
            if let Some(to) = hint.and_then(|hint| self.hint_target(&focus, hint)) {
                self.pointer_motion_to(to, crate::ipc::now_ms() as u32);
            }
        }
    }

    /// Where an unlock's cursor position hint puts the cursor: only onto
    /// the app's own surface, and never while the lock screen or a prompt
    /// is up (#EDE-316: no app places the cursor on a prompt's Allow).
    fn hint_target(&self, surface: &WlSurface, hint: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        if self.pointer_keep_overridden() {
            return None;
        }
        let origin = self.focus_origin(surface)?;
        let size = smithay::backend::renderer::utils::with_renderer_surface_state(surface, |s| s.surface_size()).flatten()?;
        let to = origin + hint;
        // Still the app's surface there (nothing drawn above it).
        (Rectangle::<i32, Logical>::from_size(size).to_f64().contains(hint) && self.surface_under(to).is_some_and(|(s, _)| s == *surface)).then_some(to)
    }

    /// Alt+Tab, Super or Ctrl+Alt+Delete: the window with the keyboard lets
    /// go of the pointer until it takes the keyboard again or is clicked.
    pub fn pointer_keep_release(&mut self) {
        if let Some(window) = self.focused_window(DeskId::PERSON) {
            self.pointer_keep.released = Some(window);
        }
        self.pointer_keep_refresh();
    }

    /// The person's own press on `window` (never a driven one, nor a focus
    /// change an app or agent asked for): a window let go of holds again.
    pub(crate) fn pointer_keep_pressed(&mut self, window: Option<&Window>) {
        if window.is_some() && window == self.pointer_keep.released.as_ref() {
            self.pointer_keep.released = None;
        }
    }
}

impl PointerConstraintsHandler for Ede {
    fn new_constraint(&mut self, _surface: &WlSurface, pointer: &PointerHandle<Self>) {
        // Only the person's pointer is held (an agent space's never).
        if self.desk.seat.get_pointer().as_ref() == Some(pointer) {
            self.pointer_keep_refresh();
        }
    }

    /// A lock the app ends: the cursor goes where the app last drew it.
    fn remove_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>, remove: ConstraintRemove) {
        // #EDE-316 (reader): only a lock that held the cursor; a lock that
        // never activated (made and dropped under a prompt, or by an X11
        // warp) moves nothing.
        let ConstraintRemove::Destroyed(constraint) = remove else { return };
        if !constraint.is_active() {
            return;
        }
        let PointerConstraint::Locked(locked) = constraint else { return };
        if self.desk.seat.get_pointer().as_ref() != Some(pointer) {
            return;
        }
        if let Some(to) = locked.cursor_position_hint().and_then(|hint| self.hint_target(surface, hint)) {
            self.pointer_motion_to(to, crate::ipc::now_ms() as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(rects: &[(RectangleKind, (i32, i32, i32, i32))]) -> RegionAttributes {
        RegionAttributes { rects: rects.iter().map(|(k, (x, y, w, h))| (*k, Rectangle::new((*x, *y).into(), (*w, *h).into()))).collect() }
    }

    #[test]
    fn a_point_inside_stays() {
        assert_eq!(confine((10.5, 20.0).into(), Some((100, 100).into()), None), Some((10.5, 20.0).into()));
    }

    #[test]
    fn the_whole_surface_clamps_to_its_edges() {
        let p = confine((150.0, -20.0).into(), Some((100, 80).into()), None).unwrap();
        assert!(p.x < 100.0 && p.x > 99.9 && p.y == 0.0, "{p:?}");
    }

    #[test]
    fn a_region_clamps_to_its_nearest_rectangle() {
        let r = region(&[(RectangleKind::Add, (10, 10, 20, 20)), (RectangleKind::Add, (60, 10, 20, 20))]);
        let p = confine((50.0, 15.0).into(), Some((100, 100).into()), Some(&r)).unwrap();
        assert_eq!(p, (60.0, 15.0).into(), "the right one is nearer");
        let p = confine((0.0, 0.0).into(), Some((100, 100).into()), Some(&r)).unwrap();
        assert_eq!(p, (10.0, 10.0).into());
    }

    #[test]
    fn a_region_is_cut_by_the_surface() {
        let r = region(&[(RectangleKind::Add, (50, 50, 500, 500))]);
        let p = confine((300.0, 300.0).into(), Some((100, 100).into()), Some(&r)).unwrap();
        assert!(p.x < 100.0 && p.y < 100.0 && p.x > 99.0, "{p:?}");
    }

    #[test]
    fn an_empty_region_holds_nothing() {
        let r = region(&[(RectangleKind::Add, (0, 0, 10, 10)), (RectangleKind::Subtract, (0, 0, 10, 10))]);
        assert_eq!(confine((50.0, 50.0).into(), Some((100, 100).into()), Some(&r)), None);
    }
}
