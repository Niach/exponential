//! The LAYOUT pass: batched measurement (≤ 3 upcalls), the main tree and
//! every layer laid out by the engine, layers placed (viewport, edge,
//! anchor with flip + shift, point, toast stack) inside the safe area,
//! scroll containers reported, `%` radii resolved against the boxes.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use taffy::prelude::*;
use taffy::style::Direction;

use super::{Frame, Layer, LayoutOutput, ListOutput, NodeDelta, PlacedFrame, ScrollOutput, Surface};
use crate::engine::LeafAnswer;
use crate::layout_tree::{LayerPlacement, NodeKind};
use crate::measure::{HeightRequest, Intrinsics, LeafRequest, Measure, MeasureMemo, MeasureRequest};
use crate::overlay::{place_inset_overlay, place_overlay, OverlayAlign, OverlayPlacement, OverlaySide, PlaceOptions, Rect as ORect, Size as OSize, OVERLAY_PADDING};
use crate::style::{self, BoxKind};

/// The widest a centred Dialog gets, and a side Drawer.
pub const DIALOG_MAX_WIDTH: f32 = 512.0;
pub const DRAWER_MAX_WIDTH: f32 = 360.0;
/// #EXP-2549: a `panel` Dialog's least frame and its least margin to the
/// view's edges; #EXP-2624: it grows with the view, `PANEL_SHARE_*` of it,
/// up to `PANEL_MAX_*` ([`panel_frame`]; web: `min(max(860px, 80%),
/// 1200px, 100% - 32px)` × `min(max(600px, 85%), 860px, 100% - 32px)`).
pub const PANEL_WIDTH: f32 = 860.0;
pub const PANEL_HEIGHT: f32 = 600.0;
pub const PANEL_MAX_WIDTH: f32 = 1200.0;
pub const PANEL_MAX_HEIGHT: f32 = 860.0;
pub const PANEL_SHARE_WIDTH: f32 = 0.8;
pub const PANEL_SHARE_HEIGHT: f32 = 0.85;
pub const PANEL_MARGIN: f32 = 16.0;

/// #EXP-2624 (fixtures/overlay-geometry.json `panel`): the centred panel's
/// size in a `view_w` × `view_h` view: at least 860 × 600, else 80 % × 85 %
/// of the view, at most 1200 × 860, and never closer than `PANEL_MARGIN` to
/// the view's edges. A view with no finite height gets `PANEL_HEIGHT`.
pub fn panel_frame(view_w: f32, view_h: f32) -> (f32, f32) {
    let fit = |view: f32, least: f32, share: f32, most: f32| (least.max(share * view)).min(most).min(view - 2.0 * PANEL_MARGIN).max(0.0);
    let w = fit(view_w, PANEL_WIDTH, PANEL_SHARE_WIDTH, PANEL_MAX_WIDTH);
    let h = if view_h.is_finite() && view_h > 0.0 { fit(view_h, PANEL_HEIGHT, PANEL_SHARE_HEIGHT, PANEL_MAX_HEIGHT) } else { PANEL_HEIGHT };
    (w, h)
}
/// A top/bottom Drawer takes at most this share of the viewport height.
pub const SHEET_MAX_HEIGHT: f32 = 0.9;
/// The widest a toast gets, and the gap between stacked toasts.
pub const TOAST_MAX_WIDTH: f32 = 420.0;
pub const TOAST_GAP: f32 = 8.0;

/// One placed layer: its placement, position name, anchor frame, the
/// physical alignment of an anchored one and whether it is hosted outside.
type Placed = (Option<OverlayPlacement>, String, Option<Frame>, Option<OverlayAlign>, bool);

/// A layout pass in progress (the step API).
#[derive(Debug, Clone)]
pub(super) struct PassState {
    started: Instant,
    upcalls: u32,
    rounds: u32,
    /// VAPP-279: strip Tabs refits this pass.
    refits: u32,
    /// Round 8: `@container` refits this pass.
    container_refits: u32,
    /// #EXP-1629: Select fade refits this pass.
    fade_refits: u32,
    missing: Vec<usize>,
    heights: Vec<HeightRequest>,
}

/// A measured leaf, OWNED: what the step API hands a host across a lock.
#[derive(Debug, Clone, PartialEq)]
pub struct LeafData {
    pub index: u32,
    pub id: String,
    pub component: String,
    pub part: Option<String>,
    pub owner_component: Option<String>,
    pub props: serde_json::Map<String, serde_json::Value>,
    pub text_style: crate::measure::TextStyle,
    pub control: crate::measure::ControlBox,
    pub lines: Option<u32>,
}

impl LeafData {
    /// The borrowed request a [`Measure`] implementation takes.
    pub fn request(&self) -> LeafRequest<'_> {
        LeafRequest { index: self.index, id: &self.id, component: &self.component, part: self.part.as_deref(), owner_component: self.owner_component.as_deref(), props: &self.props, text_style: &self.text_style, control: self.control, lines: self.lines }
    }
}

/// One step of a resumable layout pass ([`Surface::layout_begin`]).
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutStep {
    /// Measure these leaves' intrinsics; answer with `layout_intrinsics`.
    Intrinsics(Vec<LeafData>),
    /// Measure these heights; answer with `layout_heights`.
    Heights(Vec<LeafData>, Vec<HeightRequest>),
    /// The pass is complete.
    Done(Box<LayoutOutput>),
    /// No pass in progress (an answer without `layout_begin`).
    Idle,
}

/// The area layers stay inside: the viewport minus the safe-area insets.
#[derive(Debug, Clone, Copy)]
struct View {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Start / end follow the direction (RTL mirrors them).
fn physical_align(align: OverlayAlign, rtl: bool) -> OverlayAlign {
    match (align, rtl) {
        (OverlayAlign::Start, true) => OverlayAlign::End,
        (OverlayAlign::End, true) => OverlayAlign::Start,
        (a, _) => a,
    }
}

/// VAPP-281: a hosted popup lays out unclipped by the surface (its natural
/// width; the clamp is the host's window system's).
fn unbounded(view: View) -> View {
    View { w: f32::INFINITY, ..view }
}

/// VAPP-281: a hosted popup against its anchor: no flip, no shift.
fn hosted_place(a: Frame, size: OSize, side: OverlaySide, align: OverlayAlign) -> OverlayPlacement {
    let anchor = ORect { x: a.x as f64, y: a.y as f64, width: a.w as f64, height: a.h as f64 };
    let (x, y) = crate::overlay::anchor_position(&anchor, &size, side, align, crate::overlay::OVERLAY_OFFSET);
    OverlayPlacement { x: (x * 1000.0).round() / 1000.0, y: (y * 1000.0).round() / 1000.0, side, flipped: false }
}

impl Surface {
    fn leaf_request(&self, i: usize) -> LeafRequest<'_> {
        let n = &self.nodes[i];
        let s = &self.node_state[i];
        LeafRequest { index: i as u32, id: &n.id, component: &n.component, part: n.part.as_deref(), owner_component: n.owner_component.as_deref(), props: &n.props, text_style: &s.text, control: s.control, lines: n.lines }
    }

    fn is_measured_leaf(&self, i: usize) -> bool {
        self.live[i] && self.nodes[i].kind == NodeKind::Leaf && !self.nodes[i].hidden
    }

    /// The measurer check, the rebuild and the restyle every pass starts with.
    fn prepare(&mut self, measurer: u64) {
        self.ensure_reduced();
        for owner in std::mem::take(&mut self.lost_overlays) {
            self.close_lost_overlay(&owner);
        }
        if self.last_measurer.is_some_and(|m| m != measurer) {
            self.invalidate_measures();
        }
        self.last_measurer = Some(measurer);
        self.build_pending();
        self.restyle();
        self.reveal_select_choices();
    }

    /// Every live measured leaf without a (current) memo entry.
    fn missing_leaves(&self) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|&i| self.is_measured_leaf(i) && (!self.memo.intrinsics.contains_key(&(i as u32)) || self.memo_versions.get(&(i as u32)).copied() != Some(self.node_state[i].content_version)))
            .collect()
    }

    /// R8 F53: every stored answer is sanitised (`Intrinsics::sanitised`,
    /// `finite_or_zero`): a host's NaN or infinite size never reaches the
    /// memo, whose clamps would panic on it.
    fn apply_intrinsics(&mut self, missing: &[usize], answers: &[Intrinsics]) {
        for (k, &i) in missing.iter().enumerate() {
            if let Some(a) = answers.get(k) {
                self.memo.intrinsics.insert(i as u32, a.sanitised());
                let n = &self.nodes[i];
                if crate::measure::follows_width(&n.component, n.part.as_deref(), &n.props) {
                    self.memo.width_dependent.insert(i as u32);
                } else {
                    self.memo.width_dependent.remove(&(i as u32));
                }
                self.memo_versions.insert(i as u32, self.node_state[i].content_version);
                self.engine.mark_dirty(i as u32);
            }
        }
    }

    fn apply_heights(&mut self, requests: &[HeightRequest], heights: &[f32]) {
        for (k, r) in requests.iter().enumerate() {
            if let Some(h) = heights.get(k) {
                self.memo.insert_height(r.index, MeasureMemo::width_key(r.width), crate::measure::finite_or_zero(*h));
                self.engine.mark_dirty(r.index);
            }
        }
    }

    /// Phase 2: the main tree and every layer against the memo; the height
    /// requests (deduplicated) the memo could only guess.
    fn compute_all(&mut self) -> (Vec<Frame>, Vec<Placed>, Vec<HeightRequest>) {
        crate::roomy(|| self.compute_all_now())
    }

    fn compute_all_now(&mut self) -> (Vec<Frame>, Vec<Placed>, Vec<HeightRequest>) {
        let (vw, vh) = self.viewport;
        let guesses = RefCell::new(Vec::<HeightRequest>::new());
        self.dialog_holds_next.clear();
        let mut frames = vec![Frame::default(); self.nodes.len()];
        let mut placed = Vec::with_capacity(self.layers.len());
        if let Some(root) = self.main_root {
            // CSS parity (VAPP-91): a block-level surface root is as wide as
            // the surface unless its own style sets a width; the web's
            // inline-flex natives (base-css.ts) keep their content width.
            // Round 3: a `bar` Segmented always fills (base-css.ts `width: 100%`).
            let root_node = &self.nodes[root as usize];
            let inline_root = matches!(root_node.component.as_str(), "Button" | "Toggle" | "Link" | "Icon" | "Ring" | "Spinner" | "CountBadge")
                || (root_node.component == "Segmented" && (root_node.props.get("variant").and_then(|v| v.as_str()) != Some("bar") || crate::segmented::is_rail(&root_node.props)));
            // #EXP-2706: a content-sized root the host lets fit its content.
            let fits = self.fit_content_root && super::content_sized_root(&root_node.component, &root_node.props);
            if !inline_root && !fits && self.engine.style(root).size.width == Dimension::auto() {
                let mut style = self.engine.style(root).clone();
                style.size.width = Dimension::percent(1.0);
                self.engine.set_style(root, style);
            }
            // #EXP-2764: a round screen's safe area ([`Surface::set_root_safe_inset`]):
            // the padding floor, and a Stack or Box root that leaves its
            // cross-axis alignment unset centres its children.
            if let Some(inset) = self.root_safe_inset.filter(|_| !inline_root && !fits) {
                // The root is the EXPANDED tree: a Stack is a Box whose
                // `alignItems` the macro filled (`stretch` = a column that
                // left `align` unset); a key written on the node wins.
                let centre = self.root.as_ref().is_some_and(|r| {
                    let align = r.style.as_ref().and_then(|st| st.get("alignItems")).and_then(serde_json::Value::as_str);
                    match r.recipe.as_ref() {
                        Some(rc) => rc.macro_ == "Stack" && rc.part == "root" && !rc.authored.iter().any(|k| k == "alignItems") && matches!(align, None | Some("stretch")),
                        None => r.component == "Box" && align.is_none(),
                    }
                });
                let before = self.engine.style(root).clone();
                let mut style = before.clone();
                let floor = |v: LengthPercentage| {
                    let raw = v.into_raw();
                    let px = match raw.tag() {
                        taffy::CompactLength::LENGTH_TAG => raw.value(),
                        taffy::CompactLength::PERCENT_TAG => raw.value() * vw,
                        _ => return v,
                    };
                    if px < inset { LengthPercentage::length(inset) } else { v }
                };
                let p = style.padding;
                style.padding = Rect { left: floor(p.left), right: floor(p.right), top: floor(p.top), bottom: floor(p.bottom) };
                if centre {
                    style.align_items = Some(AlignItems::CENTER);
                }
                if style != before {
                    self.engine.set_style(root, style);
                }
            }
            let available = Size { width: AvailableSpace::Definite(vw.max(0.0)), height: if vh > 0.0 { AvailableSpace::Definite(vh) } else { AvailableSpace::MaxContent } };
            self.compute(root, available, &guesses);
            self.walk_frames(root, 0.0, 0.0, &mut frames);
        }
        let main_h = self.main_root.map(|r| frames[r as usize].h).unwrap_or(0.0);
        let vh_eff = if vh > 0.0 { vh } else { self.max_height.unwrap_or(main_h) };
        let ins = self.settings.insets;
        let view = View { x: ins.left, y: ins.top, w: (vw - ins.left - ins.right).max(0.0), h: (vh_eff - ins.top - ins.bottom).max(0.0) };
        let mut toast_stack = 0.0f32;
        // #VAPP-253: a popup opened above a sheet laid out at the layer
        // viewport lands in that viewport, like the frames it anchors to.
        let mut popup_view = self.popup_bounds.map_or(view, |(x, y, w, h)| View { x, y, w, h });
        for k in 0..self.layers.len() {
            let popup = matches!(self.layers[k].placement, LayerPlacement::Anchored { .. } | LayerPlacement::AtPoint { .. });
            let p = self.place_layer(k, if popup { popup_view } else { view }, vw, vh_eff, &mut frames, &guesses, &mut toast_stack);
            placed.push(p);
            if self.layers[k].modal {
                popup_view = match self.layers[k].placement {
                    LayerPlacement::Edge(OverlaySide::Top | OverlaySide::Bottom) => {
                        let (w, h) = self.sheet_viewport(vw, vh_eff);
                        View { x: ins.left, y: ins.top, w: (w - ins.left - ins.right).max(0.0), h: (h - ins.top - ins.bottom).max(0.0) }
                    }
                    _ => view,
                };
            }
        }
        let mut seen = HashSet::new();
        let pending: Vec<HeightRequest> = guesses.into_inner().into_iter().filter(|r| seen.insert((r.index, MeasureMemo::width_key(r.width)))).collect();
        (frames, placed, pending)
    }

    /// What a top or bottom Drawer lays out against: the layer viewport
    /// (#VAPP-253; height <= 0 = the surface's), else the surface's.
    fn sheet_viewport(&self, vw: f32, vh: f32) -> (f32, f32) {
        match self.layer_viewport {
            Some((w, h)) => (w, if h > 0.0 { h } else { vh }),
            None => (vw, vh),
        }
    }

    fn finish(&mut self, frames: Vec<Frame>, placed: Vec<Placed>, state: PassState) -> LayoutOutput {
        let (_, vh) = self.viewport;
        let bounded_h = if vh > 0.0 { Some(vh) } else { self.max_height };
        let layout_ns = state.started.elapsed().as_nanos() as u64;
        // EXP-1676: only a FINISHED pass (real heights, never a round's
        // guesses) fixes an open Dialog's held bottom; a closed one drops it.
        self.dialog_holds = std::mem::take(&mut self.dialog_holds_next);
        self.output(frames, placed, bounded_h, state.rounds, state.upcalls, layout_ns)
    }

    /// #EXP-1629: a Select that just opened starts its list at the TOP (the
    /// IDE's picker: every opening is a fresh pick, the cursor on the first
    /// option); the user's scroll is theirs while it stays open.
    fn reveal_select_choices(&mut self) {
        let mut open = HashSet::new();
        for spec in self.layers.iter().filter(|l| l.kind == "Select") {
            open.insert(spec.owner.clone());
            if self.select_revealed.contains(&spec.owner) {
                continue;
            }
            let Some(list) = spec.scroll_body else { continue };
            let key = self.scroll_key(list);
            self.local.scroll.remove(&key);
        }
        self.select_revealed = open;
    }

    /// Prepare the tree, then run the batched passes. At most 3 upcall
    /// rounds (intrinsics, heights, one correction). The measurer is called
    /// in-process with borrowed requests; [`Self::layout_begin`] is the same
    /// pass as resumable STEPS for a host that must not be called back
    /// while the surface is locked (the FFI).
    pub fn layout(&mut self, measure: &mut dyn Measure) -> LayoutOutput {
        let mut state = PassState { started: Instant::now(), upcalls: 0, rounds: 0, refits: 0, container_refits: 0, fade_refits: 0, missing: Vec::new(), heights: Vec::new() };
        self.prepare(measure.measure_id());
        loop {
            state.rounds += 1;
            let missing = self.missing_leaves();
            if !missing.is_empty() {
                let requests: Vec<LeafRequest> = missing.iter().map(|&i| self.leaf_request(i)).collect();
                let answers = measure.measure_intrinsics(&requests);
                state.upcalls += 1;
                self.apply_intrinsics(&missing, &answers);
            }
            let (frames, placed, pending) = self.compute_all();
            if pending.is_empty() && (self.refit_tab_strips(&frames, &mut state) || self.refit_containers(&frames, &mut state) || self.refit_select_fades(&frames, &mut state)) {
                continue;
            }
            if pending.is_empty() || state.rounds >= 3 {
                return self.finish(frames, placed, state);
            }
            let leaves: Vec<LeafRequest> = pending.iter().map(|r| self.leaf_request(r.index as usize)).collect();
            let heights = measure.measure_heights(&leaves, &pending);
            state.upcalls += 1;
            self.apply_heights(&pending, &heights);
        }
    }

    /// VAPP-279: a strip Tabs whose visible tabs changed rebuilds and lays
    /// out again (at most twice a pass: the `+N` count can widen it once).
    fn refit_tab_strips(&mut self, frames: &[Frame], state: &mut PassState) -> bool {
        // `|`: both refit in the same round.
        if state.refits >= 2 || !(self.fit_tab_strips(frames) | self.fit_tab_pagers(frames)) {
            return false;
        }
        state.refits += 1;
        state.rounds = state.rounds.saturating_sub(1);
        for id in std::mem::take(&mut self.subtree_pending) {
            if !self.rebuild_subtree(&id) {
                self.rebuild();
                self.subtree_pending.clear();
                break;
            }
        }
        self.restyle();
        true
    }

    /// #EXP-1629: an open Select's bottom `fade` shows while options sit
    /// below its list's visible end (the IDE picker's `has_more_below`);
    /// when that flips the tree rebuilds and lays out again (once a pass).
    fn refit_select_fades(&mut self, frames: &[Frame], state: &mut PassState) -> bool {
        if state.fade_refits >= 1 {
            return false;
        }
        let mut next = HashSet::new();
        for spec in self.layers.iter().filter(|l| l.kind == "Select") {
            let Some(list) = spec.scroll_body else { continue };
            let Some(f) = frames.get(list as usize).copied() else { continue };
            let content = self.engine.layout(list).content_size.height.max(f.h);
            let offset = self.local.scroll.get(&self.scroll_key(list)).map_or(0.0, |s| s.1).clamp(0.0, (content - f.h).max(0.0));
            if content > f.h + 0.5 && offset + f.h < content - 1.0 {
                next.insert(spec.owner.clone());
            }
        }
        if next == self.local.select_fade {
            return false;
        }
        self.local.select_fade = next;
        state.fade_refits += 1;
        state.rounds = state.rounds.saturating_sub(1);
        self.rebuild();
        self.subtree_pending.clear();
        self.restyle();
        true
    }

    /// Round 8 (style.json `@container`): every node with `@container`
    /// blocks takes its parent's laid-out CONTENT width; when one moved the
    /// styles re-resolve and the pass lays out again (at most twice; the
    /// first pass matches no container condition: no width yet).
    fn refit_containers(&mut self, frames: &[Frame], state: &mut PassState) -> bool {
        if state.container_refits >= 2 {
            return false;
        }
        let mut changed = false;
        for i in 0..self.nodes.len() {
            if !self.live.get(i).copied().unwrap_or(false) || !self.node_state.get(i).is_some_and(|s| s.container) {
                continue;
            }
            let Some(p) = self.nodes[i].parent else { continue };
            let Some(frame) = frames.get(p as usize) else { continue };
            let l = self.engine.layout(p);
            let w = (frame.w - l.padding.left - l.padding.right - l.border.left - l.border.right).max(0.0);
            if self.node_state[i].container_width.is_none_or(|o| (o - w).abs() > 0.5) {
                self.node_state[i].container_width = Some(w);
                self.style_dirty.insert(i as u32);
                changed = true;
            }
        }
        if changed {
            state.container_refits += 1;
            state.rounds = state.rounds.saturating_sub(1);
            self.restyle();
        }
        changed
    }

    fn owned_leaves(&self, indices: impl Iterator<Item = usize>) -> Vec<LeafData> {
        indices
            .map(|i| {
                let n = &self.nodes[i];
                let s = &self.node_state[i];
                LeafData { index: i as u32, id: n.id.clone(), component: n.component.clone(), part: n.part.clone(), owner_component: n.owner_component.clone(), props: n.props.clone(), text_style: s.text.clone(), control: s.control, lines: n.lines }
            })
            .collect()
    }

    /// Start a layout pass as STEPS: answer [`LayoutStep::Intrinsics`] with
    /// [`Self::layout_intrinsics`] and [`LayoutStep::Heights`] with
    /// [`Self::layout_heights`] until [`LayoutStep::Done`]. Same rounds and
    /// upcalls as [`Self::layout`]; the host measures between the steps
    /// without holding the surface.
    pub fn layout_begin(&mut self, measure_id: u64) -> LayoutStep {
        self.prepare(measure_id);
        self.step_state = Some(PassState { started: Instant::now(), upcalls: 0, rounds: 0, refits: 0, container_refits: 0, fade_refits: 0, missing: Vec::new(), heights: Vec::new() });
        self.step_round()
    }

    fn step_round(&mut self) -> LayoutStep {
        let missing = self.missing_leaves();
        let Some(state) = self.step_state.as_mut() else { return LayoutStep::Idle };
        state.rounds += 1;
        if !missing.is_empty() {
            let leaves = self.owned_leaves(missing.iter().copied());
            self.step_state.as_mut().expect("state").missing = missing;
            return LayoutStep::Intrinsics(leaves);
        }
        self.step_compute()
    }

    fn step_compute(&mut self) -> LayoutStep {
        let (frames, placed, pending) = self.compute_all();
        let Some(mut state) = self.step_state.take() else { return LayoutStep::Idle };
        if pending.is_empty() && (self.refit_tab_strips(&frames, &mut state) || self.refit_containers(&frames, &mut state) || self.refit_select_fades(&frames, &mut state)) {
            self.step_state = Some(state);
            return self.step_round();
        }
        if pending.is_empty() || state.rounds >= 3 {
            return LayoutStep::Done(Box::new(self.finish(frames, placed, state)));
        }
        let leaves = self.owned_leaves(pending.iter().map(|r| r.index as usize));
        state.heights = pending.clone();
        self.step_state = Some(state);
        LayoutStep::Heights(leaves, pending)
    }

    /// Abandon a stepped pass (the host's measurer failed): the next
    /// `layout_begin` starts clean; the memo keeps what was answered.
    pub fn layout_abort(&mut self) {
        self.step_state = None;
    }

    /// Is a stepped pass in progress?
    pub fn layout_in_progress(&self) -> bool {
        self.step_state.is_some()
    }

    /// The answers to [`LayoutStep::Intrinsics`], in request order.
    pub fn layout_intrinsics(&mut self, answers: &[Intrinsics]) -> LayoutStep {
        let Some(state) = self.step_state.as_mut() else { return LayoutStep::Idle };
        state.upcalls += 1;
        let missing = std::mem::take(&mut state.missing);
        self.apply_intrinsics(&missing, answers);
        self.step_compute()
    }

    /// The answers to [`LayoutStep::Heights`], in request order.
    pub fn layout_heights(&mut self, heights: &[f32]) -> LayoutStep {
        let Some(state) = self.step_state.as_mut() else { return LayoutStep::Idle };
        state.upcalls += 1;
        let requests = std::mem::take(&mut state.heights);
        self.apply_heights(&requests, heights);
        self.step_round()
    }

    /// Lay out the tree under `root`, answering leaves from the memo.
    fn compute(&mut self, root: u32, available: Size<AvailableSpace>, guesses: &RefCell<Vec<HeightRequest>>) {
        let Surface { engine, memo, nodes, .. } = self;
        let mut measure_fn = |index: u32, known: Size<Option<f32>>, avail: Size<AvailableSpace>| -> LeafAnswer {
            if nodes[index as usize].hidden {
                return LeafAnswer::default();
            }
            let req = MeasureRequest { index, known_width: known.width, known_height: known.height, available_width: avail.width, available_height: avail.height };
            let (size, guessed, baseline) = memo.answer(&req);
            if guessed {
                guesses.borrow_mut().push(HeightRequest { index, width: size.width });
            }
            LeafAnswer { size, baseline }
        };
        engine.compute(root, available, &mut measure_fn);
    }

    fn walk_frames(&self, slot: u32, ox: f32, oy: f32, out: &mut [Frame]) {
        let l = self.engine.layout(slot);
        let x = ox + l.location.x;
        let y = oy + l.location.y;
        out[slot as usize] = Frame { x, y, w: l.size.width, h: l.size.height };
        for &c in &self.nodes[slot as usize].children {
            self.walk_frames(c, x, y, out);
        }
    }

    /// A layer root's style from its restyled flat map plus `extra` edits
    /// (size bounds, safe-area padding) — recomputed each pass so the edits
    /// never accumulate.
    fn layer_root_style(&mut self, root: u32, pad_extra: [f32; 4], edit: impl FnOnce(&mut Style)) {
        let mut flat = self.node_state[root as usize].flat.clone();
        if pad_extra.iter().any(|p| *p != 0.0) {
            let base = style::sides_px(&flat, "padding", "paddingHorizontal", "paddingVertical", ["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"]).unwrap_or([0.0; 4]);
            for (k, key) in ["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"].iter().enumerate() {
                flat.insert((*key).to_string(), serde_json::json!(base[k] + pad_extra[k]));
            }
        }
        let mut s = style::to_taffy(&flat, self.direction, BoxKind::Container).unwrap_or_default();
        edit(&mut s);
        self.engine.set_style(root, s);
    }

    /// #EXP-2549: the full-screen panel's close × keeps its `$spacing.sm`
    /// from the top and inline-end edges PLUS the safe-area insets there.
    fn inset_panel_close(&mut self, root: u32, top: f32, end: f32) {
        let Some(close) = self.nodes[root as usize].children.iter().copied().find(|c| self.nodes[*c as usize].id.ends_with(".close")) else {
            return;
        };
        let mut flat = self.node_state[close as usize].flat.clone();
        for (key, by) in [("top", top), ("insetInlineEnd", end)] {
            let at = flat.get(key).and_then(style::px).unwrap_or(0.0);
            flat.insert(key.to_string(), serde_json::json!(at + by));
        }
        let Ok(s) = style::to_taffy(&flat, self.direction, BoxKind::Leaf) else {
            return;
        };
        self.engine.set_style(close, s);
    }

    #[allow(clippy::too_many_arguments)]
    fn place_layer(&mut self, k: usize, view: View, vw: f32, vh: f32, frames: &mut [Frame], guesses: &RefCell<Vec<HeightRequest>>, toast_stack: &mut f32) -> Placed {
        let spec = self.layers[k].clone();
        let root = spec.root;
        let pad = OVERLAY_PADDING as f32;
        let rtl = self.direction == Direction::Rtl;
        let ins = self.settings.insets;
        let finite = vh.is_finite() && vh > 0.0;
        let body_shrinks = spec.scroll_body.is_some();
        // VAPP-281: an anchored Popover / Menu (and its submenus) the host
        // hosts outside the surface.
        let hosted = self.settings.hosted_popups && (matches!(spec.kind.as_str(), "Popover" | "Menu") || (self.settings.hosted_tooltips && spec.kind == "Tooltip")) && matches!(spec.placement, LayerPlacement::Anchored { .. } | LayerPlacement::AtPoint { .. });
        // A hosted Menu taller than its host's room (`set_hosted_max_height`)
        // stops there; its root is its scroll body, so its rows scroll.
        let hosted_cap = self.hosted_max_height.filter(|_| hosted && spec.kind == "Menu" && spec.scroll_body == Some(root));
        if hosted_cap.is_some() {
            self.node_state[root as usize].flat.insert("overflowY".into(), serde_json::json!("auto"));
        }
        let mut aligned = None;
        let (placement, position, anchor_frame, x, y) = match spec.placement {
            LayerPlacement::Centered if spec.panel == Some(true) => {
                // #EXP-2549: below `sm` the panel is the whole screen, its
                // content (and the close ×) clear of the safe area.
                let (sw, sh) = self.sheet_viewport(vw, vh);
                let h = if sh.is_finite() && sh > 0.0 { sh } else { PANEL_HEIGHT };
                self.layer_root_style(root, [ins.top, ins.right, ins.bottom, ins.left], |s| {
                    s.size = Size { width: length(sw), height: length(h) };
                });
                self.inset_panel_close(root, ins.top, if rtl { ins.left } else { ins.right });
                self.compute(root, Size { width: AvailableSpace::Definite(sw), height: AvailableSpace::Definite(h) }, guesses);
                (None, "centered".to_string(), None, 0.0, 0.0)
            }
            LayerPlacement::Centered if spec.panel == Some(false) => {
                // #EXP-2549 / #EXP-2624: the settings frame, centred, growing
                // with the view ([`panel_frame`]).
                let (w, h) = panel_frame(view.w, if finite { view.h } else { f32::INFINITY });
                self.layer_root_style(root, [0.0; 4], |s| {
                    s.size = Size { width: length(w), height: length(h) };
                });
                self.compute(root, Size { width: AvailableSpace::Definite(w), height: AvailableSpace::Definite(h) }, guesses);
                let x = view.x + ((view.w - w) / 2.0).max(0.0);
                let y = if finite { view.y + ((view.h - h) / 2.0).max(0.0) } else { view.y + PANEL_MARGIN };
                (None, "centered".to_string(), None, x, y)
            }
            LayerPlacement::Centered => {
                // EXP-1676: centred when it opens; from its first finished
                // pass on it HOLDS its bottom edge (`centre + h0/2`, web's
                // `top: calc(50% + h0/2)` + `translateY(-100%)`), growing
                // and shrinking upward, capped `pad` below the view's top.
                let id = self.nodes[root as usize].id.clone();
                let centre = view.y + view.h / 2.0;
                let full = (view.h - 2.0 * pad).max(0.0);
                let held = if finite { self.dialog_holds.get(&id).copied() } else { None };
                let max_h = finite.then(|| held.map_or(full, |h0| (view.h / 2.0 + h0 / 2.0 - pad).clamp(0.0, full)));
                self.layer_root_style(root, [0.0; 4], |s| {
                    if let (Some(h), true) = (max_h, body_shrinks) {
                        s.max_size.height = length(h);
                    }
                });
                let width = (view.w - 2.0 * pad).clamp(0.0, DIALOG_MAX_WIDTH);
                self.compute(root, Size { width: AvailableSpace::Definite(width), height: AvailableSpace::MaxContent }, guesses);
                let size = self.engine.layout(root).size;
                let x = view.x + ((view.w - size.width) / 2.0).max(pad);
                let y = match (finite, held) {
                    (false, _) => view.y + pad,
                    (true, Some(h0)) => (centre + h0 / 2.0 - size.height).max(view.y + pad),
                    (true, None) => view.y + ((view.h - size.height) / 2.0).max(pad),
                };
                if finite {
                    self.dialog_holds_next.insert(id, held.unwrap_or(size.height.min(full)));
                }
                (None, "centered".to_string(), None, x, y)
            }
            LayerPlacement::Edge(side) => {
                let vertical = matches!(side, OverlaySide::Top | OverlaySide::Bottom);
                // The sheet reaches the edge; its content stays clear of the
                // safe area.
                let extra = match side {
                    OverlaySide::Bottom => [0.0, ins.right, ins.bottom, ins.left],
                    OverlaySide::Top => [ins.top, ins.right, 0.0, ins.left],
                    OverlaySide::Left => [ins.top, 0.0, ins.bottom, ins.left],
                    OverlaySide::Right => [ins.top, ins.right, ins.bottom, 0.0],
                };
                let (sheet_w, sheet_h) = self.sheet_viewport(vw, vh);
                let sheet_finite = sheet_h.is_finite() && sheet_h > 0.0;
                self.layer_root_style(root, extra, |s| {
                    if vertical && sheet_finite && body_shrinks {
                        s.max_size.height = length((sheet_h * SHEET_MAX_HEIGHT).max(0.0));
                    }
                });
                let available = if vertical {
                    Size { width: AvailableSpace::Definite(sheet_w), height: AvailableSpace::MaxContent }
                } else {
                    Size { width: AvailableSpace::Definite((vw - 2.0 * pad).clamp(0.0, DRAWER_MAX_WIDTH)), height: if finite { AvailableSpace::Definite(vh) } else { AvailableSpace::MaxContent } }
                };
                self.compute(root, available, guesses);
                let size = self.engine.layout(root).size;
                let (x, y) = match side {
                    OverlaySide::Top | OverlaySide::Left => (0.0, 0.0),
                    OverlaySide::Bottom => (0.0, if sheet_finite { sheet_h - size.height } else { 0.0 }),
                    OverlaySide::Right => (vw - size.width, 0.0),
                };
                (None, side.as_str().to_string(), None, x, y)
            }
            LayerPlacement::Anchored { anchor, side, align } => {
                let a = self.shown_frame(anchor, frames);
                let side = if spec.mirror && rtl {
                    match side {
                        OverlaySide::Left => OverlaySide::Right,
                        OverlaySide::Right => OverlaySide::Left,
                        s => s,
                    }
                } else {
                    side
                };
                let size = if spec.exact_anchor_width {
                    self.exact_width(root, a.w, guesses)
                } else {
                    self.shrink_to_content(root, if hosted { unbounded(view) } else { view }, pad, spec.match_anchor_width.then_some(a.w), hosted_cap, guesses)
                };
                let physical = physical_align(align, rtl);
                aligned = Some(physical);
                // #EXP-1765: an `inset` popup (the pill's) is placed the IDE
                // Popover's way (`place_inset_overlay`): the inset first, then
                // the view's margin, then whole points from the anchor.
                let inset = spec.inset.filter(|_| !hosted).map_or(0.0, f64::from);
                let p = if hosted { hosted_place(a, size, side, physical) } else { self.anchor_place_with(a, size, view, side, align, rtl, spec.offset.map(f64::from), spec.margin.map(f64::from), inset) };
                let pos = p.side.as_str().to_string();
                (Some(p), pos, Some(a), p.x as f32, p.y as f32)
            }
            LayerPlacement::AtPoint { x, y } => {
                let a = Frame { x, y, w: 0.0, h: 0.0 };
                let size = self.shrink_to_content(root, if hosted { unbounded(view) } else { view }, pad, None, hosted_cap, guesses);
                let physical = physical_align(OverlayAlign::Start, rtl);
                aligned = Some(physical);
                let p = if hosted { hosted_place(a, size, OverlaySide::Bottom, physical) } else { self.anchor_place(a, size, view, OverlaySide::Bottom, OverlayAlign::Start, rtl) };
                (Some(p), "point".to_string(), Some(a), p.x as f32, p.y as f32)
            }
            LayerPlacement::Toast { .. } => {
                let max = (view.w - 2.0 * pad).clamp(0.0, TOAST_MAX_WIDTH);
                self.compute(root, Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent }, guesses);
                let natural = self.engine.layout(root).size.width;
                if natural > max {
                    self.compute(root, Size { width: AvailableSpace::Definite(max), height: AvailableSpace::MaxContent }, guesses);
                }
                let size = self.engine.layout(root).size;
                let wide = self.breakpoints().get("md").is_some_and(|md| vw >= *md);
                let x = if wide {
                    if rtl {
                        view.x + pad
                    } else {
                        view.x + view.w - pad - size.width
                    }
                } else {
                    view.x + (view.w - size.width) / 2.0
                };
                let y = view.y + view.h - pad - *toast_stack - size.height;
                *toast_stack += size.height + TOAST_GAP;
                (None, "toast".to_string(), None, x, y)
            }
        };
        self.walk_frames(root, x, y, frames);
        (placement, position, anchor_frame, aligned, hosted)
    }

    /// #EXP-2276 (overlay-geometry.json `scrolled`): where the anchor
    /// `anchor` SHOWS: its frame is a content position, painted moved up
    /// (and left) by the offset of every scroll container it sits in, up to
    /// its tree's root (a layer root: a submenu's row scrolls with its
    /// menu's list only). Each offset is the one the painters take, clamped
    /// to the content (a container whose content fits shows none).
    fn shown_frame(&self, anchor: u32, frames: &[Frame]) -> Frame {
        let mut a = frames.get(anchor as usize).copied().unwrap_or_default();
        let mut cur = anchor;
        while !self.layers.iter().any(|l| l.root == cur) {
            let Some(p) = self.nodes.get(cur as usize).and_then(|n| n.parent) else { break };
            cur = p;
            let (sx, sy) = style::is_scroll_container(&self.node_state[p as usize].flat);
            if !sx && !sy {
                continue;
            }
            let Some(&(ox, oy)) = self.local.scroll.get(&self.scroll_key(p)) else { continue };
            let f = frames.get(p as usize).copied().unwrap_or_default();
            let content = self.engine.layout(p).content_size;
            if sx {
                a.x -= ox.clamp(0.0, (content.width.max(f.w) - f.w).max(0.0));
            }
            if sy {
                a.y -= oy.clamp(0.0, (content.height.max(f.h) - f.h).max(0.0));
            }
        }
        a
    }

    /// #EXP-1739 (overlayAnchor): an anchored overlay closes once its anchor
    /// MOVES: the first finished pass it shows in fixes its anchor's frame, a
    /// later one with another frame (the anchor moved, or went and the
    /// overlay fell back to its wrapper) closes it. Scrolls are
    /// [`Surface::close_overlays_in`]. #EXP-2047: a HOSTED layer
    /// ([`Layer::hosted`]) follows a move instead: the host places it against
    /// `anchor_frame`, so the new frame becomes the one it keeps; it still
    /// closes when its anchor goes (another node) or scrolls.
    fn check_anchor_frames(&mut self, layers: &[Layer]) {
        let anchored = |l: &Layer| l.placement.is_some() && l.position != "point" && l.class == crate::layout_tree::LayerClass::Overlay;
        let mut seen = HashMap::new();
        let mut lost = Vec::new();
        for (spec, layer) in self.layers.iter().zip(layers).filter(|(_, l)| anchored(l)) {
            let Some(frame) = layer.anchor_frame else { continue };
            // Which node it hangs off: the anchor, or its wrapper once the
            // anchor is gone (the same place is not the same anchor).
            let LayerPlacement::Anchored { anchor, .. } = spec.placement else { continue };
            let id = self.nodes[anchor as usize].id.clone();
            let width = self.viewport.0;
            // By the layer's root: a submenu shares its menu's owner.
            let key = self.nodes[layer.root as usize].id.clone();
            match self.anchor_frames.get(&key) {
                Some((opened_id, _)) if *opened_id != id => lost.push(layer.owner.clone()),
                // #EXP-2047: a hosted layer follows its anchor.
                Some(_) if layer.hosted => {
                    seen.insert(key, (id, vec![(width, frame)]));
                }
                Some((opened_id, frames)) => match frames.iter().find(|(w, _)| (w - width).abs() < 0.5) {
                    Some((_, opened)) if !same_frame(opened, &frame) => lost.push(layer.owner.clone()),
                    Some(_) => {
                        seen.insert(key, (opened_id.clone(), frames.clone()));
                    }
                    // #EXP-2439: first seen at this width: where it sits
                    // at this width (the host's two widths per frame).
                    None => {
                        let mut frames = frames.clone();
                        frames.push((width, frame));
                        seen.insert(key, (opened_id.clone(), frames));
                    }
                },
                // Opening.
                None => {
                    seen.insert(key, (id, vec![(width, frame)]));
                }
            }
        }
        self.anchor_frames = seen;
        if !lost.is_empty() {
            self.lost_overlays.extend(lost);
            if !self.pending.iter().any(|e| matches!(e, super::OutEvent::Relayout)) {
                self.pending.push(super::OutEvent::Relayout);
            }
        }
    }

    /// Lay a popup out at its natural width, clamped to the view (and at
    /// least `min_width`).
    fn shrink_to_content(&mut self, root: u32, view: View, pad: f32, min_width: Option<f32>, max_height: Option<f32>, guesses: &RefCell<Vec<HeightRequest>>) -> OSize {
        self.layer_root_style(root, [0.0; 4], |s| {
            if let Some(w) = min_width {
                s.min_size.width = length(w);
            }
            if let Some(h) = max_height {
                s.max_size.height = length(h);
            }
        });
        let max = (view.w - 2.0 * pad).max(0.0);
        self.compute(root, Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent }, guesses);
        let natural = self.engine.layout(root).size.width;
        if natural > max {
            self.compute(root, Size { width: AvailableSpace::Definite(max), height: AvailableSpace::MaxContent }, guesses);
        }
        let size = self.engine.layout(root).size;
        OSize { width: size.width as f64, height: size.height as f64 }
    }

    /// Popover `matchAnchorWidth`: the layer root laid out at EXACTLY `width`
    /// (its anchor's), whatever its content's own width.
    fn exact_width(&mut self, root: u32, width: f32, guesses: &RefCell<Vec<HeightRequest>>) -> OSize {
        let width = width.max(0.0);
        self.layer_root_style(root, [0.0; 4], |s| {
            s.min_size.width = length(width);
            s.max_size.width = length(width);
            s.size.width = length(width);
        });
        self.compute(root, Size { width: AvailableSpace::Definite(width), height: AvailableSpace::MaxContent }, guesses);
        let size = self.engine.layout(root).size;
        OSize { width: size.width as f64, height: size.height as f64 }
    }

    /// `place_overlay` inside the safe area (align start/end follow the
    /// direction).
    fn anchor_place(&self, a: Frame, size: OSize, view: View, side: OverlaySide, align: OverlayAlign, rtl: bool) -> OverlayPlacement {
        self.anchor_place_with(a, size, view, side, align, rtl, None, None, 0.0)
    }

    /// [`Self::anchor_place`] with the layer's own gap to the anchor and
    /// margin to the view's edges, and (`inset` > 0) its visible edge that far
    /// outside its content ([`place_inset_overlay`]).
    #[allow(clippy::too_many_arguments)]
    fn anchor_place_with(&self, a: Frame, size: OSize, view: View, side: OverlaySide, align: OverlayAlign, rtl: bool, offset: Option<f64>, margin: Option<f64>, inset: f64) -> OverlayPlacement {
        let align = physical_align(align, rtl);
        let anchor = ORect { x: (a.x - view.x) as f64, y: (a.y - view.y) as f64, width: a.w as f64, height: a.h as f64 };
        let vp = OSize { width: view.w as f64, height: if view.h > 0.0 { view.h as f64 } else { f64::INFINITY } };
        let defaults = PlaceOptions::default();
        let options = PlaceOptions { side, align, offset: offset.unwrap_or(defaults.offset), padding: margin.unwrap_or(defaults.padding), ..defaults };
        let mut p = if inset > 0.0 { place_inset_overlay(&anchor, &size, &vp, &options, inset) } else { place_overlay(&anchor, &size, &vp, &options) };
        p.x += view.x as f64;
        p.y += view.y as f64;
        p
    }

    /// Pre-order slots under `slot` (`out`), plus those outside any
    /// `display: none` box (`shown`).
    fn preorder_shown(&self, slot: u32, parent_shown: bool, out: &mut Vec<u32>, shown: &mut Vec<u32>) {
        out.push(slot);
        let is_shown = parent_shown && !self.node_state.get(slot as usize).is_some_and(|s| s.visual.display_none);
        if is_shown {
            shown.push(slot);
        }
        for &c in &self.nodes[slot as usize].children {
            self.preorder_shown(c, is_shown, out, shown);
        }
    }

    /// Round 2 (§5): where a list's viewport comes from — itself (bounded
    /// with taller content on its axis), its nearest scrolling ancestor, or
    /// the host viewport — and how long it is.
    fn list_view(&self, spec: &crate::layout_tree::ListSpec, frames: &[Frame], scrolls: &[ScrollOutput]) -> crate::layout_tree::ListView {
        use crate::layout_tree::{ListView, ListViewSource};
        let h = spec.horizontal;
        let ext = |f: Frame| if h { f.w } else { f.h };
        let start = |f: Frame| if h { f.x } else { f.y };
        let scrolls_on_axis = |idx: u32| {
            scrolls.iter().any(|s| s.index == idx && if h { s.scroll_x && s.content_width > frames[idx as usize].w + 0.5 } else { s.scroll_y && s.content_height > frames[idx as usize].h + 0.5 })
        };
        let f = frames[spec.node as usize];
        if scrolls_on_axis(spec.node) {
            return ListView { source: ListViewSource::Own, viewport: ext(f) };
        }
        let mut cur = self.nodes[spec.node as usize].parent;
        while let Some(p) = cur {
            if scrolls_on_axis(p) {
                let pf = frames[p as usize];
                return ListView { source: ListViewSource::Ancestor { id: self.scroll_key(p), rel: start(f) - start(pf) }, viewport: ext(pf) };
            }
            cur = self.nodes[p as usize].parent;
        }
        let viewport = if h {
            self.viewport.0
        } else if self.viewport.1 > 0.0 {
            self.viewport.1
        } else {
            self.max_height.unwrap_or(2000.0)
        };
        ListView { source: ListViewSource::Host { rel: start(f) }, viewport }
    }

    /// Round 2: the paint offsets of `position: sticky` nodes (pinned by
    /// their insets inside the nearest scroller while their parent is in
    /// view) and of pinned List section headers.
    fn sticky_offsets(&mut self, frames: &[Frame], scrolls: &[ScrollOutput], drawn: &[u32]) -> Vec<super::StickyOutput> {
        let mut out = Vec::new();
        // Pinned section headers (on the window's memoized offsets).
        for spec in self.lists.iter().filter(|l| l.sticky && !l.headers.is_empty()) {
            let Some(window) = self.local.lists.get_mut(&spec.id) else { continue };
            let Some(view) = self.local.list_views.get(&spec.id) else { continue };
            let axis = |p: (f32, f32)| if spec.horizontal { p.0 } else { p.1 };
            let scroll = match &view.source {
                crate::layout_tree::ListViewSource::Own => self.local.scroll.get(&spec.id).copied().map(axis).unwrap_or(0.0),
                crate::layout_tree::ListViewSource::Ancestor { id, rel } => self.local.scroll.get(id).copied().map(axis).unwrap_or(0.0) - rel,
                crate::layout_tree::ListViewSource::Host { rel } => self.local.surface_scroll.map(|p| axis(p) - rel).unwrap_or_else(|| self.local.scroll.get(&spec.id).copied().map(axis).unwrap_or(0.0)),
            }
            .max(0.0);
            window.gap = spec.gap;
            let Some((pin, row_offset)) = window.sticky_header_cached(&spec.keys, &spec.headers, scroll as f64) else { continue };
            let key = &spec.keys[pin.row];
            let Some(&header) = self.nodes[spec.node as usize].children.iter().find(|c| self.nodes[**c as usize].props.get("key").and_then(serde_json::Value::as_str) == Some(key.as_str())) else { continue };
            let delta = (pin.offset - row_offset) as f32;
            // The header's frame already sits at its row offset (in flow or
            // absolute); `delta` moves it to the pinned position.
            let (dx, dy) = if spec.horizontal { (delta, 0.0) } else { (0.0, delta) };
            if dx.abs() > 0.01 || dy.abs() > 0.01 {
                out.push(super::StickyOutput { index: header, dx, dy });
            }
        }
        // `position: sticky`.
        for &i in drawn {
            let flat = &self.node_state[i as usize].flat;
            if flat.get("position").and_then(serde_json::Value::as_str) != Some("sticky") {
                continue;
            }
            // A physical side, else the `inset` shorthand (logical insets
            // are physical by now).
            let all = flat.get("inset").and_then(style::px);
            let inset = |k: &str| flat.get(k).and_then(style::px).or(all);
            let (top, bottom, left, right) = (inset("top"), inset("bottom"), inset("left"), inset("right"));
            let n = frames[i as usize];
            let parent_index = self.nodes[i as usize].parent;
            let mut parent = parent_index.map(|p| frames[p as usize]).unwrap_or(n);
            // The nearest scroller: an ancestor that scrolls, else the host
            // viewport (its offset = `set_surface_scroll`).
            let mut cur = parent_index;
            let mut port: Option<(Frame, f32, f32)> = None;
            while let Some(p) = cur {
                if let Some(s) = scrolls.iter().find(|s| s.index == p && ((s.scroll_y && s.content_height > frames[p as usize].h + 0.5) || (s.scroll_x && s.content_width > frames[p as usize].w + 0.5))) {
                    // The scrollport is the padding box (CSS): a pinned node
                    // never covers the scroller's own border (VAPP-250).
                    let pad = &self.node_state[p as usize].flat;
                    let side = |k: &str| pad.get(k).or_else(|| pad.get("borderWidth")).and_then(style::px).unwrap_or(0.0);
                    let (l, t, r, b) = (side("borderLeftWidth"), side("borderTopWidth"), side("borderRightWidth"), side("borderBottomWidth"));
                    let f = frames[p as usize];
                    port = Some((Frame { x: f.x + l, y: f.y + t, w: f.w - l - r, h: f.h - t - b }, s.offset_x, s.offset_y));
                    // A direct child of the scroller is bounded by its whole
                    // scrollable content (CSS: a sticky header in a scrolling
                    // pane stays pinned all the way down).
                    if Some(p) == parent_index {
                        parent = Frame { w: s.content_width.max(parent.w), h: s.content_height.max(parent.h), ..parent };
                    }
                    break;
                }
                cur = self.nodes[p as usize].parent;
            }
            let (pf, ox, oy) = port.unwrap_or((Frame { x: 0.0, y: 0.0, w: self.viewport.0, h: self.viewport.1 }, self.local.surface_scroll.unwrap_or_default().0, self.local.surface_scroll.unwrap_or_default().1));
            // The start edges pin against the scroll offset alone; the end
            // edges need the scroller's extent (an auto-height host surface
            // has none: bottom/right never pin there).
            let mut dy = 0.0f32;
            if let Some(t) = top {
                let edge = pf.y + oy + t;
                if n.y < edge {
                    dy = (edge.min(parent.y + parent.h - n.h) - n.y).max(0.0);
                }
            } else if let (Some(b), true) = (bottom, pf.h > 0.0) {
                let edge = pf.y + oy + pf.h - b - n.h;
                if n.y > edge {
                    dy = (edge.max(parent.y) - n.y).min(0.0);
                }
            }
            let mut dx = 0.0f32;
            if let Some(l) = left {
                let edge = pf.x + ox + l;
                if n.x < edge {
                    dx = (edge.min(parent.x + parent.w - n.w) - n.x).max(0.0);
                }
            } else if let (Some(r), true) = (right, pf.w > 0.0) {
                let edge = pf.x + ox + pf.w - r - n.w;
                if n.x > edge {
                    dx = (edge.max(parent.x) - n.x).min(0.0);
                }
            }
            if dx.abs() > 0.01 || dy.abs() > 0.01 {
                out.push(super::StickyOutput { index: i, dx, dy });
            }
        }
        out
    }

    fn output(&mut self, frames: Vec<Frame>, placed: Vec<Placed>, bounded_h: Option<f32>, rounds: u32, upcalls: u32, layout_ns: u64) -> LayoutOutput {
        let mut main = Vec::new();
        let mut drawn: Vec<u32> = Vec::new();
        // #EXP-2685: the boxes a painter draws: a `display: none` subtree
        // (a reveal Row's hidden controls) keeps its frames but skips the
        // per-node work below (radii, scrollers, sticky).
        let mut shown: Vec<u32> = Vec::new();
        if let Some(root) = self.main_root {
            self.preorder_shown(root, true, &mut drawn, &mut shown);
        }
        for &i in &drawn {
            let f = frames[i as usize];
            main.push(PlacedFrame { index: i, x: f.x, y: f.y, w: f.w, h: f.h });
        }
        let mut layers = Vec::new();
        for (spec, (placement, position, anchor_frame, align, hosted)) in self.layers.clone().into_iter().zip(placed) {
            let mut order = Vec::new();
            self.preorder_shown(spec.root, true, &mut order, &mut shown);
            let lf = order.iter().map(|&i| {
                let f = frames[i as usize];
                PlacedFrame { index: i, x: f.x, y: f.y, w: f.w, h: f.h }
            });
            let frames_out: Vec<PlacedFrame> = lf.collect();
            layers.push(Layer { layer: spec.layer, kind: spec.kind.clone(), owner: spec.owner.clone(), root: spec.root, anchor_frame, placement, align, hosted, position, class: spec.class, modal: spec.modal, dismissible: spec.dismissible, frames: frames_out });
        }
        self.check_anchor_frames(&layers);
        // `%` radii against the laid-out boxes.
        for &i in &shown {
            let s = &self.node_state[i as usize];
            let Some(pct) = s.radius_pct else { continue };
            let f = frames[i as usize];
            let side = f.w.min(f.h);
            let mut v = s.visual.clone();
            if let Some(all) = pct.all {
                v.border_radius = Some(all * side);
            }
            if pct.corners.iter().any(Option::is_some) {
                let base = v.border_radius.unwrap_or(0.0);
                let mut radii = v.corner_radii.unwrap_or([base; 4]);
                for (k, c) in pct.corners.iter().enumerate() {
                    if let Some(c) = c {
                        radii[k] = c * side;
                    }
                }
                v.corner_radii = Some(radii);
            }
            if v != s.visual {
                self.node_state[i as usize].visual = v;
                self.visuals_dirty.insert(i);
            }
        }
        // Scroll containers: offsets clamped to the content.
        let mut scrolls = Vec::new();
        let mut reclamped = false;
        for &i in &shown {
            let s = &self.node_state[i as usize];
            let (sx, sy) = style::is_scroll_container(&s.flat);
            if !sx && !sy {
                continue;
            }
            let l = self.engine.layout(i);
            let f = frames[i as usize];
            let content_w = l.content_size.width.max(f.w);
            let content_h = l.content_size.height.max(f.h);
            let id = self.scroll_key(i);
            let asked = self.local.scroll.get(&id).copied();
            let (ox, oy) = asked.unwrap_or((0.0, 0.0));
            let ox = if sx { ox.clamp(0.0, (content_w - f.w).max(0.0)) } else { 0.0 };
            let oy = if sy { oy.clamp(0.0, (content_h - f.h).max(0.0)) } else { 0.0 };
            // The clamped offset IS the state (content shrank, a fling
            // overshot): a windowed list re-windows at it next pass. A
            // container whose content fits is not its own scroller (a page
            // scrolls it: the host's offset positions the window) and keeps
            // the offset it was given.
            let own_x = content_w > f.w + 0.5;
            let own_y = content_h > f.h + 0.5;
            if let Some((ax, ay)) = asked {
                let (kx, ky) = (if own_x && sx { ox } else { ax }, if own_y && sy { oy } else { ay });
                if (ax - kx).abs() > 0.01 || (ay - ky).abs() > 0.01 {
                    let (ox, oy) = (kx, ky);
                    self.local.scroll.insert(id.clone(), (ox, oy));
                    if let Some(w) = self.local.lists.get_mut(&id) {
                        w.scroll_offset = oy;
                        if (ay - oy).abs() > 0.01 && self.lists.iter().any(|l| l.id == id && l.windowed) {
                            self.subtree_pending.insert(id.clone());
                            self.rewindow.insert(id.clone());
                            reclamped = true;
                        }
                    }
                }
            }
            // #EXP-1804: a following container (a `follow` CodeBlock's body)
            // sits at its bottom unless the person scrolled up from it.
            let follows = sy && own_y && self.nodes[i as usize].props.get("follow") == Some(&serde_json::Value::Bool(true)) && !self.local.unfollowed.contains(&id);
            let oy = if follows {
                let bottom = (content_h - f.h).max(0.0);
                if (oy - bottom).abs() > 0.01 {
                    self.local.scroll.insert(id.clone(), (ox, bottom));
                }
                bottom
            } else {
                oy
            };
            scrolls.push(ScrollOutput { index: i, offset_x: ox, offset_y: oy, content_width: content_w, content_height: content_h, scroll_x: sx, scroll_y: sy });
        }
        // Windowed lists (round 2): remember the items' real extents on the
        // list's axis, then window against the list's own, its nearest
        // scrolling ancestor's or the host's viewport.
        let mut lists = Vec::new();
        let mut rewindow = false;
        for spec in self.lists.clone() {
            let view = self.list_view(&spec, &frames, &scrolls);
            self.local.list_views.insert(spec.id.clone(), view.clone());
            let axis = |p: (f32, f32)| if spec.horizontal { p.0 } else { p.1 };
            let scroll = match &view.source {
                crate::layout_tree::ListViewSource::Own => self.local.scroll.get(&spec.id).copied().map(axis).unwrap_or(0.0),
                crate::layout_tree::ListViewSource::Ancestor { id, rel } => self.local.scroll.get(id).copied().map(axis).unwrap_or(0.0) - rel,
                crate::layout_tree::ListViewSource::Host { rel } => self.local.surface_scroll.map(|p| axis(p) - rel).unwrap_or_else(|| self.local.scroll.get(&spec.id).copied().map(axis).unwrap_or(0.0)),
            }
            .max(0.0);
            let estimate = self.effective.as_ref().and_then(|t| t.tokens.control.get("row").copied()).map(|v| v as f32).unwrap_or(crate::list::DEFAULT_ESTIMATED_ITEM_HEIGHT);
            let window = self.local.lists.entry(spec.id.clone()).or_insert_with(|| crate::list::ListWindow::new(estimate, crate::list::DEFAULT_OVERSCAN, spec.gap));
            let mut changed = false;
            for child in &self.nodes[spec.node as usize].children {
                let c = &self.nodes[*child as usize];
                if matches!(c.part.as_deref(), Some("divider" | "empty" | "spacer")) {
                    continue;
                }
                let key = c.props.get("key").and_then(serde_json::Value::as_str).filter(|_| matches!(c.part.as_deref(), Some("row" | "section"))).map(str::to_string).unwrap_or_else(|| c.id.clone());
                let f = frames[*child as usize];
                changed |= window.record(&key, if spec.horizontal { f.w } else { f.h });
            }
            if spec.windowed {
                window.scroll_offset = scroll;
                let offsets = window.offsets_cached(&spec.keys);
                let range = window.visible_range(&offsets, view.viewport.max(1.0));
                let count = spec.keys.len();
                let pad = |o: &[f32], r: crate::list::VisibleRange| (o[r.start], o[count] - o[r.end.min(count)]);
                let covered = range.start >= spec.range.start && range.end <= spec.range.end;
                // Re-window when the measured extents move the window or
                // the spacers, or when the viewport now shows items the
                // window does not hold.
                if (changed && (range != spec.range || pad(&offsets, range) != pad(&spec.offsets, spec.range))) || !covered {
                    self.subtree_pending.insert(spec.id.clone());
                    self.rewindow.insert(spec.id.clone());
                    rewindow |= !covered;
                }
            }
            let content_height = window.offsets_cached(&spec.keys).last().copied().unwrap_or(0.0);
            lists.push(ListOutput { id: spec.id.clone(), node: spec.node, content_height, start: spec.range.start as u32, end: spec.range.end as u32, count: spec.keys.len() as u32, windowed: spec.windowed, horizontal: spec.horizontal });
        }
        if rewindow && !self.pending.iter().any(|e| matches!(e, super::OutEvent::Relayout)) {
            self.pending.push(super::OutEvent::Relayout);
        }
        let sticky = self.sticky_offsets(&frames, &scrolls, &shown);
        self.local.sticky_any = shown.iter().any(|&i| self.node_state[i as usize].flat.get("position").and_then(serde_json::Value::as_str) == Some("sticky"));
        self.scrolls = scrolls.clone();
        if reclamped && !self.pending.iter().any(|e| matches!(e, super::OutEvent::Relayout)) {
            // The window moved under the host: one more pass shows the rows.
            self.pending.push(super::OutEvent::Relayout);
        }
        let root_frame = self.main_root.map(|r| frames[r as usize]).unwrap_or_default();
        self.last_frames = frames;
        let mut visual_changes: Vec<u32> = self.visuals_dirty.drain().collect();
        visual_changes.sort_unstable();
        let delta = NodeDelta {
            added: std::mem::take(&mut self.delta_added).into_iter().collect(),
            removed: std::mem::take(&mut self.delta_removed).into_iter().collect(),
            changed: std::mem::take(&mut self.delta_changed).into_iter().collect(),
            renumbered: std::mem::take(&mut self.renumbered),
        };
        LayoutOutput {
            frames: main,
            layers,
            lists,
            scrolls,
            sticky,
            toasts: self.toasts.clone(),
            visual_changes,
            delta,
            structure_version: self.structure_version,
            surface_width: root_frame.w,
            surface_height: root_frame.h,
            overflow: bounded_h.is_some_and(|h| root_frame.h > h + 0.5),
            direction: if self.direction == Direction::Rtl { "rtl".into() } else { "ltr".into() },
            breakpoint: self.breakpoint.clone(),
            measure_rounds: rounds,
            upcalls,
            restyled: std::mem::take(&mut self.restyled),
            rebuilt: std::mem::take(&mut self.rebuilt),
            built_nodes: std::mem::take(&mut self.built_nodes),
            layout_ns,
        }
    }
}

/// Two anchor frames are the same place (sub-pixel noise aside). Only the
/// origin counts: a trigger restyled as open (pressed, selected) may change
/// size without going anywhere.
fn same_frame(a: &Frame, b: &Frame) -> bool {
    (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5
}
