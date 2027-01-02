//! Backends own the outputs and the renderer; everything else is [`Ede`].
//!
//! - `winit`: nested in a window on X11 or Wayland, for development.
//! - `headless`: virtual outputs drawn by pixman into memory, for CI.
//! - `udev`: the real session (DRM/KMS, libinput), behind the `udev` feature.

#[cfg(feature = "udev")]
mod cursor;
pub mod activation;
pub mod headless;
pub mod readback;
pub mod seat;
#[cfg(feature = "udev")]
pub mod udev;
#[cfg(feature = "winit")]
pub mod winit;

use std::time::Duration;

use smithay::{
    backend::renderer::{
        damage::{Error as DamageError, OutputDamageTracker, RenderOutputResult},
        element::surface::WaylandSurfaceRenderElement,
        ImportAll, ImportMem, Renderer,
    },
    desktop::layer_map_for_output,
    output::Output,
};

use crate::{
    desk::DeskId,
    handlers::layer_shell::{is_above_fullscreen, is_sealed_prompt},
    state::Ede,
};

/// What `output` shows, front to back: the lock surface while the session
/// is locked, a fullscreen window alone, else the layers and windows. A
/// screen pick's band ([`crate::screen_pick`]) sits above all of it, here
/// only: the person's own monitors, never a capture ([`capture_elements`]).
pub fn output_elements<R>(state: &mut Ede, output: &Output, renderer: &mut R) -> Vec<OutputElements<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    let mut elements: Vec<OutputElements<R>> = state.screen_pick_elements(output).into_iter().map(OutputElements::Solid).collect();
    let mut marks = Vec::new();
    let scene = scene(state, output, renderer, false, &mut marks);
    elements.extend(state.animate(renderer, output, scene, marks, std::time::Instant::now()));
    elements
}

/// What anything outside the person's own monitors may see of `output`
/// (screen capture, a lent view, an agent's screenshot): the same scene, but
/// protected windows are solid black and a locked session is black
/// altogether. Every capture path goes through here (#NEW-106).
pub fn capture_elements<R>(state: &mut Ede, output: &Output, renderer: &mut R) -> Vec<OutputElements<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    let redact = !state.debug_captures;
    scene(state, output, renderer, redact, &mut Vec::new())
}

fn scene<R>(state: &mut Ede, output: &Output, renderer: &mut R, redact: bool, marks: &mut Vec<crate::motion::Mark>) -> Vec<OutputElements<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    use smithay::{
        backend::renderer::element::{solid::SolidColorRenderElement, surface::render_elements_from_surface_tree, AsRenderElements, Id, Kind},
        backend::renderer::utils::CommitCounter,
        reexports::wayland_server::Resource,
        wayland::shell::wlr_layer::{ExclusiveZone, Layer},
    };
    use crate::motion::{Key, Mark};
    let Some(out) = state.desk.space.output_geometry(output) else { return vec![] };
    let scale = output.current_scale().fractional_scale();
    if state.is_locked() {
        if redact {
            return vec![];
        }
        let Some(lock) = state.lock_surface_on(output) else { return vec![] };
        return render_elements_from_surface_tree(renderer, &lock, (0, 0), scale, 1.0, Kind::Unspecified).into_iter().map(OutputElements::Surface).collect();
    }

    let mut elements = Vec::new();
    // The recovery screen (#EDE-16) sits above everything but the cursor.
    elements.extend(state.recovery_elements(renderer, output).into_iter().map(OutputElements::Texture));
    // #EDE-213: a sealed surface that came up takes a shown frame tooltip
    // away (it is drawn below every sealed layer in any case).
    state.frame_tip_hide_under_prompt();
    // Made before the layer map is taken: the tooltip reads it to stay
    // off a sealed prompt (a second lock on this thread would never return).
    let tip = if redact { Vec::new() } else { state.frame_tip_elements(renderer, output) };
    let focused = state.focused_window(DeskId::PERSON);
    let state = &*state;
    let window = |renderer: &mut R, elements: &mut Vec<_>, marks: &mut Vec<Mark>, w: &smithay::desktop::Window| {
        let start = elements.len();
        let Some(loc) = state.desk.space.element_location(w) else { return };
        let loc = loc - w.geometry().loc - out.loc;
        // #EDE-352: the shell's space view window is as black as its layer was.
        if redact && (state.is_protected_window(w) || state.is_space_view_window(w)) {
            let mut bbox = w.bbox();
            bbox.loc += loc;
            bbox.loc.y -= state.frame_height(w);
            bbox.size.h += state.frame_height(w);
            let geo = bbox.to_physical_precise_round(scale);
            elements.push(OutputElements::Solid(SolidColorRenderElement::new(Id::new(), geo, CommitCounter::default(), [0.0, 0.0, 0.0, 1.0], Kind::Unspecified)));
            return;
        }
        // The frame (Tier A) at the window's own place, above its surface.
        let window_loc = loc + w.geometry().loc;
        elements.extend(state.frame_elements(renderer, w, window_loc, scale, focused.as_ref() == Some(w), redact).into_iter().map(OutputElements::Texture));
        elements.extend(
            AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(w, renderer, loc.to_physical_precise_round(scale), scale.into(), 1.0)
                .into_iter()
                .map(OutputElements::Surface),
        );
        elements.extend(state.shadow_elements(renderer, w, window_loc, scale, focused.as_ref() == Some(w)).into_iter().map(OutputElements::Texture));
        marks.push(Mark { key: Key::Window(crate::ipc::window_id(w)), range: start..elements.len(), moves: !crate::ipc::x11_override_redirect(w), opener: None });
    };
    let layers = layer_map_for_output(output);
    let upper = |l: &smithay::desktop::LayerSurface| matches!(l.layer(), Layer::Overlay | Layer::Top);
    // The popups of a layer (the panel's menu) sit above every surface of
    // that layer, not only their parent: a toast mapped after the panel
    // must not cover the panel's open menu (#EDE-12). A sealed surface (a
    // polkit, consent or share prompt) is solid black in a capture, with
    // or without a fullscreen window under it (#EDE-121); so is the shell's
    // pinned view of an agent space (#EXP-2024: a space's pixels never reach
    // a person-seat screenshot, screen memory or a screen share through it),
    // and the taskbar's Agent spaces list, a popup the shell names
    // (#EXP-2041: the spaces' thumbnails; the layer's other popups stay);
    // #EDE-352: the view as the shell's window too (frame included).
    let draw = |renderer: &mut R, elements: &mut Vec<_>, marks: &mut Vec<Mark>, shown: &dyn Fn(&smithay::desktop::LayerSurface) -> bool| {
        use smithay::desktop::{utils::bbox_from_surface_tree, PopupManager};
        let hidden = |l: &smithay::desktop::LayerSurface| {
            let origin = crate::sealed::layer_origin(l);
            redact && (origin.sealed || origin.space_view)
        };
        // #AOS-32: the shell's own popups and overlays fade; never what a
        // sealed prompt shows, the panel or the wallpaper.
        let fades = |l: &smithay::desktop::LayerSurface| {
            let origin = crate::sealed::layer_origin(l);
            origin.shell && !origin.sealed
        };
        for l in layers.layers().rev().filter(|l| shown(l) && !hidden(l)) {
            let Some(geo) = layers.layer_geometry(l) else { continue };
            for (popup, location) in PopupManager::popups_for_surface(l.wl_surface()) {
                let offset = geo.loc + location - popup.geometry().loc;
                let start = elements.len();
                if redact && crate::popup_namespace::black_in_captures(&state.popups, &popup) {
                    let geo = bbox_from_surface_tree(popup.wl_surface(), offset).to_physical_precise_round(scale);
                    elements.push(OutputElements::Solid(SolidColorRenderElement::new(Id::new(), geo, CommitCounter::default(), [0.0, 0.0, 0.0, 1.0], Kind::Unspecified)));
                    continue;
                }
                elements.extend(render_elements_from_surface_tree(renderer, popup.wl_surface(), offset.to_physical_precise_round(scale), scale, 1.0, Kind::Unspecified).into_iter().map(OutputElements::Surface));
                let opener = opener(&popup).map(|p| (p + (geo.loc + location).to_f64()).to_physical(scale));
                marks.push(Mark { key: Key::Popup(popup.wl_surface().id()), range: start..elements.len(), moves: fades(l), opener });
            }
        }
        for l in layers.layers().rev().filter(|l| shown(l)) {
            let Some(geo) = layers.layer_geometry(l) else { continue };
            if hidden(l) {
                let geo = geo.to_physical_precise_round(scale);
                elements.push(OutputElements::Solid(SolidColorRenderElement::new(Id::new(), geo, CommitCounter::default(), [0.0, 0.0, 0.0, 1.0], Kind::Unspecified)));
                continue;
            }
            let start = elements.len();
            elements.extend(
                render_elements_from_surface_tree(renderer, l.wl_surface(), geo.loc.to_physical_precise_round(scale), scale, 1.0, Kind::Unspecified)
                    .into_iter()
                    .map(OutputElements::Surface),
            );
            let floats = upper(l) && !matches!(l.cached_state().exclusive_zone, ExclusiveZone::Exclusive(_));
            marks.push(Mark { key: Key::Layer(l.wl_surface().id()), range: start..elements.len(), moves: floats && fades(l), opener: None });
        }
    };
    if let Some(w) = state.fullscreen_on(output) {
        // #EDE-107: a sealed prompt holds the keyboard, so it is drawn
        // above a fullscreen window, topmost; #EDE-225: under it the
        // shell's switcher, Expo, Scale and OSD (never its toasts).
        draw(renderer, &mut elements, marks, &|l| is_sealed_prompt(l));
        draw(renderer, &mut elements, marks, &|l| is_above_fullscreen(l) && !is_sealed_prompt(l));
        window(renderer, &mut elements, marks, &w);
        return elements;
    }
    // #EDE-213: a sealed surface (a polkit, consent or share prompt) and
    // its popups sit above every other layer and every other layer's
    // popups: the taskbar's Agent spaces list never covers Allow. The
    // compositor's order, whatever layer or popup the shell asks for.
    let sealed = |l: &smithay::desktop::LayerSurface| upper(l) && crate::sealed::layer_origin(l).sealed;
    draw(renderer, &mut elements, marks, &sealed);
    draw(renderer, &mut elements, marks, &|l| upper(l) && !sealed(l));
    // #EDE-297: a frame button's tooltip, above the windows and below
    // every layer above them (#EDE-213: never above a sealed one). Under a
    // fullscreen window, none.
    elements.extend(tip.into_iter().map(OutputElements::Texture));
    for w in state.desk.space.elements().rev() {
        let Some(bbox) = state.desk.space.element_bbox(w) else { continue };
        if out.overlaps(bbox) {
            window(renderer, &mut elements, marks, w);
        }
        // Muffin's tile preview, right under the window being moved.
        if let Some(r) = state.desk.tile_preview.of(w).filter(|r| out.overlaps(*r)) {
            elements.extend(tile_preview(&state.desk.tile_preview.ids, r, out.loc, scale).into_iter().map(OutputElements::Solid));
        }
    }
    draw(renderer, &mut elements, marks, &|l| !upper(l));
    elements
}

/// The point of `popup` nearest the middle of what it opened from, in its
/// own window geometry.
fn opener(popup: &smithay::desktop::PopupKind) -> Option<smithay::utils::Point<f64, smithay::utils::Logical>> {
    let smithay::desktop::PopupKind::Xdg(popup) = popup else { return None };
    let (anchor, geo) = popup.with_committed_state(|s| s.map(|s| (s.positioner.anchor_rect, s.geometry)))?;
    let middle = anchor.loc.to_f64() + anchor.size.to_f64().to_point().downscale(2.0) - geo.loc.to_f64();
    Some((middle.x.clamp(0.0, geo.size.w.max(0) as f64), middle.y.clamp(0.0, geo.size.h.max(0) as f64)).into())
}

/// Draws `output` (damage-tracked) into `framebuffer`.
pub fn render<'a, 'd, R>(
    state: &mut Ede,
    output: &Output,
    renderer: &mut R,
    framebuffer: &mut R::Framebuffer<'a>,
    age: usize,
    damage_tracker: &'d mut OutputDamageTracker,
) -> Result<RenderOutputResult<'d>, DamageError<R::Error>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    let elements = state.zoom_on(output).show(output_elements(state, output, renderer));
    damage_tracker.render_output(renderer, framebuffer, age, &elements, state.clear_color())
}

/// Draws `output` in software (pixman) into memory: `shared` = what a
/// capture may see ([`capture_elements`]).
pub fn draw_output(renderer: &mut smithay::backend::renderer::pixman::PixmanRenderer, state: &mut Ede, output: &Output, shared: bool) -> Result<headless::Frame, String> {
    let size = upright_size(output).ok_or("output has no mode")?;
    draw_offscreen(renderer, size, output_scale(output), state.clear_color(), |renderer| {
        if shared {
            crate::zoom::View::default().show(capture_elements(state, output, renderer))
        } else {
            state.zoom_on(output).show(output_elements(state, output, renderer))
        }
    })
}

/// #EDE-317: an output's capture size in pixels, upright: its mode turned
/// by its transform (a 90° 1920×1080 monitor captures 1080×1920). The
/// scene's elements are laid out the way the person reads the screen, so
/// a capture draws them untransformed at this size.
pub fn upright_size(output: &Output) -> Option<(i32, i32)> {
    let size = output.current_transform().transform_size(output.current_mode()?.size);
    Some((size.w, size.h))
}

/// The scale an output's capture is drawn at: the output's own, as its
/// monitor draws it ([`OutputDamageTracker::from_output`]). The scene places
/// elements in physical pixels at this scale and the damage tracker sizes
/// them with it, so drawing at 1 left every surface at 1/scale of its size
/// at the right origin (#EDE-113).
fn output_scale(output: &Output) -> f64 {
    output.current_scale().fractional_scale()
}

/// A window capture is the window at its own (logical) size: scale 1.
const WINDOW_SCALE: f64 = 1.0;

pub(crate) fn draw_offscreen<E: smithay::backend::renderer::element::RenderElement<smithay::backend::renderer::pixman::PixmanRenderer>>(
    renderer: &mut smithay::backend::renderer::pixman::PixmanRenderer,
    (w, h): (i32, i32),
    scale: f64,
    clear: [f32; 4],
    elements: impl FnOnce(&mut smithay::backend::renderer::pixman::PixmanRenderer) -> Vec<E>,
) -> Result<headless::Frame, String> {
    use smithay::{
        backend::{
            allocator::Fourcc,
            renderer::{Bind, Offscreen},
        },
        utils::{Physical, Rectangle, Transform},
    };
    let size: smithay::utils::Size<i32, smithay::utils::Buffer> = (w, h).into();
    let mut image = Offscreen::<smithay::reexports::pixman::Image<'static, 'static>>::create_buffer(renderer, Fourcc::Argb8888, size).map_err(|e| e.to_string())?;
    {
        let elements = elements(renderer);
        let mut fb = renderer.bind(&mut image).map_err(|e| e.to_string())?;
        let mut damage_tracker = OutputDamageTracker::new(Rectangle::<i32, Physical>::from_size((w, h).into()).size, scale, Transform::Normal);
        damage_tracker.render_output(renderer, &mut fb, 0, &elements, clear).map_err(|e| format!("{e:?}"))?;
    }
    let stride = image.stride() / 4;
    // Safety: the image is ours, `h` rows of `stride` u32s, and no renderer
    // holds it any more (the framebuffer above is dropped).
    let data = unsafe { std::slice::from_raw_parts(image.data(), stride * h as usize) };
    let pixels = data.chunks(stride).flat_map(|row| row[..w as usize].iter().copied()).collect();
    Ok(headless::Frame { width: w, height: h, pixels })
}

/// What a capture draws.
pub enum CaptureOf<'a> {
    Output(&'a Output),
    Window(&'a smithay::desktop::Window),
}

/// A backend's own capture path ([`Ede::capture_renderer`]).
pub type CaptureRenderer = Box<dyn FnMut(&mut Ede, CaptureOf<'_>) -> Result<headless::Frame, String>>;

/// Runs the backend's capture renderer, `None` when it has none.
fn backend_capture(state: &mut Ede, what: CaptureOf<'_>) -> Option<Result<headless::Frame, String>> {
    let mut capture = state.capture_renderer.take()?;
    let frame = capture(state, what);
    state.capture_renderer = Some(capture);
    Some(frame)
}

/// An output as `ede-protocol` captures it: on the backend's own renderer
/// when it has one (udev, winit), else drawn in software (headless).
pub fn capture_output(state: &mut Ede, output: &Output) -> Result<headless::Frame, String> {
    if let Some(frame) = backend_capture(state, CaptureOf::Output(output)) {
        return frame;
    }
    let mut renderer = smithay::backend::renderer::pixman::PixmanRenderer::new().map_err(|e| e.to_string())?;
    draw_output(&mut renderer, state, output, true)
}

/// One window alone (popups included) at its own size, on transparent black.
/// The caller checks it may be captured.
pub fn capture_window(state: &mut Ede, window: &smithay::desktop::Window) -> Result<headless::Frame, String> {
    if let Some(frame) = backend_capture(state, CaptureOf::Window(window)) {
        return frame;
    }
    let mut renderer = smithay::backend::renderer::pixman::PixmanRenderer::new().map_err(|e| e.to_string())?;
    let (size, at) = window_capture_place(window);
    draw_offscreen(&mut renderer, size, WINDOW_SCALE, [0.0, 0.0, 0.0, 0.0], |renderer| window_capture_elements(window, renderer, at))
}

/// A window capture's size and where the window goes in it.
fn window_capture_place(window: &smithay::desktop::Window) -> ((i32, i32), smithay::utils::Point<i32, smithay::utils::Physical>) {
    use smithay::desktop::space::SpaceElement;
    let bbox = SpaceElement::bbox(window);
    let size = (bbox.size.w.max(1), bbox.size.h.max(1));
    (size, smithay::utils::Point::<i32, smithay::utils::Logical>::from((-bbox.loc.x, -bbox.loc.y)).to_physical(1))
}

fn window_capture_elements<R>(window: &smithay::desktop::Window, renderer: &mut R, at: smithay::utils::Point<i32, smithay::utils::Physical>) -> Vec<OutputElements<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    use smithay::backend::renderer::element::AsRenderElements;
    AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(window, renderer, at, 1.0.into(), 1.0)
        .into_iter()
        .map(OutputElements::Surface)
        .collect()
}

/// A capture drawn on the GLES renderer that draws the outputs (udev,
/// winit): the dmabufs of GPU clients import there, and with a tiled
/// modifier never into pixman, so a pixman capture lost those windows
/// (#EDE-100). Same scene and redaction as the software path.
pub fn capture_on_gles(renderer: &mut smithay::backend::renderer::gles::GlesRenderer, state: &mut Ede, what: CaptureOf<'_>) -> Result<headless::Frame, String> {
    match what {
        CaptureOf::Output(output) => {
            let size = upright_size(output).ok_or("output has no mode")?;
            let clear = state.clear_color();
            draw_offscreen_gles(renderer, size, output_scale(output), clear, |renderer| capture_elements(state, output, renderer))
        }
        CaptureOf::Window(window) => {
            let (size, at) = window_capture_place(window);
            draw_offscreen_gles(renderer, size, WINDOW_SCALE, [0.0, 0.0, 0.0, 0.0], |renderer| window_capture_elements(window, renderer, at))
        }
    }
}

fn draw_offscreen_gles(
    renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
    (w, h): (i32, i32),
    scale: f64,
    clear: [f32; 4],
    elements: impl FnOnce(&mut smithay::backend::renderer::gles::GlesRenderer) -> Vec<OutputElements<smithay::backend::renderer::gles::GlesRenderer>>,
) -> Result<headless::Frame, String> {
    use smithay::{
        backend::{
            allocator::Fourcc,
            renderer::{gles::GlesRenderbuffer, Bind, ExportMem, Offscreen},
        },
        utils::{Buffer, Rectangle, Size, Transform},
    };
    let size: Size<i32, Buffer> = (w, h).into();
    // RGBA8: every GLES reads it back (BGRA needs an extension).
    let mut buffer: GlesRenderbuffer = Offscreen::<GlesRenderbuffer>::create_buffer(renderer, Fourcc::Abgr8888, size).map_err(|e| e.to_string())?;
    let elements = elements(renderer);
    let mut fb = renderer.bind(&mut buffer).map_err(|e| e.to_string())?;
    let mut damage_tracker = OutputDamageTracker::new((w, h), scale, Transform::Normal);
    damage_tracker.render_output(renderer, &mut fb, 0, &elements, clear).map_err(|e| format!("{e:?}"))?;
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888).map_err(|e| e.to_string())?;
    let bytes = renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
    // R, G, B, A bytes, top row first → 0xAARRGGBB.
    let pixels = bytes.chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
    Ok(headless::Frame { width: w, height: h, pixels })
}

/// #LOGS-2: the main loop's hang watchdog (`ede_observability::LoopWatch`),
/// started on the loop's thread only when diagnostics or
/// `EXP_FRAME_STATS=1` listen. #EXP-2555: it reads this thread from its own
/// (in `epoll_wait` = idle), with no timer on the loop: a 50 ms heartbeat
/// woke the compositor 20 times a second, a render attempt each with idle
/// outputs parked.
pub fn watch_main_loop(_handle: &smithay::reexports::calloop::LoopHandle<'static, Ede>) {
    if ede_observability::LoopWatch::start().is_none() {
        tracing::debug!("main-loop watchdog off (no diagnostics, no EXP_FRAME_STATS)");
    }
}

/// #EDE-162: with `EXP_FRAME_STATS=1`, a timer every [`crate::spaces::frames::PROBE`]
/// whose lateness the spaces' stats record: how long anything on this
/// thread (a space's capture included) held up a person's vblank.
pub fn watch_space_lateness(handle: &smithay::reexports::calloop::LoopHandle<'static, Ede>, on: bool) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    use std::time::Instant;
    if !on {
        return;
    }
    let probe = crate::spaces::frames::PROBE;
    let mut due = Instant::now() + probe;
    let inserted = handle.insert_source(Timer::from_deadline(due), move |_, _, state| {
        let now = Instant::now();
        state.spaces_loop_late(now.saturating_duration_since(due));
        due = now + probe;
        TimeoutAction::ToInstant(due)
    });
    if let Err(e) = inserted {
        tracing::warn!("space lateness probe: {e}");
    }
}

/// How often a surface an output does not show (behind the lock, under a
/// fullscreen window, off every output) still gets a frame callback, so a
/// client blocked on one never hangs (#EDE-100).
pub const HIDDEN_FRAME_INTERVAL: Duration = Duration::from_secs(1);

/// Whether `output` shows `window` and is its primary output (most of the
/// window on it): such a surface gets this output's frame callbacks and
/// presentation feedback at the refresh rate.
struct ShownOn {
    output: Output,
    locked: bool,
    fullscreen: Option<smithay::desktop::Window>,
}

impl ShownOn {
    fn new(state: &Ede, output: &Output) -> Self {
        Self { output: output.clone(), locked: state.is_locked(), fullscreen: state.fullscreen_on(output) }
    }

    fn window(&self, state: &Ede, window: &smithay::desktop::Window) -> Option<Output> {
        let shown = !self.locked && self.fullscreen.as_ref().is_none_or(|f| f == window) && primary_output(state, window).as_ref() == Some(&self.output);
        shown.then(|| self.output.clone())
    }

    fn layer(&self, layer: &smithay::desktop::LayerSurface) -> Option<Output> {
        // #EDE-107, #EDE-225: above a fullscreen window only a sealed
        // prompt and the shell's overlays show.
        let shown = !self.locked && (self.fullscreen.is_none() || is_above_fullscreen(layer));
        shown.then(|| self.output.clone())
    }
}

/// After `output`'s frame: frame callbacks so clients draw the next one,
/// then housekeeping and a flush. `presented` = the frame showed something
/// new; only then does [`Ede::frame_serial`] move, so a `since` capture of
/// an idle desktop is unchanged (#EDE-100). A surface gets this output's
/// callbacks at the refresh rate only when the output shows it and it is
/// its primary output (most of the window on it); every other surface at
/// most once per [`HIDDEN_FRAME_INTERVAL`].
///
/// #EXP-2568: the callbacks go out at the frame's render (udev: its queued
/// flip), not at its vblank. Sent at the vblank, a client could only start
/// its next frame after it, and on the GPU rig (`lag-gpu.sh`) that cost the
/// IDE under CPU load (stressed click p50 36 → 48 ms, wheel 10 → 16 ms).
/// The real presentation time is wp_presentation's
/// ([`take_presentation_feedback`]).
pub fn frame_done(state: &mut Ede, output: &Output, presented: bool) {
    if presented {
        state.frame_serial += 1;
    }
    let now = state.start_time.elapsed();
    let shown = ShownOn::new(state, output);
    for window in state.desk.space.elements() {
        let primary = shown.window(state, window);
        window.send_frame(output, now, Some(HIDDEN_FRAME_INTERVAL), |_, _| primary.clone());
    }
    for layer in layer_map_for_output(output).layers() {
        let primary = shown.layer(layer);
        layer.send_frame(output, now, Some(HIDDEN_FRAME_INTERVAL), |_, _| primary.clone());
    }
    state.lock_frame_done(output, now);
    // #EDE-366: what holds the pointer follows the frame's state (a prompt
    // that came up, a window that left fullscreen).
    state.pointer_keep_refresh();
    state.desk.space.refresh();
    state.popups.cleanup();
    layer_map_for_output(output).cleanup();
    let _ = state.display_handle.flush_clients();
}

/// #EXP-2568: the wp_presentation feedback of the surfaces a frame of
/// `output` drew (`states` = its render element states), the surfaces
/// [`frame_done`] paces at the refresh rate. Marked presented when the
/// frame shows (udev: its vblank, with the kernel's timestamp; headless:
/// the virtual vblank), discarded when it never does (dropped).
pub fn take_presentation_feedback(state: &Ede, output: &Output, states: &smithay::backend::renderer::element::RenderElementStates) -> smithay::desktop::utils::OutputPresentationFeedback {
    use smithay::desktop::utils::{surface_presentation_feedback_flags_from_states, OutputPresentationFeedback};
    let mut feedback = OutputPresentationFeedback::new(output);
    let shown = ShownOn::new(state, output);
    for window in state.desk.space.elements() {
        let primary = shown.window(state, window);
        window.take_presentation_feedback(&mut feedback, |_, _| primary.clone(), |s, _| surface_presentation_feedback_flags_from_states(s, None, states));
    }
    for layer in layer_map_for_output(output).layers() {
        let primary = shown.layer(layer);
        layer.take_presentation_feedback(&mut feedback, |_, _| primary.clone(), |s, _| surface_presentation_feedback_flags_from_states(s, None, states));
    }
    feedback
}

/// The clock wp_presentation timestamps are on (CLOCK_MONOTONIC).
pub fn presentation_clock() -> u32 {
    <smithay::utils::Monotonic as smithay::utils::ClockSource>::ID as u32
}

/// Now, on [`presentation_clock`].
pub fn presentation_now() -> smithay::utils::Time<smithay::utils::Monotonic> {
    smithay::utils::Clock::<smithay::utils::Monotonic>::new().now()
}

/// #EXP-2555: a client still waits for a frame callback [`frame_done`]
/// sends for `output` (a window, a popup, a layer surface on it), or the
/// session is locked (its surfaces are paced on their own). Without one,
/// an output whose last frame was empty has nothing to pace: it waits for
/// the next event instead of re-rendering every refresh.
pub fn frame_callbacks_pending(state: &Ede, output: &Output) -> bool {
    use smithay::wayland::compositor::SurfaceAttributes;
    if state.is_locked() {
        return true;
    }
    let mut pending = false;
    let mut check = |_: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface, states: &smithay::wayland::compositor::SurfaceData| {
        if !pending {
            pending = !states.cached_state.get::<SurfaceAttributes>().current().frame_callbacks.is_empty();
        }
    };
    for window in state.desk.space.elements() {
        window.with_surfaces(&mut check);
    }
    for layer in layer_map_for_output(output).layers() {
        layer.with_surfaces(&mut check);
    }
    pending
}

/// #EXP-2555: what an output whose last frame was empty does next: `true`
/// = park (render again on the next event; a render hint, input, any
/// client request or timer wakes the loop), `false` = keep the frame clock
/// (a refresh later: frame callbacks out, render again).
pub fn park_when_idle(callbacks_pending: bool, animates: bool) -> bool {
    !callbacks_pending && !animates
}

/// The output most of `window` is on (`None` = on none).
pub(crate) fn primary_output(state: &Ede, window: &smithay::desktop::Window) -> Option<Output> {
    let bbox = state.desk.space.element_bbox(window)?;
    state
        .desk.space
        .outputs()
        .filter_map(|o| {
            let overlap = state.desk.space.output_geometry(o)?.intersection(bbox)?;
            Some((overlap.size.w as i64 * overlap.size.h as i64, o))
        })
        .filter(|(area, _)| *area > 0)
        .max_by_key(|(area, _)| *area)
        .map(|(_, o)| o.clone())
}

/// The tile preview's elements, front to back: a 2 px ring border around
/// a translucent fill of the tile `r` (space coordinates).
fn tile_preview(
    ids: &[smithay::backend::renderer::element::Id; 5],
    r: crate::layout::Rect,
    origin: smithay::utils::Point<i32, smithay::utils::Logical>,
    scale: f64,
) -> Vec<smithay::backend::renderer::element::solid::SolidColorRenderElement> {
    use smithay::backend::renderer::{element::{solid::SolidColorRenderElement, Kind}, utils::CommitCounter};
    use smithay::utils::Rectangle;
    const LINE: i32 = 2;
    // Premultiplied: the foreground at 15 %, the ring opaque.
    let fg = crate::text::colour::FOREGROUND.map(|c| c as f32 / 255.0);
    let fill = [fg[0] * 0.15, fg[1] * 0.15, fg[2] * 0.15, 0.15];
    let ring = crate::text::colour::RING.map(|c| c as f32 / 255.0);
    let r = Rectangle::new(r.loc - origin, r.size);
    let (x, y, w, h) = (r.loc.x, r.loc.y, r.size.w, r.size.h);
    let rect = |x: i32, y: i32, w: i32, h: i32| Rectangle::<i32, smithay::utils::Logical>::new((x, y).into(), (w.max(0), h.max(0)).into()).to_physical_precise_round(scale);
    let parts = [
        (rect(x, y, w, LINE), ring),
        (rect(x, y + h - LINE, w, LINE), ring),
        (rect(x, y + LINE, LINE, h - 2 * LINE), ring),
        (rect(x + w - LINE, y + LINE, LINE, h - 2 * LINE), ring),
        (rect(x + LINE, y + LINE, w - 2 * LINE, h - 2 * LINE), fill),
    ];
    parts
        .into_iter()
        .zip(ids)
        .map(|((geo, colour), id)| SolidColorRenderElement::new(id.clone(), geo, CommitCounter::default(), colour, Kind::Unspecified))
        .collect()
}

smithay::backend::renderer::element::render_elements! {
    /// Everything an output shows: the cursor on top, then layers + windows
    /// (`Memory` = the cursor, a window frame or the recovery screen;
    /// `Solid` = a protected window in a capture).
    pub OutputElements<R> where R: ImportAll + ImportMem;
    Memory=smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement<R>,
    Texture=crate::motion::Piece<<R as smithay::backend::renderer::RendererSuper>::TextureId>,
    Surface=WaylandSurfaceRenderElement<R>,
    Solid=smithay::backend::renderer::element::solid::SolidColorRenderElement,
}

/// Where a cursor image goes on an output of `scale`: the pointer at `pos`
/// (output-local, logical) less the image's `hotspot` (logical). Returns the
/// image's top-left in the output's physical pixels and the hotspot in
/// physical pixels, the plane's HOTSPOT_X/Y (a host cursor in a VM puts it
/// under the host pointer). Both are in physical pixels: the elements are
/// laid out in them, so a logical position at a scale above 1 drew the
/// cursor towards the top left.
pub fn cursor_placement(
    pos: smithay::utils::Point<f64, smithay::utils::Logical>,
    hotspot: smithay::utils::Point<f64, smithay::utils::Logical>,
    scale: f64,
) -> (smithay::utils::Point<i32, smithay::utils::Physical>, smithay::utils::Point<i32, smithay::utils::Physical>) {
    let hotspot = hotspot.to_physical(scale).to_i32_round();
    (pos.to_physical(scale).to_i32_round() - hotspot, hotspot)
}

/// The scale an xcursor image is picked and uploaded at on an output of
/// `scale`: the next whole one (1.5 takes the 2x image, drawn at 1.5).
pub fn cursor_buffer_scale(scale: f64) -> i32 {
    (scale.ceil() as i32).max(1)
}

/// The pointer at `pos` (output-local, logical) on an output of `scale`:
/// the client's cursor surface if it set one, nothing if it hid it, else
/// `fallback` (uploaded at `cursor_buffer_scale`) with its hotspot in
/// logical pixels. Also returns the hotspot in physical pixels (`None` =
/// no cursor).
#[cfg_attr(not(feature = "udev"), allow(dead_code))]
pub fn cursor_elements<R>(
    state: &Ede,
    renderer: &mut R,
    pos: smithay::utils::Point<f64, smithay::utils::Logical>,
    scale: f64,
    fallback: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    hotspot: smithay::utils::Point<f64, smithay::utils::Logical>,
) -> (Vec<OutputElements<R>>, Option<smithay::utils::Point<i32, smithay::utils::Physical>>)
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    use smithay::{
        backend::renderer::element::{memory::MemoryRenderBufferRenderElement, surface::render_elements_from_surface_tree, Kind},
        input::pointer::{CursorImageAttributes, CursorImageStatus},
        wayland::compositor::with_states,
    };
    match &state.desk.cursor_status {
        CursorImageStatus::Hidden => (vec![], None),
        CursorImageStatus::Surface(surface) => {
            let hotspot = with_states(surface, |s| {
                s.data_map.get::<std::sync::Mutex<CursorImageAttributes>>().map(|a| a.lock().unwrap().hotspot).unwrap_or_default()
            });
            let (at, hotspot) = cursor_placement(pos, hotspot.to_f64(), scale);
            let elements = render_elements_from_surface_tree(renderer, surface, at, scale, 1.0, Kind::Cursor)
                .into_iter()
                .map(OutputElements::Surface)
                .collect();
            (elements, Some(hotspot))
        }
        CursorImageStatus::Named(_) => {
            let (at, hotspot) = cursor_placement(pos, hotspot, scale);
            let elements = MemoryRenderBufferRenderElement::from_buffer(renderer, at.to_f64(), fallback, None, None, None, Kind::Cursor)
                .map(|e| vec![OutputElements::Memory(e)])
                .unwrap_or_default();
            (elements, Some(hotspot))
        }
    }
}

/// The node a card renders through: the one EGL's device names, else the
/// card's own render node, else the card itself. Mesa's software device
/// (llvmpipe on vmwgfx without 3D, a firmware framebuffer) names no node at
/// all, and the card's render node is where the primary GPU is looked up
/// (#EDE-40: registering the renderer under the card left every frame
/// without one).
pub fn render_node_for<T: Copy>(egl: Option<T>, own_render: Option<T>, card: T) -> T {
    egl.or(own_render).unwrap_or(card)
}

/// The reason the session stops when no card could be driven: every
/// card's own failure, and the usual cause when they read like a locked
/// device (another display server holds the seat's GPUs: eDE started from
/// inside a running desktop).
pub fn no_gpu_message(failures: &[String]) -> String {
    let busy = failures.iter().any(|f| f.contains("ermission denied") || f.contains("EACCES") || f.contains("EBUSY") || f.contains("usy"));
    let hint = if busy || failures.is_empty() { "; is another display server running on this seat? (nested: run inside X11/Wayland without --udev)" } else { "" };
    if failures.is_empty() {
        return format!("no GPU could be opened{hint}");
    }
    format!("no GPU could be driven: {}{hint}", failures.join("; "))
}

/// The reason the session stops when displays are connected and none could
/// be driven (`failures`, one per display); `None` = at least one draws, or
/// none is connected.
pub fn all_dark_message(outputs: usize, failures: &[String]) -> Option<String> {
    (outputs == 0 && !failures.is_empty()).then(|| format!("no display could be driven: {}", failures.join("; ")))
}

/// `Some(node)` when `primary` is not a node a renderer was registered
/// under: the first registered one renders instead (`None` = fine as is).
pub fn reconcile_primary<T: Copy + PartialEq>(primary: T, registered: &[T]) -> Option<T> {
    if registered.contains(&primary) {
        None
    } else {
        registered.first().copied()
    }
}

/// The mode an output switches to after its connector changed while
/// connected (hotplug with a new mode list: a VM window resized, a monitor
/// re-reading its EDID): the `[[outputs]]` mode when the connector still
/// offers it (`pinned`), else the connector's new `preferred` mode; `None`
/// when that is the `current` mode already.
pub fn mode_to_follow(current: Option<smithay::output::Mode>, preferred: smithay::output::Mode, pinned: Option<smithay::output::Mode>) -> Option<smithay::output::Mode> {
    let wanted = pinned.unwrap_or(preferred);
    (current != Some(wanted)).then_some(wanted)
}

/// Whether the outputs ever drew (udev, #EDE-40). A session whose outputs
/// get no frame at all would stay black forever with the log filling up;
/// after [`FATAL_FAILURES`] attempts without one frame it stops itself with
/// the reason, and arcos-session shows it and falls back.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FrameHealth {
    pub drawn: bool,
    pub failures: u32,
}

pub const FATAL_FAILURES: u32 = 20;
/// After the first, a repeated failure is logged this often.
const LOG_EVERY: u32 = 600;

/// What to do with one failed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Log,
    Quiet,
    /// Nothing was ever drawn and this keeps happening: stop the session.
    Fatal,
}

impl FrameHealth {
    pub fn drew(&mut self) {
        self.drawn = true;
        self.failures = 0;
    }

    /// #EDE-109: only a flip the kernel took is a shown frame; a refused
    /// one is a failed frame like a failed render.
    pub fn flipped(&mut self, queued: Result<(), String>) -> Result<(), (Failure, String)> {
        match queued {
            Ok(()) => {
                self.drew();
                Ok(())
            }
            Err(error) => Err((self.failed(&error), error)),
        }
    }

    pub fn failed(&mut self, _error: &str) -> Failure {
        self.failures += 1;
        if !self.drawn && self.failures >= FATAL_FAILURES {
            Failure::Fatal
        } else if self.failures == 1 || self.failures % LOG_EVERY == 0 {
            Failure::Log
        } else {
            Failure::Quiet
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    Scan,
    Render,
}

/// What a device does when the session comes back, in order (#EDE-109): a
/// monitor plugged or a mode changed while away was missed, so an activated
/// device scans its connectors first; then every output draws.
pub fn on_resume(activated: bool) -> &'static [Resume] {
    if activated {
        &[Resume::Scan, Resume::Render]
    } else {
        &[Resume::Render]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_sits_under_the_pointer_at_every_scale() {
        // 4K at 200%: the pointer at logical (960, 540) is physical (1920, 1080).
        let (at, hot) = cursor_placement((960.0, 540.0).into(), (4.0, 4.0).into(), 2.0);
        assert_eq!((at.x, at.y, hot.x, hot.y), (1912, 1072, 8, 8));
        assert_eq!(at + hot, (1920, 1080).into(), "the hotspot lands exactly on the pointer");
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for (pos, hotspot) in [((0.0, 0.0), (0.0, 0.0)), ((1280.4, 719.6), (4.0, 3.0)), ((10.0, 3000.0), (12.5, 12.5))] {
                let (at, hot) = cursor_placement(pos.into(), hotspot.into(), scale);
                let pointer = smithay::utils::Point::<f64, smithay::utils::Logical>::from(pos).to_physical(scale).to_i32_round();
                assert_eq!(at + hot, pointer, "scale {scale}, pointer {pos:?}");
                assert_eq!(hot, smithay::utils::Point::<f64, smithay::utils::Logical>::from(hotspot).to_physical(scale).to_i32_round());
            }
        }
        // At 100% nothing moves (the case that always looked right).
        let (at, hot) = cursor_placement((100.0, 50.0).into(), (1.0, 1.0).into(), 1.0);
        assert_eq!((at.x, at.y, hot.x, hot.y), (99, 49, 1, 1));
    }

    #[test]
    fn an_xcursor_image_is_picked_at_the_next_whole_scale() {
        assert_eq!(cursor_buffer_scale(1.0), 1);
        assert_eq!(cursor_buffer_scale(1.25), 2);
        assert_eq!(cursor_buffer_scale(1.5), 2);
        assert_eq!(cursor_buffer_scale(2.0), 2);
        assert_eq!(cursor_buffer_scale(2.5), 3);
        assert_eq!(cursor_buffer_scale(0.5), 1);
    }

    #[test]
    fn a_card_renders_through_egls_node_else_its_own_render_node_else_itself() {
        assert_eq!(render_node_for(Some("renderD129"), Some("renderD128"), "card0"), "renderD129");
        // Mesa's software device names no node: the card's render node, where the primary GPU lives.
        assert_eq!(render_node_for(None, Some("renderD128"), "card0"), "renderD128");
        assert_eq!(render_node_for(None, None, "card0"), "card0");
    }

    #[test]
    fn a_changed_connector_follows_its_new_preferred_mode_unless_the_config_pins_one() {
        let mode = |w, h| smithay::output::Mode { size: (w, h).into(), refresh: 60_000 };
        // VirtualBox: the window grew, vmwgfx's preferred mode followed.
        assert_eq!(mode_to_follow(Some(mode(2560, 1440)), mode(3942, 2148), None), Some(mode(3942, 2148)));
        // The same layout pushed again (VBoxDRMClient repeats it): nothing to do.
        assert_eq!(mode_to_follow(Some(mode(3942, 2148)), mode(3942, 2148), None), None);
        // `[[outputs]]` pins a mode the connector still offers: it stays.
        assert_eq!(mode_to_follow(Some(mode(1920, 1080)), mode(3942, 2148), Some(mode(1920, 1080))), None);
        // The pinned mode went away with the old window size: the preferred one.
        assert_eq!(mode_to_follow(Some(mode(3200, 1824)), mode(1280, 800), None), Some(mode(1280, 800)));
        // A pinned mode that just appeared (the window is that size again) wins.
        assert_eq!(mode_to_follow(Some(mode(1280, 800)), mode(3200, 1824), Some(mode(3200, 1824))), Some(mode(3200, 1824)));
        assert_eq!(mode_to_follow(None, mode(1280, 800), None), Some(mode(1280, 800)));
    }

    #[test]
    fn the_no_gpu_message_carries_every_cards_reason() {
        let broken = no_gpu_message(&["/dev/dri/card2: nvidia-drm renders in software only (Mesa's llvmpipe): …".into()]);
        assert!(broken.starts_with("no GPU could be driven: /dev/dri/card2: nvidia-drm renders in software"), "{broken}");
        assert!(!broken.contains("another display server"), "a driver failure is not a busy seat: {broken}");
        let busy = no_gpu_message(&["/dev/dri/card0: Permission denied (os error 13)".into()]);
        assert!(busy.contains("another display server"), "{busy}");
        assert!(no_gpu_message(&[]).contains("another display server"));
    }

    #[test]
    fn a_session_stops_only_when_every_connected_display_failed() {
        let failed = ["DP-1: no planes: EINVAL".to_string(), "HDMI-A-1: no free CRTC".to_string()];
        assert_eq!(all_dark_message(0, &failed).unwrap(), "no display could be driven: DP-1: no planes: EINVAL; HDMI-A-1: no free CRTC");
        assert_eq!(all_dark_message(1, &failed), None, "the other monitor draws");
        assert_eq!(all_dark_message(0, &[]), None, "nothing is plugged in yet");
    }

    #[test]
    fn the_primary_gpu_is_one_the_renderers_know() {
        assert_eq!(reconcile_primary("renderD128", &["renderD128"]), None);
        assert_eq!(reconcile_primary("renderD128", &["card0", "renderD129"]), Some("card0"));
        assert_eq!(reconcile_primary("renderD128", &[]), None, "no devices: the caller already fails");
    }

    #[test]
    fn a_session_that_never_draws_stops_after_twenty_failed_frames() {
        let mut h = FrameHealth::default();
        assert_eq!(h.failed("x"), Failure::Log, "the first failure is logged");
        for _ in 1..FATAL_FAILURES - 1 {
            assert_eq!(h.failed("x"), Failure::Quiet);
        }
        assert_eq!(h.failed("x"), Failure::Fatal);
    }

    /// #EDE-109: a frame that rendered but whose flip the kernel refused
    /// is not a shown frame: refused every time, the session stops with
    /// the reason; a flip that went through is.
    #[test]
    fn a_rendered_frame_whose_flip_failed_is_a_failed_frame() {
        let mut health = FrameHealth::default();
        let refused = || Err::<(), _>("card0-DP-1: queue_frame: EACCES".to_string());
        assert_eq!(health.flipped(refused()).unwrap_err().0, Failure::Log);
        for _ in 1..FATAL_FAILURES - 1 {
            assert_eq!(health.flipped(refused()).unwrap_err().0, Failure::Quiet);
        }
        assert!(!health.drawn);
        assert_eq!(health.flipped(refused()).unwrap_err().0, Failure::Fatal);
        let mut shown = FrameHealth::default();
        assert!(shown.flipped(Ok(())).is_ok());
        assert!(shown.drawn);
    }

    /// #EDE-109: connectors that changed while the session was paused (a
    /// monitor plugged on another VT) are scanned on resume, before the
    /// first frame.
    #[test]
    fn a_resumed_device_scans_its_connectors_before_it_draws() {
        assert_eq!(on_resume(true), [Resume::Scan, Resume::Render]);
        assert_eq!(on_resume(false), [Resume::Render], "not activated: nothing to scan with");
    }

    #[test]
    fn a_session_that_drew_once_only_logs_later_failures() {
        let mut h = FrameHealth::default();
        h.drew();
        assert_eq!(h.failed("x"), Failure::Log);
        for _ in 0..5 * FATAL_FAILURES {
            assert_ne!(h.failed("x"), Failure::Fatal);
        }
        h.drew();
        assert_eq!(h.failures, 0);
        assert_eq!(h.failed("x"), Failure::Log);
    }
}
