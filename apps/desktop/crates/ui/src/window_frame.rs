//! Rounded Linux CSD window frame (EXP-269).
//!
//! Vendored adaptation of gpui-component's `window_border.rs` (rev a9a7341,
//! Apache-2.0; itself derived from zed's `window_shadow.rs` example). This
//! file is Apache-2.0, NOT the repository licence — see the `NOTICE` and
//! `LICENSE-APACHE-2.0` files at the root of this crate. Two deliberate
//! deltas from the stock version — which is why we carry a copy at all
//! (upstream hardcodes `BORDER_RADIUS: px(0.0)`):
//!
//! 1. [`FRAME_RADIUS`] is 12px (the glass section radius), and
//! 2. ALL FOUR corners are rounded (stock only rounds the top pair).
//!
//! The stock `Root` frame is disabled (`Root::bordered(false)` +
//! a transparent Root background) and every window's root view wraps its
//! content in [`window_frame`] instead. Non-Linux platforms and the Linux
//! server-decoration fallback render a pass-through. `window_paddings` is NOT
//! copied — the public `gpui_component::window_paddings` stays the source of
//! truth for inset math (it is radius-independent).

use gpui::{
    div, point, prelude::FluentBuilder as _, px, AnyElement, App, Corners, CursorStyle, Decorations,
    Edges, Hsla, InteractiveElement as _, IntoElement, MouseButton, ParentElement, Pixels, Point,
    RenderOnce, ResizeEdge, Size, Styled, Tiling, Window,
};

use gpui_component::ActiveTheme;

#[cfg(not(target_os = "linux"))]
const SHADOW_SIZE: Pixels = px(0.0);
#[cfg(target_os = "linux")]
const SHADOW_SIZE: Pixels = px(12.0);
const BORDER_SIZE: Pixels = px(1.0);
/// Half-width of the resize hit band on each side of the visible frame.
const RESIZE_HIT_SIZE: Pixels = px(4.0);
/// EXP-269: rounded window corners — the glass section radius.
const FRAME_RADIUS: Pixels = px(12.0);

/// Create a new rounded window frame.
pub(crate) fn window_frame() -> WindowFrame {
    WindowFrame::default()
}

/// Renders the custom rounded window border and shadow on Linux CSD;
/// pass-through everywhere else.
#[derive(IntoElement, Default)]
pub(crate) struct WindowFrame {
    children: Vec<AnyElement>,
}

/// The visible frame's per-corner radius — zero on every corner the frame
/// itself renders square (server decorations, or a tiled edge).
///
/// **Every layer that paints to the window EDGE must apply these radii to
/// itself.** gpui's `ContentMask` is a plain rectangle (`ContentMask { bounds }`
/// at the pinned rev), so the `overflow_hidden` on the frame does NOT clip a
/// child's background quad to the rounded corner: the child keeps painting
/// its square corner into the 12px notch outside the arc, and on Linux CSD
/// that reads as an opaque "black corner" sticking out from behind the
/// rounded frame. Only the element that actually paints can round itself —
/// hence this is a shared helper rather than something the frame can enforce.
pub(crate) fn frame_radii(window: &Window) -> Corners<Pixels> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Corners::all(px(0.0));
    };
    let radius = |rounded: bool| if rounded { FRAME_RADIUS } else { px(0.0) };
    Corners {
        top_left: radius(!(tiling.top || tiling.left)),
        top_right: radius(!(tiling.top || tiling.right)),
        bottom_right: radius(!(tiling.bottom || tiling.right)),
        bottom_left: radius(!(tiling.bottom || tiling.left)),
    }
}

/// Horizontal width the Linux CSD frame takes out of the viewport: the
/// shadow padding plus the 1px border on each untiled side. [`WindowFrame`]
/// renders both INSIDE the window's bounds, so `Window::viewport_size` minus
/// this is what content can actually use — width budgets computed from the
/// viewport (the titlebar tab strip, EXP-343) must subtract it or they run
/// ~26px long and overflow into the window controls. Zero off Linux CSD and
/// on tiled edges (a tiled side drops both its shadow and its border).
pub(crate) fn frame_horizontal_chrome(window: &Window) -> Pixels {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return px(0.0);
    };
    let side = |tiled: bool| if tiled { px(0.0) } else { SHADOW_SIZE + BORDER_SIZE };
    side(tiling.left) + side(tiling.right)
}

/// Vertical counterpart of [`frame_horizontal_chrome`]: the shadow padding
/// plus the 1px border the Linux CSD frame takes off the top and bottom of
/// the viewport (EXP-716: a window sized to its content must add it back).
pub(crate) fn frame_vertical_chrome(window: &Window) -> Pixels {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return px(0.0);
    };
    let side = |tiled: bool| if tiled { px(0.0) } else { SHADOW_SIZE + BORDER_SIZE };
    side(tiling.top) + side(tiling.bottom)
}

/// EXP-781: how far a bottom-flush control must sit ABOVE the content box's
/// bottom edge to stay clickable.
///
/// Under Linux CSD the frame draws a 1px border there and
/// [`resize_hit_zones`] lays an absolute cursor/drag overlay `RESIZE_HIT_SIZE`
/// deep INSIDE it, so the last few pixels of the content box belong to the
/// window resize, not to whatever is painted under them — the session bar
/// mounts flush with that edge and lost its bottom row of hit area. Zero
/// everywhere else (server decorations have no such overlay; macOS reports
/// `Decorations::Server`) and on a tiled bottom edge, which drops both.
pub(crate) fn frame_bottom_resize_inset(window: &Window) -> Pixels {
    match window.window_decorations() {
        Decorations::Client { tiling } if !tiling.bottom => BORDER_SIZE + RESIZE_HIT_SIZE,
        _ => px(0.0),
    }
}

/// [`frame_vertical_chrome`] for a window that does not exist yet: the
/// untiled Linux CSD frame (shadow + border, top and bottom), zero elsewhere.
pub(crate) fn untiled_frame_vertical_chrome() -> Pixels {
    if cfg!(target_os = "linux") {
        (SHADOW_SIZE + BORDER_SIZE) * 2.
    } else {
        px(0.0)
    }
}

/// Apply [`frame_radii`] to a layer that paints to ALL FOUR window edges —
/// the full-size page-gradient background every `window_frame()` host puts
/// directly inside the frame. A no-op off Linux CSD (all radii zero).
pub(crate) fn round_to_frame<E: Styled>(el: E, window: &Window) -> E {
    apply_radii(el, frame_radii(window))
}

fn apply_radii<E: Styled>(el: E, radii: Corners<Pixels>) -> E {
    el.rounded_tl(radii.top_left)
        .rounded_tr(radii.top_right)
        .rounded_br(radii.bottom_right)
        .rounded_bl(radii.bottom_left)
}

/// Per-side inset of the visible frame from the outer window bounds.
fn client_frame_insets(shadow_size: Pixels, tiling: &Tiling) -> Edges<Pixels> {
    let mut insets = Edges::all(shadow_size);
    if tiling.top {
        insets.top = px(0.0);
    }
    if tiling.bottom {
        insets.bottom = px(0.0);
    }
    if tiling.left {
        insets.left = px(0.0);
    }
    if tiling.right {
        insets.right = px(0.0);
    }
    insets
}

impl ParentElement for WindowFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for WindowFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let decorations = window.window_decorations();
        // Keep the platform client inset stable even when fully tiled —
        // clearing it makes the first resize after restore double-count the
        // shadow in `compute_outer_size` and the window jumps larger.
        let platform_inset = SHADOW_SIZE;
        let visual_shadow = match decorations {
            Decorations::Client { tiling }
                if tiling.top && tiling.bottom && tiling.left && tiling.right =>
            {
                px(0.0)
            }
            _ => SHADOW_SIZE,
        };
        if matches!(decorations, Decorations::Client { .. }) {
            window.set_client_inset(platform_inset);
        }
        let window_size = window.window_bounds().get_bounds().size;
        let radii = frame_radii(window);

        div()
            .id("window-backdrop")
            .bg(gpui::transparent_black())
            .map(|div| match decorations {
                Decorations::Server => div,
                Decorations::Client { tiling, .. } => apply_radii(
                    div.flex()
                        .flex_col()
                        .overflow_hidden()
                        .bg(gpui::transparent_black()),
                    radii,
                )
                    .when(!tiling.top, |div| div.pt(visual_shadow))
                    .when(!tiling.bottom, |div| div.pb(visual_shadow))
                    .when(!tiling.left, |div| div.pl(visual_shadow))
                    .when(!tiling.right, |div| div.pr(visual_shadow))
                    .on_mouse_down(MouseButton::Left, move |_, window, _| {
                        let Decorations::Client { tiling } = window.window_decorations() else {
                            return;
                        };
                        if tiling.top && tiling.bottom && tiling.left && tiling.right {
                            return;
                        }
                        let size = window.window_bounds().get_bounds().size;
                        let pos = window.mouse_position();
                        let insets = client_frame_insets(platform_inset, &tiling);

                        if let Some(edge) =
                            resize_edge(pos, size, insets, &tiling, RESIZE_HIT_SIZE)
                        {
                            window.start_window_resize(edge)
                        }
                    }),
            })
            .size_full()
            .when_some(
                match decorations {
                    Decorations::Client { tiling } if !tiling.is_tiled() => Some(window_shadow(
                        window_size,
                        visual_shadow,
                        radii,
                        window.scale_factor(),
                    )),
                    _ => None,
                },
                |this, shadow| this.child(shadow),
            )
            .child(
                div()
                    .cursor(CursorStyle::default())
                    .map(|div| match decorations {
                        Decorations::Server => div.size_full(),
                        Decorations::Client { tiling } => apply_radii(
                            div.flex_1().min_h_0().min_w_0().overflow_hidden(),
                            radii,
                        )
                            .border_color(cx.theme().window_border)
                            .when(!tiling.top, |div| div.border_t(BORDER_SIZE))
                            .when(!tiling.bottom, |div| div.border_b(BORDER_SIZE))
                            .when(!tiling.left, |div| div.border_l(BORDER_SIZE))
                            .when(!tiling.right, |div| div.border_r(BORDER_SIZE)),
                    })
                    // EXP-521: NO blanket `on_mouse_move` + `stop_propagation`
                    // here (it rode in with the Zed CSD example in EXP-269).
                    // Our frame styles resize cursors via the dedicated
                    // `resize_hit_zones` overlay, so the stopper protected
                    // nothing — while starving every window-level bubble
                    // listener of mouse moves, which is exactly what the
                    // gpui-base TextSelection layer needs for pointer sweeps.
                    .bg(gpui::transparent_black())
                    .children(self.children),
            )
            .when(matches!(decorations, Decorations::Client { .. }), |this| {
                let Decorations::Client { tiling, .. } = decorations else {
                    return this;
                };
                this.child(div().absolute().size_full().children(resize_hit_zones(
                    window_size,
                    platform_inset,
                    RESIZE_HIT_SIZE,
                    &tiling,
                )))
            })
    }
}

/// #EXP-2555: the window's drop shadow, painted only along the frame's rim.
///
/// One `BoxShadow` on the content box shaded every pixel of the window: the
/// shadow quad spans the whole frame, and its gaussian (four samples per
/// pixel) ran under all the opaque content too, on every redrawn pixel (a
/// board switch redraws ~0.6 Mpx: ~0.9 ms of GPU on the Intel rig). The same
/// shadow is now painted four times, each clipped to one strip of
/// [`shadow_rim`]; the strips cover every pixel where the shadow shows (the
/// padding and the rounded corners' notches) and leave out the content's
/// opaque middle, where nothing of it shows.
fn window_shadow(window_size: Size<Pixels>, shadow: Pixels, radii: Corners<Pixels>, scale: f32) -> AnyElement {
    let radius = radii.top_left.max(radii.top_right).max(radii.bottom_right).max(radii.bottom_left);
    let content = Size::new(window_size.width - shadow * 2., window_size.height - shadow * 2.);
    // Laid out like the resize overlay: from the padded content box's origin.
    let frame_origin = point(shadow, shadow);
    div()
        .absolute()
        .size_full()
        .children(shadow_rim(window_size, shadow, radius, scale).into_iter().map(|strip| {
            let origin = strip.origin - frame_origin;
            div()
                .absolute()
                .left(origin.x)
                .top(origin.y)
                .w(strip.size.width)
                .h(strip.size.height)
                .overflow_hidden()
                .child(
                    apply_radii(
                        div()
                            .absolute()
                            .left(shadow - strip.origin.x)
                            .top(shadow - strip.origin.y)
                            .w(content.width)
                            .h(content.height),
                        radii,
                    )
                    .shadow(vec![gpui::BoxShadow {
                        color: Hsla { h: 0., s: 0., l: 0., a: 0.3 },
                        blur_radius: shadow / 2.,
                        spread_radius: px(0.),
                        offset: point(px(0.0), px(0.0)),
                        inset: false,
                    }]),
                )
        }))
        .into_any_element()
}

/// The strips (window coordinates) [`window_shadow`] paints: top and bottom
/// across the window, left and right between them, each reaching past the
/// shadow padding by the corner radius plus a pixel, so the corners' notches
/// are inside. Disjoint, so no pixel is shaded twice, with their edges on
/// whole device pixels, so no pixel centre sits on the edge of two strips.
fn shadow_rim(window_size: Size<Pixels>, shadow: Pixels, radius: Pixels, scale: f32) -> [gpui::Bounds<Pixels>; 4] {
    let scale = scale.max(1. / 64.);
    let up = |v: Pixels| px((f32::from(v) * scale - 1e-3).ceil() / scale);
    let down = |v: Pixels| px((f32::from(v) * scale + 1e-3).floor() / scale);
    let (w, h) = (window_size.width, window_size.height);
    let depth = up(shadow + radius + px(1.0)).min(down(h / 2.)).min(down(w / 2.));
    let (bottom, right) = (down(h - depth), down(w - depth));
    let rect = |x: Pixels, y: Pixels, width: Pixels, height: Pixels| gpui::Bounds {
        origin: point(x, y),
        size: Size::new(width.max(px(0.0)), height.max(px(0.0))),
    };
    [
        rect(px(0.0), px(0.0), w, depth),
        rect(px(0.0), bottom, w, h - bottom),
        rect(px(0.0), depth, depth, bottom - depth),
        rect(right, depth, w - right, bottom - depth),
    ]
}

fn cursor_style_for_resize_edge(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// Cursor-only overlay for each resize edge/corner; resize starts from the
/// backdrop `on_mouse_down` via [`resize_edge`].
fn resize_hit_zones(
    window_size: Size<Pixels>,
    shadow_size: Pixels,
    hit_size: Pixels,
    tiling: &Tiling,
) -> Vec<AnyElement> {
    if tiling.top && tiling.bottom && tiling.left && tiling.right {
        return Vec::new();
    }

    let insets = client_frame_insets(shadow_size, tiling);
    let inner_left = insets.left;
    let inner_right = window_size.width - insets.right;
    let inner_top = insets.top;
    let inner_bottom = window_size.height - insets.bottom;
    // Overlay is laid out in the padded content box; convert from window coords.
    let frame_origin = point(insets.left, insets.top);
    let band = hit_size + hit_size;
    let span_x = inner_right - inner_left + band;
    let span_y = inner_bottom - inner_top + band;

    let mut zones: Vec<AnyElement> = Vec::new();

    let mut push_zone = |edge: ResizeEdge, origin: Point<Pixels>, zone_size: Size<Pixels>| {
        let origin = origin - frame_origin;
        zones.push(
            div()
                .absolute()
                .left(origin.x)
                .top(origin.y)
                .w(zone_size.width)
                .h(zone_size.height)
                .cursor(cursor_style_for_resize_edge(edge))
                .into_any_element(),
        );
    };

    if !tiling.top {
        push_zone(
            ResizeEdge::Top,
            point(inner_left - hit_size, inner_top - hit_size),
            Size::new(span_x, band),
        );
    }
    if !tiling.bottom {
        push_zone(
            ResizeEdge::Bottom,
            point(inner_left - hit_size, inner_bottom - hit_size),
            Size::new(span_x, band),
        );
    }
    if !tiling.left {
        push_zone(
            ResizeEdge::Left,
            point(inner_left - hit_size, inner_top - hit_size),
            Size::new(band, span_y),
        );
    }
    if !tiling.right {
        push_zone(
            ResizeEdge::Right,
            point(inner_right - hit_size, inner_top - hit_size),
            Size::new(band, span_y),
        );
    }

    // Corners after edge strips so hit-testing prefers them.
    if !tiling.top && !tiling.left {
        push_zone(
            ResizeEdge::TopLeft,
            point(inner_left - hit_size, inner_top - hit_size),
            Size::new(band, band),
        );
    }
    if !tiling.top && !tiling.right {
        push_zone(
            ResizeEdge::TopRight,
            point(inner_right - hit_size, inner_top - hit_size),
            Size::new(band, band),
        );
    }
    if !tiling.bottom && !tiling.left {
        push_zone(
            ResizeEdge::BottomLeft,
            point(inner_left - hit_size, inner_bottom - hit_size),
            Size::new(band, band),
        );
    }
    if !tiling.bottom && !tiling.right {
        push_zone(
            ResizeEdge::BottomRight,
            point(inner_right - hit_size, inner_bottom - hit_size),
            Size::new(band, band),
        );
    }

    zones
}

/// Hit-test resize edges on a narrow band around the visible inner frame,
/// not the full shadow padding.
fn resize_edge(
    pos: Point<Pixels>,
    size: Size<Pixels>,
    insets: Edges<Pixels>,
    tiling: &Tiling,
    hit_size: Pixels,
) -> Option<ResizeEdge> {
    let inner_left = insets.left;
    let inner_right = size.width - insets.right;
    let inner_top = insets.top;
    let inner_bottom = size.height - insets.bottom;

    let on_left = pos.x >= inner_left - hit_size
        && pos.x <= inner_left + hit_size
        && pos.y >= inner_top - hit_size
        && pos.y <= inner_bottom + hit_size;
    let on_right = pos.x >= inner_right - hit_size
        && pos.x <= inner_right + hit_size
        && pos.y >= inner_top - hit_size
        && pos.y <= inner_bottom + hit_size;
    let on_top = pos.y >= inner_top - hit_size
        && pos.y <= inner_top + hit_size
        && pos.x >= inner_left - hit_size
        && pos.x <= inner_right + hit_size;
    let on_bottom = pos.y >= inner_bottom - hit_size
        && pos.y <= inner_bottom + hit_size
        && pos.x >= inner_left - hit_size
        && pos.x <= inner_right + hit_size;

    if !tiling.top && !tiling.left && on_top && on_left {
        return Some(ResizeEdge::TopLeft);
    }
    if !tiling.top && !tiling.right && on_top && on_right {
        return Some(ResizeEdge::TopRight);
    }
    if !tiling.bottom && !tiling.left && on_bottom && on_left {
        return Some(ResizeEdge::BottomLeft);
    }
    if !tiling.bottom && !tiling.right && on_bottom && on_right {
        return Some(ResizeEdge::BottomRight);
    }
    if !tiling.top && on_top {
        return Some(ResizeEdge::Top);
    }
    if !tiling.bottom && on_bottom {
        return Some(ResizeEdge::Bottom);
    }
    if !tiling.left && on_left {
        return Some(ResizeEdge::Left);
    }
    if !tiling.right && on_right {
        return Some(ResizeEdge::Right);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    /// How many strips hold the device pixel whose centre is `(x, y)`, as
    /// the GPU clips (both edges inclusive).
    fn holding(strips: &[gpui::Bounds<Pixels>; 4], scale: f32, x: u32, y: u32) -> usize {
        let (cx, cy) = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
        strips
            .iter()
            .filter(|s| {
                let (x0, y0) = (f32::from(s.origin.x), f32::from(s.origin.y));
                let (x1, y1) = (x0 + f32::from(s.size.width), y0 + f32::from(s.size.height));
                cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1
            })
            .count()
    }

    /// #EXP-2555: every pixel the shadow can show on (the padding and the
    /// rounded corners' notches: within shadow + radius of an edge) is shaded
    /// exactly once, the content's middle never, at every common scale.
    #[test]
    fn the_rim_shades_the_edge_once_and_skips_the_middle() {
        let (shadow, radius) = (px(12.0), px(12.0));
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            // A window's device size is whole pixels.
            let (w, h) = (1601u32, 1003u32);
            let size = Size::new(px(w as f32 / scale), px(h as f32 / scale));
            let strips = shadow_rim(size, shadow, radius, scale);
            let edge = (f32::from(shadow + radius) * scale).ceil() as u32 + 1;
            let middle = (f32::from(shadow + radius + px(1.0)) * scale).ceil() as u32 + 1;
            let mut shaded = 0u64;
            for y in 0..h {
                for x in 0..w {
                    let n = holding(&strips, scale, x, y);
                    assert!(n <= 1, "pixel {x},{y} at {scale}x is shaded {n} times");
                    let near = x < edge || y < edge || x + edge >= w || y + edge >= h;
                    assert!(!near || n == 1, "edge pixel {x},{y} at {scale}x is not shaded");
                    let inside = x > middle && y > middle && x + middle < w && y + middle < h;
                    assert!(!inside || n == 0, "middle pixel {x},{y} at {scale}x is shaded");
                    shaded += n as u64;
                }
            }
            assert!(shaded * 6 < (w * h) as u64, "{shaded} of {} pixels at {scale}x", w * h);
        }
    }

    struct ShadowProbe {
        rim: bool,
    }

    impl gpui::Render for ShadowProbe {
        fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let (shadow, radii) = (px(12.0), Corners::all(FRAME_RADIUS));
            let size = window.viewport_size();
            let content = apply_radii(div().flex_1().min_h_0().overflow_hidden().bg(gpui::rgb(0x1c1c20)), radii)
                .border_1()
                .border_color(gpui::rgb(0x34343a))
                .child(div().m(px(40.0)).size(px(60.0)).bg(gpui::rgb(0x6b8cff)));
            div()
                .size_full()
                .flex()
                .flex_col()
                .p(shadow)
                .bg(gpui::rgb(0xe8e4dc))
                .when(self.rim, |this| this.child(window_shadow(size, shadow, radii, window.scale_factor())))
                .child(if self.rim {
                    content
                } else {
                    content.shadow(vec![gpui::BoxShadow {
                        color: Hsla { h: 0., s: 0., l: 0., a: 0.3 },
                        blur_radius: shadow / 2.,
                        spread_radius: px(0.),
                        offset: point(px(0.0), px(0.0)),
                        inset: false,
                    }])
                })
        }
    }

    /// #EXP-2555: on the GPU (mint: NVIDIA Vulkan, the IDE's adapter there;
    /// `ZED_DEVICE_ID` picks another), the rim's four clipped shadows draw
    /// the pixels the one whole shadow drew, over a light ground where every
    /// shade of it shows.
    #[test]
    fn the_rim_draws_what_the_whole_shadow_drew() {
        if !crate::shell_bench::gpu_or_skip("the_rim_draws_what_the_whole_shadow_drew") {
            return;
        }
        let mut cx = crate::shell_bench::headless();
        let mut shot = |rim: bool| {
            let window: gpui::AnyWindowHandle = cx
                .open_window(Size::new(px(400.0), px(300.0)), |_, cx| cx.new(|_| ShadowProbe { rim }))
                .expect("a headless window")
                .into();
            cx.run_until_parked();
            cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels")
        };
        let (whole, rim) = (shot(false), shot(true));
        assert_eq!(whole.dimensions(), rim.dimensions());
        let differing: Vec<_> = whole.enumerate_pixels().filter(|(x, y, p)| rim.get_pixel(*x, *y) != *p).map(|(x, y, _)| (x, y)).take(8).collect();
        assert!(differing.is_empty(), "the rim's pixels differ from the whole shadow's at {differing:?}");
        // The shadow shows: the padding is darker than the ground.
        assert_ne!(whole.get_pixel(6, 150), whole.get_pixel(0, 0), "no shadow drawn");
    }

    #[test]
    fn a_tiny_window_is_all_rim() {
        let strips = shadow_rim(Size::new(px(40.0), px(30.0)), px(12.0), px(12.0), 1.0);
        let area: f32 = strips.iter().map(|s| f32::from(s.size.width) * f32::from(s.size.height)).sum();
        assert_eq!(area, 40.0 * 30.0);
        for y in 0..30 {
            for x in 0..40 {
                assert_eq!(holding(&strips, 1.0, x, y), 1, "{x},{y}");
            }
        }
    }
}
