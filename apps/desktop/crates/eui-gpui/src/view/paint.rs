//! Building the element tree: one absolutely positioned div per placed node
//! at its frame relative to its parent's (scrolled) frame, the box from the
//! node's cached `PaintStyle` (animated by [`super::motion`]), the leaf
//! content inside, children nested in PAINT order; scroll containers clip,
//! translate their descendants by the core's offsets and draw scrollbars;
//! layers paint as surface-coordinate overlays (a scrim for modal ones),
//! the non-anchored ones moved into the region the host shows.

use std::rc::Rc;
use std::time::Instant;

use eui_core::layout_tree::{LayerClass, NodeKind};
use eui_core::surface::{Layer, PlacedNode};
use gpui_component::scroll::{Scrollbar, ScrollbarAxis};
use gpui::{canvas, div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Context, Div, ExternalPaths, Hsla, MouseButton, SharedString, Stateful, Window};
use serde_json::{json, Value};

use super::state::{a11y_current, a11y_description, a11y_hidden, a11y_label, authored_role, is_text_field, role_of, NodeFlags};
use super::SurfaceView;
use crate::extension::PaintContext;
use crate::host::PaintError;
use crate::measure::{display_text, text_chrome, Shaper};
use crate::paint::icons;
use crate::paint::markdown::{self, MdPaint, MdStyles, TextSpec};
use crate::paint::natives::{self, aligned, styled_box, LeafCx};
use crate::paint::parts::{part_visual, px_prop, spacing, theme_color};
use crate::paint::PaintStyle;
use crate::text;

/// #PERF-16: how far past a windowed List's viewport a row still builds
/// (an overflowing shadow or focus ring of the row at the edge).
const LIST_CULL_MARGIN: f32 = 16.0;

/// #EXP-2045: how soon a host's popup window draws again while something in
/// the surface moves (its enter, a hover's transition).
const HOSTED_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// The nearest clipping ancestor with rounded corners, in PAINTED surface
/// coordinates: descendants touching its corners round theirs to match
/// (gpui's content masks are rectangular).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radii: [f32; 4],
}

/// A child's corner radii after a rounded clipping ancestor: a corner that
/// lies inside the ancestor's rounded corner square takes the ancestor's
/// radius minus the inset (so an image flush with a card's corner clips).
pub fn inherit_radii(own: [f32; 4], (x, y, w, h): (f32, f32, f32, f32), clip: &Clip) -> [f32; 4] {
    let (l, t) = (x - clip.x, y - clip.y);
    let (r, b) = ((clip.x + clip.w) - (x + w), (clip.y + clip.h) - (y + h));
    let corner = |own: f32, cr: f32, dx: f32, dy: f32| {
        if cr <= 0.0 || dx >= cr || dy >= cr {
            own
        } else {
            own.max(cr - dx.max(dy).max(0.0))
        }
    };
    [corner(own[0], clip.radii[0], l, t), corner(own[1], clip.radii[1], r, t), corner(own[2], clip.radii[2], r, b), corner(own[3], clip.radii[3], l, b)]
}

/// Where a node's parent puts it: the parent's content origin (its frame
/// plus its scroll offset, surface coordinates), where that origin is
/// painted, and the rounded clip in force. `scale` (1 = none) is a
/// paint-only uniform scale of the whole subtree (NEW-77: a VoiceWave's
/// child): a node's local box is multiplied by it, then moved by `shift`
/// (the pivot's `c × (1 − scale)`; only the scaled subtree's root carries
/// one, its descendants sit relative to their scaled parent).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    pub origin: (f32, f32),
    pub abs: (f32, f32),
    pub clip: Option<Clip>,
    pub scale: f32,
    pub shift: (f32, f32),
    /// EXP-1644: the opacity a transparent ancestor handed down instead of
    /// fading its own element (see `paint_node`).
    pub dim: f32,
}

impl Place {
    pub(crate) fn at(origin: (f32, f32), abs: (f32, f32), clip: Option<Clip>) -> Place {
        Place { origin, abs, clip, scale: 1.0, shift: (0.0, 0.0), dim: 1.0 }
    }
}

/// #EDE-301: the focus recipe's input for a painted node (its own box at
/// the origin): the target (a destructive Button rings in `destructive`, a
/// selected Row root gets the active marker) and whether the keyboard
/// focused it.
pub fn focus_input(n: &PlacedNode, part_query: Option<&eui_core::theme::RecipeQuery>, keyboard_focus: bool, high_contrast: bool, rtl: bool, w: f32, h: f32, radius: f32) -> eui_core::focus::FocusInput {
    use eui_core::focus::{FocusFrame, FocusInput, FocusOrigin, FocusTarget};
    let row = part_query.filter(|q| q.component == "Row" && q.part == "root");
    let target = if row.is_some() {
        FocusTarget::Row
    } else if n.component == "Button" && n.part.is_none() && n.props.get("variant").and_then(Value::as_str) == Some("destructive") {
        FocusTarget::ButtonDestructive
    } else if n.component == "Button" {
        FocusTarget::Button
    } else {
        FocusTarget::Box
    };
    FocusInput {
        target,
        origin: keyboard_focus.then_some(FocusOrigin::Keyboard),
        selected: row.is_some_and(|q| q.props.get("selected").and_then(Value::as_bool) == Some(true)),
        high_contrast,
        rtl,
        frame: FocusFrame { x: 0.0, y: 0.0, width: w, height: h },
        radius,
    }
}

/// #EDE-301: what the painter draws for focus: the outline (outer edge,
/// relative to the box) and the active marker. The conformance runner
/// replays `fixtures/focus-ring.json` through it.
pub fn focus_decor(input: &eui_core::focus::FocusInput) -> (Option<eui_core::focus::FocusOutline>, Option<eui_core::focus::ActiveMarker>) {
    (eui_core::focus::focus_outline(input), eui_core::focus::active_marker(input))
}

fn rounded<E: Styled>(e: E, r: [f32; 4]) -> E {
    e.rounded_tl(px(r[0])).rounded_tr(px(r[1])).rounded_br(px(r[2])).rounded_bl(px(r[3]))
}

/// A box with an ink glyph dimmed to `dim` the way the web dims a layer
/// (group opacity): the fill and border keep `dim` as alpha, the ink is
/// pre-blended over `under` (the opaque background the box sits on) so no
/// fill shows through it. Without an opaque `under` it falls back to the
/// element opacity.
pub(crate) fn group_dim(mut style: PaintStyle, ink: Hsla, under: Option<Hsla>, dim: f32) -> (PaintStyle, Hsla) {
    if dim >= 1.0 {
        style.opacity = None;
        return (style, ink);
    }
    let Some(under) = under.filter(|c| c.a >= 0.999) else {
        style.opacity = Some(dim);
        return (style, ink);
    };
    // The ink as the web composites it: over the box's fill, then the
    // layer at `dim` over `under`.
    let face = style.bg.map_or(under, |fill| under.blend(fill));
    let inked = face.blend(ink);
    style.opacity = None;
    style.bg = style.bg.map(|c| c.opacity(dim));
    style.border_color = style.border_color.map(|c| c.opacity(dim));
    (style, under.blend(inked.opacity(dim)))
}

impl SurfaceView {
    fn now(&self) -> Instant {
        self.now_or_instant()
    }

    /// The style node `index` shows now (mid-transition when one runs; a
    /// ghost's slots are its own, so it shows its last style as is).
    pub(crate) fn shown_style(&self, index: u32) -> PaintStyle {
        let target = self.styles.get(index as usize).cloned().unwrap_or_default();
        if self.ghosting.get() {
            return target;
        }
        self.motion.style(index, &target, self.now())
    }

    /// genUI round 4: what a background picture shows until it painted:
    /// the theme's `Image/fallback` fill, else `muted`.
    fn picture_placeholder(&self) -> Option<Hsla> {
        let theme = self.surface.theme().cloned();
        let mode = self.surface.mode();
        let props = crate::paint::parts::part_props(theme.as_deref(), mode, "Image", "fallback", &serde_json::Map::new(), &[]);
        crate::paint::PaintStyle::from_visual(&eui_core::style::visual(&props, eui_core::style::BoxKind::Leaf)).bg.or_else(|| crate::paint::parts::theme_color(theme.as_deref(), mode, "muted"))
    }

    /// EXP-1555: an Image placeholder's surroundings: does an ancestor
    /// already paint a background (no second muted fill), and does a later
    /// sibling lay the Mosaic's "+N" over it (no glyph under the count)?
    fn image_surround(&self, n: &PlacedNode) -> natives::ImageSurround {
        let mut backdrop = false;
        let mut at = n.parent;
        while let Some(p) = at {
            if self.styles.get(p as usize).is_some_and(|s| s.bg.is_some_and(|c| c.a > 0.0) || s.gradient.is_some() || s.picture.is_some()) {
                backdrop = true;
                break;
            }
            at = self.cache.node(p).and_then(|x| x.parent);
        }
        // The Mosaic macro names the scrim `<tile id>.more` beside `<tile id>.image`.
        let covered = n.id.rsplit_once('.').and_then(|(tile, _)| self.cache.index_of(&format!("{tile}.more"))).and_then(|m| self.cache.node(m)).is_some_and(|m| !m.hidden);
        natives::ImageSurround { backdrop, covered }
    }

    /// The opaque background a node sits on: the nearest ancestor that
    /// paints a fill (`None` = a translucent or gradient one, or none).
    /// The opaque colour a node composites over: its ancestors' fills, a
    /// translucent one flattened over the next one out, down to the theme
    /// `background` (the surface's page). None under a gradient.
    fn backdrop_of(&self, n: &PlacedNode) -> Option<Hsla> {
        let mut fills = Vec::new();
        let mut at = n.parent;
        while let Some(p) = at {
            if let Some(s) = self.styles.get(p as usize) {
                if s.gradient.is_some() || s.picture.is_some() {
                    return None;
                }
                if let Some(bg) = s.bg.filter(|c| c.a > 0.0) {
                    fills.push(bg);
                    if bg.a >= 0.999 {
                        break;
                    }
                }
            }
            at = self.cache.node(p).and_then(|x| x.parent);
        }
        let base = match fills.last() {
            Some(bg) if bg.a >= 0.999 => fills.pop()?,
            _ => theme_color(self.surface.theme().map(|t| t.as_ref()), self.surface.mode(), "background")?,
        };
        Some(fills.into_iter().rev().fold(base, |under, fill| under.blend(fill)))
    }

    pub(crate) fn owner_props(&self, index: u32) -> serde_json::Map<String, Value> {
        let o = self.cache.owner_of(index);
        self.cache.node(o).map(|n| n.props.clone()).unwrap_or_default()
    }

    /// A built-in UI string (`catalog/strings.json` id) from the surface's
    /// table: the host's override, else the English default.
    pub(crate) fn builtin_string(&self, id: &str) -> String {
        self.surface.strings().get(id).cloned().or_else(|| eui_core::strings::default_string(id).map(str::to_string)).unwrap_or_else(|| id.to_string())
    }

    /// The states a measured leaf `id` paints its own parts with (a Slider
    /// thumb, a Switch thumb): the core's part states, the pointer's and
    /// the keyboard's, and the host's forced ones (#EXP-1781).
    pub fn leaf_states(&self, id: &str) -> Vec<String> {
        self.placed_nodes().iter().find(|n| n.id == id && !n.removed).map(|n| self.states_of(n)).unwrap_or_default()
    }

    fn states_of(&self, n: &PlacedNode) -> Vec<String> {
        let mut s = n.states.clone();
        s.extend(self.interaction.get(&n.id).copied().unwrap_or_default().states());
        // #EXP-1781: the host's forced states (a Slider thumb's focus).
        for f in self.surface.forced_states_of(&n.id) {
            if !s.contains(&f) {
                s.push(f);
            }
        }
        s
    }

    fn checked(&self, n: &PlacedNode) -> bool {
        n.states.iter().any(|s| s == "checked") || matches!(n.props.get("checked"), Some(Value::Bool(true)))
    }

    /// The toggled state a reader announces: round 8, a mixed Checkbox is
    /// `Mixed` whatever `checked` says (a11y.json: mixed wins).
    pub(crate) fn toggled(&self, n: &PlacedNode) -> gpui::Toggled {
        if is_mixed(n) {
            gpui::Toggled::Mixed
        } else if self.checked(n) {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        }
    }

    /// One node and its subtree (`None` = hidden).
    pub(crate) fn paint_node(&self, index: u32, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = index as usize;
        let n = self.cache.node(index)?;
        if n.hidden {
            // An animation restarts when the node shows again.
            if self.styles.get(index as usize).is_some_and(|s| s.animation.is_some()) {
                self.anim_start.borrow_mut().remove(self.cache.ids[index as usize].as_ref());
            }
            return None;
        }
        if let Some(t) = self.paint_trace.borrow_mut().as_mut() {
            t.push(index);
        }
        let mut style = self.shown_style(index);
        if style.invisible {
            // `visibility: hidden`: the box keeps its place, nothing paints.
            return None;
        }
        // #EXP-2685: a `display: none` box (a reveal Row's hidden gear and
        // Menus, one per sidebar row) builds no element at all: its zero
        // frame painted nothing, but every redraw paid for its subtree.
        if style.display_none {
            return None;
        }
        let target = self.frames.get(i).copied().unwrap_or_default();
        // #EXP-2685: a box going `display: none` (a reveal Row's control
        // the pointer left) snaps to its zero frame, as on the web: its
        // shrink would draw the glyph sliding out of the row.
        let origin = n.parent.and_then(|p| self.frames.get(p as usize)).map(|f| (f.x, f.y)).unwrap_or((0.0, 0.0));
        let f = if self.ghosting.get() { target } else { Some(self.motion.frame(index, target, origin, self.now())).filter(|f| *f == target || !self.in_display_none(index)).unwrap_or(target) };
        // Round 2 §2: a keyframe animation composes OUTSIDE the node's own
        // transform; opacity multiplies; a leaf scales about its centre; a
        // rotation turns an Icon's glyph (gpui rotates no other box).
        let anim = if self.ghosting.get() { None } else { self.animation_frame(index, &style, window, cx) };
        // Round 4 motion: a leaving ghost plays its exit instead.
        let anim = if n.exiting && !self.ghosting.get() { self.exit_frame(index, &style, window, cx).or(anim) } else { anim };
        if let Some(a) = &anim {
            style.opacity = Some(style.opacity.unwrap_or(1.0) * a.opacity as f32);
            style.transform.tx += a.translate_x as f32;
            style.transform.ty += a.translate_y as f32;
            style.transform.scale *= a.scale as f32;
            style.transform.rotate += a.rotate as f32;
        }
        // A host-driven entrance (`SurfaceView::set_entrance`).
        if !self.ghosting.get() && !self.surface.settings().reduced_motion {
            if let Some(entrance) = &self.entrance {
                let now = self.now();
                if let Some((opacity, ty)) = entrance.frame(self.cache.ids[i].as_ref(), now) {
                    style.opacity = Some(style.opacity.unwrap_or(1.0) * opacity);
                    style.transform.ty += ty;
                    window.request_animation_frame();
                }
            }
        }
        let tf = style.transform;
        let leaf = n.kind == NodeKind::Leaf;
        // EXP-1644: gpui fades an element by multiplying its opacity into
        // every primitive below it, not as one layer like CSS, so a dimmed
        // Button inside a dimmed Form drew its flattened label translucent
        // over its own fill (dimmed twice). A container that paints nothing
        // itself hands its opacity down instead: its descendants fade by the
        // TOTAL, and a Button flattens with it (`group_dim`).
        // EXP-1832: the dragged row of a List drag dims (its lifted copy,
        // painted as a ghost, does not).
        let lifted = if !self.ghosting.get() && self.list_paint.iter().any(|p| p.row == index) { eui_core::list_reorder::LIST_DRAG_DIM } else { 1.0 };
        let total = place.dim * style.opacity.unwrap_or(1.0) * lifted;
        let hand_down = !leaf && total < 1.0 && style.bg.is_none() && style.gradient.is_none() && style.picture.is_none() && style.shadows.is_empty() && !style.has_border() && anim.is_none() && n.component != "Extension" && n.component != "VoiceWave" && !self.scrolls.contains_key(&index);
        style.opacity = (!hand_down && total < 1.0).then_some(total);
        let child_dim = if hand_down { total } else { 1.0 };
        // Round 2 §2: `position: sticky` / a pinned section header moves by
        // the core's offset (inside its scroller's translation).
        let (sdx, sdy) = self.sticky.get(&index).copied().unwrap_or((0.0, 0.0));
        // Paint-only transform: the translate moves the box; a leaf's scale
        // grows it about its centre (containers keep their size).
        let (mut x, mut y, mut w, mut h) = (f.x - place.origin.0 + tf.tx + sdx, f.y - place.origin.1 + tf.ty + sdy, f.w, f.h);
        if leaf && (tf.scale - 1.0).abs() > 1e-3 && tf.scale > 0.0 {
            let (nw, nh) = (w * tf.scale, h * tf.scale);
            x -= (nw - w) / 2.0;
            y -= (nh - h) / 2.0;
            w = nw;
            h = nh;
        }
        // NEW-77: inside a scaled subtree (a VoiceWave's child) the box and
        // its insets, corners and type scale with it (paint only).
        let ps = place.scale;
        if (ps - 1.0).abs() > 1e-4 {
            x = x * ps + place.shift.0;
            y = y * ps + place.shift.1;
            w *= ps;
            h *= ps;
            style.radii = style.radii.map(|r| r * ps);
            style.border = style.border.map(|b| b * ps);
            style.padding = style.padding.map(|p| p * ps);
            style.gap *= ps;
            style.letter_spacing *= ps;
        }
        let abs = (place.abs.0 + x, place.abs.1 + y);
        let mut radii = style.radii.map(|r| r.min(w.min(h) / 2.0).max(0.0));
        if let Some(clip) = &place.clip {
            radii = inherit_radii(radii, (abs.0, abs.1, w, h), clip);
        }
        let id = self.cache.ids[i].clone();
        let mut el = div().id(id.clone()).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        // `native: true`: the platform control paints the part itself.
        // Round 8: gpui-component's checkbox has no mixed state, so a MIXED
        // box always paints the eUI look (the dash).
        let native = style.native && leaf && !is_mixed(n) && matches!((n.component.as_str(), n.part.as_deref()), ("Checkbox", Some("box" | "checkbox")));
        let mut style = if native { PaintStyle { bg: None, border: [0.0; 4], shadows: Vec::new(), gradient: None, picture: None, ..style } } else { style };
        // A dimmed (disabled) Button / Toggle fades as ONE layer on the web:
        // its label never shows its own fill through it. On an opaque
        // backdrop the dim is flattened (`group_dim`); elsewhere it stays the
        // element opacity. At 0 it paints nothing: flattened, a hidden ✕ showed
        // in the backdrop's colour on the tab drawn between them.
        let mut ink_override = None;
        if leaf && !native && style.gradient.is_none() && matches!(n.component.as_str(), "Button" | "Toggle") {
            if let (Some(o), Some(under)) = (style.opacity.filter(|o| *o > 0.0 && *o < 1.0), self.backdrop_of(n)) {
                let (flat, ink) = group_dim(style.clone(), self.inks.get(i).copied().unwrap_or(gpui::white()), Some(under), o);
                style = flat;
                ink_override = Some(ink);
            }
        }
        // A Skeleton leaf's fill is its pulse (`natives::skeleton`), not the box's.
        let pulses = leaf && n.component == "Skeleton";
        let inset_bg = style.padding_box && style.has_border();
        // #EXP-1876: a tailed box paints its fill and border as ONE outline
        // (`tail::tail_canvas`, under the children), never the box's own.
        let tail = style.tail.filter(|_| !pulses && !native);
        el = el.when_some(style.bg.filter(|_| !pulses && !inset_bg && tail.is_none()), |d, bg| d.bg(bg));
        el = rounded(el, radii);
        // #EXP-1629: a padding-box fill sits inside the border overlay.
        if let Some(bg) = style.bg.filter(|_| !pulses && inset_bg) {
            let [t, r, b, l] = style.border;
            let inner = [radii[0] - t.max(l), radii[1] - t.max(r), radii[2] - b.max(r), radii[3] - b.max(l)].map(|x| x.max(0.0));
            el = el.child(rounded(div().absolute().top(px(t)).left(px(l)).w(px((w - l - r).max(0.0))).h(px((h - t - b).max(0.0))).bg(bg), inner));
        }
        if !style.shadows.is_empty() {
            el = el.shadow(style.shadows.clone());
        }
        if let Some(o) = style.opacity {
            el = el.opacity(o);
        }
        if style.clip_x && style.clip_y {
            el = el.overflow_hidden();
        } else if style.clip_x {
            el = el.overflow_x_hidden();
        } else if style.clip_y {
            el = el.overflow_y_hidden();
        }
        if let Some(c) = style.color {
            el = el.text_color(c);
        }
        let ghost = self.ghosting.get();
        // EXP-1586: a ZoomableImage's view is its own a11y node and tab stop.
        if !ghost && n.component != "ZoomableImage" {
            el = self.accessible(el, n);
            if let Some(h) = self.focus_handles.get(&n.id) {
                el = el.track_focus(h);
            }
        }
        if !style.pointer_none && !ghost {
            el = self.interactive(el, index, n, &style, cx);
            if let Some(c) = style.cursor {
                el = el.cursor(c);
            }
        }
        // genUI round 4: the picture (+ its scrim) over the colour, then the
        // gradient (a radial one rasterised: `paint::background`).
        if let Some(p) = style.picture.as_ref().filter(|_| !pulses && tail.is_none()) {
            let placeholder = self.picture_placeholder();
            el = el.child(crate::paint::background::picture(p, w, h, radii, placeholder, self.host.as_ref(), window, cx));
        }
        if let Some(g) = &style.gradient {
            el = el.child(if g.centre.is_some() { crate::paint::background::radial(g, w, h, radii, window, cx) } else { gradient(g, w, h, radii) });
        }
        // The border paints over the background, under the children, and
        // never offsets them (an overlay, not gpui's box border).
        if let Some(t) = tail {
            let uniform = style.border.iter().copied().fold(0.0, f32::max);
            let border = style.border_color.filter(|_| style.has_border()).map(|c| (uniform, c));
            el = el.child(crate::paint::tail::tail_canvas(t, style.rtl == Some(true), radii, style.bg, border));
        } else if style.has_border() {
            let mut b = div().absolute().top_0().left_0().w(px(w)).h(px(h)).border_color(style.border_color.unwrap_or_default());
            b = b.border_t(px(style.border[0])).border_r(px(style.border[1])).border_b(px(style.border[2])).border_l(px(style.border[3]));
            if style.dashed {
                b = b.border_dashed();
            }
            el = el.child(rounded(b, radii));
        }
        if let Some(bounds) = self.debug_bounds.as_ref().filter(|_| !ghost) {
            let (map, key) = (bounds.clone(), n.id.clone());
            el = el.child(canvas(move |b, _, _| {
                map.borrow_mut().insert(key.clone(), b);
            }, |_, _, _, _| {}).absolute().size_full());
        }
        let ink = ink_override.unwrap_or_else(|| self.inks.get(i).copied().unwrap_or(gpui::white()));
        if n.component == "Extension" {
            if self.paint_blocked(n, cx) {
                return Some(el.into_any_element());
            }
            return Some(self.paint_extension(el, index, n, w, h, place, abs, window, cx));
        }
        if leaf && !self.paint_blocked(n, cx) {
            // A painter that panics (a prop it cannot paint) leaves an empty
            // box and reaches the host (`onPaintError`); the surface stays.
            let painted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.paint_leaf(index, n, &style, ink, w, h, radii, place.scale, window, cx)));
            match painted {
                Ok(Some(content)) => el = el.child(content),
                Ok(None) => {}
                Err(panic) => self.paint_failed(n, &panic_message(panic.as_ref()), cx),
            }
        }
        // Children: the content origin shifts by the scroll offset.
        let (sx, sy) = self.scrolls.get(&index).map(|s| (s.offset_x, s.offset_y)).unwrap_or((0.0, 0.0));
        let clip = if style.clips() && radii.iter().any(|r| *r > 0.0) && sx == 0.0 && sy == 0.0 { Some(Clip { x: abs.0, y: abs.1, w, h, radii }) } else if style.clips() { None } else { place.clip };
        // #EDE-65 lane O: an end-anchored List's short rows sit at its end.
        let slack = self.end_slack(index);
        let mut child_place = Place { origin: (f.x + sx, f.y + sy - slack), abs, clip, scale: ps, shift: (0.0, 0.0), dim: child_dim };
        let mut kids_shown = true;
        if n.component == "VoiceWave" && !leaf && natives::voice_wave_is_bars(&n.props) {
            // VAPP-162: the `bars` meter has no child (it stays in the tree,
            // laid out and unpainted).
            el = el.children(self.voice_wave(index, n, w, h, ink));
            kids_shown = false;
        } else if n.component == "VoiceWave" && !leaf {
            el = el.children(self.voice_wave(index, n, w, h, ink));
            // NEW-77 THE CHILD RULE: the core centres the one child at its
            // own size; it paints scaled about the wave's centre by
            // min(1, childSize / its longer edge), never up
            // (`voice_wave::child_box`); at `sm` it is built but dropped.
            use eui_core::voice_wave::{child_box, child_size, ChildSize};
            let edge = f.w.min(f.h).max(0.0) as f64;
            kids_shown = child_size(edge) > 0.0;
            if let Some(cf) = n.children.first().and_then(|c| self.frames.get(*c as usize)) {
                let s = child_box(edge, ChildSize { width: cf.w as f64, height: cf.h as f64 }).scale as f32;
                child_place.scale = ps * s;
                child_place.shift = (ps * f.w / 2.0 * (1.0 - s), ps * f.h / 2.0 * (1.0 - s));
            }
        }
        // The child is still built at `sm` (it is laid out and visible to the
        // core; the native suppresses it), its element dropped.
        let kids = self.children_elements(index, child_place, window, cx);
        let kids = if kids_shown { kids } else { Vec::new() };
        // A scroll container's viewport reaches the selectable text inside
        // (`markdown_selection::viewport_markers`: the drag auto-scroll's edge).
        if self.scrolls.contains_key(&index) && !kids.is_empty() {
            let (enter, leave) = crate::paint::markdown_selection::viewport_markers();
            el = el.child(enter).children(kids).child(leave);
        } else {
            el = el.children(kids);
        }
        // FEED-200: the trackpad pages a swipeable Tabs (`view/swipe.rs`):
        // its content's probe paints after the subtree, a node that pans
        // itself inside reports the pointer over it.
        if !ghost && !style.pointer_none {
            if self.is_swipe_content(index) {
                el = el.child(self.swipe_content_probe(index));
            } else if self.is_swipe_blocker(index) {
                el = el.child(self.swipe_blocker_probe(index));
            }
        }
        // The shimmer band sweeps OVER the content (the web's `::after`),
        // clipped to its own box; the node's children stay unclipped.
        if let (Some(band), Some(a)) = (anim.and_then(|a| a.band), style.animation.as_ref()) {
            el = el.child(self.shimmer_band(&a.name, band as f32, w, h, radii));
        }
        if let Some(s) = self.scrolls.get(&index).copied() {
            el = self.scroll_container(el, index, n, s, w, h, cx);
        }
        // #EXP-1629: a Select option's cursor is its fill, never a ring.
        let option = n.owner_component.as_deref() == Some("Select") && n.part.as_deref() == Some("item");
        // #EXP-2204: a JobGraph's focus is its keyboard node's `focus` look.
        let own_focus = matches!(n.component.as_str(), "JobGraph" | "Graph");
        // #EDE-301 (eui_core::focus, fixtures/focus-ring.json): a selected
        // Row's leading bar, separate from focus; then the keyboard focus
        // outline, 1 px of `ring` 1 px outside the box (more contrast: 2 px
        // of `foreground`). A forced focus covers the node's subtree; only a
        // focusable node of it rings (the web's rule).
        let theme = self.surface.theme().map(|t| t.as_ref());
        let keyboard_focus = self.interaction.get(&n.id).is_some_and(|s| s.focus_visible) || (super::state::is_focusable(n) && self.surface.forced_states_of(&n.id).iter().any(|f| f == "focus-visible"));
        let input = focus_input(n, self.surface.layout_node(index).and_then(|l| l.part_query.as_ref()), keyboard_focus, self.high_contrast(), style.rtl.unwrap_or(self.rtl), w, h, radii[0]);
        let (outline, marker) = focus_decor(&input);
        if let Some(m) = marker {
            let fill = theme_color(theme, self.surface.mode(), m.token).unwrap_or(ink);
            let bar = div().absolute().top_0().h(px(m.frame.height)).w(px(m.frame.width)).left(px(m.frame.x)).bg(fill);
            let r = radii;
            el = el.child(if input.rtl { bar.rounded_tr(px(r[1])).rounded_br(px(r[2])) } else { bar.rounded_tl(px(r[0])).rounded_bl(px(r[3])) });
        }
        if let Some(o) = outline.filter(|_| style.shadows.is_empty() && !option && !own_focus) {
            let ring = theme_color(theme, self.surface.mode(), o.token).unwrap_or(ink.opacity(0.5));
            let reach = o.frame.x.abs();
            let mut frame = div().absolute().top(px(-reach)).left(px(-reach)).w(px(o.frame.width)).h(px(o.frame.height)).border_color(ring);
            frame = if o.stroke_width >= 2.0 { frame.border_2() } else { frame.border_1() };
            el = el.child(rounded(frame, radii.map(|r| if r > 0.0 { r + reach } else { 0.0 })));
        }
        Some(el.into_any_element())
    }

    /// #EDE-301: the surface paints for more contrast (the focus outline
    /// thickens to the recipe's `CONTRAST_WIDTH` of `foreground`).
    pub(crate) fn high_contrast(&self) -> bool {
        let s = self.surface.settings();
        match s.contrast {
            eui_core::surface::ContrastSetting::High => true,
            eui_core::surface::ContrastSetting::Normal => false,
            eui_core::surface::ContrastSetting::System => s.system_high_contrast,
        }
    }

    /// The keyframe frame of an animated node now (`None` = not animated);
    /// asks for the next frame while it moves (reduced motion: the rest
    /// frame, never moving).
    fn animation_frame(&self, index: u32, style: &PaintStyle, window: &mut Window, cx: &mut Context<Self>) -> Option<eui_core::animation::AnimationFrame> {
        let a = style.animation.as_ref()?;
        let reduced = a.reduced || self.surface.settings().reduced_motion;
        let now = self.now();
        let id = self.cache.ids.get(index as usize)?.clone();
        let start = *self.anim_start.borrow_mut().entry(id.clone()).or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f64() * 1000.0;
        let frame = eui_core::animation::frame_with_timing(&a.name, &a.timing, elapsed, reduced)?;
        let total = eui_core::animation::total_ms(&a.timing);
        if !reduced && a.timing.delay_ms > 0.0 && elapsed < a.timing.delay_ms {
            // Round 4 motion: the enter waits (stagger + animationDelay) on
            // its first keyframe: one timer for its start, no frames.
            if self.delay_armed.borrow_mut().insert(id.clone()) {
                let wait = std::time::Duration::from_secs_f64((a.timing.delay_ms - elapsed).max(1.0) / 1000.0);
                let armed = id.clone();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |v, cx| {
                        v.delay_armed.borrow_mut().remove(&armed);
                        cx.notify();
                    });
                })
                .detach();
            }
        } else if !reduced && a.timing.duration_ms > 0.0 && elapsed < total {
            // #LOGS-3: a LOOP (a spinner's `spin`, a `pulse`) lives as long
            // as what it marks: on the shared stepped grid, not every frame.
            // A finite run (an entrance) keeps every frame.
            if total.is_infinite() {
                let _span = tracing::trace_span!("anim.step", id = "eui.loop").entered();
                crate::controls::repaint_on_next_step(&self.loop_armed_until, crate::controls::SMOOTH_STEP, window, cx);
            } else {
                window.request_animation_frame();
            }
        }
        Some(frame)
    }

    /// Round 4 motion: the exit frame of a leaving ghost (from when it began
    /// leaving); frames while it runs, then `Surface::finish_exit` on the
    /// next pass (its end frame holds until then).
    fn exit_frame(&self, index: u32, _style: &PaintStyle, window: &mut Window, cx: &mut Context<Self>) -> Option<eui_core::animation::AnimationFrame> {
        let a = self.styles.get(index as usize)?.exit.clone()?;
        let now = self.now();
        let id = self.cache.ids.get(index as usize)?.clone();
        let start = *self.exit_start.borrow_mut().entry(id.clone()).or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f64() * 1000.0;
        let frame = eui_core::animation::frame_with_timing(&a.name, &a.timing, elapsed, false)?;
        if elapsed < eui_core::animation::total_ms(&a.timing) {
            window.request_animation_frame();
        } else {
            let mut done = self.exits_done.borrow_mut();
            if !done.iter().any(|d| d == id.as_ref()) {
                done.push(id.to_string());
                cx.notify();
            }
        }
        Some(frame)
    }

    /// The shimmer band at `band` box widths (−1 → 1): the set's band colour
    /// (a theme colour) through its alpha stops.
    fn shimmer_band(&self, name: &str, band: f32, w: f32, h: f32, radii: [f32; 4]) -> AnyElement {
        let def = eui_core::animation::ANIMATIONS.get(name).and_then(|d| d.band.clone());
        let theme = self.surface.theme().cloned();
        let color = def
            .as_ref()
            .and_then(|b| b.color.strip_prefix("$color.").map(str::to_string))
            .and_then(|c| theme_color(theme.as_deref(), self.surface.mode(), &c))
            .unwrap_or(gpui::white());
        let peak = def.as_ref().and_then(|b| b.stops.iter().map(|s| s.alpha).reduce(f64::max)).unwrap_or(0.5) as f32;
        let edge = Hsla { a: 0.0, ..color };
        let mid = Hsla { a: color.a * peak, ..color };
        let half = w / 2.0;
        let left = div().absolute().top_0().h(px(h)).left(px(band * w)).w(px(half)).bg(linear_gradient(90.0, linear_color_stop(edge, 0.0), linear_color_stop(mid, 1.0)));
        let right = div().absolute().top_0().h(px(h)).left(px(band * w + half)).w(px(half)).bg(linear_gradient(90.0, linear_color_stop(mid, 0.0), linear_color_stop(edge, 1.0)));
        rounded(div().absolute().top_0().left_0().w(px(w)).h(px(h)).overflow_hidden(), radii).child(left).child(right).into_any_element()
    }

    /// A node's role, name and description (`None` = no a11y node).
    pub(crate) fn node_a11y(&self, n: &PlacedNode) -> Option<super::AccessibleInfo> {
        // Round 9 §5.1: `accessibility.hidden` covers the subtree.
        let mut above = n.parent;
        while let Some(p) = above.and_then(|p| self.cache.node(p)) {
            if a11y_hidden(p) {
                return None;
            }
            above = p.parent;
        }
        let parent = n.parent.and_then(|p| self.cache.node(p)).map(|p| p.component.as_str());
        let macro_root = self.cache.macro_root(n.index);
        let role = match authored_role(n) {
            Some(authored) => authored?,
            None => role_of(n, parent, macro_root)?,
        };
        // A macro root is labelled by its title (a Group described by its
        // footer), unless the author named it.
        let title = macro_root.and_then(|_| self.cache.macro_part_text(n.index, "title"));
        let footer = macro_root.filter(|m| m.name == "Group").and_then(|_| self.cache.macro_part_text(n.index, "footer"));
        // The core's `accessibility` defaults: a windowed item's place in the
        // whole list, a heading's level (a List section header = 3).
        let a = n.accessibility.as_ref();
        let count = |k: &str| a.and_then(|a| a.get(k)).and_then(Value::as_u64).map(|v| v as usize);
        let level = (role == gpui::Role::Heading).then(|| count("level").unwrap_or(3));
        let position = count("posInSet").zip(count("setSize"));
        Some(super::AccessibleInfo { role, label: a11y_label(n, self.surface.strings()).or(title), description: a11y_description(n).or(footer), level, position, live: n.live.clone().map(Into::into) })
    }

    /// The Composer's built-in button names: `(send or stop, attach)`.
    pub(crate) fn composer_labels(&self, n: &PlacedNode) -> (String, String) {
        let busy = n.props.get("busy").and_then(Value::as_bool) == Some(true);
        let submit = n.props.get("submitLabel").and_then(Value::as_str).filter(|s| !s.is_empty());
        let send = if busy { self.builtin_string("stop") } else { submit.map(str::to_string).unwrap_or_else(|| self.builtin_string("send")) };
        (send, self.builtin_string("browse"))
    }

    /// A Carousel dot's name (`pageOf`, 1-based).
    pub(crate) fn carousel_dot_label(&self, page: usize, total: usize) -> String {
        eui_core::strings::format_string(&self.builtin_string("pageOf"), json!({"page": page + 1, "total": total}).as_object().expect("object"))
    }

    /// Role, name, description and the part states a reader announces.
    fn accessible(&self, mut el: Stateful<Div>, n: &PlacedNode) -> Stateful<Div> {
        let Some(info) = self.node_a11y(n) else { return el };
        let role = info.role;
        let flags = NodeFlags::of(n);
        el = el.role(role);
        if let Some(label) = info.label {
            // #EDE-322: AccessKit names a label by its VALUE (AT-SPI,
            // `label_comes_from_value`): with the label alone every Text
            // read as an empty label.
            if role == gpui::Role::Label {
                el = el.aria_value(label.clone());
            }
            el = el.aria_label(label);
        }
        if let Some(d) = info.description {
            el = el.aria_description(d);
        }
        if let Some(l) = info.level {
            el = el.aria_level(l);
        }
        if let Some((at, of)) = info.position {
            el = el.aria_position_in_set(at).aria_size_of_set(of);
        }
        match role {
            gpui::Role::Tab | gpui::Role::ListBoxOption | gpui::Role::GridCell | gpui::Role::Row => el = el.aria_selected(flags.selected),
            gpui::Role::CheckBox | gpui::Role::Switch | gpui::Role::RadioButton | gpui::Role::MenuItemCheckBox => {
                el = el.aria_toggled(self.toggled(n));
            }
            gpui::Role::ComboBox | gpui::Role::DateInput => el = el.aria_expanded(flags.open),
            gpui::Role::Splitter => {
                let num = |k: &str| n.props.get(k).and_then(Value::as_f64);
                if let Some(v) = num("valueNow") {
                    el = el.aria_numeric_value(v);
                }
                el = el.aria_min_numeric_value(num("valueMin").unwrap_or(0.0)).aria_max_numeric_value(num("valueMax").unwrap_or(100.0));
                el = el.aria_orientation(if n.props.get("orientation").and_then(Value::as_str) == Some("horizontal") { gpui::Orientation::Horizontal } else { gpui::Orientation::Vertical });
            }
            gpui::Role::Slider => {
                let num = |k: &str| n.props.get(k).and_then(Value::as_f64);
                if let Some(v) = num("value") {
                    el = el.aria_numeric_value(v);
                }
                el = el.aria_min_numeric_value(num("min").unwrap_or(0.0)).aria_max_numeric_value(num("max").unwrap_or(100.0));
            }
            gpui::Role::Button if n.component == "Toggle" => {
                el = el.aria_toggled(if flags.selected || n.props.get("pressed").and_then(Value::as_bool) == Some(true) { gpui::Toggled::True } else { gpui::Toggled::False });
            }
            gpui::Role::Button if n.part.as_deref() == Some("trigger") => el = el.aria_expanded(flags.open),
            _ => {}
        }
        // #EXP-1629: the author's `accessibility.selected` / `.expanded`
        // (fixtures/a11y-states.json) win over the role's own.
        if let Some(selected) = super::state::a11y_state(n, "selected") {
            el = el.aria_selected(selected);
        }
        if let Some(expanded) = super::state::a11y_state(n, "expanded") {
            el = el.aria_expanded(expanded);
        }
        // EXP-1495: `current` (the active Outline row, the current Carousel
        // thumbnail) reads as selected; AccessKit has no aria-current.
        if a11y_current(n) && !matches!(role, gpui::Role::Tab | gpui::Role::ListBoxOption | gpui::Role::GridCell | gpui::Role::Row) {
            el = el.aria_selected(true);
        }
        el
    }

    fn children_elements(&self, index: u32, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(n) = self.cache.node(index) else { return Vec::new() };
        let layer = n.layer;
        let mut out = Vec::with_capacity(n.children.len());
        let mut members = Vec::new();
        let pins = n.children.iter().any(|c| self.sticky.contains_key(c));
        let window_band = self.code_block_window(index, n);
        let cull = self.list_cull_band(index);
        let keep = if cull.is_some() { self.cull_keepers(index) } else { Vec::new() };
        for &c in &n.children {
            let Some(child) = self.cache.node(c) else { continue };
            if child.hidden || child.layer != layer {
                continue;
            }
            // #PERF-16: a windowed List that scrolls itself builds only the
            // rows its viewport (± a shadow margin) shows; the core's
            // overscan rows stay laid out, unbuilt.
            if let Some((lo, hi, horizontal)) = cull {
                let f = self.frames.get(c as usize).copied().unwrap_or_default();
                let (a, b) = if horizontal { (f.x, f.x + f.w) } else { (f.y, f.y + f.h) };
                if (b < lo || a > hi) && !self.sticky.contains_key(&c) && !keep.contains(&c) {
                    continue;
                }
            }
            // #EXP-2204 §6: a self-scrolling CodeBlock past `windowThreshold`
            // lines builds only the lines in view ± `windowOverscan`.
            if let Some((top, bottom)) = window_band {
                let f = self.frames.get(c as usize).copied().unwrap_or_default();
                if f.y + f.h < top || f.y > bottom {
                    continue;
                }
            }
            let Some(el) = self.paint_node(c, place, window, cx) else { continue };
            if pins {
                // Element (= AccessKit) order stays the DOM order; the pinned
                // child paints on top of the siblings scrolling under it.
                let f = self.frames.get(c as usize).copied().unwrap_or_default();
                let (dx, dy) = self.sticky.get(&c).copied().unwrap_or((0.0, 0.0));
                let rect = gpui::Bounds::new(gpui::point(px(f.x - place.origin.0 + dx), px(f.y - place.origin.1 + dy)), gpui::size(px(f.w), px(f.h)));
                members.push(super::pinned::Member { element: el, rect, pinned: self.sticky.contains_key(&c) });
            } else {
                out.push(el);
            }
        }
        if !members.is_empty() {
            out.push(super::pinned::PinnedStack::new(members).into_any_element());
        }
        out
    }

    /// #PERF-16: the band (surface space, unscrolled, on the list's axis)
    /// a windowed List that scrolls itself builds its rows in: its viewport
    /// ± `LIST_CULL_MARGIN` (`None` = build every row).
    fn list_cull_band(&self, index: u32) -> Option<(f32, f32, bool)> {
        let l = self.lists.get(&index).filter(|l| l.windowed)?;
        let s = self.scrolls.get(&index)?;
        let f = self.frames.get(index as usize).copied().unwrap_or_default();
        // Children paint at `offset - end slack` (an end-anchored List).
        let slack = if l.horizontal { 0.0 } else { self.end_slack(index) };
        let (start, size, offset) = if l.horizontal { (f.x, f.w, s.offset_x) } else { (f.y - slack, f.h, s.offset_y) };
        let lo = start + offset - LIST_CULL_MARGIN;
        Some((lo, lo + size + 2.0 * LIST_CULL_MARGIN, l.horizontal))
    }

    /// The children of `index` a cull never drops: the one holding the
    /// focused node, a dragged row's.
    fn cull_keepers(&self, index: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let starts = self.focused.into_iter().chain(self.list_paint.iter().map(|p| p.row));
        for start in starts {
            let mut at = Some(start);
            while let Some(i) = at {
                let Some(n) = self.cache.node(i) else { break };
                if n.parent == Some(index) {
                    out.push(i);
                    break;
                }
                at = n.parent;
            }
        }
        out
    }

    /// #EXP-2204 §6: the band of frame y a CodeBlock `body` builds lines in
    /// (`None` = every line): its viewport ± `windowOverscan` lines, only
    /// when it scrolls itself vertically, holds more than
    /// `windowThreshold` lines and does not wrap (uniform line heights).
    fn code_block_window(&self, index: u32, n: &PlacedNode) -> Option<(f32, f32)> {
        if n.owner_component.as_deref() != Some("CodeBlock") || n.part.as_deref() != Some("body") || n.children.len() <= eui_core::list::WINDOW_THRESHOLD {
            return None;
        }
        let s = self.scrolls.get(&index).filter(|s| s.scroll_y)?;
        let wraps = n.owner.as_deref().and_then(|o| self.cache.index_of(o)).and_then(|i| self.cache.node(i)).is_some_and(|o| o.props.get("wrap").and_then(Value::as_bool) == Some(true));
        if wraps {
            return None;
        }
        let f = self.frames.get(index as usize).copied().unwrap_or_default();
        let line = n.children.first().and_then(|c| self.frames.get(*c as usize)).map(|c| c.h).filter(|h| *h > 0.0).unwrap_or(20.0); // #EXP-2421: the theme's `type.lineHeight.sm` (14 / 20), not 22.75
        let over = eui_core::list::DEFAULT_OVERSCAN as f32 * line;
        // Child frames are in the surface's space, unscrolled.
        let top = f.y + s.offset_y - over;
        Some((top, top + f.h + 2.0 * over))
    }

    /// The CodeBlock lines built in the last frame's window (tests).
    pub fn code_block_built_lines(&self, id: &str) -> Option<usize> {
        let body = self.cache.nodes.iter().find(|m| !m.removed && m.owner.as_deref() == Some(id) && m.part.as_deref() == Some("body"))?;
        match self.code_block_window(body.index, body) {
            None => Some(body.children.len()),
            Some((top, bottom)) => Some(body.children.iter().filter(|c| self.frames.get(**c as usize).is_some_and(|f| !(f.y + f.h < top || f.y > bottom))).count()),
        }
    }

    /// A scroll container: wheel / trackpad scroll the core's offset (a
    /// scroll at an edge chains to the host), the IDE's overlay scrollbar
    /// shows the position and drags.
    #[allow(clippy::too_many_arguments)]
    fn scroll_container(&self, mut el: Stateful<Div>, index: u32, n: &PlacedNode, s: eui_core::surface::ScrollOutput, w: f32, h: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let overflows_y = s.scroll_y && s.content_height > h + 0.5;
        let overflows_x = s.scroll_x && s.content_width > w + 0.5;
        if !overflows_x && !overflows_y {
            return el;
        }
        let id = n.id.clone();
        el = el.on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _window, cx| this.wheel(index, &id, ev, cx)));
        // #EXP-1629: the IDE's own scrollbar over the container
        // (`view/scrollbar.rs`), fed the core's offset.
        let handle = self.scrollbars.borrow_mut().entry(n.id.clone()).or_default().clone();
        handle.sync(index, (s.offset_x, s.offset_y), (s.content_width, s.content_height));
        // #EXP-2348: the bar's strip claims every press under it while it
        // shows; a small control reaching into it (the sidebar's Teams `+`)
        // keeps its press: the bar steps aside while the pointer is on one.
        if !handle.dragging() && self.control_under_bar(index) {
            return el;
        }
        let axis = match (overflows_x, overflows_y) {
            (true, true) => ScrollbarAxis::Both,
            (true, false) => ScrollbarAxis::Horizontal,
            _ => ScrollbarAxis::Vertical,
        };
        el.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(Scrollbar::new(&handle).id(SharedString::from(format!("{}.scrollbar", n.id))).axis(axis).viewport_from_layout()),
        )
    }

    /// #EXP-2348: the pointer rests on a pressable control inside scroll
    /// container `index` that reaches into its overlay scrollbar's strip
    /// (the container's end edge, [`Scrollbar::width`] wide) and is a
    /// control, not a row: narrower than half the container.
    fn control_under_bar(&self, index: u32) -> bool {
        let Some(f) = self.frames.get(index as usize).copied() else { return false };
        let strip = f.x + f.w - f32::from(Scrollbar::width());
        self.interaction.iter().any(|(id, s)| {
            if !s.hover {
                return false;
            }
            let Some(i) = self.cache.index_of(id) else { return false };
            let (Some(n), Some(c)) = (self.cache.nodes.get(i as usize), self.frames.get(i as usize)) else { return false };
            if !n.pressable || c.x + c.w <= strip || c.w >= f.w / 2.0 {
                return false;
            }
            let mut at = n.parent;
            while let Some(p) = at {
                if p == index {
                    return true;
                }
                at = self.cache.nodes.get(p as usize).and_then(|n| n.parent);
            }
            false
        })
    }

    /// Pointer / hover handlers of a node.
    fn interactive(&self, mut el: Stateful<Div>, index: u32, n: &PlacedNode, style: &PaintStyle, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = n.id.clone();
        let owner = n.owner_component.as_deref().unwrap_or("");
        // A context Menu opens at the pointer (right click on anything in it).
        if eui_core::layout_tree::is_context_menu(&n.component, &n.props) {
            el = el.on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.context_menu(index, ev.position, cx);
            }));
        }
        // A Box's `auxPress` (middle on press, right on release, as
        // Cinnamon's tray does) and `scroll` (one event per wheel step, a
        // touchpad's pixels in steps of [`WHEEL_STEP_PX`]).
        let (aux, wheel) = self.cache.pointer_fires.get(index as usize).copied().unwrap_or((false, false));
        if aux {
            el = el
                .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.fire(index, "auxPress", Some(json!({"button": "middle"})), cx);
                }))
                .on_mouse_up(MouseButton::Right, cx.listener(move |this, _: &gpui::MouseUpEvent, _, cx| {
                    cx.stop_propagation();
                    this.fire(index, "auxPress", Some(json!({"button": "right"})), cx);
                }));
        }
        if wheel {
            el = el.on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                for direction in this.wheel_steps(index, ev) {
                    this.fire(index, "scroll", Some(json!({"direction": direction})), cx);
                }
            }));
        }
        // #EXP-1629: a KeyRecorder's field, while it records: modifier
        // changes and mouse buttons 3-5 over it go to `record`.
        if self.key_recorder_field(index).is_some() {
            el = el
                .on_any_mouse_down(cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    if this.record_mouse(ev.button, &ev.modifiers, cx) {
                        cx.stop_propagation();
                    }
                }))
                .on_modifiers_changed(cx.listener(|this, ev: &gpui::ModifiersChangedEvent, _, cx| {
                    if this.record_modifiers(&ev.modifiers, cx) {
                        cx.stop_propagation();
                    }
                }));
        }
        // FileUpload: OS file drops (the `dragover` state while over it).
        if owner == "FileUpload" && n.part.as_deref() == Some("dropzone") {
            let (drop_id, move_id) = (id.clone(), id.clone());
            el = el
                .on_drag_move::<ExternalPaths>(cx.listener(move |this, ev: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                    let inside = ev.bounds.contains(&ev.event.position);
                    if this.set_interaction(&move_id, |s| s.dragover = inside) {
                        cx.notify();
                    }
                }))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.set_interaction(&drop_id, |s| s.dragover = false);
                    this.files_dropped(&drop_id, paths.paths().to_vec(), cx);
                }));
        }
        // #EXP-2253 (composerDrop): a Composer with `attachments` takes OS
        // file drops on its card: its root reports `dragover` while a drag
        // carrying files hovers it; a drop attaches every file.
        if n.component == "Composer" && n.part.is_none() && n.props.get("attachments").and_then(Value::as_bool) == Some(true) {
            let (drop_id, move_id) = (id.clone(), id.clone());
            el = el
                .on_drag_move::<ExternalPaths>(cx.listener(move |this, ev: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                    let inside = ev.bounds.contains(&ev.event.position) && !ev.drag(cx).paths().is_empty();
                    if this.set_interaction(&move_id, |s| s.dragover = inside) {
                        cx.notify();
                    }
                }))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.composer_drop(&drop_id, paths.paths().to_vec(), cx);
                    cx.notify();
                }));
            // The drag left the window (or ended elsewhere): no move says so.
            if !cx.has_active_drag() && self.interaction.get(&id).is_some_and(|s| s.dragover) {
                let (view, stale) = (cx.entity().downgrade(), id.clone());
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.set_interaction(&stale, |s| s.dragover = false) {
                            cx.notify();
                        }
                    });
                });
            }
        }
        // A trigger that opens on hover (Tooltip, a hover Popover): its hover
        // styles at once, the core opens it after the platform delay
        // (`trigger_hover`, #EXP-2555).
        if n.trigger_for.as_deref().is_some_and(|t| self.opens_on_hover(t)) {
            let hid = id.clone();
            el = el.on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                this.hover(&hid, *hovered, cx);
                if !hovered {
                    this.pointer_left(&hid, window);
                }
            }));
        }
        // Round 2 §1: a Resizable handle drags from an 8 px hit area centred
        // on its hairline; the core resizes from the sizes at the start.
        if owner == "Resizable" && n.part.as_deref() == Some("handle") {
            let vertical = n.props.get("orientation").and_then(Value::as_str) == Some("horizontal");
            let hit = n.props.get("hit").and_then(Value::as_f64).unwrap_or(eui_core::layout::RESIZE_HANDLE_HIT) as f32;
            let f = self.frames.get(index as usize).copied().unwrap_or_default();
            let cursor = if vertical { gpui::CursorStyle::ResizeRow } else { gpui::CursorStyle::ResizeColumn };
            let down_id = id.clone();
            let area = div().id(SharedString::from(format!("{id}.hit"))).absolute().cursor(cursor).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let p = if vertical { f32::from(ev.position.y) } else { f32::from(ev.position.x) };
                    this.resize_start(&down_id, vertical, p, window, cx);
                }),
            );
            let area = if vertical { area.left_0().w(px(f.w)).top(px((f.h - hit) / 2.0)).h(px(hit)) } else { area.top_0().h(px(f.h)).left(px((f.w - hit) / 2.0)).w(px(hit)) };
            // The hit area (it covers the hairline) owns the hover state.
            let hid = id.clone();
            let area = area.on_hover(cx.listener(move |this, h: &bool, _, cx| this.hover(&hid, *h, cx)));
            return el.child(area);
        }
        let is_slider = n.component == "Slider" && n.part.as_deref() == Some("track");
        if is_slider {
            let (down_id, probe_id) = (id.clone(), id.clone());
            let bounds = self.slider_bounds.clone();
            return el
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.drag_start(&down_id, f32::from(ev.position.x), cx)
                    }),
                )
                .child(
                    canvas(
                        move |b, _, _| {
                            bounds.borrow_mut().insert(probe_id.clone(), b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                );
        }
        // A Drawer's handle (or its sheet) drags toward its edge to dismiss;
        // #EXP-2460: so does a Menu presented as a bottom sheet (its layer's
        // kind is the Drawer's).
        let sheet_menu = owner == "Menu" && n.owner.as_deref().is_some_and(|o| self.layers.iter().any(|l| l.owner == o && l.kind == "Drawer"));
        if (owner == "Drawer" || sheet_menu) && matches!(n.part.as_deref(), Some("handle" | "content")) {
            let root = if n.part.as_deref() == Some("content") { Some(index) } else { n.owner.as_deref().and_then(|o| self.layers.iter().find(|l| l.owner == o)).map(|l| l.root) };
            if let Some(root) = root {
                el = el.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| this.sheet_drag_start(root, ev.position, cx)));
            }
        }
        let toast_root = owner == "Toast" && n.part.as_deref() == Some("root");
        let motion = n.component == "Motion" && n.part.is_none();
        // #EDE-65: a Box's `on.hover` fires on entering, like Motion's.
        let box_hover = self.cache.hover_fires.get(index as usize).copied().unwrap_or(false);
        let hoverable = motion || box_hover || n.pressable || self.cache.hover_styled.get(index as usize).copied().unwrap_or(false) || is_text_field(n) || toast_root || style.transition.is_some();
        if hoverable && n.trigger_for.as_deref().is_none_or(|t| !self.opens_on_hover(t)) {
            let hid = id.clone();
            let toast = toast_root.then(|| n.owner.clone()).flatten();
            el = el.on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                // gpui may repeat a hover: only a real enter fires.
                let entered = *hovered && !this.interaction.get(&hid).is_some_and(|s| s.hover);
                this.hover(&hid, *hovered, cx);
                if *hovered {
                    this.select_hover_focus(&hid, window, cx);
                }
                if box_hover && entered {
                    if let Some(i) = this.cache.index_of(&hid) {
                        this.fire(i, "hover", None, cx);
                    }
                }
                if motion {
                    this.motion_hover(&hid, *hovered, cx);
                }
                if let Some(t) = &toast {
                    this.toast_hovered(t, *hovered, window, cx);
                }
            }));
        }
        // VAPP-162 (§9): a `hold` Button feeds the core's hold machine (its
        // `pressed` state is the core's, never the view's): pointer down
        // starts it; the window then follows the pointer (`holding`) for
        // the slop and the release. Its painted box is probed for the
        // pointer's local coordinates.
        if n.pressable && super::events::is_hold_button(n) {
            let (down, probe) = (id.clone(), id);
            let bounds = self.hold_bounds.clone();
            return el
                .when(style.cursor.is_none(), |d| d.cursor_pointer())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.keyboard = false;
                        let (x, y) = this.hold_point(&down, ev.position);
                        this.hold_input(index, eui_core::hold::HoldInput::PointerDown { x, y }, cx);
                    }),
                )
                .child(
                    canvas(
                        move |b, _, _| {
                            bounds.borrow_mut().insert(probe.clone(), b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                );
        }
        // EXP-1605: a Motion without `on.press` still feeds its state
        // machine pointer down / up / click (a pressable one through press).
        if motion && !n.pressable {
            let (down, up) = (id.clone(), id.clone());
            el = el
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| this.motion_pointer(&down, true, false, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| this.motion_pointer(&up, false, true, cx)));
        }
        // VAPP-279: a strip tab's press may become a reorder drag.
        let strip_tab = n.pressable && self.is_strip_tab(index);
        // EXP-1832: a press inside a reorderable List's row may become its
        // drag (a field keeps its own pointer).
        let reorder = !is_text_field(n) && (n.pressable || self.is_list_reorder_row(index)) && self.surface.list_reorder_row(index).is_some();
        if reorder && !n.pressable {
            el = el.on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, _| this.list_drag_down(index, ev.position)));
        }
        if n.pressable && !is_text_field(n) {
            let (down, up, out) = (id.clone(), id.clone(), id);
            el = el
                .when(style.cursor.is_none(), |d| d.cursor_pointer())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        // #EDE-65 lane O: a press on the host's window-selectable
                        // text is the text's too: the pressable takes it without
                        // stopping it, so the window's selection begins under it
                        // (a gpui `on_click` over selectable text, as the IDE's
                        // own views do); an outer pressable leaves it.
                        if ev.click_count == 1 && this.host_window_selection(cx) && gpui_base::TextSelection::is_selectable_at(ev.position, window, cx) {
                            if this.text_press == Some(ev.position) {
                                return;
                            }
                            this.text_press = Some(ev.position);
                        } else {
                            cx.stop_propagation();
                        }
                        if strip_tab {
                            this.tab_drag_down(&down, f32::from(ev.position.x));
                        }
                        if reorder {
                            this.list_drag_down(index, ev.position);
                        }
                        this.press_down(&down, window, cx)
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        // A sweep across the text selected it: no press.
                        if this.text_press.take().is_some() && this.pressed.as_deref() == Some(up.as_str()) && gpui_base::TextSelection::has_selection(window, cx) {
                            this.press_cancel(&up, cx);
                            return;
                        }
                        if this.pressed.as_deref() == Some(up.as_str()) {
                            cx.stop_propagation();
                        }
                        this.press_up(&up, window, cx)
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.text_press = None;
                        this.press_cancel(&out, cx)
                    }),
                );
        }
        el
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_extension(&self, el: Stateful<Div>, index: u32, n: &PlacedNode, w: f32, h: f32, place: Place, abs: (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = self.frames.get(index as usize).copied().unwrap_or_default();
        let children = self.children_elements(index, Place { origin: (f.x, f.y), abs, clip: place.clip, scale: place.scale, shift: (0.0, 0.0), dim: 1.0 }, window, cx);
        let kind = n.extension_kind.clone().unwrap_or_default();
        let Some(painter) = self.painters.get(&kind).cloned() else {
            // No painter registered: the placeholder note, children kept.
            let ink = self.inks.get(index as usize).copied().unwrap_or(gpui::white());
            return el.child(div().absolute().size_full().flex().items_center().justify_center().text_size(px(12.0)).text_color(ink.opacity(0.6)).child(SharedString::from(kind))).children(children).into_any_element();
        };
        let Some(visual) = self.surface.visual(index).cloned() else { return el.children(children).into_any_element() };
        let text_style = self.texts.get(index as usize).cloned().unwrap_or_default();
        let theme = self.surface.theme().cloned();
        let this = self.this.clone();
        let ctx = PaintContext {
            node: n,
            visual: &visual,
            text_style: &text_style,
            width: w,
            height: h,
            children,
            theme: theme.as_ref(),
            mode: self.surface.mode(),
            emit: Box::new(move |event, payload, window, cx| {
                if let Some(this) = this.upgrade() {
                    let event = event.to_string();
                    this.update(cx, |this, cx| this.fire(index, &event, payload, cx));
                    let _ = window;
                }
            }),
        };
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| painter.paint(ctx, window, cx))) {
            Ok(painted) => el.child(painted).into_any_element(),
            Err(panic) => {
                self.paint_failed(n, &panic_message(panic.as_ref()), cx);
                el.into_any_element()
            }
        }
    }

    /// A Video / AudioPlayer press: its policed `src` to the system player
    /// (`media::play`); `None` when the media policy denies it (inert).
    fn media_play(&self, n: &PlacedNode, fallback: &'static str) -> natives::MediaPlay {
        self.media_play_src(n.props.get("src").and_then(Value::as_str).unwrap_or("").to_string(), fallback)
    }

    fn media_play_src(&self, src: String, fallback: &'static str) -> natives::MediaPlay {
        crate::media::handoff(self.host.as_ref(), &src)?;
        let host = self.host.clone();
        Some(Rc::new(move |cx: &mut gpui::App| crate::media::play(host.clone(), &src, fallback, cx)))
    }

    /// #FEED-323: an AudioPlayer's press, seek and state. With the `audio`
    /// feature it plays INLINE (`crate::audio`: the policed request streamed
    /// with its headers, decoded, the default output), keyed by the node and
    /// its src; without it the press hands the src to the system player.
    fn audio_controls(&self, id: &str, props: &serde_json::Map<String, Value>) -> natives::AudioControls {
        let src = props.get("src").and_then(Value::as_str).unwrap_or("").to_string();
        let start_ms = props.get("startMs").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0);
        let failed_label = self.builtin_string("mediaFailed");
        #[cfg(feature = "audio")]
        {
            let given = props.get("durationMs").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).map(|v| v as u64);
            let key = format!("{id}\u{1f}{src}");
            let allowed = crate::media::handoff(self.host.as_ref(), &src).is_some();
            let state = crate::audio::snapshot(&key).map(|s| natives::AudioState {
                playing: s.playing,
                opening: s.opening,
                position_ms: s.position_ms as f64,
                duration_ms: s.duration_ms.map(|d| d as f64),
                failed: s.failed,
            });
            let host = self.host.clone();
            let k = key.clone();
            let press = allowed.then(|| {
                Rc::new(move |cx: &mut gpui::App| {
                    crate::audio::toggle(&k, || crate::media::audio_source(host.as_ref(), &src), start_ms as u64);
                    crate::audio::refresh(cx);
                }) as Rc<dyn Fn(&mut gpui::App)>
            });
            let seek = allowed.then(|| {
                Rc::new(move |fraction: f32, cx: &mut gpui::App| {
                    crate::audio::seek(&key, fraction, given);
                    cx.refresh_windows();
                }) as Rc<dyn Fn(f32, &mut gpui::App)>
            });
            natives::AudioControls { press, seek, state, start_ms, failed_label }
        }
        #[cfg(not(feature = "audio"))]
        {
            let _ = id;
            natives::AudioControls { press: self.media_play_src(src, "m4a"), seek: None, state: None, start_ms, failed_label }
        }
    }

    /// #EXP-1947: an Image / ZoomableImage the host's
    /// [`crate::host::HostPlugin::image_source`] refuses: its stand-in text
    /// and, for a link, the press (the URL policy and the host's opener).
    /// `None` = it loads.
    pub(crate) fn image_stand_in(&self, n: &PlacedNode) -> Option<(String, Option<Rc<dyn Fn(&mut gpui::App)>>)> {
        let prop = |key: &str| n.props.get(key).and_then(Value::as_str).unwrap_or("");
        // An empty src keeps the catalog's empty-image look (the web's
        // `imageSourceOf`: no src, no question).
        if prop("src").is_empty() {
            return None;
        }
        // genUI round 4 (catalog/host.json media.map): a `map:` src the
        // host's `resolve_url` does not resolve paints nothing.
        if prop("src").starts_with("map:") && { let resolved = self.host.resolve_url(prop("src")); resolved.is_empty() || resolved.starts_with("map:") } {
            return Some((String::new(), None));
        }
        match self.host.image_source(prop("src"), prop("alt"))? {
            crate::host::ImageSourceVerdict::Load => None,
            crate::host::ImageSourceVerdict::Text(text) => Some((text, None)),
            crate::host::ImageSourceVerdict::Link { href, text } => {
                let host = self.host.clone();
                Some((text, Some(Rc::new(move |cx: &mut gpui::App| host.open_url(&href, cx)) as Rc<dyn Fn(&mut gpui::App)>)))
            }
        }
    }

    /// #EXP-1947: a content picture under the host's image menu once it
    /// rendered (unchanged when the host has none).
    fn with_image_menu(&self, n: &PlacedNode, picture: AnyElement, cx: &mut gpui::App) -> AnyElement {
        if !self.host.has_image_menu(cx) {
            return picture;
        }
        let prop = |key: &str| n.props.get(key).and_then(Value::as_str).unwrap_or("");
        crate::image_menu::with_image_menu(self.host.clone(), SharedString::from(format!("{}.picture", n.id)), prop("src"), prop("alt"), picture)
    }

    /// Did `n`'s painter fail on these very props? Then it stays an empty
    /// box. Changed props forget the failure (here and the host's dedupe:
    /// [`HostPlugin::on_paint_retry`]) and paint again.
    pub(crate) fn paint_blocked(&self, n: &PlacedNode, cx: &mut gpui::App) -> bool {
        let mut failed = self.failed_paints.borrow_mut();
        let Some(&hash) = failed.get(&n.id) else { return false };
        if hash == props_hash(n) {
            return true;
        }
        failed.remove(&n.id);
        let (host, surface_id, component_id) = (self.host.clone(), self.surface.id.clone(), n.id.clone());
        cx.defer(move |cx| host.on_paint_retry(&surface_id, &component_id, cx));
        false
    }

    /// `onPaintError` (`catalog/host.json` paint), deferred out of render;
    /// the node is remembered with its props ([`Self::paint_blocked`]).
    pub(crate) fn paint_failed(&self, n: &PlacedNode, why: &str, cx: &mut gpui::App) {
        self.failed_paints.borrow_mut().insert(n.id.clone(), props_hash(n));
        let host = self.host.clone();
        let error = PaintError { surface_id: self.surface.id.clone(), component_id: n.id.clone(), message: format!("{} failed to paint: {why}", n.component) };
        cx.defer(move |cx| host.on_paint_error(&error, cx));
    }

    /// The content of a measured leaf.
    #[allow(clippy::too_many_arguments)]
    fn paint_leaf(&self, index: u32, n: &PlacedNode, style: &PaintStyle, ink: Hsla, w: f32, h: f32, radii: [f32; 4], scale: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = index as usize;
        let theme = self.surface.theme().cloned();
        // FEED-316: a control drawn inside another owner (a Menu `switch`
        // entry's compact track) paints its parts under its OWN props.
        let owner_props = if n.component == "Switch" && n.owner_component.as_deref() != Some("Switch") { n.props.clone() } else { self.owner_props(index) };
        let states = self.states_of(n);
        let mut text_style = self.texts.get(i).cloned().unwrap_or_default();
        if (scale - 1.0).abs() > 1e-4 {
            text_style.font_size *= scale;
            text_style.line_height *= scale;
            text_style.letter_spacing = text_style.letter_spacing.map(|l| l * scale);
        }
        let lcx = LeafCx {
            node: n,
            w,
            h,
            style,
            ink,
            text_style: &text_style,
            font: self.node_fonts.get(i).cloned().unwrap_or_else(|| self.default_font()),
            theme: theme.as_deref(),
            mode: self.surface.mode(),
            host: self.host.as_ref(),
            states: &states,
            owner_props: &owner_props,
            rtl: style.rtl.unwrap_or(self.rtl),
            reduced_motion: self.surface.settings().reduced_motion,
            shimmer: self.text_shimmer(index, n, style, ink, window, cx),
            radii,
            formatter: self.surface.formatter().as_ref(),
            scale,
        };
        let part = n.part.as_deref();
        Some(match (n.component.as_str(), part) {
            // An exiting layer's field paints its text (the live input
            // belongs to the open surface).
            _ if is_text_field(n) && self.ghosting.get() => {
                let v = display_text(n.props.get("value"));
                let shown = if v.is_empty() { lcx.str("placeholder").to_string() } else { v };
                natives::text_lines(&lcx, &[shown], Some(1), window)
            }
            _ if is_text_field(n) => {
                if n.component == "Composer" {
                    self.paint_composer(&lcx, cx)
                } else {
                    self.field_element(&lcx, cx)?
                }
            }
            ("Select" | "DatePicker" | "DateRangePicker" | "TimePicker", Some("trigger")) => {
                let text = lcx.str("text");
                let ph = lcx.str("placeholder");
                let is_placeholder = text.is_empty() || (!ph.is_empty() && text == ph && !has_value(n));
                if n.component == "Select" {
                    natives::select_trigger(&lcx, if text.is_empty() { ph } else { text }, is_placeholder || lcx.bool("placeholder"), lcx.str("icon"))
                } else {
                    natives::trigger_content(&lcx, if text.is_empty() { ph } else { text }, is_placeholder, lcx.str("icon"))
                }
            }
            // Round 4 (fixtures/text-runs.json): runs and the drop cap.
            // #EXP-2224: a part too (SearchList's marked label).
            ("Text", _) if crate::paint::rich_text::rich_spans(&n.props, lcx.style.text_transform.as_deref()).is_some() => self.paint_text_rich(&lcx, index, window, cx),
            ("Text", _) => self.paint_text(&lcx, window, cx),
            ("Markdown", _) => self.paint_markdown(&lcx, index, window, cx),
            ("Button" | "Toggle", _) => natives::button(&lcx, &n.component, window),
            ("Link", _) => natives::link(&lcx),
            ("Icon", _) => natives::icon(&lcx, cx),
            ("Avatar", _) => natives::avatar(&lcx, window, cx),
            // #EXP-1947: a picture the host refuses is a link or its text;
            // a rendered one answers the host's image menu.
            ("Image" | "ZoomableImage", None) if self.image_stand_in(n).is_some() => {
                let (text, open) = self.image_stand_in(n).unwrap_or_default();
                natives::image_stand_in(&lcx, &text, open)
            }
            ("Image", _) => {
                let picture = natives::image(&lcx, self.image_surround(n), self.cache.ids.get(i).map(|id| (id, &self.held_images)), window, cx);
                self.with_image_menu(n, picture, cx)
            }
            // An exiting layer paints nothing live (the view is the open tree's).
            ("ZoomableImage", _) if self.ghosting.get() => return None,
            ("ZoomableImage", _) => {
                let picture = self.zoom_element(&n.id, w, h, cx)?;
                self.with_image_menu(n, picture, cx)
            }
            // EXP-1604: the raster's frame as an image (view/motion_leaf.rs).
            ("Motion", _) => self.motion_element(n, cx),
            // Round 8: the shapes' raster + native text (view/canvas_leaf.rs).
            ("Canvas", _) => self.canvas_element(n, cx),
            // #EXP-2204: the log (toolbar + windowed rows) and the job
            // graph (view/ci_leaf.rs).
            ("LogLines", None) => self.log_lines_element(&lcx, window, cx),
            ("JobGraph", None) => self.job_graph_element(&lcx, cx),
            // #EDE-358: the diff (header + rows) and the wave graph
            // (view/diff_graph_leaf.rs).
            ("Diff", None) => self.diff_element(&lcx, window, cx),
            ("Graph", None) => self.graph_element(&lcx, cx),
            // #EDE-65: the nested surface in place (view/embed.rs).
            ("Embed", _) => self.embed_element(n, window, cx)?,
            ("Video", _) => natives::video(&lcx, self.media_play(n, "mp4")),
            ("AudioPlayer", _) => natives::audio(&lcx, self.audio_controls(&n.id, &n.props)),
            ("Spinner", _) => natives::spinner(&lcx),
            ("Ring", _) => natives::ring(&lcx),
            ("CountBadge", _) => natives::count_badge(&lcx),
            ("Skeleton", _) => natives::skeleton(&lcx),
            ("Chart", _) => crate::paint::chart::paint(&lcx, self.chart_hover(index), cx.listener(move |this, hovered: &Option<usize>, _, cx| this.chart_hovered(index, *hovered, cx))),
            ("TreeGuides", _) => natives::tree_guides(&lcx),
            ("QrCode", _) => crate::paint::qr::qr_code(&lcx),
            ("QrScanner", _) => self.paint_qr_scanner(&lcx, index, window, cx),
            ("Unknown", _) => natives::unknown(&lcx),
            ("Checkbox", Some("box" | "checkbox")) if style.native && !is_mixed(n) => gpui_component::checkbox::Checkbox::new(SharedString::from(format!("{}.native", n.id))).checked(self.checked(n)).tab_stop(false).into_any_element(),
            ("Checkbox", Some("box" | "checkbox")) => natives::check_box(&lcx, self.checked(n), is_mixed(n)),
            ("Switch", Some("track")) => natives::switch_thumb(&lcx, self.checked(n)),
            ("Radio", Some("dot")) => {
                if self.checked(n) {
                    self.radio_dot(&lcx)
                } else {
                    return None;
                }
            }
            ("Slider", Some("track")) => {
                let (min, max) = (lcx.num("min").unwrap_or(0.0), lcx.num("max").unwrap_or(100.0));
                let v = self.slider_value(index);
                let frac = if max > min { ((v - min) / (max - min)) as f32 } else { 0.0 };
                natives::slider(&lcx, frac)
            }
            ("Segmented", _) => self.paint_segmented(&lcx, index, window, cx),
            ("Box", Some("indicator")) if n.owner_component.as_deref() == Some("Carousel") => self.paint_indicator(&lcx, index, cx),
            ("Input" | "Select" | "DatePicker" | "Textarea" | "NumberField" | "TimePicker" | "DateRangePicker" | "ChipInput", None) => {
                let v = display_text(n.props.get("value"));
                let shown = if v.is_empty() { lcx.str("placeholder").to_string() } else { v };
                natives::text_lines(&lcx, &[shown], Some(1), window)
            }
            // Geometry mode only: an expanded native paints its parts.
            ("Table" | "CodeBlock" | "FileUpload", None) if n.children.is_empty() => {
                // Geometry mode (controls not expanded): a stand-in label
                // from the strings table (round 2 §3), never the kind name.
                let label = match n.component.as_str() {
                    "CodeBlock" => lcx.str("code").to_string(),
                    "Table" => self.builtin_string("table"),
                    _ => self.builtin_string("dropFiles"),
                };
                natives::text_lines(&lcx, &label.split('\n').map(str::to_string).collect::<Vec<_>>(), None, window)
            }
            _ => return None,
        })
    }

    /// EXP-1324: a `shimmer` Text's gradient now, repainting on the next step
    /// line while it shows (reduced motion = the plain text, no frames).
    fn text_shimmer(&self, index: u32, n: &PlacedNode, style: &PaintStyle, ink: Hsla, window: &mut Window, cx: &mut Context<Self>) -> Option<natives::ShimmerPaint> {
        if n.component != "Text" || n.props.get("shimmer").and_then(Value::as_bool) != Some(true) || self.surface.settings().reduced_motion || self.ghosting.get() {
            return None;
        }
        let now = self.now();
        let id = self.cache.ids.get(index as usize)?.clone();
        let start = *self.anim_start.borrow_mut().entry(id).or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f64() * 1000.0;
        let _span = tracing::trace_span!("anim.step", id = "eui.shimmer").entered();
        crate::controls::repaint_on_next_step(&self.shimmer_armed_until, crate::controls::SMOOTH_STEP, window, cx);
        Some(natives::ShimmerPaint::new(ink, self.surface.mode() == eui_core::theme::Mode::Dark, natives::ShimmerPaint::progress_at(elapsed), style.rtl.unwrap_or(self.rtl)))
    }

    /// VAPP-162 (§7): a QrScanner: the host's camera feed when it gives one
    /// (an enabled scanner only; the scan line sweeps off the seconds since
    /// the feed appeared, asking for the next frame, static at the centre
    /// under reduced motion), else the placeholder.
    fn paint_qr_scanner(&self, lcx: &LeafCx, index: u32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        let disabled = self.disabled(index);
        let formats: Vec<String> = match n.props.get("formats").and_then(Value::as_array) {
            Some(a) if a.iter().any(|f| f.as_str().is_some_and(|s| !s.is_empty())) => a.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).collect(),
            _ => vec!["qr".to_string()],
        };
        let feed = if disabled || self.ghosting.get() { None } else { self.host.qr_scanner_feed(&n.id, &formats, window, cx) };
        let mut line_at = None;
        if let Some(id) = self.cache.ids.get(index as usize).cloned() {
            if feed.is_some() && !lcx.reduced_motion && !self.ghosting.get() {
                let now = self.now();
                let start = *self.anim_start.borrow_mut().entry(id).or_insert(now);
                line_at = Some(now.saturating_duration_since(start).as_secs_f64() * 1000.0);
                window.request_animation_frame();
            } else if !self.ghosting.get() {
                self.anim_start.borrow_mut().remove(id.as_ref());
            }
        }
        crate::paint::qr::qr_scanner(lcx, feed, line_at, &self.builtin_string("cameraUnavailable"))
    }

    /// NEW-77: a VoiceWave's rings now. While its activity animates (and
    /// motion is not reduced) the phase runs off the seconds since the node
    /// started animating; otherwise the clock resets so the next animating
    /// activity starts at phase 0. VAPP-160: the next frame is asked for
    /// by a [`natives::frame_ticker`] over the wave, i.e. only while the
    /// wave is actually painted on screen (never from here: a hidden node
    /// never gets here, an offscreen or clipped-away one asks for nothing).
    fn voice_wave(&self, index: u32, n: &PlacedNode, w: f32, h: f32, ink: Hsla) -> Vec<AnyElement> {
        let reduced = self.surface.settings().reduced_motion;
        let moving = natives::voice_wave_activity(&n.props).animates() && !reduced && !self.ghosting.get();
        let mut elapsed = 0.0;
        if let Some(id) = self.cache.ids.get(index as usize).cloned() {
            if moving {
                let now = self.now();
                let start = *self.anim_start.borrow_mut().entry(id).or_insert(now);
                elapsed = now.saturating_duration_since(start).as_secs_f64();
            } else if !self.ghosting.get() {
                self.anim_start.borrow_mut().remove(id.as_ref());
            }
        }
        let theme = self.surface.theme().cloned();
        let wave = if natives::voice_wave_is_bars(&n.props) {
            natives::voice_wave_bars(&n.id, &n.props, theme.as_deref(), self.surface.mode(), w, h, elapsed, reduced, ink)
        } else {
            natives::voice_wave(&n.id, &n.props, theme.as_deref(), self.surface.mode(), w, h, elapsed, reduced, ink)
        };
        let mut out = vec![wave];
        if moving {
            out.push(natives::frame_ticker().absolute().top_0().left_0().w(px(w)).h(px(h)).into_any_element());
        }
        out
    }

    /// The checked dot of a Radio, centred in its circle.
    fn radio_dot(&self, lcx: &LeafCx) -> AnyElement {
        let props = lcx.part_props("Radio", "dot", &["checked".to_string()]);
        let dot = PaintStyle::from_visual(&eui_core::style::visual(&props, eui_core::style::BoxKind::Leaf));
        let (w, h) = (lcx.w, lcx.h);
        let d = px_prop(&props, "width").filter(|d| *d < w.min(h)).unwrap_or(w.min(h) / 2.0);
        let st = PaintStyle { bg: dot.bg.or(lcx.style.color).or(Some(lcx.ink)), radii: [d / 2.0; 4], border: [0.0; 4], ..dot };
        styled_box(div().absolute().left(px((w - d) / 2.0)).top(px((h - d) / 2.0)).size(px(d)), &st, d, d).into_any_element()
    }

    /// Any `Text` leaf: its lines broken exactly as measured, with the
    /// chrome its part carries (a tab's icon and count, an accordion
    /// chevron, an option's check, a sort arrow), typed table cells and the
    /// CodeBlock's tokens.
    fn paint_text(&self, lcx: &LeafCx, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        // #VAPP-282: a marked calendar day = the day's text + its event dot
        // (4 x 4, centred, 1 px over the bottom; primaryForeground on the
        // selected day; fixtures/month-grid.json).
        if n.owner_component.as_deref() == Some("DatePicker") && n.part.as_deref() == Some("day") {
            if let Some(tone) = n.props.get("mark").and_then(Value::as_str) {
                let text = self.paint_text_plain(lcx, window, cx);
                let token = if NodeFlags::of(n).selected { "primaryForeground" } else { mark_token(tone) };
                let dot = lcx.theme_color(token).unwrap_or(lcx.ink);
                let (d, inset) = (4.0, 1.0);
                return div().size_full().child(text).child(div().absolute().left(px((lcx.w - d) / 2.0)).top(px(lcx.h - inset - d)).size(px(d)).rounded_full().bg(dot)).into_any_element();
            }
        }
        self.paint_text_plain(lcx, window, cx)
    }

    fn paint_text_plain(&self, lcx: &LeafCx, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        // #EXP-1674: a `hostLinks` Text (the Row subtitle) the host links part of.
        if n.props.get("hostLinks").and_then(Value::as_bool) == Some(true) {
            let text = display_text(n.props.get("text"));
            let links = self.host.text_links(&text, cx);
            if let Some(segments) = links.and_then(|links| eui_core::host::police_text_links(self.host.url_policy().as_ref(), &text, links)) {
                return natives::linked_text(lcx, segments, self.host.clone());
            }
        }
        let owner = n.owner_component.as_deref().unwrap_or("");
        let part = n.part.as_deref();
        let shown_text = display_text(n.props.get("text"));
        let raw = shown_text.as_str();
        let ts = lcx.text_style;
        let (x, y, w, h) = lcx.inner();
        if owner == "Table" && part == Some("cell") {
            match lcx.str("cellType") {
                "boolean" => return natives::bool_cell(lcx, crate::paint::natives::cell_text(n.props.get("value")) == "true"),
                "badge" if !raw.is_empty() => return natives::badge_cell(lcx, raw),
                _ => {}
            }
        }
        if owner == "CodeBlock" && part == Some("code") {
            if let Some(tokens) = n.props.get("tokens").and_then(Value::as_array) {
                return self.paint_code(lcx, tokens);
            }
        }
        let count = n.props.get("count").map(|v| display_text(Some(v))).filter(|s| !s.is_empty());
        // #EXP-1765: a mono Select option's `trailing`, in the surface's sans type.
        let trailing = n.props.get("trailing").map(|v| display_text(Some(v))).filter(|s| !s.is_empty());
        let mut shaper = Shaper::new(window, &self.fonts);
        let trailing_font = gpui::Font { family: self.fonts.default.clone(), ..lcx.font.clone() };
        let count_w = count.as_ref().map(|c| shaper.line_width(c, &lcx.font, ts.font_size)).or_else(|| trailing.as_ref().map(|t| shaper.line_width(t, &trailing_font, ts.font_size))).unwrap_or(0.0);
        let (lead, trail) = text_chrome(owner, part, &n.props, lcx.style.gap, count_w);
        let shown = text::transform(raw, lcx.style.text_transform.as_deref()).into_owned();
        // The lines break with the measurer's `letterSpacing`.
        shaper.tracking = ts.letter_spacing.unwrap_or(0.0);
        // #EXP-2696: a Tabs header always takes the row below, so a bare
        // label centres in its (taller, maybe filled) box like one with an
        // icon or a count.
        let tab = owner == "Tabs" && part == Some("tab");
        if lead == 0.0 && trail == 0.0 && !tab {
            let clamp = n.lines.filter(|l| *l > 0).map(|l| l as usize);
            let lines = if clamp == Some(1) { Rc::new(vec![shown.replace('\n', " ")]) } else { shaper.lines(&shown, &lcx.font, ts.font_size, Some(w.max(1.0))) };
            // A Table cell centres its line in the row (the web's
            // `align-items: center`).
            if owner == "Table" && matches!(part, Some("cell" | "headerCell")) && h > ts.line_height * lines.len() as f32 {
                let pad = (h - ts.line_height * lines.len().min(clamp.unwrap_or(usize::MAX)) as f32) / 2.0;
                return div().absolute().left_0().top(px(pad)).w(px(lcx.w)).h(px(lcx.h - pad)).child(natives::text_lines(lcx, &lines, clamp, window)).into_any_element();
            }
            return natives::text_lines(lcx, &lines, clamp, window);
        }
        // A one-line text with chrome: [lead] text [trail], mirrored in RTL.
        let gap = lcx.style.gap.max(4.0);
        let mut row = lcx.row(lcx.typed(div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)))).items_center().gap(px(gap)).whitespace_nowrap();
        if lead > 0.0 {
            if let Some(icon) = n.props.get("icon").and_then(Value::as_str) {
                // #EXP-1629: a menu item's `iconColor` tints its glyph.
                let ink = n.props.get("iconColor").and_then(Value::as_str).and_then(|c| lcx.prop_color(c)).unwrap_or(lcx.ink);
                let own = lcx.host.icon_element(icon, 16.0, ink, cx);
                row = row.child(div().flex_none().child(own.unwrap_or_else(|| icons::concept_mirrored(lcx.host, icon, 16.0, ink, lcx.rtl))));
            }
        }
        let align = if owner == "Tabs" { "center" } else { lcx.align() };
        if lcx.style.letter_spacing != 0.0 || lcx.shimmer.is_some() {
            row = row.child(natives::tracked_text(lcx.tracked(vec![shown], align, true)).min_w_0().flex_1().h(px(ts.line_height)));
        } else {
            // VAPP-279: the measurer gave this box exactly the shaped width;
            // gpui's ellipsis can fire on a sub-pixel shortfall (a strip tab
            // read "google keywor…" where every other renderer showed the
            // whole title), so a text within a pixel of its box never truncates.
            let need = shaper.line_width(&shown, &lcx.font, ts.font_size);
            let room = w - lead - trail;
            // A tab's label hugs its text so the row centres icon + label +
            // count together (a filled tab no longer pins its icon to the edge).
            let text_box = if tab { div().min_w_0() } else { div().min_w_0().flex_1() };
            let text_box = if need <= room + 1.0 { text_box.overflow_hidden() } else { text_box.truncate() };
            row = row.child(aligned(text_box, align).child(SharedString::from(text::with_paragraph_direction(&shown, lcx.rtl).into_owned())));
        }
        match (owner, part) {
            ("Tabs", Some("tab")) => {
                if let Some(c) = count {
                    let muted = lcx.theme_color("mutedForeground").unwrap_or(lcx.ink);
                    row = row.child(div().flex_none().text_color(muted).child(SharedString::from(c)));
                }
                let selected = NodeFlags::of(n).selected;
                let states: Vec<String> = if selected { vec!["selected".into()] } else { vec![] };
                let ind_props = lcx.part_props("Tabs", "indicator", &states);
                let ind = PaintStyle::from_visual(&eui_core::style::visual(&ind_props, eui_core::style::BoxKind::Leaf));
                let ind_h = px_prop(&ind_props, "height").unwrap_or(0.0);
                let mut out = div().size_full().child(row.justify_center());
                if selected && ind_h > 0.0 {
                    if let Some(bg) = ind.bg {
                        out = out.child(div().absolute().left_0().bottom_0().w_full().h(px(ind_h)).bg(bg).rounded(px(ind.radius())));
                    }
                }
                return out.into_any_element();
            }
            ("Accordion", Some("trigger")) => {
                if let Some(c) = count {
                    let cp = lcx.part("Accordion", "count", &[]);
                    let muted = cp.color.or_else(|| lcx.theme_color("mutedForeground")).unwrap_or(lcx.ink);
                    row = row.child(div().flex_none().text_color(muted).child(SharedString::from(c)));
                }
                let open = NodeFlags::of(n).open;
                let chevron = icons::concept_rotated(lcx.host, "ui-chevron-down", 16.0, lcx.ink, if open { std::f32::consts::PI } else { 0.0 });
                row = row.child(div().flex_none().child(chevron));
            }
            ("Select", Some("item")) => {
                if let Some(t) = trailing {
                    let muted = lcx.theme_color("mutedForeground").unwrap_or(lcx.ink);
                    row = row.child(div().flex_none().font(trailing_font.clone()).text_color(muted).child(SharedString::from(t)));
                }
                let check = lcx.str("check");
                let selected = NodeFlags::of(n).selected || lcx.bool("selected");
                // #EXP-1629: the `check` part's recipe size and colour.
                let cp = lcx.part_props("Select", "check", &[]);
                let size = px_prop(&cp, "width").or_else(|| px_prop(&cp, "height")).unwrap_or(16.0) * lcx.scale;
                let ink = lcx.part("Select", "check", &[]).color.unwrap_or(lcx.ink);
                // #EXP-1778: a `button` menu row holds the check on the chosen row only.
                if selected || lcx.str("checkSlot") != "chosen" {
                    row = row.child(div().flex_none().size(px(size)).when(selected, |d| d.child(icons::concept(lcx.host, if check.is_empty() { "ui-check" } else { check }, size, ink))));
                }
            }
            ("Table", Some("headerCell")) => {
                let icon = lcx.str("sortIcon");
                row = row.child(div().flex_none().size(px(16.0)).when(!icon.is_empty(), |d| d.child(icons::concept(lcx.host, icon, 16.0, lcx.ink))));
            }
            _ => {}
        }
        row.into_any_element()
    }

    /// A CodeBlock line: the core tokenizer's tokens, each coloured by the
    /// `CodeBlock/token {kind}` recipe.
    fn paint_code(&self, lcx: &LeafCx, tokens: &[Value]) -> AnyElement {
        let mut text = String::new();
        let mut runs = Vec::with_capacity(tokens.len());
        let mut cache: std::collections::HashMap<String, (Option<Hsla>, Option<u16>, bool)> = std::collections::HashMap::new();
        let theme = self.surface.theme().cloned();
        let mode = self.surface.mode();
        for t in tokens {
            let kind = t.get("kind").and_then(Value::as_str).unwrap_or("plain").to_string();
            let s = t.get("text").and_then(Value::as_str).unwrap_or("");
            if s.is_empty() {
                continue;
            }
            let (color, weight, italic) = cache
                .entry(kind.clone())
                .or_insert_with(|| crate::paint::parts::code_token_look(theme.as_deref(), mode, &lcx.owner_props, &kind))
                .to_owned();
            text.push_str(s);
            let mut font = lcx.font.clone();
            if let Some(w) = weight {
                font.weight = gpui::FontWeight(w as f32);
            }
            if italic {
                font.style = gpui::FontStyle::Italic;
            }
            runs.push(gpui::TextRun { len: s.len(), font, color: color.unwrap_or(lcx.ink), background_color: None, underline: None, strikethrough: None });
        }
        let runs = crate::fallback::cluster_runs(&self.fonts.text_system, &text, &runs, &crate::fallback::default_chain());
        lcx.content().whitespace_nowrap().child(gpui::StyledText::new(text).with_runs(runs)).into_any_element()
    }

    /// Round 4 (fixtures/text-runs.json): a Text's runs as one inline
    /// paragraph through the Markdown span machinery (the measurer's
    /// [`crate::paint::rich_text::flow`]), its drop cap a box `lines` ×
    /// lineHeight tall at the inline start, the glyph by half-leading in it.
    /// Links open through the host's URL policy (denied = plain) and never
    /// press the parent; nothing is selectable.
    fn paint_text_rich(&self, lcx: &LeafCx, index: u32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use crate::paint::rich_text as rt;
        let (x, y, w, h) = lcx.inner();
        let ts = lcx.text_style;
        let Some(spans) = rt::rich_spans(&lcx.node.props, ts.text_transform.as_deref()) else { return div().into_any_element() };
        let props = rt::style_props();
        let styles = MdStyles::resolve(lcx.theme, lcx.mode, rt::spec_of(ts), &props);
        let (theme, mode) = (lcx.theme, lcx.mode);
        let tone_ink = |tone: &str| {
            let mut q = serde_json::Map::new();
            if let Some(v) = lcx.node.props.get("variant") {
                q.insert("variant".into(), v.clone());
            }
            q.insert("tone".into(), Value::from(tone));
            crate::paint::color::color_of(crate::paint::parts::part_visual(theme, mode, "Text", "root", &q, &[]).color.as_deref())
        };
        let policy = self.host.url_policy();
        let href = |raw: &str| eui_core::host::safe_href(policy.as_ref(), raw).map(|_| raw.to_string());
        let fill = crate::paint::highlight::MarkColors::of(lcx.theme, lcx.mode).matched;
        let inlines = markdown::text_run_inlines(&spans.runs, &tone_ink, fill, &href);
        let (mut colors, muted, border, code_block_bg) = MdPaint::colors(lcx.theme, lcx.mode, lcx.ink, &props);
        // A Text's link keeps its run's colour (the #EXP-1674 text link look).
        colors.link = lcx.ink;
        let mut shaper = Shaper::new(window, &self.fonts);
        let family = self.fonts.family(ts.font_family.as_deref());
        let cap = spans.cap.as_ref().map(|(cap, lines)| {
            let (font, size) = rt::cap_font(family.clone(), cap, ts, *lines);
            let advance = shaper.line_width(&cap.text, &font, size);
            (cap.clone(), font, size, advance, advance + crate::paint::parts::spacing(lcx.theme, eui_core::text_runs::DROP_CAP_GAP_TOKEN), *lines)
        });
        let flow = rt::flow(&inlines, &styles, w, cap.as_ref().map(|c| (c.4, c.5)), lcx.rtl, &mut shaper);
        let task_box = natives::task_box_painter(lcx, self.host.clone());
        let chip_box = crate::paint::PaintStyle::from_visual(&crate::paint::parts::part_visual(lcx.theme, lcx.mode, "Chip", "root", &serde_json::Map::new(), &[]));
        let mono = self.fonts.family(styles.code.family.as_deref().or(Some(self.fonts.mono.as_ref())));
        let code_copy = self.md_code_copy(lcx.theme, lcx.mode, muted, cx);
        let make = |marks| {
        let host = self.host.clone();
        MdPaint {
            family: family.clone(),
            heading_family: family.clone(),
            mono: mono.clone(),
            styles: styles.clone(),
            colors,
            muted,
            border,
            code_block_bg,
            rtl: lcx.rtl,
            on_link: Rc::new({
                let host = host.clone();
                move |href, _window, cx| host.open_url(href, cx)
            }),
            image: Rc::new(move |src| crate::media::image_source(host.as_ref(), src)),
            node: index,
            units: None,
            selection: None,
            selection_bg: gpui::transparent_black(),
            task_box: task_box.clone(),
            code_token: Rc::new(|_| None),
            text_system: Some(self.fonts.text_system.clone()),
            chip_box: chip_box.clone(),
            chip_label: None,
            chip_looks: Default::default(),
            code_block_border: None,
            header_bg: None,
            icon: {
                let host = self.host.clone();
                Rc::new(move |name, size, color| crate::paint::icons::concept(host.as_ref(), name, size, color))
            },
            image_menu: None,
            image_press: None,
            image_failed: Rc::new(|_, _| None),
            image_failed_bg: None,
            chip_hover: None,
            task_press: None,
            window_selection: None,
            visible: None,
            attachments: std::cell::RefCell::new(Default::default()),
            live: std::cell::RefCell::new(None),
            marks,
            code_copy: Some(code_copy.clone()),
        }
        };
        let spec = lcx.node.props.get("highlight").and_then(eui_core::text_highlight::highlight_spec);
        let mut el = div().id(SharedString::from(format!("{}.rich", lcx.node.id))).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).overflow_hidden();
        if let Some((cap, font, size, advance, _, lines)) = &cap {
            let boxed = *lines as f32 * ts.line_height;
            let ink = cap.tone.as_deref().and_then(tone_ink).unwrap_or(lcx.ink);
            let left = if lcx.rtl { w - advance } else { 0.0 };
            el = el.child(div().absolute().left(px(left)).top_0().w(px(*advance)).h(px(boxed)).font(font.clone()).text_size(px(*size)).line_height(px(boxed)).text_color(ink).whitespace_nowrap().child(SharedString::from(cap.text.clone())));
        }
        for (k, piece) in flow.pieces.iter().enumerate() {
            // #EDE-95: the search marks of each piece.
            let marks = make(spec.as_ref().map(|spec| crate::paint::highlight::markdown_marks(&piece.blocks, spec, crate::paint::highlight::MarkColors::of(lcx.theme, lcx.mode))).unwrap_or_default());
            let id = format!("{}.r{k}", lcx.node.id);
            el = el.child(div().absolute().left(px(piece.x)).top(px(piece.y)).w(px(piece.width)).child(markdown::paint(&id, &piece.blocks, &piece.layout, piece.width, &marks, &mut shaper)));
        }
        el.into_any_element()
    }

    fn paint_markdown(&self, lcx: &LeafCx, index: u32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (x, y, w, h) = lcx.inner();
        let text = lcx.str("text").to_string();
        // Round 9 §9.1: the inline profile is always the built-in painter.
        let inline = markdown::inline_variant(&lcx.node.props);
        if inline.is_none() {
            if let Some(el) = self.host.markdown(&text, lcx.text_style, w, window, cx) {
                return div().absolute().left(px(x)).top(px(y)).w(px(w)).child(el).into_any_element();
            }
        }
        // #VAPP-258 step 5: the host's options (the chat rhythm, selection;
        // #EDE-65 lane O: per text, the streaming reply's own).
        let options = self.host.markdown_options_for(&text, cx);
        let blocks = {
            let mut cache = self.markdown.borrow_mut();
            match cache.get(&index) {
                Some((t, streaming, b)) if *t == text && *streaming == options.streaming => b.clone(),
                _ => {
                    let b = Rc::new(markdown::parse_for(self.host.as_ref(), &text, cx));
                    cache.insert(index, (text.clone(), options.streaming, b.clone()));
                    b
                }
            }
        };
        let ts = lcx.text_style;
        let body = TextSpec { size: ts.font_size, line_height: ts.line_height, weight: ts.font_weight, family: ts.font_family.clone() };
        let viewport = f32::from(window.viewport_size().height);
        // #VAPP-258: an unchanged paint reuses the laid-out blocks
        // ([`crate::paint::markdown_memo`]) when the host versions its answers.
        let mode = if matches!(lcx.mode, eui_core::theme::Mode::Dark) { "dark" } else { "light" };
        let layout_key = crate::paint::markdown_memo::LayoutKey {
            text: &text,
            width: w,
            theme: lcx.theme.map_or(0, |t| t as *const _ as usize),
            mode,
            text_style: (ts.font_size, ts.line_height, ts.font_weight, ts.font_family.as_deref()),
            props: &lcx.node.props,
            options: &options,
            viewport,
            hooks: 0,
        };
        let memo = self.host.markdown_hooks_version(&text, cx).map(|hooks| crate::paint::markdown_memo::key(&crate::paint::markdown_memo::LayoutKey { hooks, ..layout_key }));
        let props = markdown::density_props(&lcx.node.props, options.chat);
        // The theme-resolved look, once per theme / props / options / host.
        let look_key = crate::paint::markdown_memo::look_key(&layout_key, lcx.ink, Rc::as_ptr(&self.host) as *const () as usize);
        let look = crate::paint::markdown_memo::look(look_key, || crate::paint::markdown_memo::MdLook {
            styles: MdStyles::resolve(lcx.theme, lcx.mode, body, &props).imaged(&options, viewport),
            // An inline paragraph IS a Text: its colour too (a dimmed layer keeps its ink).
            colors: MdPaint::colors(lcx.theme, lcx.mode, inline.filter(|_| self.inks.get(index as usize) == Some(&lcx.ink)).and_then(|v| markdown::inline_ink(lcx.theme, lcx.mode, v)).unwrap_or(lcx.ink), &props),
            selection_bg: lcx.theme_color("ring").or_else(|| lcx.theme_color("primary")).unwrap_or(gpui::blue()).opacity(0.3),
            task_box: natives::task_box_painter(lcx, self.host.clone()),
            chip_box: crate::paint::PaintStyle::from_visual(&crate::paint::parts::part_visual(lcx.theme, lcx.mode, "Chip", "root", &serde_json::Map::new(), &[])),
            chip_label: crate::paint::color::color_of(crate::paint::parts::part_visual(lcx.theme, lcx.mode, "Chip", "label", &serde_json::Map::new(), &[]).color.as_deref()),
            chip_looks: markdown::ChipLook::of_kinds(lcx.theme, lcx.mode, &props),
            code_block_border: crate::paint::color::color_of(crate::paint::parts::part_visual(lcx.theme, lcx.mode, "Markdown", "codeBlock", &props, &[]).border_color.as_deref()),
            header_bg: crate::paint::color::color_of(crate::paint::parts::part_visual(lcx.theme, lcx.mode, "Markdown", "headerCell", &props, &[]).background_color.as_deref()),
        });
        let styles = look.styles.clone();
        let window_selection = !self.ghosting.get() && options.selectable != Some(false) && self.host.markdown_window_selection(cx);
        let mut shaper = Shaper::new(window, &self.fonts);
        let (blocks, lay) = crate::paint::markdown_memo::layout(memo, || {
            // A host's text links (and #VAPP-258 its attachments and image
            // sizes) read live, like a `hostLinks` Text's; the measurer asks the same.
            let blocks = markdown::hosted(self.host.as_ref(), &blocks, cx).map_or(blocks, Rc::new);
            let blocks = markdown::size_chips(&blocks, &styles, Some(w), &mut shaper).map_or(blocks, Rc::new);
            let lay = markdown::layout(&blocks, &styles, w, &mut shaper);
            (blocks, lay)
        });
        drop(shaper);
        // cannot size keeps the placeholder box until it decodes; then its
        // size goes to the media cache and the leaf measures again (one
        // relayout to the picture's real aspect, measure = paint).
        let mut decoded = false;
        for b in blocks.iter() {
            if let markdown::BlockKind::Image { src, size: None, .. } = &b.kind {
                if let Some(Ok(image)) = crate::media::image_source(self.host.as_ref(), src).and_then(|source| crate::paint::natives::render_image(&source, window, cx)) {
                    let px = image.size(0);
                    decoded |= crate::media::remember_size(src, (px.width.0 as f32, px.height.0 as f32));
                }
            }
        }
        if decoded {
            crate::paint::markdown_memo::forget(memo);
            self.md_remeasure.borrow_mut().push(index);
            cx.notify();
        }
        let mut shaper = Shaper::new(window, &self.fonts);
        let attachments = self.markdown_attachments(lcx, &blocks, &lay, &styles, w);
        let (colors, muted, border, code_block_bg) = look.colors;
        let code_copy = self.md_code_copy(lcx.theme, lcx.mode, muted, cx);
        let host = self.host.clone();
        let paint = MdPaint {
            family: self.fonts.family(styles.body.family.as_deref()),
            heading_family: self.fonts.family(styles.heading.family.as_deref()),
            mono: self.fonts.family(styles.code.family.as_deref().or(Some(self.fonts.mono.as_ref()))),
            styles,
            colors,
            muted,
            border,
            code_block_bg,
            rtl: lcx.rtl,
            on_link: Rc::new({
                let host = host.clone();
                move |href, _window, cx| host.open_url(href, cx)
            }),
            image: Rc::new(move |src| crate::media::image_source(host.as_ref(), src)),
            node: index,
            units: (!self.ghosting.get()).then(|| self.md_pending.clone()),
            selection: self.md_selection,
            selection_bg: look.selection_bg,
            task_box: look.task_box.clone(),
            code_token: {
                // #VAPP-258: CodeBlock's token colours, by kind.
                let (theme, mode) = (self.surface.theme().cloned(), self.surface.mode());
                Rc::new(move |kind| crate::paint::parts::code_token_look(theme.as_deref(), mode, &serde_json::Map::new(), kind).0)
            },
            text_system: Some(self.fonts.text_system.clone()),
            chip_box: look.chip_box.clone(),
            chip_label: look.chip_label,
            chip_looks: look.chip_looks.clone(),
            code_block_border: look.code_block_border,
            header_bg: look.header_bg,
            icon: {
                let host = self.host.clone();
                Rc::new(move |name, size, color| host.chip_icon(name, size, color).unwrap_or_else(|| crate::paint::icons::concept(host.as_ref(), name, size, color)))
            },
            image_menu: self.host.has_image_menu(cx).then(|| {
                let host = self.host.clone();
                Rc::new(move |id: SharedString, src: &str, alt: &str, picture: AnyElement| crate::image_menu::with_image_menu(host.clone(), id, src, alt, picture)) as markdown::ImageMenuWrap
            }),
            image_press: self.host.image_pressable(cx).then(|| {
                let host = self.host.clone();
                Rc::new(move |src: &str, window: &mut Window, cx: &mut gpui::App| host.on_image_press(src, window, cx)) as markdown::LinkHandler
            }),
            image_failed: {
                let host = self.host.clone();
                Rc::new(move |src: &str, alt: &str| host.image_failed(src, alt))
            },
            image_failed_bg: lcx.theme_color("muted"),
            chip_hover: Some({
                let host = self.host.clone();
                Rc::new(move |chip: &str, href: &str, bounds: Option<gpui::Bounds<gpui::Pixels>>, window: &mut Window, cx: &mut gpui::App| host.on_chip_hover(chip, href, bounds, window, cx)) as markdown::ChipHover
            }),
            task_press: self.host.tasks_pressable(cx).then(|| {
                let host = self.host.clone();
                Rc::new(move |ordinal: usize, checked: bool, window: &mut Window, cx: &mut gpui::App| host.on_task_toggle(ordinal, checked, window, cx)) as markdown::TaskPress
            }),
            window_selection: window_selection.then(|| lcx.theme_color("ring").or_else(|| lcx.theme_color("primary")).unwrap_or(gpui::blue()).opacity(0.3)),
            // #VAPP-258: a host that windows its Markdown against its own
            // viewport (the app's transcripts) builds only the blocks near it.
            visible: (self.host.markdown_visible_only(cx) && self.visible.height > 0.0).then(|| {
                let abs = self.frames.get(index as usize).map_or(0.0, |f| f.y) + y;
                // This frame's clip (the band moves with every frame's build).
                let margin = 64.0;
                (self.visible.top - abs - margin, self.visible.top + self.visible.height - abs + margin)
            }),
            attachments: std::cell::RefCell::new(attachments),
            live: std::cell::RefCell::new(None),
            // #EDE-95: `highlight` marks each searched block's matches.
            marks: lcx
                .node
                .props
                .get("highlight")
                .and_then(eui_core::text_highlight::highlight_spec)
                .map(|spec| crate::paint::highlight::markdown_marks(&blocks, &spec, crate::paint::highlight::MarkColors::of(lcx.theme, lcx.mode)))
                .unwrap_or_default(),
            code_copy: Some(code_copy),
        };
        // Units commit once painted (their text layouts can hit-test then).
        let (pending, committed) = (self.md_pending.clone(), self.md_units.clone());
        let commit = canvas(|_, _, _| {}, move |_, _, _, _| {
            if let Some(units) = pending.borrow_mut().remove(&index) {
                committed.borrow_mut().insert(index, units);
            }
        })
        .absolute()
        .size_0();
        let mut el = div().id(SharedString::from(format!("{}.md", lcx.node.id))).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).overflow_hidden().child(markdown::paint(&lcx.node.id, &blocks, &lay, w, &paint, &mut shaper)).child(commit);
        if !self.ghosting.get() && options.selectable != Some(false) && !window_selection {
            // Selectable text: press-drag selects (the drag follows the
            // pointer anywhere in the window), Shift extends, the platform
            // copy shortcut copies (`copy_selection`).
            el = el
                .cursor_text()
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| this.md_press(index, ev.position, ev.modifiers.shift, window, cx)));
        }
        el.into_any_element()
    }

    /// #VAPP-258: a Markdown's attachment blocks as the EXISTING natives
    /// paint them (`catalog/host.json` markdown): `video` = the Video look
    /// (no poster, its play button) min(width, mediaIntrinsicWidth) wide,
    /// `audio` = the AudioPlayer look with the name as its title, `file` =
    /// the FileUpload `file` row (fileIcon + fileName; a press opens the
    /// href). Each sized to its laid-out block, start-aligned.
    fn markdown_attachments(&self, lcx: &LeafCx, blocks: &[markdown::Block], lay: &markdown::MdLayout, styles: &MdStyles, width: f32) -> std::collections::HashMap<usize, AnyElement> {
        let mut out = std::collections::HashMap::new();
        for (i, (b, bx)) in blocks.iter().zip(&lay.blocks).enumerate() {
            let markdown::BlockKind::Attachment { kind, name, href } = &b.kind else { continue };
            let mut node = lcx.node.clone();
            node.id = format!("{}.md{i}.attachment", lcx.node.id);
            node.part = None;
            node.owner_component = None;
            node.children.clear();
            let (component, w, fallback) = match kind {
                markdown::AttachmentKind::Video => ("Video", width.min(eui_core::layout::MEDIA_INTRINSIC_WIDTH as f32), "mp4"),
                markdown::AttachmentKind::Audio => ("AudioPlayer", width, "m4a"),
                markdown::AttachmentKind::File => ("FileUpload", width, ""),
            };
            node.component = component.to_string();
            node.props = serde_json::Map::from_iter([("src".to_string(), Value::from(href.clone())), ("title".to_string(), Value::from(name.clone()))]);
            let own = lcx.part(component, "root", &[]);
            let style = crate::paint::PaintStyle { radii: own.radii, ..Default::default() };
            let leaf = LeafCx { node: &node, w, h: bx.height, style: &style, owner_props: &node.props, shimmer: None, font: lcx.font.clone(), radii: own.radii, ..*lcx };
            let el = match kind {
                markdown::AttachmentKind::Video => natives::video(&leaf, self.media_play(&node, fallback)),
                markdown::AttachmentKind::Audio => natives::audio(&leaf, self.audio_controls(&node.id, &node.props)),
                markdown::AttachmentKind::File => natives::file_row(&leaf, name, &styles.attach, Some(href.clone()), self.host.clone()),
            };
            let x = if lcx.rtl { (width - w).max(0.0) } else { 0.0 };
            out.insert(i, div().absolute().top_0().left(px(x)).w(px(w)).h(px(bx.height)).child(el).into_any_element());
        }
        out
    }

    fn paint_composer(&self, lcx: &LeafCx, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        let (x, y, w, h) = lcx.inner();
        let send_props = lcx.part_props("Composer", "send", &[]);
        let send = px_prop(&send_props, "height").unwrap_or(36.0);
        let busy = lcx.bool("busy");
        let send_style = lcx.part("Composer", "send", &[]);
        // #EDE-65: the send/stop glyph's size is the `sendIcon` recipe part.
        let send_icon = px_prop(&lcx.part_props("Composer", "sendIcon", &[]), "width").unwrap_or(16.0);
        let field_props = lcx.part_props("Composer", "field", &[]);
        let fs = px_prop(&field_props, "fontSize").unwrap_or(lcx.text_style.font_size);
        let field_ink = crate::paint::color::color_of(field_props.get("color").and_then(Value::as_str)).unwrap_or(lcx.ink);
        let gap = lcx.style.gap;
        // #EXP-1762: `flat` = one row: the field between the leading slot and
        // the controls, spanning the row (the disc's height while one line,
        // growing upward: the controls stay at the bottom).
        // #EXP-1762: the core lays an `above` slot out at the content top; the
        // field (and a flat row) start one gap below it.
        let top = self.cache.index_of(&format!("{}.above", n.id)).and_then(|i| self.frames.get(i as usize)).map_or(0.0, |f| f.h + gap);
        let rh = (h - top).max(0.0);
        let (field_x, field_y, field_w, field_h) = if lcx.str("layout") == "flat" {
            let part = |name: &str| self.cache.index_of(&format!("{}.{name}", n.id)).and_then(|i| self.frames.get(i as usize));
            let slot = |name: &str| part(name).map_or(0.0, |f| f.w + gap);
            let lead = slot("leading");
            // #EXP-2696: a row too narrow for `trailing` wraps it, the
            // attach control and send onto a second line (send below the
            // spacer the field sits on): the field spans the first line.
            let wrapped = matches!((part("spacer"), part("sendSpace")), (Some(sp), Some(se)) if se.y > sp.y + 0.5);
            let (fw, rh) = if wrapped {
                let second = part("end").map_or(send, |e| e.h);
                ((w - lead).max(0.0), (rh - second - gap).max(0.0))
            } else {
                let att = if lcx.bool("attachments") { eui_core::measure::COMPOSER_ATTACH_W + gap } else { 0.0 };
                ((w - lead - slot("trailing") - att - send - gap).max(0.0), rh)
            };
            let x = if lcx.rtl { w - lead - fw } else { lead };
            // The TEXT starts the field recipe's `paddingTop` below the row's
            // top, one line or grown (the IDE's bottom-aligned row):
            // gpui-component's Textarea draws its text its own editor inset
            // (`Size::Medium` `input_py`) below its top, so the widget sits
            // that inset above it and covers the rest of the row.
            let (y, fh) = flat_field_box(rh, px_prop(&field_props, "paddingTop").unwrap_or(0.0), f32::from(gpui_component::Size::Medium.input_py()));
            (x, top + y, fw, fh)
        } else {
            (0.0, top, w, (rh - send - gap).max(0.0))
        };
        let empty = self.fields.get(&n.id).is_none_or(|f| f.value(cx).trim().is_empty());
        let mut out = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        if let Some(field) = self.fields.get(&n.id) {
            // #EDE-65 R: a pasted image fires `attach` {files} (composerPaste).
            let paste = {
                let (view, id) = (cx.entity().downgrade(), n.id.clone());
                move |item: &gpui::ClipboardItem, _: &mut Window, cx: &mut gpui::App| {
                    // Files without an image do nothing (no path as text).
                    let images = super::composer_paste::clipboard_images(item);
                    let taken = !images.is_empty() && view.update(cx, |this, cx| this.composer_paste(&id, images, cx)).unwrap_or(false);
                    taken || super::composer_paste::clipboard_has_files(item)
                }
            };
            let el = match &field.input {
                super::input::FieldInput::Multi(s) => gpui_component::input::Textarea::new(s).appearance(false).font(lcx.font.clone()).text_size(px(fs)).text_color(field_ink).w(px(field_w)).h(px(field_h)).on_paste(paste).into_any_element(),
                super::input::FieldInput::Line(s) => gpui_component::input::Input::new(s).appearance(false).w(px(field_w)).h(px(field_h)).on_paste(paste).into_any_element(),
            };
            // The field claims its presses (see `field_element`).
            out = out.child(
                div()
                    .absolute()
                    .left(px(field_x))
                    .top(px(field_y))
                    .w(px(field_w))
                    .h(px(field_h))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(el),
            );
        }
        let mut bar = lcx.row(div().absolute().left_0().bottom_0().w(px(w)).h(px(send))).items_center().justify_end().gap(px(spacing(lcx.theme, "xs")));
        let idx = self.cache.index_of(&n.id).unwrap_or(0);
        if lcx.bool("attachments") {
            let att = lcx.part("Composer", "attachment", &[]);
            bar = bar.child(
                styled_box(div().id(SharedString::from(format!("{}.attach", n.id))).h(px(send.min(28.0))).px(px(8.0)).flex().items_center().justify_center().cursor_pointer(), &att, 28.0, 28.0)
                    .role(gpui::Role::Button)
                    .aria_label(self.composer_labels(n).1)
                    .on_click(cx.listener(move |this, _, _, cx| this.fire(idx, "attach", None, cx)))
                    .child(icons::concept(lcx.host, "ui-attach", 16.0, att.color.unwrap_or(lcx.ink))),
            );
        }
        // #EDE-65 R: the core lays the `trailing` slot out before the send
        // disc; the attach control sits before it (composerSlots).
        if let Some(t) = self.cache.index_of(&format!("{}.trailing", n.id)).and_then(|i| self.frames.get(i as usize)) {
            bar = bar.child(div().flex_none().w(px(t.w)).h(px(1.0)));
        }
        let label = self.composer_labels(n).0;
        let fid = n.id.clone();
        // #EDE-65 lane O: a host may send an empty draft (staged files).
        let disabled = !busy && ((empty && !lcx.host.composer_submits_empty(&n.id, cx)) || lcx.host.composer_send_blocked(&n.id, cx));
        // The web dims the send button as ONE layer (the `send` part's
        // `state: disabled` opacity, 0.5 without one; the `busy` recipe's): fill and glyph fade together over the
        // composer. gpui fades each primitive on its own (the glyph would
        // show the fill through it), so the dim is flattened here: the fill
        // at the dim alpha, the glyph pre-blended over the composer's own
        // background, flattened over what it sits on (`group_dim`).
        let dim = if disabled { lcx.part("Composer", "send", &["disabled".to_string()]).opacity.unwrap_or(0.5) } else { send_style.opacity.unwrap_or(1.0) };
        let under = match lcx.style.bg.filter(|c| c.a > 0.0) {
            Some(bg) if bg.a >= 0.999 => Some(bg),
            bg => self.backdrop_of(n).map(|b| bg.map_or(b, |bg| b.blend(bg))),
        };
        let (send_style, send_ink) = group_dim(send_style.clone(), send_style.color.unwrap_or(lcx.ink), under, dim);
        bar = bar.child(
            styled_box(div().id(SharedString::from(format!("{}.send", n.id))).size(px(send)).flex().items_center().justify_center(), &send_style, send, send)
                .when(!disabled, |d| d.cursor_pointer())
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(label))
                .on_click(cx.listener(move |this, _, window, cx| this.submit_composer(&fid, window, cx)))
                .child(icons::concept(
                    lcx.host,
                    if busy { eui_core::layout_tree::builtin_icon("Composer.stop").unwrap_or("ui-stop") } else { eui_core::layout_tree::builtin_icon("Composer.send").unwrap_or("ui-submit") },
                    send_icon,
                    send_ink,
                )),
        );
        out.child(bar).into_any_element()
    }

    fn paint_segmented(&self, lcx: &LeafCx, index: u32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let n = lcx.node;
        let items = n.props.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let fill = lcx.bool("fill");
        let current = n.props.get("value").cloned().unwrap_or(Value::Null);
        let chosen: Vec<String> = match &current {
            Value::Array(a) => a.iter().map(|v| display_text(Some(v))).collect(),
            Value::String(s) if lcx.str("type") == "multiple" || s.contains(',') => s.split(',').map(str::to_string).collect(),
            v => vec![display_text(Some(v))],
        };
        // Round 3: `bar` (the old TabBar) = full-width bottom destinations,
        // each item a COLUMN of icon over a caption label sharing the width.
        let bar = lcx.str("variant") == "bar";
        // VAPP-162 §3: `orientation: vertical` stacks the segments top to
        // bottom; a vertical `bar` is THE rail (items rail-wide × tabBar).
        let vertical = eui_core::segmented::is_vertical(&n.props);
        let rail = bar && vertical;
        let item_props = lcx.part_props("Segmented", "item", &[]);
        let ih = if rail {
            px_prop(&item_props, "height").unwrap_or_else(|| crate::paint::parts::control(lcx.theme, "tabBar", 56.0))
        } else if bar {
            // #EXP-2696: inside the bar's padding (the exponential theme pads
            // it 4 so its selection pill has room).
            lcx.inner().3
        } else {
            px_prop(&item_props, "height").unwrap_or(lcx.h)
        };
        let pad = px_prop(&item_props, "paddingHorizontal").or_else(|| px_prop(&item_props, "padding")).unwrap_or(12.0);
        // VAPP-164: the label paints in the style it was measured in (the
        // `Segmented/item` recipe's size, weight, family), not the inherited
        // surface default (400): measure and paint agree, as on the web.
        let item_ts = crate::measure::segmented_item_text(&item_props, lcx.text_style);
        let item_font = self.fonts.for_style(&item_ts);
        let (x, y, w, h) = lcx.inner();
        let focused_item = self.focused == Some(index) && self.keyboard;
        let roving = self.group_index(n);
        let frame = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        let mut row = if vertical { frame.flex().flex_col().items_stretch() } else { lcx.row(frame).items_center() }.gap(px(lcx.style.gap));
        // #EXP-2696: a single Segmented's sliding `indicator` (every
        // variant, either orientation): ONE box behind the items at the
        // selected item's box (measured at the last prepaint), wearing the
        // `item` recipe in `selected` (box keys only); the selected item
        // then paints none of its own chrome. A new box is reached by
        // sliding (`$motion.standard`, `$ease.standard`); reduced motion and
        // the first paint snap.
        let single = eui_core::tab_indicator::draws_indicator("Segmented", &n.props);
        let picked = items.iter().position(|it| chosen.contains(&display_text(Some(&it.get("value").cloned().unwrap_or(Value::Null))))).filter(|_| single);
        let indicator = picked.and_then(|k| {
            let mut slides = self.seg_slides.borrow_mut();
            let st = slides.entry(n.id.clone()).or_default();
            let target = st.items.get(k).copied().filter(|_| st.items.len() == items.len())?;
            let theme = lcx.theme;
            let ms = theme.and_then(|t| t.tokens.motion.get("standard").copied()).unwrap_or(super::motion::ENTER_FALLBACK_MS);
            let ease = theme.and_then(|t| t.tokens.ease.get("standard")).filter(|e| e.len() == 4).map_or([0.2, 0.0, 0.0, 1.0], |e| [e[0], e[1], e[2], e[3]]);
            let (b, sliding) = st.at(target, self.now(), ms, ease, self.surface.settings().reduced_motion);
            if sliding {
                window.request_animation_frame();
            }
            Some(b)
        });
        if picked.is_none() {
            if let Some(st) = self.seg_slides.borrow_mut().get_mut(&n.id) {
                st.from = None;
                st.to = None;
            }
        }
        {
            let (ix, iy, iw, ih2) = indicator.map_or((0.0, 0.0, 0.0, 0.0), |b| (b.x as f32, b.y as f32, b.w as f32, b.h as f32));
            let mut ind = div().absolute().left(px(ix)).top(px(iy)).w(px(iw)).h(px(ih2));
            if indicator.is_some() {
                let sel = lcx.part("Segmented", "item", &["selected".to_string()]);
                ind = styled_box(ind, &PaintStyle { opacity: None, ..sel }, iw, ih2);
            }
            row = row.child(ind);
            let slides = self.seg_slides.clone();
            let id = n.id.clone();
            row = row.on_children_prepainted(move |bounds, window, _| {
                let Some(first) = bounds.first() else { return };
                let mut map = slides.borrow_mut();
                let st = map.entry(id.clone()).or_default();
                let (ox, oy) = (f32::from(first.origin.x) - ix, f32::from(first.origin.y) - iy);
                let boxes: Vec<eui_core::tab_indicator::IndicatorBox> = bounds[1..]
                    .iter()
                    .map(|b| eui_core::tab_indicator::IndicatorBox { x: f64::from(f32::from(b.origin.x) - ox), y: f64::from(f32::from(b.origin.y) - oy), w: f64::from(f32::from(b.size.width)), h: f64::from(f32::from(b.size.height)) })
                    .collect();
                let near = st.items.len() == boxes.len() && st.items.iter().zip(&boxes).all(|(a, b)| (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5 && (a.w - b.w).abs() < 0.5 && (a.h - b.h).abs() < 0.5);
                if !near {
                    st.items = boxes;
                    window.refresh();
                }
            });
        }
        for (k, it) in items.iter().enumerate() {
            let value = it.get("value").cloned().unwrap_or(Value::Null);
            let selected = chosen.contains(&display_text(Some(&value)));
            let disabled = matches!(it.get("disabled"), Some(Value::Bool(true)));
            let item_id = format!("{}.item.{k}", n.id);
            let hovered = self.interaction.get(&item_id).is_some_and(|s| s.hover);
            let mut st: Vec<String> = Vec::new();
            if selected {
                st.push("selected".into());
            }
            if disabled {
                st.push("disabled".into());
            }
            if hovered {
                st.push("hover".into());
            }
            let ring = focused_item && roving == k;
            if ring {
                st.push("focus-visible".into());
            }
            // #EXP-1781: the host's forced states of this item (paint only).
            for f in self.surface.forced_states_of(&item_id) {
                if !st.contains(&f) {
                    st.push(f);
                }
            }
            let s = lcx.part("Segmented", "item", &st);
            // #EXP-2696: the indicator paints the selection's chrome.
            let s = if indicator.is_some() && picked == Some(k) { PaintStyle { bg: None, border_color: Some(gpui::transparent_black()), shadows: Vec::new(), ..s } } else { s };
            let color = s.color.unwrap_or(lcx.ink);
            let label = display_text(it.get("label"));
            if bar {
                row = row.child(self.segmented_bar_item(lcx, index, item_id, it, &label, value, &st, &s, color, ring, disabled, ih, rail.then_some(w), window, cx));
                continue;
            }
            let mut item = styled_box(lcx.row(div().id(SharedString::from(item_id.clone())).h(px(ih)).px(px(pad))).items_center().justify_center().gap(px(px_prop(&item_props, "gap").unwrap_or(0.0))).whitespace_nowrap().font(item_font.clone()).text_size(px(item_ts.font_size)).line_height(px(item_ts.line_height)).text_color(color), &s, 80.0, ih)
                .when(fill && !vertical, |d| d.flex_1())
                .when(vertical, |d| d.flex_none().w(px(w)))
                .role(gpui::Role::RadioButton)
                .aria_label(SharedString::from(label.clone()))
                .aria_selected(selected);
            if ring && s.shadows.is_empty() {
                let rc = lcx.theme_color("ring").unwrap_or(lcx.ink.opacity(0.5));
                item = item.border_2().border_color(rc);
            }
            if !disabled {
                let hid = item_id.clone();
                item = item
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, h: &bool, _, cx| this.hover(&hid, *h, cx)))
                    .on_click(cx.listener(move |this, _, window, cx| this.segmented_select(index, value.clone(), window, cx)));
            }
            if let Some(icon) = it.get("icon").and_then(Value::as_str) {
                item = item.child(icons::concept(self.host.as_ref(), icon, 16.0, color));
            }
            if !label.is_empty() {
                let shown = crate::text::transform(&label, lcx.style.text_transform.as_deref()).into_owned();
                if lcx.style.letter_spacing != 0.0 {
                    // Tracked as measured: the item's size and weight.
                    let (size, font) = (item_ts.font_size, item_font.clone());
                    let tw = natives::tracked_width(window, &font, size, &shown, lcx.style.letter_spacing);
                    let t = natives::Tracked { font, size, ink: color, ..lcx.tracked(vec![shown], "left", false) };
                    item = item.child(natives::tracked_text(t).flex_none().w(px(tw)).h(px(lcx.text_style.line_height)));
                } else {
                    item = item.child(SharedString::from(shown));
                }
            }
            row = row.child(item);
        }
        row.into_any_element()
    }

    /// One `bar` Segmented item: a column (the `icon` part over the caption
    /// `label` part), `flexGrow 1` / `flexBasis 0`, a navigation button
    /// whose selected item is the current page.
    #[allow(clippy::too_many_arguments)]
    /// VAPP-162 §3: `rail` = the item width of a vertical bar (a fixed
    /// rail-wide × tabBar item, not a share of the row); an option's
    /// `count` paints a badge at the icon's top-end corner.
    fn segmented_bar_item(&self, lcx: &LeafCx, index: u32, item_id: String, it: &Value, label: &str, value: Value, st: &[String], s: &PaintStyle, color: Hsla, ring: bool, disabled: bool, h: f32, rail: Option<f32>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let selected = st.iter().any(|x| x == "selected");
        let icon_ink = lcx.part("Segmented", "icon", st).color.unwrap_or(color);
        let label_ink = lcx.part("Segmented", "label", st).color.unwrap_or(color);
        let label_props = lcx.part_props("Segmented", "label", st);
        let caption = crate::measure::bar_caption(lcx.theme, lcx.mode, lcx.text_style);
        let weight = label_props.get("fontWeight").and_then(Value::as_u64).map(|w| w as u16).unwrap_or(lcx.text_style.font_weight);
        let icon_size = crate::paint::parts::control(lcx.theme, "iconMd", 20.0);
        let (xxs, xs) = (spacing(lcx.theme, "xxs"), spacing(lcx.theme, "xs"));
        let badge = eui_core::segmented::option_badge(Some("bar"), it);
        let base = div().id(SharedString::from(item_id.clone())).flex().flex_col().items_center().justify_center().gap(px(xxs)).h(px(h)).py(px(xs));
        let base = match rail {
            Some(rw) => base.flex_none().w(px(rw)),
            None => base.flex_1().flex_basis(px(0.0)).min_w(px(0.0)),
        };
        let mut item = styled_box(base, s, 80.0, h)
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(eui_core::segmented::item_accessibility_label(label, badge.as_deref())))
            .aria_selected(selected);
        if ring && s.shadows.is_empty() {
            let rc = lcx.theme_color("ring").unwrap_or(lcx.ink.opacity(0.5));
            item = item.border_2().border_color(rc);
        }
        if !disabled {
            let hid = item_id.clone();
            item = item
                .cursor_pointer()
                .on_hover(cx.listener(move |this, h: &bool, _, cx| this.hover(&hid, *h, cx)))
                .on_click(cx.listener(move |this, _, window, cx| this.segmented_select(index, value.clone(), window, cx)));
        }
        if let Some(icon) = it.get("icon").and_then(Value::as_str) {
            let mut holder = div().relative().flex_none().size(px(icon_size)).child(icons::concept(self.host.as_ref(), icon, icon_size, icon_ink));
            if let Some(text) = badge.as_deref() {
                holder = holder.child(segmented_badge(lcx, text, icon_size, st, window));
            }
            item = item.child(holder);
        }
        if !label.is_empty() {
            let font = crate::measure::make_font(lcx.font.family.clone(), weight);
            item = item.child(
                div()
                    .max_w_full()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font(font)
                    .text_size(px(caption.font_size))
                    .line_height(px(caption.line_height))
                    .text_color(label_ink)
                    .child(SharedString::from(label.to_string())),
            );
        }
        item.into_any_element()
    }

    fn paint_indicator(&self, lcx: &LeafCx, index: u32, cx: &mut Context<Self>) -> AnyElement {
        let count = lcx.num("count").unwrap_or(0.0).max(0.0) as usize;
        let page = lcx.num("page").unwrap_or(0.0).max(0.0) as usize;
        let owner = self.cache.owner_of(index);
        let gap = spacing(lcx.theme, "xs");
        let mut row = lcx.row(div().absolute().left_0().bottom_0().w(px(lcx.w)).h(px(lcx.h))).items_center().justify_center().gap(px(gap)).overflow_hidden();
        for i in 0..count {
            let states: Vec<String> = if i == page { vec!["selected".into()] } else { vec![] };
            let s = lcx.part("Carousel", "indicator", &states);
            let props = lcx.part_props("Carousel", "indicator", &states);
            // #EXP-2293: a dot is `height` tall and `width` wide (the
            // selected one may be a capsule), rounded to a pill.
            let h = px_prop(&props, "height").or_else(|| px_prop(&props, "width")).unwrap_or(8.0).min(lcx.h.max(1.0));
            let w = px_prop(&props, "width").unwrap_or(h).max(h);
            let fallback = if i == page { lcx.theme_color("primary") } else { lcx.theme_color("border") };
            let s = PaintStyle { bg: s.bg.or(fallback), radii: [h / 2.0; 4], ..s };
            row = row.child(
                styled_box(div().id(SharedString::from(format!("{}.dot.{i}", lcx.node.id))).flex_none().w(px(w)).h(px(h)), &s, w, h)
                    .cursor_pointer()
                    .role(gpui::Role::Tab)
                    .aria_label(SharedString::from(self.carousel_dot_label(i, count)))
                    .aria_selected(i == page)
                    .on_click(cx.listener(move |this, _, _, cx| this.fire(owner, "change", Some(json!({"page": i})), cx))),
            );
        }
        row.into_any_element()
    }

    /// Whether a layer is placed against the viewport (not an anchor).
    fn viewport_layer(layer: &Layer) -> bool {
        layer.placement.is_none() && layer.position != "point"
    }

    /// #VAPP-252: a modal layer is open and hangs from the window.
    pub(crate) fn layers_lifted(&self) -> bool {
        self.lift_layers && self.layers.iter().any(|l| l.modal)
    }

    /// Where a layer paints, from its core frame: a viewport-placed one in
    /// the region the host shows; #VAPP-252 under `lift_layers` a modal at
    /// its place in the window, a popup anchored inside a modal with it.
    pub(crate) fn layer_offset(&self, layer: &Layer) -> (f32, f32) {
        // VAPP-281: a hosted popup paints with its root at (0, 0) of the
        // host's popup.
        if layer.hosted {
            let f = self.frames.get(layer.root as usize).copied().unwrap_or_default();
            return (-f.x, -f.y);
        }
        if self.lift_layers && layer.class == LayerClass::Overlay {
            let modal = if layer.modal { Some(layer) } else { self.layers.iter().take_while(|l| l.root != layer.root).filter(|l| l.modal).last() };
            if let Some(modal) = modal {
                let f = self.frames.get(modal.root as usize).copied().unwrap_or_default();
                let (x, y) = window_layer_at(&modal.position, (f.w, f.h), self.window_size, self.dialog_holds.get(&modal.owner).copied());
                return (x - f32::from(self.origin.x) - f.x, y - f32::from(self.origin.y) - f.y);
            }
        }
        (0.0, if Self::viewport_layer(layer) { self.visible.top } else { 0.0 })
    }

    /// VAPP-281: the hosted popup layer `owner` as an element with its root
    /// at (0, 0), sized to the root frame, for the HOST to render in its
    /// own popup (any window: presses, hover and keys route back to this
    /// view, which owns the surface). `None` when no such layer is open.
    pub fn hosted_popup_element(&mut self, owner: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let k = self.layers.iter().position(|l| l.hosted && l.owner == owner)?;
        let layer = self.layers[k].clone();
        if layer.kind == "Menu" {
            self.hosted_key_windows.insert(layer.owner.clone(), window.window_handle().window_id());
        }
        let f = self.frames.get(layer.root as usize).copied().unwrap_or_default();
        // #EXP-2045: the host's popup is a window of its own, with frames of
        // its own. Its paint reads the clock now: the motion clock is the
        // one the surface window's last frame set, and that window need not
        // draw while the popup enters (on eDE it drew none: the list's enter
        // painted at opacity 0 and stayed so). While anything moves, its own
        // window draws again a frame later.
        let now = self.clock();
        self.motion.now = Some(now);
        if self.motion.active(now) {
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(HOSTED_FRAME).await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
        }
        let shown = self.motion.layer_progress(&layer.owner, now).unwrap_or(1.0);
        let painted = self.hosted_shown.entry(layer.owner.clone()).or_insert((1.0, 0));
        *painted = (shown, painted.1 + 1);
        let el = self.paint_layer_at(k, &layer, None, window, cx);
        // #EDE-155: the popup's window is not under the surface's root, so
        // it carries the root's type itself: anything inside that inherits
        // (an Avatar's initials, a section label) paints in the theme's
        // family, never gpui's `.SystemUIFont` (which panics when the
        // machine has none of its fallbacks).
        let theme = self.surface.theme().cloned();
        let ink = crate::paint::parts::default_ink(theme.as_deref(), self.surface.mode());
        Some(div().relative().w(px(f.w)).h(px(f.h)).font(self.default_font()).text_size(px(14.0)).line_height(px(20.0)).text_color(ink).child(el).into_any_element())
    }

    /// #EXP-2045: how much of the hosted popup layer `owner` its host's last
    /// paint showed: its enter's progress, 1 = all of it (`None` = never
    /// painted).
    pub fn hosted_popup_shown(&self, owner: &str) -> Option<f32> {
        self.hosted_shown.get(owner).map(|(shown, _)| *shown)
    }

    /// #EXP-2045: how many times its host painted the hosted popup layer
    /// `owner` since it opened.
    pub fn hosted_popup_paints(&self, owner: &str) -> u64 {
        self.hosted_shown.get(owner).map_or(0, |(_, paints)| *paints)
    }

    /// VAPP-281: the host closes a hosted popup (its compositor dismissed
    /// it: a press outside, `xdg_popup.popup_done`); a non-dismissible one
    /// stays.
    pub fn dismiss_hosted_popup(&mut self, owner: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(root) = self.layers.iter().find(|l| l.hosted && l.owner == owner).map(|l| l.root) {
            // #EXP-2024: the host dismisses after a press anywhere (another
            // window, the desktop). Only a press on this layer's own trigger
            // that is still going on is the toggle its release must not open
            // again; after a press elsewhere the next press on the trigger
            // opens it (it was eaten: every second open took two presses).
            let on_trigger = self.pressed.as_deref().and_then(|id| self.cache.index_of(id)).and_then(|i| self.cache.node(i)).is_some_and(|n| n.trigger_for.as_deref() == Some(owner));
            self.dismiss_layer_at(root, window, cx);
            if !on_trigger {
                self.just_dismissed = None;
            }
        }
    }

    /// An open layer: the scrim (modal ones), the content root at its
    /// surface-coordinate frame (viewport-placed ones moved into the region
    /// the host shows), the enter animation, outside-press dismissal.
    pub(crate) fn paint_layer(&mut self, k: usize, layer: &Layer, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.paint_layer_at(k, layer, None, window, cx)
    }

    /// A layer at an explicit progress (`exit` = an exiting ghost's 1 → 0
    /// fade: not hit-tested, no dismissal), else its enter animation's.
    pub(crate) fn paint_layer_at(&mut self, k: usize, layer: &Layer, exit: Option<f32>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let root = layer.root;
        let ghost = exit.is_some();
        let (shift_x, shift) = self.layer_offset(layer);
        let progress = exit.or_else(|| self.motion.layer_progress(&layer.owner, self.now()));
        let mut container = div().absolute().left(px(shift_x)).top(px(shift));
        if layer.modal {
            let theme = self.surface.theme().cloned();
            let owner_props = self.cache.index_of(&layer.owner).and_then(|o| self.cache.node(o)).map(|o| o.props.clone()).unwrap_or_default();
            let overlay = PaintStyle::from_visual(&part_visual(theme.as_deref(), self.surface.mode(), &layer.kind, "overlay", &owner_props, &["open".to_string()]));
            let scrim = overlay.bg.unwrap_or(gpui::black().opacity(0.5));
            let height = if self.visible.height > 0.0 { self.visible.height } else { self.surface_height.max(self.viewport_height) };
            // #VAPP-252: lifted, the scrim is the whole window's.
            let (left, top, w, h) = if self.lift_layers {
                (-f32::from(self.origin.x) - shift_x, -f32::from(self.origin.y) - shift, self.window_size.0, self.window_size.1)
            } else {
                (0.0, 0.0, self.width, height)
            };
            let scrim_el = div()
                .id(SharedString::from(format!("{}.overlay{}", layer.owner, if ghost { ".exit" } else { "" })))
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w))
                .h(px(h))
                .bg(scrim)
                .when_some(progress, |d, p| d.opacity(p));
            container = container.child(if ghost {
                scrim_el
            } else {
                scrim_el.occlude().on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dismiss_layer_at(root, window, cx);
                }))
            });
        }
        if self.cache.node(root).is_some_and(|n| !n.hidden) {
            let f = self.frames.get(root as usize).copied().unwrap_or_default();
            let place = Place::at((f.x, f.y), (f.x + shift_x, f.y + shift), None);
            let inner = self.paint_node(root, Place { origin: (f.x, f.y), ..place }, window, cx);
            // The root div sits at its own frame inside a wrapper at (0,0);
            // the wrapper owns the occlusion and the outside press.
            // The enter rises in; an exit is opacity only (EXP-1243).
            let rise = progress.filter(|_| !ghost).map(|p| (1.0 - p) * if layer.position == "top" { -8.0 } else { 8.0 }).unwrap_or(0.0);
            let (dx, dy) = self.sheet_drag.as_ref().filter(|d| d.root == root && !ghost).map(|d| d.offset).unwrap_or((0.0, 0.0));
            let mut wrap = div().id(SharedString::from(format!("{}.{}.{k}", layer.owner, if ghost { "exit" } else { "layer" }))).absolute().left(px(f.x + dx)).top(px(f.y + rise + dy)).w(px(f.w)).h(px(f.h)).when(!ghost, |d| d.occlude()).when_some(progress, |d, p| d.opacity(p));
            if let Some(el) = inner {
                wrap = wrap.child(el);
            }
            if ghost {
                return container.child(wrap).into_any_element();
            }
            if self.opens_on_hover(&layer.owner) {
                let owner = layer.owner.clone();
                wrap = wrap.on_hover(cx.listener(move |this, hovered: &bool, window, cx| this.hover_card(&owner, *hovered, window, cx)));
            }
            let outside = !layer.modal && layer.class == LayerClass::Overlay && layer.kind != "Tooltip";
            if outside {
                wrap = wrap.on_mouse_down_out(cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| this.outside_press(root, ev.position, window, cx)));
            }
            container = container.child(wrap);
        }
        container.into_any_element()
    }
}

/// #VAPP-252: where a lifted modal of `size` lands in the window (`position`
/// = the core's: `centered`, or the edge it hangs from). A Dialog is centred
/// (`OVERLAY_PADDING` clear of the top when it is taller), a sheet on its
/// edge; a top or bottom sheet is the window's width (#VAPP-253,
/// `set_layer_viewport`), so centring it lands it on the window's left.
/// EXP-1676: `held` = the Dialog's first height: it HOLDS its bottom edge at
/// `centre + held/2` while its content grows or shrinks (the core's rule).
pub(crate) fn window_layer_at(position: &str, size: (f32, f32), window: (f32, f32), held: Option<f32>) -> (f32, f32) {
    let (w, h) = size;
    let (win_w, win_h) = window;
    let centre_x = (win_w - w) / 2.0;
    let pad = eui_core::overlay::OVERLAY_PADDING as f32;
    match position {
        "left" => (0.0, 0.0),
        "right" => (win_w - w, 0.0),
        "top" => (centre_x, 0.0),
        "bottom" => (centre_x, win_h - h),
        _ => match held {
            Some(h0) => (centre_x, (win_h / 2.0 + h0.min((win_h - 2.0 * pad).max(0.0)) / 2.0 - h).max(pad)),
            None => (centre_x, ((win_h - h) / 2.0).max(pad)),
        },
    }
}

/// #EXP-1762 (interactions-round1.json composerSlots `field`): a flat
/// Composer's Textarea `(top, height)` in a row `row_h` tall: its text
/// starts `pad_top` (the field recipe's `paddingTop`) below the row's top,
/// one line or grown; the widget draws its text `inset` below its own top,
/// so it sits that inset higher and reaches the row's bottom.
pub(crate) fn flat_field_box(row_h: f32, pad_top: f32, inset: f32) -> (f32, f32) {
    let top = pad_top - inset;
    (top, (row_h - top).max(0.0))
}

/// Did the user pick something (the trigger shows a value, not the
/// placeholder)?
fn has_value(n: &PlacedNode) -> bool {
    let set = |k: &str| match n.props.get(k) {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        _ => true,
    };
    set("value") || set("start") || set("end")
}

/// A linear gradient over the box: gpui paints two stops; more stops are
/// chained as segments along an axis-aligned angle (others use the end
/// stops).
fn gradient(g: &crate::paint::GradientPaint, w: f32, h: f32, radii: [f32; 4]) -> AnyElement {
    let first = g.stops[0];
    let last = *g.stops.last().unwrap_or(&first);
    if g.stops.len() == 2 || (g.angle % 90.0).abs() > 0.01 {
        return rounded(div().absolute().top_0().left_0().w(px(w)).h(px(h)).bg(linear_gradient(g.angle, linear_color_stop(first.0, first.1), linear_color_stop(last.0, last.1))), radii).into_any_element();
    }
    // Axis-aligned, 3+ stops: one 2-stop segment per pair.
    let a = g.angle.rem_euclid(360.0);
    let horizontal = (a - 90.0).abs() < 0.01 || (a - 270.0).abs() < 0.01;
    let reversed = (a - 270.0).abs() < 0.01 || a.abs() < 0.01;
    let len = if horizontal { w } else { h };
    let mut out = rounded(div().absolute().top_0().left_0().w(px(w)).h(px(h)).overflow_hidden(), radii);
    for pair in g.stops.windows(2) {
        let (s0, s1) = (pair[0], pair[1]);
        let (o0, o1) = if reversed { (1.0 - s1.1, 1.0 - s0.1) } else { (s0.1, s1.1) };
        let (c0, c1) = if reversed { (s1.0, s0.0) } else { (s0.0, s1.0) };
        let start = o0 * len;
        let size = ((o1 - o0) * len).max(0.0);
        let seg = div().absolute().bg(linear_gradient(if horizontal { 90.0 } else { 180.0 }, linear_color_stop(c0, 0.0), linear_color_stop(c1, 1.0)));
        out = out.child(if horizontal { seg.top_0().h(px(h)).left(px(start)).w(px(size)) } else { seg.left_0().w(px(w)).top(px(start)).h(px(size)) });
    }
    out.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lifted_modal_hangs_from_the_window() {
        let window = (1000.0, 600.0);
        assert_eq!(window_layer_at("centered", (400.0, 200.0), window, None), (300.0, 200.0));
        assert_eq!(window_layer_at("centered", (400.0, 590.0), window, None), (300.0, 8.0), "a tall Dialog stays clear of the top");
        assert_eq!(window_layer_at("right", (448.0, 600.0), window, None), (552.0, 0.0));
        assert_eq!(window_layer_at("left", (448.0, 600.0), window, None), (0.0, 0.0));
        assert_eq!(window_layer_at("bottom", (1000.0, 300.0), window, None), (0.0, 300.0));
        assert_eq!(window_layer_at("top", (1000.0, 300.0), window, None), (0.0, 0.0));
    }

    /// EXP-1676: a lifted Dialog that grew (a refused save's inline errors)
    /// keeps its bottom edge where it opened; never above the top padding.
    #[test]
    fn a_lifted_dialog_holds_its_bottom_edge() {
        let window = (1000.0, 600.0);
        let opened = window_layer_at("centered", (400.0, 200.0), window, Some(200.0));
        assert_eq!(opened, (300.0, 200.0), "as opened: centred");
        let grown = window_layer_at("centered", (400.0, 260.0), window, Some(200.0));
        assert_eq!(grown.1 + 260.0, 400.0, "the bottom edge holds");
        assert_eq!(window_layer_at("centered", (400.0, 590.0), window, Some(200.0)).1, 8.0, "a tall one stops at the top padding");
    }

    /// #EXP-1762 composerSlots `field`: a flat field's text starts the
    /// recipe's paddingTop below the row's top, one line (the disc's row)
    /// or grown, the widget reaching the row's bottom.
    #[test]
    fn a_flat_composer_sets_its_text_at_the_field_top_padding() {
        let ey = f32::from(gpui_component::Size::Medium.input_py());
        for (row, pad) in [(36.0, 8.0), (68.0, 8.0), (32.0, 4.25), (56.75, 4.25)] {
            let (top, h) = flat_field_box(row, pad, ey);
            assert!((top + ey - pad).abs() < 1e-4, "row {row}: the text's top is the field's paddingTop");
            assert!((top + h - row).abs() < 1e-4, "row {row}: the field reaches the row's bottom");
        }
    }

    #[test]
    fn rounded_clips_pass_to_children_in_their_corners() {
        let card = Clip { x: 0.0, y: 0.0, w: 200.0, h: 100.0, radii: [12.0; 4] };
        assert_eq!(inherit_radii([0.0; 4], (0.0, 0.0, 200.0, 60.0), &card), [12.0, 12.0, 0.0, 0.0], "a flush header image rounds its top corners");
        assert_eq!(inherit_radii([0.0; 4], (4.0, 4.0, 192.0, 92.0), &card), [8.0; 4], "an inset child takes the radius minus the inset");
        assert_eq!(inherit_radii([0.0; 4], (20.0, 20.0, 20.0, 20.0), &card), [0.0; 4], "a child away from the corners keeps square ones");
        assert_eq!(inherit_radii([16.0, 0.0, 0.0, 0.0], (0.0, 0.0, 10.0, 10.0), &card)[0], 16.0, "its own larger radius wins");
    }
}

/// A caught panic's message (`&str` / `String` payloads).
pub(crate) fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panicked".into())
}

/// A node's component + props, hashed (what a failed paint is keyed on).
fn props_hash(n: &PlacedNode) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    n.component.hash(&mut h);
    serde_json::to_string(&n.props).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// VAPP-162 §3: a `bar` item's count badge (the `Segmented/badge` recipe:
/// min width 16 × 16, padding xxs, a full radius, the primary fill, xs
/// medium text), its centre on the icon box's top-end corner (top-left
/// under RTL).
fn segmented_badge(lcx: &LeafCx, text: &str, icon: f32, states: &[String], window: &Window) -> AnyElement {
    let p = lcx.part_props("Segmented", "badge", states);
    let s = lcx.part("Segmented", "badge", states);
    let size = px_prop(&p, "fontSize").unwrap_or(12.0);
    let lh = px_prop(&p, "lineHeight").unwrap_or(16.0);
    let weight = p.get("fontWeight").and_then(Value::as_u64).map(|w| w as u16).unwrap_or(500);
    let font = crate::measure::make_font(lcx.font.family.clone(), weight);
    let pad = px_prop(&p, "paddingHorizontal").or_else(|| px_prop(&p, "padding")).unwrap_or(2.0);
    let bh = px_prop(&p, "height").unwrap_or(16.0);
    let bw = (natives::tracked_width(window, &font, size, text, 0.0) + 2.0 * pad).max(px_prop(&p, "minWidth").unwrap_or(16.0)).ceil();
    let cx_ = if lcx.rtl { 0.0 } else { icon };
    let ink = s.color.unwrap_or(lcx.ink);
    div()
        .absolute()
        .left(px(cx_ - bw / 2.0))
        .top(px(-bh / 2.0))
        .w(px(bw))
        .h(px(bh))
        .rounded(px(bh / 2.0))
        .when_some(s.bg, |d, bg| d.bg(bg))
        .flex()
        .items_center()
        .justify_center()
        .font(font)
        .text_size(px(size))
        .line_height(px(lh))
        .text_color(ink)
        .whitespace_nowrap()
        .child(SharedString::from(text.to_string()))
        .into_any_element()
}

/// #VAPP-282: the theme colour of a calendar event dot's tone.
fn mark_token(tone: &str) -> &'static str {
    match tone {
        "success" => "success",
        "warning" => "warning",
        "danger" | "destructive" => "destructive",
        "info" => "info",
        "neutral" | "muted" => "mutedForeground",
        _ => "primary",
    }
}

/// Round 8: a Checkbox (its root or its `box` part, whose props carry it)
/// in the MIXED state (`indeterminate: true`).
pub(crate) fn is_mixed(n: &PlacedNode) -> bool {
    (n.component == "Checkbox" || n.owner_component.as_deref() == Some("Checkbox")) && n.props.get("indeterminate").and_then(Value::as_bool) == Some(true)
}

impl SurfaceView {
    /// EXP-1832 (fixtures/list-reorder.json): the live List drag over the
    /// surface: the drop line (2px primary from the row's indent, a ring at
    /// its start) or the into highlight (a primary ring + a faint primary
    /// fill), and the lifted copy of the dragged row following the pointer
    /// (the row painted again on the popover colour, lifted by a shadow).
    pub(crate) fn paint_list_drag(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        use eui_core::list_reorder::{LIST_INTO_FILL, LIST_LIFT_OPACITY};
        // The ring and the into outline are `LIST_DROP_LINE` (2) wide: `border_2`.
        if self.list_paint.is_empty() {
            return None;
        }
        let theme = self.surface.theme().cloned();
        let mode = self.surface.mode();
        let color = |name: &str| theme_color(theme.as_deref(), mode, name);
        let primary = color("primary").unwrap_or(gpui::blue());
        let background = color("background").unwrap_or(gpui::black());
        let popover = color("popover").or_else(|| color("card")).unwrap_or(background);
        let radius = theme.as_deref().and_then(|t| t.tokens.radius.get("md").copied()).unwrap_or(10.0) as f32; // #EXP-2421: the default theme's `radius.md`
        let mut layer = div().id("exponential-ui-list-drag").absolute().top_0().left_0().size_full();
        for p in &self.list_paint {
            let (sx, sy) = self.scroll_above(p.list_index);
            let at = |f: eui_core::surface::Frame| (f.x - sx, f.y - sy, f.w, f.h);
            if let Some((x, y, w, h)) = p.into.map(at) {
                layer = layer.child(div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).rounded(px(radius)).bg(primary.opacity(LIST_INTO_FILL)).border_2().border_color(primary));
            }
            if let Some((x, y, w, h)) = p.line.map(at) {
                layer = layer.child(div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).rounded(px(1.0)).bg(primary));
            }
            if let Some((x, y, w, h)) = p.ring.map(at) {
                layer = layer.child(div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).rounded_full().bg(background).border_2().border_color(primary));
            }
            // #EXP-2027: a row from outside the List: the host's drag
            // carries its copy, the List paints only the drop.
            if p.external {
                continue;
            }
            let (x, y, w, h) = at(p.lift);
            let row = self.frames.get(p.row as usize).copied().unwrap_or_default();
            self.ghosting.set(true);
            let copy = self.paint_node(p.row, Place::at((row.x, row.y), (x, y), None), window, cx);
            self.ghosting.set(false);
            let shadow = gpui::BoxShadow { color: gpui::black().opacity(0.35), offset: gpui::point(px(0.0), px(8.0)), blur_radius: px(24.0), spread_radius: px(0.0), inset: false };
            layer = layer.child(
                div()
                    .id("exponential-ui-list-lift")
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(radius))
                    .bg(popover)
                    .shadow(vec![shadow])
                    .opacity(LIST_LIFT_OPACITY)
                    .children(copy),
            );
        }
        Some(layer.into_any_element())
    }
}
