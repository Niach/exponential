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
use std::rc::Rc;
use std::collections::{HashMap, HashSet};

use gpui::{div, prelude::*, px, AnyElement, AnyView, Context, Entity, IntoElement, Render, SharedString, StyleRefinement, WeakEntity, Window};

use super::paint::Place;
use super::SurfaceView;

/// One cached row: the List child it paints and where.
pub(crate) struct RowView {
    surface: WeakEntity<SurfaceView>,
    index: u32,
    place: Place,
    /// The List's element box (w, h): the row's own box spans it, the row
    /// inside at its place (as it sits among the List's children).
    list: (f32, f32),
}

impl Render for RowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (index, place) = (self.index, self.place);
        let el = self.surface.update(cx, |view, cx| view.paint_row(index, place, window, cx)).ok().flatten();
        div().absolute().top_0().left_0().w(px(self.list.0)).h(px(self.list.1)).children(el)
    }
}

/// The view's tracked changes wake it through this child (see the module
/// docs): it paints nothing.
pub(crate) struct Pulse;

/// An empty cached view prepainted before the rows: it renders only when
/// gpui re-renders every view (`Window::refresh`: a focus change, a resize,
/// a theme), or the surface moved; then every row builds in place (the
/// cached ones would all re-render, each at a view's cost).
pub(crate) struct Probe(Rc<Cell<bool>>);

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.set(true);
        gpui::Empty
    }
}

impl Render for Pulse {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

struct Slot {
    /// The node the slot's view paints (a slot reused by another node
    /// starts over).
    id: SharedString,
    /// Made the first time the row paints cached.
    view: Option<Entity<RowView>>,
    place: Place,
    /// The wrapper's extra pixel (flipped to repaint).
    wide: bool,
    used: bool,
    /// The paint generation the view last painted in: an older one (a frame
    /// built every row in place since) waits to paint cached again.
    gen: u64,
}

/// #PERF-18: the fewest nodes a unit holds (a smaller subtree paints with
/// its parent: replaying it costs about what building it does).
/// `EXP_UNIT_MIN_NODES` overrides it (the measurements).
pub(crate) fn unit_min_nodes() -> u32 {
    static MIN: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MIN.get_or_init(|| std::env::var("EXP_UNIT_MIN_NODES").ok().and_then(|v| v.parse().ok()).unwrap_or(UNIT_MIN_NODES))
}

const UNIT_MIN_NODES: u32 = 4;

/// Rows built in place that take their cached view per frame (the rest
/// stay in place until a later frame).
const VIEWS_PER_FRAME: usize = 8;

#[derive(Default)]
pub(crate) struct Rows {
    /// By node slot.
    slots: RefCell<HashMap<u32, Slot>>,
    /// The paint generation (from 1; a slot's 0 = waiting): a frame that
    /// builds every row in place starts a new one (every view waits to
    /// paint cached again, untouched).
    gen: u64,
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
    /// #PERF-18: the nodes under each slot, itself included, and the tree
    /// shape they were counted for.
    sizes: Vec<u32>,
    sizes_key: Option<(u64, usize)>,
    probe: RefCell<Option<Entity<Probe>>>,
    /// Rows this frame may still give a view (a row built in place takes
    /// its view a few at a time, at a view's cost each).
    views_left: Cell<usize>,
    /// The probe rendered this frame (a refresh).
    probed: Rc<Cell<bool>>,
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
        self.rows = on.then(|| Rows { all: true, gen: 1, ..Default::default() });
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

    /// The next frame for an animation the view paints itself: through the
    /// pulse when the rows are cached (a notify of the view would repaint
    /// every row in it), else gpui's.
    pub(crate) fn request_frame(&self, window: &mut Window) {
        match self.rows.as_ref().filter(|r| r.pulse_drawn.get()).and_then(|r| r.pulse.borrow().clone()) {
            Some(pulse) => window.on_next_frame(move |_, cx| pulse.update(cx, |_, cx| cx.notify())),
            None => window.request_animation_frame(),
        }
    }

    /// Node `index` (its row) repaints.
    pub(crate) fn row_dirty(&mut self, index: u32) {
        if let Some(rows) = self.rows.as_mut() {
            rows.dirty.insert(index);
        }
    }

    /// Does node `index` paint through a cached view of its own? A List's
    /// row, and (#PERF-18) a container among two or more children (a card
    /// of a grid, a section of a page): what a one-prop change leaves alone
    /// replays. A leaf, an only child or the root paints in place (its
    /// parent's element is built anyway).
    pub(crate) fn is_unit(&self, index: u32) -> bool {
        let Some(n) = self.cache.node(index) else { return false };
        let Some(p) = n.parent else { return false };
        if n.hidden {
            return false;
        }
        // A unit small enough costs more as a view than it saves: it
        // paints with its parent (`unit_min_nodes`).
        if self.rows.as_ref().and_then(|r| r.sizes.get(index as usize)).copied().unwrap_or(0) < unit_min_nodes() {
            return false;
        }
        if self.lists.contains_key(&p) {
            return true;
        }
        n.kind != eui_core::layout_tree::NodeKind::Leaf && !n.children.is_empty() && self.cache.node(p).is_some_and(|parent| parent.children.len() >= 2)
    }

    /// The nodes under every slot, itself included (a unit's size).
    pub(crate) fn count_unit_sizes(&mut self) {
        let Some(rows) = self.rows.as_mut() else { return };
        let n = self.cache.nodes.len();
        // Only a change of the tree's shape moves them.
        let key = (self.cache.version, n);
        if rows.sizes_key == Some(key) {
            return;
        }
        rows.sizes_key = Some(key);
        let mut sizes = vec![0u32; n];
        // Post-order over every live root (the main tree, the layers).
        let roots: Vec<u32> = self.cache.nodes.iter().filter(|x| !x.removed && x.parent.is_none()).map(|x| x.index).collect();
        let mut stack: Vec<(u32, bool)> = roots.into_iter().map(|r| (r, false)).collect();
        while let Some((i, done)) = stack.pop() {
            let Some(node) = self.cache.node(i) else { continue };
            if done {
                sizes[i as usize] = 1 + node.children.iter().map(|c| sizes.get(*c as usize).copied().unwrap_or(0)).sum::<u32>();
            } else {
                stack.push((i, true));
                stack.extend(node.children.iter().map(|c| (*c, false)));
            }
        }
        rows.sizes = sizes;
    }

    /// The nearest unit holding node `index` (itself included; `None`:
    /// none, it paints with the view).
    pub(crate) fn row_of(&self, index: u32) -> Option<u32> {
        self.units_of(index).next()
    }

    /// Every unit holding node `index`, innermost first: each one's cached
    /// paint contains it.
    pub(crate) fn units_of(&self, index: u32) -> impl Iterator<Item = u32> + '_ {
        let mut at = Some(index);
        std::iter::from_fn(move || loop {
            let i = at?;
            at = self.cache.node(i).and_then(|n| n.parent);
            if self.is_unit(i) {
                return Some(i);
            }
        })
    }

    /// Before the element tree is built: which rows repaint this frame.
    pub(crate) fn plan_rows(&mut self, now: std::time::Instant) {
        let Some(rows) = self.rows.as_mut() else { return };
        if std::mem::take(&mut rows.notified) || rows.probed.replace(false) {
            rows.all = true;
        }
        let dirty = std::mem::take(&mut rows.dirty);
        let mut all = rows.all;
        // The units are read with the rows in place (their sizes).
        // An easing node's units, its own and every one holding it (an
        // inner view repaints only inside a repainted outer one).
        let animating: HashSet<u32> = self.motion.animating(now).into_iter().flat_map(|i| self.units_of(i).collect::<Vec<_>>()).collect();
        let mut repaint: HashSet<u32> = HashSet::new();
        if !all {
            // Many changed nodes (a scroll, a resize): every row moved anyway.
            if dirty.len() > 512 {
                all = true;
            } else {
                for &i in &dirty {
                    repaint.extend(self.units_of(i));
                }
            }
        }
        let Some(rows) = self.rows.as_mut() else { return };
        rows.all = all;
        repaint.extend(animating.iter().copied());
        repaint.extend(rows.animated.iter().copied());
        rows.animated = animating.clone();
        rows.animating = animating;
        rows.repaint = repaint;
        rows.built.borrow_mut().clear();
        rows.views_left.set(VIEWS_PER_FRAME);
        if rows.all {
            // Every row builds in place: no slot is read or written (the
            // generation moves on: each view waits to paint cached again).
            rows.gen += 1;
        } else {
            for slot in rows.slots.get_mut().values_mut() {
                slot.used = false;
            }
        }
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
            if !rows.all {
                rows.slots.get_mut().retain(|_, s| s.used);
            }
            rows.all = false;
        }
    }

    /// Every row of this frame builds in place (the view was notified, a
    /// gpui refresh re-renders every view anyway, most rows moved).
    pub(crate) fn rows_in_place(&self) -> bool {
        self.rows.as_ref().is_some_and(|r| r.all)
    }

    /// Does this List's row `index` paint through its cached view? Not
    /// while a screen reader reads the window (gpui builds the
    /// accessibility tree only from what paints anew), nor for ghosts.
    pub(crate) fn caches_rows(&self, window: &Window) -> bool {
        self.rows.is_some() && !self.ghosting.get() && !window.is_a11y_active()
    }

    /// Does row `index` paint anew at `place` this frame (it changed, it
    /// moved, it is new)? A row only waiting for its view does not count.
    pub(crate) fn row_stale(&self, index: u32, place: &Place) -> bool {
        let Some(rows) = self.rows.as_ref() else { return true };
        if rows.all || rows.repaint.contains(&index) {
            return true;
        }
        let Some(id) = self.cache.ids.get(index as usize) else { return true };
        rows.slots.borrow().get(&index).is_some_and(|s| s.gen == rows.gen && s.id == *id && !same_place(&s.place, place))
    }

    /// Row `index` has no view that painted it in this generation (new,
    /// another node's slot, or built in place since): it waits to paint
    /// cached.
    fn row_waiting(&self, index: u32) -> bool {
        let Some(rows) = self.rows.as_ref() else { return true };
        let Some(id) = self.cache.ids.get(index as usize) else { return true };
        rows.slots.borrow().get(&index).is_none_or(|s| s.view.is_none() || s.gen != rows.gen || s.id != *id)
    }

    /// Row `index` of the List whose element box is `list` (w, h), at
    /// `place`: its cached view, repainted when it changed. `inline` (most
    /// of the List's rows paint anew anyway: a scroll, a notify, a gpui
    /// refresh) builds it in place, exactly as without the cache (no view,
    /// no wrapper); an easing row then asks the view for its frames (every
    /// row repaints in them, as without the cache).
    pub(crate) fn cached_row(&self, index: u32, place: Place, list: (f32, f32), inline: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rows = self.rows.as_ref()?;
        // A row waiting for its view that nothing changed takes it while
        // this frame's share lasts, else it stays in place.
        let inline = inline
            || (self.row_waiting(index) && !self.row_stale(index, &place) && {
                let left = rows.views_left.get();
                rows.views_left.set(left.saturating_sub(1));
                left == 0
            });
        if inline {
            if !rows.all {
                // Kept, waiting to paint cached again.
                if let Some(slot) = rows.slots.borrow_mut().get_mut(&index) {
                    slot.used = true;
                    slot.gen = 0;
                }
            }
            rows.built.borrow_mut().push(index);
            let el = self.paint_node(index, place, window, cx);
            if rows.animating.contains(&index) {
                self.request_frame(window);
            }
            return el;
        }
        let id = self.cache.ids.get(index as usize)?.clone();
        let surface = self.this.clone();
        let mut slots = rows.slots.borrow_mut();
        let slot = slots.entry(index).or_insert_with(|| Slot { id: id.clone(), view: None, place, wide: false, used: false, gen: 0 });
        if slot.id != id {
            slot.id = id;
            slot.gen = 0;
        }
        let stale = slot.view.is_none() || slot.gen != rows.gen || !same_place(&slot.place, &place) || rows.repaint.contains(&index);
        slot.used = true;
        if stale {
            rows.built.borrow_mut().push(index);
            slot.place = place;
            slot.wide = !slot.wide;
            slot.gen = rows.gen;
        }
        let view = match &slot.view {
            Some(view) => {
                if stale {
                    view.update(cx, |row, _| {
                        row.index = index;
                        row.place = place;
                        row.list = list;
                    });
                }
                view.clone()
            }
            None => {
                let view = cx.new(|_| RowView { surface, index, place, list });
                slot.view = Some(view.clone());
                view
            }
        };
        let w = list.0 + if slot.wide { 1.0 } else { 0.0 };
        let style = StyleRefinement::default().absolute().top_0().left_0().w(px(w)).h(px(list.1));
        Some(AnyView::from(view).cached(style).into_any_element())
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

    /// The refresh probe's element, prepainted before the view's tree
    /// (`SurfaceElement::prepaint`).
    pub(crate) fn probe_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rows = self.rows.as_ref()?;
        let probed = rows.probed.clone();
        let probe = rows.probe.borrow_mut().get_or_insert_with(|| cx.new(|_| Probe(probed))).clone();
        Some(AnyView::from(probe).cached(StyleRefinement::default().absolute().size_0()).into_any_element())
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
