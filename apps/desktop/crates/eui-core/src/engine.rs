//! The layout ENGINE: taffy's algorithms (flexbox, grid, block) over the
//! surface's own node slots (taffy's "custom tree" API), so the core
//! controls what `TaffyTree` hides:
//!
//! - a measured leaf answers with its size AND its first BASELINE
//!   (`alignItems: baseline` aligns text by its first line, not its bottom);
//! - nodes live in STABLE SLOTS (the surface's node indices): a re-windowed
//!   list or an opened overlay touches only the slots that changed, and
//!   `mark_dirty` clears the layout cache of a node and its ancestors only;
//! - `content_size` per node (scroll containers report their scrollable
//!   extent).

use taffy::prelude::*;
use taffy::{
    compute_block_layout, compute_cached_layout, compute_flexbox_layout, compute_grid_layout, compute_hidden_layout, compute_leaf_layout,
    compute_root_layout, round_layout, CacheTree, LayoutInput, LayoutOutput, RunMode,
};

/// VAPP-103: the per-slot layout CACHE. taffy 0.12's own `Cache` keys
/// every size request on the PARENT size too, and nested flex items get
/// asked once with the parent's width known and once without: both land in
/// the same slot, evict each other, and every level re-measures its subtree
/// twice (layout time doubled per level: 20 nested Stacks = 0.6 s, 14
/// nested Cards = 160 s). The parent size only matters to a node whose OWN
/// style holds a percentage (its size, insets, margins, padding, border,
/// gap or flex basis resolve against it), so only those nodes key on it, in
/// a second bank of slots per parent-width state. A request HITS when its
/// known dimensions equal the entry's and each unknown dimension's
/// available space is roughly equal (taffy's own rule otherwise), the
/// entry answered the same AXIS or both (grid sizes items one axis at a
/// time: a width-only answer carries a meaningless height) and the same
/// SIZING MODE (a content-size answer ignores the node's own size style;
/// taffy's cache conflates the two).
#[derive(Debug, Clone, Copy)]
struct CacheEntry<T> {
    known: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    parent: Size<Option<f32>>,
    axis: taffy::RequestedAxis,
    sizing: taffy::SizingMode,
    content: T,
}

impl<T> CacheEntry<T> {
    fn matches(&self, input: &LayoutInput, percent: bool) -> bool {
        let known = input.known_dimensions;
        known.width == self.known.width
            && known.height == self.known.height
            && (known.width.is_some() || self.available.width.is_roughly_equal(input.available_space.width))
            && (known.height.is_some() || self.available.height.is_roughly_equal(input.available_space.height))
            && (!percent || self.parent == input.parent_size)
            && (self.axis == input.axis || self.axis == taffy::RequestedAxis::Both)
            && self.sizing == input.sizing_mode
    }
}

/// #EXP-2457: the answers a size slot holds ([`Cache::sizes`]).
const SLOT_ENTRIES: usize = 2;

/// The size slots: taffy's nine (by how many dimensions are known and
/// whether an unknown one is sized under min-content), × parent width
/// known / unknown for a percentage-sensitive node, × the sizing mode.
#[derive(Debug, Clone, Default)]
struct Cache {
    layout: Option<CacheEntry<LayoutOutput>>,
    /// Only the slots this node was asked for (most use one to three), by
    /// slot number, the newest last. #EXP-2457: a slot holds the TWO latest
    /// answers: a flex item asked at two widths of one kind per pass (a
    /// List's rows: their own width and the list's) evicted the other each
    /// time, and every level below re-measured its subtree (~50 times per
    /// node: a re-windowed sidebar List re-laid out every row, 1.5 ms).
    sizes: Vec<(u8, CacheEntry<Size<f32>>)>,
}

impl Cache {
    /// The slot of a size request. The sizing mode has slots of its own:
    /// an entry only answers its own mode, so sharing a slot made an
    /// inherent-size and a content-size request of one node evict each
    /// other, and nested BLOCK boxes over a wrapping text re-measured their
    /// subtree per level (2^depth: 47 nested Boxes never finished).
    fn slot(input: &LayoutInput, percent: bool) -> u8 {
        use AvailableSpace::MinContent;
        let (known, available) = (input.known_dimensions, input.available_space);
        let base = match (known.width.is_some(), known.height.is_some()) {
            (true, true) => 0,
            (true, false) => 1 + (available.height == MinContent) as u8,
            (false, true) => 3 + (available.width == MinContent) as u8,
            (false, false) => 5 + (available.height == MinContent) as u8 + 2 * (available.width == MinContent) as u8,
        };
        let parent = if percent && input.parent_size.width.is_some() { 9 } else { 0 };
        let sizing = if input.sizing_mode == taffy::SizingMode::ContentSize { 18 } else { 0 };
        base + parent + sizing
    }

    fn get(&self, input: &LayoutInput, percent: bool) -> Option<LayoutOutput> {
        match input.run_mode {
            RunMode::PerformLayout => self.layout.filter(|e| e.matches(input, percent)).map(|e| e.content),
            RunMode::ComputeSize => self.sizes.iter().find(|(_, e)| e.matches(input, percent)).map(|(_, e)| LayoutOutput::from_outer_size(e.content)),
            RunMode::PerformHiddenLayout => None,
        }
    }

    fn store(&mut self, input: &LayoutInput, output: LayoutOutput, percent: bool) {
        let (known, available, parent, axis, sizing) = (input.known_dimensions, input.available_space, input.parent_size, input.axis, input.sizing_mode);
        match input.run_mode {
            RunMode::PerformLayout => self.layout = Some(CacheEntry { known, available, parent, axis, sizing, content: output }),
            RunMode::ComputeSize => {
                let entry = CacheEntry { known, available, parent, axis, sizing, content: output.size };
                let slot = Self::slot(input, percent);
                // #EXP-2457: SLOT_ENTRIES a slot, the oldest leaving.
                let held: Vec<usize> = self.sizes.iter().enumerate().filter(|(_, (s, _))| *s == slot).map(|(i, _)| i).collect();
                if held.len() >= SLOT_ENTRIES {
                    self.sizes.remove(held[0]);
                }
                self.sizes.push((slot, entry));
            }
            RunMode::PerformHiddenLayout => {}
        }
    }

    fn clear(&mut self) {
        self.layout = None;
        self.sizes.clear();
    }
}

/// Does any length of the node's OWN style resolve against its parent's size?
fn percent_sensitive(style: &Style) -> bool {
    let rect = |r: &Rect<LengthPercentage>| [r.left, r.right, r.top, r.bottom].iter().any(|v| v.into_raw().uses_percentage());
    let rect_auto = |r: &Rect<LengthPercentageAuto>| [r.left, r.right, r.top, r.bottom].iter().any(|v| v.into_raw().uses_percentage());
    let size = |s: &Size<Dimension>| s.width.into_raw().uses_percentage() || s.height.into_raw().uses_percentage();
    size(&style.size)
        || size(&style.min_size)
        || size(&style.max_size)
        || rect(&style.padding)
        || rect(&style.border)
        || rect_auto(&style.margin)
        || rect_auto(&style.inset)
        || style.flex_basis.into_raw().uses_percentage()
        || style.gap.width.into_raw().uses_percentage()
        || style.gap.height.into_raw().uses_percentage()
}

/// What a measured leaf answers for one taffy request.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LeafAnswer {
    pub size: Size<f32>,
    /// The first baseline, from the top of the border box; `None` = the
    /// bottom edge (CSS synthesizes it there).
    pub baseline: Option<f32>,
}

#[derive(Debug, Clone)]
struct ENode {
    style: Style,
    /// EXP-1629: the style taffy lays out while pixel snapping is on (its
    /// absolute lengths on the device-pixel grid); `None` = `style`.
    laid: Option<Style>,
    cache: Cache,
    unrounded: Layout,
    rounded: Layout,
    children: Vec<u32>,
    parent: Option<u32>,
    /// A measured leaf (its size comes from the measure callback).
    measured: bool,
    /// Its own style resolves a percentage against the parent size.
    percent: bool,
    /// #EDE-65 R: a measured leaf that lays its children (if any) out at its
    /// measured size (a Composer's slot row): its padding + border `[top,
    /// right, bottom, left]` (they stay out of taffy), the box they sit in.
    /// `None` = children make it a flex container (a Menu owner's trigger).
    inset: Option<[f32; 4]>,
    /// #EXP-1762: a FLAT Composer (`layout: "flat"`): its field shares the
    /// row with the slots, so its measure wraps at the width they leave.
    reserve: bool,
}

/// #EXP-1762 / #EXP-2696: what a flat Composer's slots take from its field's
/// width ([`View::slot_reserve`]): `fixed` = `leading` + the gaps beside the
/// slots, `trail` = `trailing`'s max-content width, `others` = the whole row
/// but `trailing` (the spacer at its floor, every margin and gap included),
/// `inset` = the Composer's horizontal padding + border (the measure gets
/// its border box). #EXP-2696: when the one row does not fit (`others` +
/// `trail` past the content width) the bar WRAPS (web's `flex-wrap`): the
/// field takes the first line but `lead` (the parts before the spacer, each
/// + its gap), `trailing` and send move to a second line `row` tall (+ the
/// row gap); `own` = what the host measure keeps off the field itself (send
/// + its gap + the attach control, the margin of the part after the spacer).
#[derive(Clone, Copy, Default)]
struct SlotReserve {
    flat: bool,
    fixed: f32,
    trail: Option<f32>,
    others: f32,
    inset: f32,
    lead: f32,
    own: f32,
    row: f32,
}

impl SlotReserve {
    /// Does the bar wrap at border-box width `w` (`None` = max-content)?
    fn wraps(&self, w: Option<f32>) -> bool {
        self.flat && w.is_some_and(|w| w - self.inset + 0.01 < self.others + self.trail.unwrap_or(0.0))
    }

    /// The reserve at border-box width `w` and the height a wrapped second
    /// line adds: one row = `trailing` at its own width (it fits); wrapped =
    /// only the parts before the spacer, the host measure's own share given
    /// back (the field spans the line).
    /// A min-content request (`w` = 0) never wraps: the Composer keeps the
    /// one row's floor as its min-content width.
    fn at(&self, w: Option<f32>, min_content: bool) -> (f32, f32) {
        if !min_content && self.wraps(w) {
            return (self.lead - self.own, self.row);
        }
        let trail = self.trail.map_or(0.0, |t| match w {
            Some(w) => t.min((w - self.inset - self.others).max(0.0)),
            None => t,
        });
        (self.fixed + trail, 0.0)
    }
}

impl Default for ENode {
    fn default() -> Self {
        ENode {
            style: Style::default(),
            laid: None,
            cache: Cache::default(),
            unrounded: Layout::with_order(0),
            rounded: Layout::with_order(0),
            children: Vec::new(),
            parent: None,
            measured: false,
            percent: false,
            inset: None,
            reserve: false,
        }
    }
}

impl ENode {
    fn laid_style(&self) -> &Style {
        self.laid.as_ref().unwrap_or(&self.style)
    }
}

/// gpui's midpoint rule: half a device pixel rounds toward zero (a 1 px
/// line at 150 % paints 1 dp, not 2).
fn round_half_toward_zero(v: f32) -> f32 {
    (v.abs() - 0.5).ceil().copysign(v)
}

/// A style's absolute lengths on the device-pixel grid at `scale`, the way
/// gpui's `to_taffy` hands them to taffy: lengths round to the nearest
/// device pixel, a non-zero border to at least one; percentages, `auto`
/// and grid tracks stay as they are.
fn snap_style(style: &Style, scale: f32) -> Style {
    let len = |v: f32| round_half_toward_zero(v * scale) / scale;
    let stroke = |v: f32| if v == 0.0 { 0.0 } else { round_half_toward_zero(v.max(0.0) * scale).max(1.0) / scale };
    let lp = |v: LengthPercentage, f: &dyn Fn(f32) -> f32| {
        let raw = v.into_raw();
        if raw.tag() == CompactLength::LENGTH_TAG { LengthPercentage::length(f(raw.value())) } else { v }
    };
    let lpa = |v: LengthPercentageAuto| {
        let raw = v.into_raw();
        if raw.tag() == CompactLength::LENGTH_TAG { LengthPercentageAuto::length(len(raw.value())) } else { v }
    };
    let dim = |v: Dimension| {
        let raw = v.into_raw();
        if raw.tag() == CompactLength::LENGTH_TAG { Dimension::length(len(raw.value())) } else { v }
    };
    let size = |s: Size<Dimension>| Size { width: dim(s.width), height: dim(s.height) };
    let rect = |r: Rect<LengthPercentage>, f: &dyn Fn(f32) -> f32| Rect { left: lp(r.left, f), right: lp(r.right, f), top: lp(r.top, f), bottom: lp(r.bottom, f) };
    let rect_auto = |r: Rect<LengthPercentageAuto>| Rect { left: lpa(r.left), right: lpa(r.right), top: lpa(r.top), bottom: lpa(r.bottom) };
    Style {
        inset: rect_auto(style.inset),
        size: size(style.size),
        min_size: size(style.min_size),
        max_size: size(style.max_size),
        margin: rect_auto(style.margin),
        padding: rect(style.padding, &len),
        border: rect(style.border, &stroke),
        gap: Size { width: lp(style.gap.width, &len), height: lp(style.gap.height, &len) },
        flex_basis: dim(style.flex_basis),
        scrollbar_width: len(style.scrollbar_width),
        ..style.clone()
    }
}

/// One tree of slots; several roots (the main tree, every overlay layer).
#[derive(Debug, Clone, Default)]
pub struct Engine {
    nodes: Vec<ENode>,
    rounding: bool,
    /// EXP-1629: gpui's pixel snapping at this scale factor (`None` = off).
    snap: Option<f32>,
    /// Tests only: every request misses (the differential reference).
    #[cfg(test)]
    no_cache: bool,
}

/// The measure callback: `(slot, known size, available space) → answer`.
pub type MeasureFn<'a> = dyn FnMut(u32, Size<Option<f32>>, Size<AvailableSpace>) -> LeafAnswer + 'a;

struct View<'t, 'm> {
    engine: &'t mut Engine,
    measure: &'t mut MeasureFn<'m>,
}

pub struct ChildIter<'a>(std::slice::Iter<'a, u32>);

impl Iterator for ChildIter<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        self.0.next().map(|i| NodeId::from(*i as usize))
    }
}

fn slot(id: NodeId) -> usize {
    usize::from(id)
}

impl taffy::TraversePartialTree for View<'_, '_> {
    type ChildIter<'a>
        = ChildIter<'a>
    where
        Self: 'a;

    fn child_ids(&self, node: NodeId) -> Self::ChildIter<'_> {
        ChildIter(self.engine.nodes[slot(node)].children.iter())
    }

    fn child_count(&self, node: NodeId) -> usize {
        self.engine.nodes[slot(node)].children.len()
    }

    fn get_child_id(&self, node: NodeId, index: usize) -> NodeId {
        NodeId::from(self.engine.nodes[slot(node)].children[index] as usize)
    }
}

impl taffy::TraverseTree for View<'_, '_> {}

impl taffy::LayoutPartialTree for View<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, node: NodeId) -> Self::CoreContainerStyle<'_> {
        self.engine.nodes[slot(node)].laid_style()
    }

    fn set_unrounded_layout(&mut self, node: NodeId, layout: &Layout) {
        self.engine.nodes[slot(node)].unrounded = *layout;
    }

    fn resolve_calc_value(&self, _val: *const (), _basis: f32) -> f32 {
        0.0
    }

    fn compute_child_layout(&mut self, node: NodeId, inputs: LayoutInput) -> LayoutOutput {
        crate::deep(|| self.compute_child(node, inputs))
    }
}

impl View<'_, '_> {
    fn compute_child(&mut self, node: NodeId, inputs: LayoutInput) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return compute_hidden_layout(self, node);
        }
        let inputs = self.clamped_known(node, inputs);
        compute_cached_layout(self, node, inputs, |view, node, inputs| {
            let n = &view.engine.nodes[slot(node)];
            let display = n.laid_style().display;
            let has_children = !n.children.is_empty();
            let overlay = n.measured && n.inset.is_some();
            match (display, has_children) {
                (Display::None, _) => compute_hidden_layout(view, node),
                // #EDE-65 R: a measured leaf with children (a slotted
                // Composer) sizes by its measure; its children are laid out
                // as a flex box at THAT size (they never size it).
                (Display::Flex, true) if overlay => {
                    let own = view.measured_leaf(node, inputs);
                    if inputs.run_mode == RunMode::PerformLayout {
                        let [t, r, b, l] = view.engine.nodes[slot(node)].inset.unwrap_or_default();
                        let (w, h) = ((own.size.width - l - r).max(0.0), (own.size.height - t - b).max(0.0));
                        let at = LayoutInput { known_dimensions: Size { width: Some(w), height: Some(h) }, parent_size: Size { width: Some(w), height: Some(h) }, available_space: Size { width: AvailableSpace::Definite(w), height: AvailableSpace::Definite(h) }, ..inputs };
                        compute_flexbox_layout(view, node, at);
                        // The children sit inside the leaf's padding + border.
                        for c in view.engine.nodes[slot(node)].children.clone() {
                            let cn = &mut view.engine.nodes[c as usize];
                            cn.unrounded.location.x += l;
                            cn.unrounded.location.y += t;
                        }
                    }
                    own
                }
                (Display::Block, true) => compute_block_layout(view, node, inputs, None),
                (Display::Flex, true) => compute_flexbox_layout(view, node, inputs),
                (Display::Grid, true) => compute_grid_layout(view, node, inputs),
                (_, false) => view.measured_leaf(node, inputs),
            }
        })
    }

    /// #EDE-65 lane O: a known (definite) dimension is the node's own
    /// min/max-clamped one, as CSS uses it. taffy sizes a flex item's base
    /// size with its `width: 100%` resolved but NOT clamped by its
    /// `maxWidth` (a centred column item), then lays it out clamped: a
    /// wrapping text inside came out shorter in the sizing than in the
    /// layout (a chat row a line short, the next row painted over it).
    fn clamped_known(&self, node: NodeId, inputs: LayoutInput) -> LayoutInput {
        use taffy::util::{MaybeMath as _, MaybeResolve as _};
        let style = self.engine.nodes[slot(node)].laid_style();
        let calc = |_: *const (), _: f32| 0.0;
        let (parent, known) = (inputs.parent_size, inputs.known_dimensions);
        let clamp = |value: Option<f32>, min: Dimension, max: Dimension, basis: Option<f32>| {
            value.map(|v| v.maybe_min(max.maybe_resolve(basis, calc)).maybe_max(min.maybe_resolve(basis, calc)))
        };
        let width = clamp(known.width, style.min_size.width, style.max_size.width, parent.width);
        let height = clamp(known.height, style.min_size.height, style.max_size.height, parent.height);
        if width == known.width && height == known.height {
            return inputs;
        }
        LayoutInput { known_dimensions: Size { width, height }, ..inputs }
    }

    /// #EXP-1762: the width a flat Composer's slots take from its field:
    /// the bar's children before the spacer (where the field sits), the
    /// gaps, and `trailing` (inside the `end` group after the spacer, before
    /// the send square: the measure keeps send, its gap and the attach
    /// control, `end`'s margin, itself). #EXP-2696: the row wraps `end` onto
    /// a second line once it does not fit beside the spacer's floor (its
    /// `minWidth`, the field's 160 px): [`SlotReserve::at`].
    fn slot_reserve(&mut self, node: NodeId) -> SlotReserve {
        use taffy::util::MaybeResolve as _;
        let n = &self.engine.nodes[slot(node)];
        // The bar is the LAST child (an `above` column comes first, #EXP-1762).
        let Some(&bar) = n.children.last().filter(|_| n.reserve) else { return SlotReserve::default() };
        let [_, r, _, l] = n.inset.unwrap_or_default();
        let calc = |_: *const (), _: f32| 0.0;
        let gaps = |s: &Style| -> (f32, f32) {
            let (w, h): (Option<f32>, Option<f32>) = (s.gap.width.maybe_resolve(None, calc), s.gap.height.maybe_resolve(None, calc));
            (w.unwrap_or(0.0), h.unwrap_or(0.0))
        };
        let margins = |s: &Style| -> (f32, f32) {
            let m = |v: taffy::LengthPercentageAuto| -> f32 { v.maybe_resolve(None, calc).unwrap_or(0.0) };
            (m(s.margin.left) + m(s.margin.right), m(s.margin.top) + m(s.margin.bottom))
        };
        let b = &self.engine.nodes[bar as usize];
        let (gap, row_gap) = gaps(b.laid_style());
        let kids = b.children.clone();
        let Some(spacer) = kids.iter().position(|c| self.engine.nodes[*c as usize].laid_style().flex_grow > 0.0) else { return SlotReserve::default() };
        let max_content = |axis| LayoutInput {
            run_mode: RunMode::ComputeSize,
            sizing_mode: taffy::SizingMode::InherentSize,
            axis,
            known_dimensions: Size::NONE,
            parent_size: Size::NONE,
            available_space: Size::MAX_CONTENT,
            vertical_margins_are_collapsible: Line::FALSE,
        };
        let mut out = SlotReserve { flat: true, inset: l + r, others: gap * kids.len().saturating_sub(1) as f32, ..SlotReserve::default() };
        for (k, c) in kids.iter().enumerate() {
            let style = self.engine.nodes[*c as usize].laid_style().clone();
            let (mx, my) = margins(&style);
            out.others += mx;
            if k == spacer {
                // The field's floor: the spacer's min width + its margins.
                let min: Option<f32> = style.min_size.width.maybe_resolve(None, calc);
                out.others += min.unwrap_or(0.0);
                continue;
            }
            if k < spacer {
                let w = self.compute_child(NodeId::from(*c as usize), max_content(taffy::RequestedAxis::Horizontal)).size.width;
                out.others += w;
                out.lead += w + mx + gap;
                out.fixed += w + gap;
                continue;
            }
            // `end`: [`trailing`,] send. Its margin = the attach control.
            let size = self.compute_child(NodeId::from(*c as usize), max_content(taffy::RequestedAxis::Both)).size;
            out.row = row_gap + size.height + my;
            out.own += mx;
            let inner = self.engine.nodes[*c as usize].children.clone();
            let (in_gap, _) = gaps(&style);
            let Some((&send, rest)) = inner.split_last() else { continue };
            let send_w = self.compute_child(NodeId::from(send as usize), max_content(taffy::RequestedAxis::Horizontal)).size.width;
            out.others += send_w;
            out.own += send_w + if rest.is_empty() { gap } else { in_gap };
            if let Some(&t) = rest.first() {
                let w = self.compute_child(NodeId::from(t as usize), max_content(taffy::RequestedAxis::Horizontal)).size.width;
                out.trail = Some(w);
                out.others += in_gap;
                out.fixed += gap;
            }
        }
        out
    }

    /// #EXP-1762: a slotted Composer's `above` column (its FIRST of two
    /// children: `above`, then the bar) sizes it: its height at the content
    /// width `w` plus the Composer's own (column) gap. 0 without one.
    fn above_extra(&mut self, node: NodeId, w: f32) -> f32 {
        use taffy::util::MaybeResolve as _;
        let n = &self.engine.nodes[slot(node)];
        if !n.measured || n.inset.is_none() || n.children.len() != 2 {
            return 0.0;
        }
        let above = n.children[0];
        let calc = |_: *const (), _: f32| 0.0;
        let gap: Option<f32> = n.laid_style().gap.height.maybe_resolve(None, calc);
        let gap = gap.unwrap_or(0.0);
        let input = LayoutInput {
            run_mode: RunMode::ComputeSize,
            sizing_mode: taffy::SizingMode::InherentSize,
            axis: taffy::RequestedAxis::Vertical,
            known_dimensions: Size { width: Some(w), height: None },
            parent_size: Size { width: Some(w), height: None },
            available_space: Size { width: AvailableSpace::Definite(w), height: AvailableSpace::MaxContent },
            vertical_margins_are_collapsible: Line::FALSE,
        };
        self.compute_child(NodeId::from(above as usize), input).size.height + gap
    }

    /// A leaf's layout: its measure (or zero when not measured).
    fn measured_leaf(&mut self, node: NodeId, inputs: LayoutInput) -> LayoutOutput {
        let index = slot(node) as u32;
        let reserve = self.slot_reserve(node);
        let View { engine, measure } = self;
        let n = &engine.nodes[slot(node)];
        let measured = n.measured;
        let ratio = n.style.aspect_ratio.filter(|r| r.is_finite() && *r > 0.0);
        let snap = engine.snap;
        let mut baseline = None;
        let mut output = compute_leaf_layout(inputs, n.laid_style(), |_, _| 0.0, |known, available| {
            // Round 2 §7: an aspect-ratio box whose width is known
            // (stretched, flexed) takes height = width / ratio, as
            // CSS transfers it (taffy only does for SIZED axes).
            if let (Some(r), Some(w), None) = (ratio, known.width, known.height) {
                return Size { width: w, height: w / r };
            }
            if !measured {
                return Size::ZERO;
            }
            // #EXP-1762: a flat Composer measures its field at the width its
            // slots leave; the slots' width is added back.
            // #EXP-2696: a row too narrow for `trailing` wraps it (and
            // send) onto a second line: the field spans the first one, the
            // second line's height is added.
            let min_content = known.width.is_none() && available.width == AvailableSpace::MinContent;
            let (reserve, extra) = reserve.at(
                match (known.width, available.width) {
                    (Some(w), _) | (None, AvailableSpace::Definite(w)) => Some(w),
                    (None, AvailableSpace::MinContent) => Some(0.0),
                    (None, AvailableSpace::MaxContent) => None,
                },
                min_content,
            );
            let less = |w: f32| (w - reserve).max(0.0);
            let known = Size { width: known.width.map(less), height: known.height.map(|h| (h - extra).max(0.0)) };
            let available = Size { width: available.width.map_definite_value(less), ..available };
            let answer = measure(index, known, available);
            baseline = answer.baseline;
            let size = Size { width: answer.size.width + reserve, height: answer.size.height + extra };
            // gpui rounds a measured size UP to whole device pixels.
            match snap {
                Some(s) => size.map(|d| (d.max(0.0) * s).ceil() / s),
                None => size,
            }
        });
        if let Some(b) = baseline {
            output.first_baselines.y = Some(b);
        }
        // #EXP-1762: a Composer's `above` slot grows it by its height + the
        // gap (a known height stays the parent's word).
        if inputs.known_dimensions.height.is_none() {
            let [_, r, _, l] = self.engine.nodes[slot(node)].inset.unwrap_or_default();
            let w = (output.size.width - l - r).max(0.0);
            output.size.height += self.above_extra(node, w);
        }
        output
    }
}

impl CacheTree for View<'_, '_> {
    fn cache_get(&self, node: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        #[cfg(test)]
        if self.engine.no_cache {
            return None;
        }
        let n = &self.engine.nodes[slot(node)];
        n.cache.get(input, n.percent)
    }

    fn cache_store(&mut self, node: NodeId, input: &LayoutInput, output: LayoutOutput) {
        let n = &mut self.engine.nodes[slot(node)];
        n.cache.store(input, output, n.percent)
    }

    fn cache_clear(&mut self, node: NodeId) {
        self.engine.nodes[slot(node)].cache.clear();
    }
}

impl taffy::LayoutFlexboxContainer for View<'_, '_> {
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, node: NodeId) -> Self::FlexboxContainerStyle<'_> {
        self.engine.nodes[slot(node)].laid_style()
    }

    fn get_flexbox_child_style(&self, child: NodeId) -> Self::FlexboxItemStyle<'_> {
        self.engine.nodes[slot(child)].laid_style()
    }
}

impl taffy::LayoutGridContainer for View<'_, '_> {
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_grid_container_style(&self, node: NodeId) -> Self::GridContainerStyle<'_> {
        self.engine.nodes[slot(node)].laid_style()
    }

    fn get_grid_child_style(&self, child: NodeId) -> Self::GridItemStyle<'_> {
        self.engine.nodes[slot(child)].laid_style()
    }
}

impl taffy::LayoutBlockContainer for View<'_, '_> {
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_block_container_style(&self, node: NodeId) -> Self::BlockContainerStyle<'_> {
        self.engine.nodes[slot(node)].laid_style()
    }

    fn get_block_child_style(&self, child: NodeId) -> Self::BlockItemStyle<'_> {
        self.engine.nodes[slot(child)].laid_style()
    }
}

impl taffy::RoundTree for View<'_, '_> {
    fn get_unrounded_layout(&self, node: NodeId) -> Layout {
        self.engine.nodes[slot(node)].unrounded
    }

    fn set_final_layout(&mut self, node: NodeId, layout: &Layout) {
        self.engine.nodes[slot(node)].rounded = *layout;
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    /// Off = fractional frames (the default).
    pub fn set_rounding(&mut self, on: bool) {
        self.rounding = on;
    }

    /// EXP-1629: snap like gpui's own layout at `scale` device pixels per
    /// unit (`None` = off): absolute lengths round to the device-pixel grid
    /// before layout, measured sizes round UP to it, and after layout every
    /// box's outer edges round in absolute coordinates (so coincident edges
    /// close), half a pixel toward zero.
    pub fn set_pixel_snap(&mut self, scale: Option<f32>) {
        let scale = scale.filter(|s| s.is_finite() && *s > 0.0);
        if self.snap == scale {
            return;
        }
        self.snap = scale;
        for n in &mut self.nodes {
            n.laid = scale.map(|s| snap_style(&n.style, s));
        }
        self.mark_all_dirty();
    }

    pub fn pixel_snap(&self) -> Option<f32> {
        self.snap
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Grow (or shrink) to `n` slots; new slots are empty leaves.
    pub fn resize(&mut self, n: usize) {
        self.nodes.resize_with(n, ENode::default);
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Replace a slot's style; its cache and its ancestors' are cleared when
    /// the style differs.
    pub fn set_style(&mut self, i: u32, style: Style) -> bool {
        if self.nodes[i as usize].style == style {
            return false;
        }
        self.nodes[i as usize].percent = percent_sensitive(&style);
        self.nodes[i as usize].laid = self.snap.map(|s| snap_style(&style, s));
        self.nodes[i as usize].style = style;
        self.mark_dirty(i);
        true
    }

    pub fn style(&self, i: u32) -> &Style {
        &self.nodes[i as usize].style
    }

    /// Set a slot's children (parent pointers follow); dirty when changed.
    pub fn set_children(&mut self, i: u32, children: &[u32]) {
        if self.nodes[i as usize].children == children {
            return;
        }
        for c in std::mem::take(&mut self.nodes[i as usize].children) {
            if self.nodes[c as usize].parent == Some(i) {
                self.nodes[c as usize].parent = None;
            }
        }
        for &c in children {
            self.nodes[c as usize].parent = Some(i);
        }
        self.nodes[i as usize].children = children.to_vec();
        self.mark_dirty(i);
    }

    pub fn children(&self, i: u32) -> &[u32] {
        &self.nodes[i as usize].children
    }

    /// #EDE-65 R: a measured leaf whose children lay out at its measured
    /// size inside `inset` (its padding + border, `[top, right, bottom,
    /// left]`); `None` = the default (children make it a flex container).
    pub fn set_inset(&mut self, i: u32, inset: Option<[f32; 4]>) {
        if self.nodes[i as usize].inset != inset {
            self.nodes[i as usize].inset = inset;
            self.mark_dirty(i);
        }
    }

    /// #EXP-1762: a flat Composer (see [`ENode::reserve`]).
    pub fn set_reserve(&mut self, i: u32, reserve: bool) {
        if self.nodes[i as usize].reserve != reserve {
            self.nodes[i as usize].reserve = reserve;
            self.mark_dirty(i);
        }
    }

    pub fn set_measured(&mut self, i: u32, measured: bool) {
        if self.nodes[i as usize].measured != measured {
            self.nodes[i as usize].measured = measured;
            self.mark_dirty(i);
        }
    }

    /// Forget the cached layout of `i` and every ancestor.
    pub fn mark_dirty(&mut self, i: u32) {
        let mut cur = Some(i);
        while let Some(n) = cur {
            let node = &mut self.nodes[n as usize];
            node.cache.clear();
            cur = node.parent;
        }
    }

    pub fn mark_all_dirty(&mut self) {
        for n in &mut self.nodes {
            n.cache.clear();
        }
    }

    /// Lay out the tree under `root` against the available space.
    pub fn compute(&mut self, root: u32, available: Size<AvailableSpace>, measure: &mut MeasureFn) {
        let (rounding, snap) = (self.rounding, self.snap);
        let mut view = View { engine: self, measure };
        compute_root_layout(&mut view, NodeId::from(root as usize), available);
        if let Some(scale) = snap {
            self.snap_edges(root, (0.0, 0.0), (0.0, 0.0), scale);
        } else if rounding {
            round_layout(&mut view, NodeId::from(root as usize));
        }
    }

    /// gpui's post-layout snapping: a box's outer corners round in ABSOLUTE
    /// device pixels (`abs` = the parent's unrounded origin, `snapped` =
    /// its rounded one); border, padding and content size keep their
    /// pre-layout values.
    fn snap_edges(&mut self, i: u32, abs: (f32, f32), snapped: (f32, f32), scale: f32) {
        let px = |v: f32| round_half_toward_zero(v * scale) / scale;
        let n = &mut self.nodes[i as usize];
        let u = n.unrounded;
        let (x, y) = (abs.0 + u.location.x, abs.1 + u.location.y);
        let (sx, sy) = (px(x), px(y));
        let mut r = u;
        r.location = taffy::Point { x: sx - snapped.0, y: sy - snapped.1 };
        r.size = Size { width: px(x + u.size.width) - sx, height: px(y + u.size.height) - sy };
        n.rounded = r;
        let children = std::mem::take(&mut n.children);
        for &c in &children {
            crate::deep(|| self.snap_edges(c, (x, y), (sx, sy), scale));
        }
        self.nodes[i as usize].children = children;
    }

    /// The final layout of a slot (relative to its parent).
    pub fn layout(&self, i: u32) -> &Layout {
        let n = &self.nodes[i as usize];
        if self.rounding || self.snap.is_some() {
            &n.rounded
        } else {
            &n.unrounded
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_alignment_uses_the_measured_first_baseline() {
        let mut e = Engine::new();
        e.resize(3);
        e.set_style(0, Style { display: Display::Flex, align_items: Some(AlignItems::BASELINE), ..Style::default() });
        e.set_children(0, &[1, 2]);
        e.set_measured(1, true);
        e.set_measured(2, true);
        // A 40 px control whose text baseline sits at 26, beside a 20 px
        // text line whose baseline is 15: the text moves down by 11.
        let mut measure = |i: u32, _k: Size<Option<f32>>, _a: Size<AvailableSpace>| match i {
            1 => LeafAnswer { size: Size { width: 80.0, height: 40.0 }, baseline: Some(26.0) },
            _ => LeafAnswer { size: Size { width: 50.0, height: 20.0 }, baseline: Some(15.0) },
        };
        e.compute(0, Size { width: AvailableSpace::Definite(300.0), height: AvailableSpace::MaxContent }, &mut measure);
        assert_eq!(e.layout(1).location.y, 0.0);
        assert_eq!(e.layout(2).location.y, 11.0);
        // Without baselines the bottoms align (CSS synthesizes them there).
        let mut bottoms = |i: u32, _k: Size<Option<f32>>, _a: Size<AvailableSpace>| match i {
            1 => LeafAnswer { size: Size { width: 80.0, height: 40.0 }, baseline: None },
            _ => LeafAnswer { size: Size { width: 50.0, height: 20.0 }, baseline: None },
        };
        e.mark_all_dirty();
        e.compute(0, Size { width: AvailableSpace::Definite(300.0), height: AvailableSpace::MaxContent }, &mut bottoms);
        assert_eq!(e.layout(2).location.y, 20.0);
    }

    /// #EDE-65 lane O: a centred column item `width: 100%` + `maxWidth`
    /// over a wrapping text: its height is the text's at the CLAMPED width
    /// (taffy sized its flex base at the unclamped 100%, a line short of
    /// the layout: the next item painted over it).
    #[test]
    fn a_max_width_clamps_the_width_a_flex_item_is_sized_at() {
        let mut e = Engine::new();
        e.resize(3);
        e.set_style(0, Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Style::default() });
        e.set_style(
            1,
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_self: Some(AlignSelf::CENTER),
                size: Size { width: Dimension::percent(1.0), height: Dimension::auto() },
                max_size: Size { width: Dimension::length(200.0), height: Dimension::auto() },
                ..Style::default()
            },
        );
        e.set_children(0, &[1]);
        e.set_children(1, &[2]);
        e.set_measured(2, true);
        // 1000 px of text, 20 px a line: the lines it takes at its width.
        let mut measure = |_: u32, known: Size<Option<f32>>, available: Size<AvailableSpace>| {
            let w = known.width.or(available.width.into_option()).unwrap_or(1000.0).min(1000.0);
            LeafAnswer { size: Size { width: w, height: (1000.0 / w).ceil() * 20.0 }, baseline: None }
        };
        e.compute(0, Size { width: AvailableSpace::Definite(500.0), height: AvailableSpace::MaxContent }, &mut measure);
        assert_eq!(e.layout(1).size.width, 200.0);
        assert_eq!(e.layout(2).size.height, 100.0, "five lines at 200");
        assert_eq!(e.layout(1).size.height, 100.0, "the item holds its text");
    }

    #[test]
    fn pixel_snapping_follows_gpui() {
        // Half a device pixel rounds toward zero.
        assert_eq!(round_half_toward_zero(0.5), 0.0);
        assert_eq!(round_half_toward_zero(1.5), 1.0);
        assert_eq!(round_half_toward_zero(1.6), 2.0);
        let mut e = Engine::new();
        e.resize(6);
        let lp = LengthPercentage::length;
        // The root's width 100.3 lands on 100.5 (a length, snapped before layout).
        e.set_style(0, Style { display: Display::Flex, flex_direction: FlexDirection::Column, size: Size { width: Dimension::length(100.3), height: Dimension::auto() }, ..Style::default() });
        e.set_style(1, Style { padding: Rect { left: lp(3.3), right: lp(3.3), top: lp(3.3), bottom: lp(3.3) }, border: Rect { left: lp(0.2), right: lp(0.2), top: lp(0.2), bottom: lp(0.2) }, ..Style::default() });
        e.set_style(2, Style { display: Display::Flex, ..Style::default() });
        for i in 3..6 {
            e.set_style(i, Style { flex_grow: 1.0, size: Size { width: Dimension::length(0.0), height: Dimension::length(4.0) }, ..Style::default() });
        }
        e.set_children(0, &[1, 2]);
        e.set_children(1, &[]);
        e.set_children(2, &[3, 4, 5]);
        e.set_measured(1, true);
        e.set_pixel_snap(Some(2.0));
        let mut measure = |_: u32, _k: Size<Option<f32>>, _a: Size<AvailableSpace>| LeafAnswer { size: Size { width: 20.0, height: 10.3 }, baseline: None };
        e.compute(0, Size { width: AvailableSpace::Definite(100.3), height: AvailableSpace::MaxContent }, &mut measure);
        // Padding 3.3 → 3.5, border 0.2 → one device pixel, the measured
        // 10.3 rounds UP to 10.5: 0.5 + 3.5 + 10.5 + 3.5 + 0.5.
        assert_eq!(e.layout(1).size.height, 18.5);
        assert_eq!(e.layout(2).location.y, 18.5);
        // Three equal shares of 100.5: outer edges round in absolute device
        // pixels, so neighbours close and the last ends on the row's edge.
        let xs: Vec<f32> = (3..6).map(|i| e.layout(i).location.x).collect();
        assert_eq!(xs, vec![0.0, 33.5, 67.0]);
        assert_eq!(e.layout(5).location.x + e.layout(5).size.width, e.layout(2).size.width);
        assert_eq!(e.layout(2).size.width, 100.5);
        // Off again: the fractional frames come back.
        e.set_pixel_snap(None);
        e.compute(0, Size { width: AvailableSpace::Definite(100.3), height: AvailableSpace::MaxContent }, &mut measure);
        assert!((e.layout(1).size.height - 17.3).abs() < 1e-4);
    }

    #[test]
    fn dirty_marking_climbs_to_the_root_only() {
        let mut e = Engine::new();
        e.resize(4);
        e.set_style(0, Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Style::default() });
        e.set_children(0, &[1, 2]);
        e.set_style(2, Style { display: Display::Flex, ..Style::default() });
        e.set_children(2, &[3]);
        for i in [1, 3] {
            e.set_measured(i, true);
        }
        let calls = std::cell::Cell::new(0);
        let mut measure = |_i: u32, _k: Size<Option<f32>>, _a: Size<AvailableSpace>| {
            calls.set(calls.get() + 1);
            LeafAnswer { size: Size { width: 10.0, height: 10.0 }, baseline: None }
        };
        e.compute(0, Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::MaxContent }, &mut measure);
        let first = calls.get();
        e.compute(0, Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::MaxContent }, &mut measure);
        assert_eq!(calls.get(), first, "a clean tree answers from its caches");
        e.mark_dirty(3);
        e.compute(0, Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::MaxContent }, &mut measure);
        assert!(calls.get() > first, "the dirty leaf is measured again");
    }
}


#[cfg(test)]
mod cache_tests {
    use super::*;

    /// VAPP-103: nested flex columns measure their leaf a constant number
    /// of times at any depth (taffy 0.12's cache made it 2^depth), with and
    /// without percentages in every level's own style.
    #[test]
    fn nested_flex_columns_measure_the_leaf_a_constant_number_of_times() {
        for percent in [false, true] {
            for depth in [4usize, 30, 50] {
                let mut e = Engine::new();
                e.resize(depth + 1);
                for i in 0..depth {
                    let mut style = Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Style::default() };
                    if percent {
                        style.size.width = Dimension::percent(1.0);
                        style.padding.left = LengthPercentage::percent(0.01);
                    }
                    e.set_style(i as u32, style);
                    e.set_children(i as u32, &[(i + 1) as u32]);
                }
                e.set_measured(depth as u32, true);
                let calls = std::cell::Cell::new(0);
                let mut measure = |_i: u32, _k: Size<Option<f32>>, _a: Size<AvailableSpace>| {
                    calls.set(calls.get() + 1);
                    LeafAnswer { size: Size { width: 10.0, height: 10.0 }, baseline: None }
                };
                e.compute(0, Size { width: AvailableSpace::Definite(400.0), height: AvailableSpace::MaxContent }, &mut measure);
                assert!(calls.get() <= 8, "depth {depth} (percent {percent}): {} measures", calls.get());
                assert_eq!(e.layout(depth as u32).size.height, 10.0);
            }
        }
    }

    /// Nested BLOCK boxes over a WRAPPING leaf (its height follows the
    /// width it gets) measure it a constant number of times at any depth:
    /// a content-size and an inherent-size request no longer evict each
    /// other's slot (47 nested Boxes over a sentence used to never finish).
    #[test]
    fn nested_block_boxes_over_a_wrapping_leaf_measure_it_a_constant_number_of_times() {
        for display in [Display::Block, Display::Flex] {
            for depth in [4usize, 30, 50] {
                let mut e = Engine::new();
                e.resize(depth + 1);
                for i in 0..depth {
                    e.set_style(i as u32, Style { display, flex_direction: FlexDirection::Column, ..Style::default() });
                    e.set_children(i as u32, &[(i + 1) as u32]);
                }
                e.set_measured(depth as u32, true);
                let calls = std::cell::Cell::new(0);
                let mut measure = |_i: u32, k: Size<Option<f32>>, a: Size<AvailableSpace>| {
                    calls.set(calls.get() + 1);
                    let width = k.width.unwrap_or(match a.width {
                        AvailableSpace::Definite(w) => w.min(300.0),
                        AvailableSpace::MinContent => 60.0,
                        AvailableSpace::MaxContent => 300.0,
                    });
                    LeafAnswer { size: Size { width, height: k.height.unwrap_or((300.0 / width).ceil() * 16.0) }, baseline: None }
                };
                e.compute(0, Size { width: AvailableSpace::Definite(200.0), height: AvailableSpace::MaxContent }, &mut measure);
                assert!(calls.get() <= 12, "{display:?} depth {depth}: {} measures", calls.get());
                assert_eq!(e.layout(depth as u32).size.height, 32.0);
            }
        }
    }
}

#[cfg(test)]
mod differential_tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn n(&mut self, m: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % m
        }
    }

    fn dim(r: &mut Rng) -> Dimension {
        match r.n(4) {
            0 => Dimension::length((r.n(20) * 10) as f32),
            1 => Dimension::percent((r.n(10) as f32 + 1.0) / 10.0),
            _ => Dimension::auto(),
        }
    }

    fn lp(r: &mut Rng) -> LengthPercentage {
        match r.n(3) {
            0 => LengthPercentage::length(r.n(8) as f32),
            1 => LengthPercentage::percent(r.n(5) as f32 / 100.0),
            _ => LengthPercentage::length(0.0),
        }
    }

    fn style(r: &mut Rng, leaf: bool) -> Style {
        let mut s = Style::default();
        s.display = if leaf {
            Display::Flex
        } else {
            match r.n(3) {
                0 => Display::Block,
                1 => Display::Grid,
                _ => Display::Flex,
            }
        };
        s.flex_direction = if r.n(2) == 0 { FlexDirection::Row } else { FlexDirection::Column };
        if r.n(3) == 0 {
            s.flex_wrap = FlexWrap::Wrap;
        }
        s.size = Size { width: dim(r), height: if r.n(3) == 0 { dim(r) } else { Dimension::auto() } };
        if r.n(4) == 0 {
            s.min_size.width = dim(r);
        }
        if r.n(4) == 0 {
            s.max_size.width = dim(r);
        }
        s.padding = Rect { left: lp(r), right: lp(r), top: lp(r), bottom: lp(r) };
        s.flex_grow = r.n(3) as f32;
        s.flex_shrink = if r.n(4) == 0 { 0.0 } else { 1.0 };
        if r.n(4) == 0 {
            s.flex_basis = dim(r);
        }
        if r.n(4) == 0 {
            s.align_items = Some(AlignItems::FLEX_START);
        }
        if r.n(5) == 0 {
            s.gap = Size { width: lp(r), height: lp(r) };
        }
        s
    }

    /// A wrapping text leaf: `words` 13 px words on 16 px lines.
    fn text(words: u32, known: Size<Option<f32>>, avail: Size<AvailableSpace>) -> Size<f32> {
        let total = words as f32 * 13.0;
        let w = known.width.unwrap_or(match avail.width {
            AvailableSpace::Definite(w) => w.min(total).max(13.0),
            AvailableSpace::MinContent => 13.0,
            AvailableSpace::MaxContent => total,
        });
        let per = (w / 13.0).floor().max(1.0);
        Size { width: w, height: known.height.unwrap_or((words as f32 / per).ceil() * 16.0) }
    }

    fn build(styles: &[Style], kids: &[Vec<u32>], no_cache: bool) -> Engine {
        let mut e = Engine::new();
        e.no_cache = no_cache;
        e.resize(styles.len());
        for i in 0..styles.len() {
            e.set_style(i as u32, styles[i].clone());
            e.set_children(i as u32, &kids[i]);
            if kids[i].is_empty() {
                e.set_measured(i as u32, true);
            }
        }
        e
    }

    /// #EXP-2457: a sidebar row's title is asked its height at two known
    /// widths per pass (its flex basis, then its final width): both answers
    /// stay, so a relaid List answers its rows from their caches (one
    /// answer a slot re-measured each title ~50 times a pass, 1.5 ms).
    #[test]
    fn a_slot_keeps_two_answers() {
        let ask = |w: f32| LayoutInput {
            run_mode: RunMode::ComputeSize,
            sizing_mode: taffy::SizingMode::ContentSize,
            axis: taffy::RequestedAxis::Vertical,
            known_dimensions: Size { width: Some(w), height: None },
            parent_size: Size { width: Some(w), height: None },
            available_space: Size { width: AvailableSpace::Definite(w), height: AvailableSpace::MaxContent },
            vertical_margins_are_collapsible: taffy::Line::FALSE,
        };
        let mut cache = Cache::default();
        let answer = |h: f32| LayoutOutput::from_outer_size(Size { width: 0.0, height: h });
        cache.store(&ask(56.0), answer(40.0), false);
        cache.store(&ask(185.0), answer(20.0), false);
        assert_eq!(cache.get(&ask(56.0), false).map(|o| o.size.height), Some(40.0));
        assert_eq!(cache.get(&ask(185.0), false).map(|o| o.size.height), Some(20.0));
        // A third width: the oldest answer leaves.
        cache.store(&ask(90.0), answer(30.0), false);
        assert_eq!(cache.get(&ask(56.0), false), None);
        assert_eq!(cache.get(&ask(185.0), false).map(|o| o.size.height), Some(20.0));
    }

    /// VAPP-103 rfix: a grid sizes its items one axis at a time; a
    /// width-only cache answer must never serve a height request (the box
    /// holding a 160 px child got height 0 and the next item overlapped it).
    #[test]
    fn grid_items_keep_their_heights_under_the_cache() {
        let grid = Style { display: Display::Grid, ..Style::default() };
        let a = Style { size: Size { width: Dimension::length(180.0), height: Dimension::auto() }, ..Style::default() };
        let tall = Style { size: Size { width: Dimension::auto(), height: Dimension::length(160.0) }, ..Style::default() };
        let styles = vec![grid, a, tall, Style::default()];
        let kids = vec![vec![1, 3], vec![2], vec![], vec![]];
        let mut e = build(&styles, &kids, false);
        e.set_measured(2, false);
        let mut m = |_i: u32, k: Size<Option<f32>>, a: Size<AvailableSpace>| LeafAnswer { size: text(5, k, a), baseline: None };
        e.compute(0, Size { width: AvailableSpace::Definite(400.0), height: AvailableSpace::MaxContent }, &mut m);
        assert_eq!(e.layout(1).size.height, 160.0);
        assert_eq!(e.layout(3).location.y, 160.0);
    }

    /// The cache never changes a layout: random flex/grid/block trees with
    /// percentages, laid out over a changing viewport by ONE cached engine,
    /// equal a fresh uncached engine at every pass.
    #[test]
    fn cached_layout_equals_uncached_layout_on_random_trees() {
        let viewports = [(400.0f32, None), (250.0, Some(300.0)), (400.0, None), (137.0, Some(300.0)), (400.0, Some(90.0))];
        for seed in 0..1000u64 {
            let mut r = Rng(seed * 7919 + 1);
            let n = if seed % 2 == 0 { 2 + r.n(4) as usize } else { 3 + r.n(25) as usize };
            let mut kids: Vec<Vec<u32>> = vec![vec![]; n];
            for i in 1..n {
                kids[r.n(i as u64) as usize].push(i as u32);
            }
            let styles: Vec<Style> = (0..n).map(|i| style(&mut r, kids[i].is_empty())).collect();
            let words: Vec<u32> = (0..n).map(|_| 1 + r.n(30) as u32).collect();
            let mut cached = build(&styles, &kids, false);
            for (pass, &(w, h)) in viewports.iter().enumerate() {
                let avail = Size { width: AvailableSpace::Definite(w), height: h.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite) };
                let mut m = |i: u32, k: Size<Option<f32>>, a: Size<AvailableSpace>| LeafAnswer { size: text(words[i as usize], k, a), baseline: None };
                cached.compute(0, avail, &mut m);
                let mut reference = build(&styles, &kids, true);
                reference.compute(0, avail, &mut m);
                for i in 0..n as u32 {
                    let (a, b) = (cached.layout(i), reference.layout(i));
                    let d = (a.size.width - b.size.width).abs()
                        + (a.size.height - b.size.height).abs()
                        + (a.location.x - b.location.x).abs()
                        + (a.location.y - b.location.y).abs();
                    assert!(d <= 0.01, "seed {seed} pass {pass} node {i}: cached {:?}@{:?} uncached {:?}@{:?}", a.size, a.location, b.size, b.location);
                }
            }
        }
    }

    /// The depth bench: nested grid and block columns measure their leaf a
    /// bounded number of times at depth 30 (the axis key must not bring
    /// back the per-level doubling).
    #[test]
    fn nested_grid_and_block_measure_the_leaf_a_bounded_number_of_times() {
        for display in [Display::Grid, Display::Block, Display::Flex] {
            let depth = 30usize;
            let mut e = Engine::new();
            e.resize(depth + 1);
            for i in 0..depth {
                e.set_style(i as u32, Style { display, flex_direction: FlexDirection::Column, ..Style::default() });
                e.set_children(i as u32, &[(i + 1) as u32]);
            }
            e.set_measured(depth as u32, true);
            let calls = std::cell::Cell::new(0u64);
            let mut measure = |_i: u32, _k: Size<Option<f32>>, _a: Size<AvailableSpace>| {
                calls.set(calls.get() + 1);
                LeafAnswer { size: Size { width: 10.0, height: 10.0 }, baseline: None }
            };
            e.compute(0, Size { width: AvailableSpace::Definite(400.0), height: AvailableSpace::MaxContent }, &mut measure);
            assert!(calls.get() <= 16, "{display:?} depth {depth}: {} measures", calls.get());
            assert_eq!(e.layout(depth as u32).size.height, 10.0);
        }
    }
}
