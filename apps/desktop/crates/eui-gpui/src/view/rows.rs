//! #EXP-2681: a List's rows as cached gpui views. A hover or a selection
//! changes one row; before, every frame of it (and of its tint transition)
//! rebuilt, laid out and prepainted every row the List showed. With
//! [`SurfaceView::set_row_cache`] each row paints inside its own entity,
//! embedded with [`AnyView::cached`]: gpui replays the row's last
//! prepaint and paint unless the view repaints it.
//!
//! A row repaints when a node of it changed in a layout pass (restyled,
//! rebuilt, moved, re-inked), its interaction state changed, it animates
//! (and once more when that ends), its place moved, or when everything
//! repaints: a notify of the view itself (anything the view does not track
//! per row), a rebuilt node cache, [`SurfaceView::invalidate_rows`] (a
//! host's own paint state: its glyphs) or a gpui refresh. The two changes
//! it tracks per row (a hover, a data write) wake the view through a
//! child view (`Pulse`), so they never count as a notify of it.
//!
//! The repaint happens in the frame that finds it: the row's wrapper box
//! (the List's own) grows by a pixel or shrinks back, and gpui re-renders a
//! cached view whose bounds moved. Nothing paints in the wrapper itself.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use gpui::{div, prelude::*, px, AnyElement, AnyView, Context, Entity, IntoElement, Render, SharedString, StyleRefinement, WeakEntity, Window};

use super::paint::Place;
use super::SurfaceView;

/// One cached row: the List child it paints and where.
pub(crate) struct RowView {
    surface: WeakEntity<SurfaceView>,
    index: u32,
    place: Place,
}

impl Render for RowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (index, place) = (self.index, self.place);
        let el = self.surface.update(cx, |view, cx| view.paint_row(index, place, window, cx)).ok().flatten();
        div().relative().size_full().children(el)
    }
}

/// The view's tracked changes wake it through this child (see the module
/// docs): it paints nothing.
pub(crate) struct Pulse;

impl Render for Pulse {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

struct Slot {
    view: Entity<RowView>,
    index: u32,
    place: Place,
    /// The wrapper's extra pixel (flipped to repaint).
    wide: bool,
    used: bool,
}

#[derive(Default)]
pub(crate) struct Rows {
    slots: RefCell<HashMap<SharedString, Slot>>,
    /// Node slots changed since the rows last painted.
    pub dirty: HashSet<u32>,
    /// Every row repaints in the next frame.
    pub all: bool,
    /// The view itself was notified since its last render.
    pub notified: bool,
    pulse: RefCell<Option<Entity<Pulse>>>,
    /// The pulse is in the window's last frame (a notify of it reaches the
    /// view).
    pulse_drawn: Cell<bool>,
    /// Rows (List children) that repaint in this frame.
    pub repaint: HashSet<u32>,
    /// Rows animating in this frame: they ask for the next one themselves.
    pub animating: HashSet<u32>,
    /// Rows that animated in the last frame (one more paint at rest).
    animated: HashSet<u32>,
    /// Rows built (repainted) in the last frame.
    built: RefCell<Vec<u32>>,
}

impl Rows {
    pub fn invalidate(&mut self) {
        self.all = true;
    }
}

impl SurfaceView {
    /// #EXP-2681: paint each row of a List as its own cached gpui view (see
    /// `view/rows.rs`), so a hover or a selection change repaints only the
    /// rows it changed. The host promises to call [`Self::invalidate_rows`]
    /// when what its hooks paint from its own state
    /// (`HostPlugin::icon_element`, painters) changes without a data write.
    pub fn set_row_cache(&mut self, on: bool, cx: &mut Context<Self>) {
        if on == self.rows.is_some() {
            return;
        }
        self.rows = on.then(|| Rows { all: true, ..Default::default() });
        self.rows_observer = on.then(|| {
            cx.observe_self(|this, _| {
                if let Some(rows) = this.rows.as_mut() {
                    rows.notified = true;
                }
            })
        });
        cx.notify();
    }

    /// #EXP-2681: every cached row repaints in the next frame (a host's own
    /// paint state changed). No notify: call it with one, or from a render
    /// that draws this view in the same frame.
    pub fn invalidate_rows(&mut self) {
        if let Some(rows) = self.rows.as_mut() {
            rows.invalidate();
        }
    }

    /// The List rows the last frame built anew (empty when the row cache
    /// is off).
    pub fn rows_built(&self) -> Vec<u32> {
        self.rows.as_ref().map_or_else(Vec::new, |r| r.built.borrow().clone())
    }

    /// A change the rows track by node (a hover, a data write): wake the
    /// view through its pulse, not as a notify of it (which repaints every
    /// row). Before the pulse is drawn it is a plain notify.
    pub(crate) fn notify_tracked(&mut self, cx: &mut Context<Self>) {
        match self.rows.as_ref().filter(|r| r.pulse_drawn.get()).and_then(|r| r.pulse.borrow().clone()) {
            Some(pulse) => pulse.update(cx, |_, cx| cx.notify()),
            None => cx.notify(),
        }
    }

    /// Node `index` (its row) repaints.
    pub(crate) fn row_dirty(&mut self, index: u32) {
        if let Some(rows) = self.rows.as_mut() {
            rows.dirty.insert(index);
        }
    }

    /// The List child holding node `index` (`None`: outside every List).
    pub(crate) fn row_of(&self, index: u32) -> Option<u32> {
        let mut at = index;
        loop {
            let n = self.cache.node(at)?;
            let parent = n.parent?;
            if self.lists.contains_key(&parent) {
                return Some(at);
            }
            at = parent;
        }
    }

    /// Before the element tree is built: which rows repaint this frame.
    pub(crate) fn plan_rows(&mut self, now: std::time::Instant) {
        let Some(mut rows) = self.rows.take() else { return };
        if std::mem::take(&mut rows.notified) {
            rows.all = true;
        }
        let animating: HashSet<u32> = self.motion.animating(now).into_iter().filter_map(|i| self.row_of(i)).collect();
        let mut repaint: HashSet<u32> = HashSet::new();
        if !rows.all {
            // Many changed nodes (a scroll, a resize): every row moved anyway.
            if rows.dirty.len() > 512 {
                rows.all = true;
            } else {
                repaint.extend(rows.dirty.iter().filter_map(|&i| self.row_of(i)));
            }
        }
        repaint.extend(animating.iter().copied());
        repaint.extend(rows.animated.iter().copied());
        rows.dirty.clear();
        rows.animated = animating.clone();
        rows.animating = animating;
        rows.repaint = repaint;
        rows.built.borrow_mut().clear();
        for slot in rows.slots.get_mut().values_mut() {
            slot.used = false;
        }
        self.rows = Some(rows);
    }

    /// Every node easing at `now` sits in a row that repainted this frame
    /// (that row asked for the next frame itself) or paints nothing (a
    /// removed slot's ease runs out unseen).
    pub(crate) fn rows_cover_motion(&self, now: std::time::Instant) -> bool {
        let Some(rows) = self.rows.as_ref() else { return false };
        let built = rows.built.borrow();
        !self.motion.layers_active(now) && self.motion.animating(now).into_iter().all(|i| self.cache.node(i).is_none_or(|n| n.hidden) || self.row_of(i).is_some_and(|r| built.contains(&r)))
    }

    /// After the element tree is built: the rows no List painted leave.
    pub(crate) fn finish_rows(&mut self) {
        if let Some(rows) = self.rows.as_mut() {
            rows.slots.get_mut().retain(|_, s| s.used);
            rows.all = false;
        }
    }

    /// Does this List's row `index` paint through its cached view? Not
    /// while a screen reader reads the window (gpui builds the
    /// accessibility tree only from what paints anew), nor for ghosts.
    pub(crate) fn caches_rows(&self, window: &Window) -> bool {
        self.rows.is_some() && !self.ghosting.get() && !window.is_a11y_active()
    }

    /// Row `index` of the List whose element box is `list` (w, h), at
    /// `place`: its cached view, repainted when it changed.
    /// Does row `index` paint anew at `place` this frame?
    pub(crate) fn row_stale(&self, index: u32, place: &Place) -> bool {
        let Some(rows) = self.rows.as_ref() else { return true };
        let Some(id) = self.cache.ids.get(index as usize) else { return true };
        rows.all || rows.repaint.contains(&index) || rows.slots.borrow().get(id).is_none_or(|s| s.index != index || !same_place(&s.place, place))
    }

    /// Row `index` of the List whose element box is `list` (w, h), at
    /// `place`: its cached view, repainted when it changed. `inline` (most
    /// of the List's rows paint anew anyway: a scroll, a resize) builds it
    /// in place under its view's element id, so its element state (hover,
    /// press) carries on, without a view's cost per row.
    pub(crate) fn cached_row(&self, index: u32, place: Place, list: (f32, f32), inline: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.cache.ids.get(index as usize)?.clone();
        let surface = self.this.clone();
        let rows = self.rows.as_ref()?;
        if inline {
            let view = {
                let mut slots = rows.slots.borrow_mut();
                let slot = slots.entry(id).or_insert_with(|| Slot { view: cx.new(|_| RowView { surface, index, place }), index, place, wide: false, used: false });
                slot.used = true;
                slot.index = index;
                slot.place = place;
                slot.view.clone()
            };
            view.update(cx, |row, _| {
                row.index = index;
                row.place = place;
            });
            rows.built.borrow_mut().push(index);
            let el = self.paint_node(index, place, window, cx);
            if rows.animating.contains(&index) {
                window.request_animation_frame();
            }
            let wrapper = div().id(gpui::ElementId::View(view.entity_id())).absolute().top_0().left_0().w(px(list.0)).h(px(list.1));
            return Some(wrapper.child(div().relative().size_full().children(el)).into_any_element());
        }
        let mut slots = rows.slots.borrow_mut();
        let fresh = !slots.contains_key(&id);
        let slot = slots.entry(id).or_insert_with(|| Slot { view: cx.new(|_| RowView { surface, index, place }), index, place, wide: false, used: false });
        let moved = slot.index != index || !same_place(&slot.place, &place);
        if fresh || rows.all || moved || rows.repaint.contains(&index) {
            if !fresh {
                slot.wide = !slot.wide;
            }
            slot.index = index;
            slot.place = place;
            let view = slot.view.clone();
            view.update(cx, |row, _| {
                row.index = index;
                row.place = place;
            });
            rows.built.borrow_mut().push(index);
        }
        slot.used = true;
        let w = list.0 + if slot.wide { 1.0 } else { 0.0 };
        let style = StyleRefinement::default().absolute().top_0().left_0().w(px(w)).h(px(list.1));
        Some(AnyView::from(slot.view.clone()).cached(style).into_any_element())
    }

    /// A cached row's element (its view's render).
    pub(crate) fn paint_row(&mut self, index: u32, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let el = self.paint_node(index, place, window, cx);
        // An animating row asks for its next frame itself: only it repaints
        // then (a request of the view would repaint every row).
        if self.rows.as_ref().is_some_and(|r| r.animating.contains(&index)) {
            window.request_animation_frame();
        }
        el
    }

    /// The pulse (an empty cached child) for the element tree.
    pub(crate) fn pulse_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rows = self.rows.as_ref()?;
        let pulse = rows.pulse.borrow_mut().get_or_insert_with(|| cx.new(|_| Pulse)).clone();
        rows.pulse_drawn.set(true);
        Some(AnyView::from(pulse).cached(StyleRefinement::default().absolute().size_0()).into_any_element())
    }
}

fn same_place(a: &Place, b: &Place) -> bool {
    a.origin == b.origin && a.abs == b.abs && a.clip == b.clip && a.scale == b.scale && a.shift == b.shift && a.dim == b.dim
}
