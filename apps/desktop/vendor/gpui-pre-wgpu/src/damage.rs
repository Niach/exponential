//! Exponential patch (#EXP-2629): redraw only what changed since the last
//! presented frame.
//!
//! Upstream rendered the whole window every frame. On an integrated GPU a
//! 1600×1000 window took ~8–12 ms of GPU per frame, even when the frame only
//! turned a spinner, so a window that animates anything (a spinner, a working
//! mark, a shimmer, 30 times a second) kept the GPU busy most of the time and
//! every input's frame queued behind it.
//!
//! A window now renders into a texture it keeps ([`KeptFrame`]), compares
//! the scene with the previous frame's ([`SceneSignature`]), redraws only the
//! region whose primitives changed (scissored, after clearing it), and copies
//! the texture to the surface. A pixel outside that region is covered by the
//! same primitives, at the same draw orders, as in the previous frame, so it
//! keeps its colour: the frame is the same as a full redraw.

use gpui::{Bounds, DevicePixels, Path, Scene, ScaledPixels, Size, TransformationMatrix};
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};

/// One primitive: a hash of everything the renderer reads from it (its draw
/// order included) and the device-pixel region it can paint.
#[derive(Clone, Copy, Debug)]
struct Entry {
    /// Everything the renderer reads from the primitive but its draw order.
    hash: u64,
    painted: Bounds<ScaledPixels>,
    /// Where the renderer draws it: (draw order, kind as gpui's batches
    /// rank kinds, position in its kind's sorted list).
    key: (u32, u8, u32),
}

/// Every primitive of a scene, sorted by hash.
#[derive(Debug, Default)]
pub struct SceneSignature {
    entries: Vec<Entry>,
    /// Something the signature cannot describe (a surface): always redraw.
    opaque: bool,
}

/// Device pixels a primitive's antialiasing may reach past its bounds.
const AA_MARGIN: f32 = 1.0;

/// `value` with its draw order zeroed (the order is compared apart, by
/// [`SceneSignature::damage`]).
fn without_order<T: Copy>(value: &T, set: impl FnOnce(&mut T)) -> T {
    let mut copy = *value;
    set(&mut copy);
    copy
}

fn hash_bytes<T>(kind: u8, value: &T) -> u64 {
    // SAFETY: the scene's primitives are `#[repr(C)]` plain data the renderer
    // already uploads byte for byte (`instance_bytes`).
    let bytes = unsafe {
        std::slice::from_raw_parts((value as *const T).cast::<u8>(), std::mem::size_of::<T>())
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn hash_path(path: &Path<ScaledPixels>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    7u8.hash(&mut hasher);
    hash_bytes(0, &path.bounds).hash(&mut hasher);
    hash_bytes(0, &path.content_mask).hash(&mut hasher);
    hash_bytes(0, &path.color).hash(&mut hasher);
    // SAFETY: as above; the vertices are what the rasterization pass uploads.
    let vertices = unsafe {
        std::slice::from_raw_parts(
            path.vertices.as_ptr().cast::<u8>(),
            std::mem::size_of_val(path.vertices.as_slice()),
        )
    };
    vertices.hash(&mut hasher);
    hasher.finish()
}

fn transformed(bounds: Bounds<ScaledPixels>, t: &TransformationMatrix) -> Bounds<ScaledPixels> {
    if *t == TransformationMatrix::unit() {
        return bounds;
    }
    // The sprite shader: transpose(rotation_scale) * position + translation,
    // `rotation_scale` stored row-major.
    let m = t.rotation_scale;
    let corners = [
        (bounds.origin.x.0, bounds.origin.y.0),
        (bounds.origin.x.0 + bounds.size.width.0, bounds.origin.y.0),
        (bounds.origin.x.0, bounds.origin.y.0 + bounds.size.height.0),
        (bounds.origin.x.0 + bounds.size.width.0, bounds.origin.y.0 + bounds.size.height.0),
    ];
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in corners {
        let tx = m[0][0] * x + m[0][1] * y + t.translation[0];
        let ty = m[1][0] * x + m[1][1] * y + t.translation[1];
        x0 = x0.min(tx);
        y0 = y0.min(ty);
        x1 = x1.max(tx);
        y1 = y1.max(ty);
    }
    rect(x0, y0, x1 - x0, y1 - y0)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
    Bounds {
        origin: gpui::Point { x: ScaledPixels(x), y: ScaledPixels(y) },
        size: Size { width: ScaledPixels(w.max(0.0)), height: ScaledPixels(h.max(0.0)) },
    }
}

fn dilate(b: Bounds<ScaledPixels>, by: f32) -> Bounds<ScaledPixels> {
    rect(
        b.origin.x.0 - by,
        b.origin.y.0 - by,
        b.size.width.0 + 2.0 * by,
        b.size.height.0 + 2.0 * by,
    )
}

fn clip(b: Bounds<ScaledPixels>, mask: &Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
    let x0 = b.origin.x.0.max(mask.origin.x.0);
    let y0 = b.origin.y.0.max(mask.origin.y.0);
    let x1 = (b.origin.x.0 + b.size.width.0).min(mask.origin.x.0 + mask.size.width.0);
    let y1 = (b.origin.y.0 + b.size.height.0).min(mask.origin.y.0 + mask.size.height.0);
    rect(x0, y0, x1 - x0, y1 - y0)
}

fn overlaps(a: &Bounds<ScaledPixels>, b: &Bounds<ScaledPixels>) -> bool {
    a.origin.x.0 < b.origin.x.0 + b.size.width.0
        && b.origin.x.0 < a.origin.x.0 + a.size.width.0
        && a.origin.y.0 < b.origin.y.0 + b.size.height.0
        && b.origin.y.0 < a.origin.y.0 + a.size.height.0
}

fn is_empty(b: &Bounds<ScaledPixels>) -> bool {
    b.size.width.0 <= 0.0 || b.size.height.0 <= 0.0
}

impl SceneSignature {
    pub fn new(scene: &Scene) -> Self {
        let mut entries = Vec::with_capacity(
            scene.quads.len()
                + scene.shadows.len()
                + scene.paths.len()
                + scene.underlines.len()
                + scene.monochrome_sprites.len()
                + scene.subpixel_sprites.len()
                + scene.polychrome_sprites.len(),
        );
        let mut push = |hash: u64, painted: Bounds<ScaledPixels>, mask: &Bounds<ScaledPixels>, key: (u32, u8, u32)| {
            let painted = clip(dilate(painted, AA_MARGIN), &dilate(*mask, AA_MARGIN));
            entries.push(Entry { hash, painted, key });
        };
        // Kinds ranked as gpui's batches rank them at one draw order.
        for (i, s) in scene.shadows.iter().enumerate() {
            // The shadow shader's geometry: the element (inset) or the
            // shadow rect plus its gaussian tail.
            let geometry = if s.inset != 0 {
                s.element_bounds
            } else {
                dilate(s.bounds, 3.0 * s.blur_radius.0)
            };
            let hash = hash_bytes(2, &without_order(s, |s| s.order = 0));
            push(hash, geometry, &s.content_mask.bounds, (s.order, 0, i as u32));
        }
        for (i, q) in scene.quads.iter().enumerate() {
            let hash = hash_bytes(1, &without_order(q, |q| q.order = 0));
            push(hash, q.bounds, &q.content_mask.bounds, (q.order, 1, i as u32));
        }
        for (i, p) in scene.paths.iter().enumerate() {
            push(hash_path(p), p.clipped_bounds(), &p.content_mask.bounds, (p.order, 2, i as u32));
        }
        for (i, u) in scene.underlines.iter().enumerate() {
            let hash = hash_bytes(3, &without_order(u, |u| u.order = 0));
            push(hash, u.bounds, &u.content_mask.bounds, (u.order, 3, i as u32));
        }
        for (i, s) in scene.monochrome_sprites.iter().enumerate() {
            let hash = hash_bytes(4, &without_order(s, |s| s.order = 0));
            push(hash, transformed(s.bounds, &s.transformation), &s.content_mask.bounds, (s.order, 4, i as u32));
        }
        for (i, s) in scene.subpixel_sprites.iter().enumerate() {
            let hash = hash_bytes(5, &without_order(s, |s| s.order = 0));
            push(hash, transformed(s.bounds, &s.transformation), &s.content_mask.bounds, (s.order, 5, i as u32));
        }
        for (i, s) in scene.polychrome_sprites.iter().enumerate() {
            let hash = hash_bytes(6, &without_order(s, |s| s.order = 0));
            push(hash, s.bounds, &s.content_mask.bounds, (s.order, 6, i as u32));
        }
        entries.sort_unstable_by_key(|e| (e.hash, e.key));
        Self {
            entries,
            opaque: !scene.surfaces.is_empty(),
        }
    }

    /// The rectangles covering every primitive one of the two scenes has
    /// and the other lacks (device pixels, inside `size`): `None` = nothing
    /// changed.
    pub fn damage(&self, previous: &SceneSignature, size: Size<DevicePixels>) -> Option<Damage> {
        if self.opaque || previous.opaque {
            return Some(Damage::full(size));
        }
        let mut changed: Vec<DamageRect> = Vec::new();
        let mut add = |b: &Bounds<ScaledPixels>| {
            if let Some(rect) = DamageRect::covering(b, size) {
                changed.push(rect);
            }
        };
        // Primitives one scene has and the other lacks; the rest are pairs
        // of the same primitive, drawn at a key in each scene.
        let (a, b) = (&self.entries, &previous.entries);
        let (mut i, mut j) = (0, 0);
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        loop {
            match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if x.hash == y.hash => {
                    pairs.push((i, j));
                    i += 1;
                    j += 1;
                }
                (Some(x), Some(y)) if x.hash < y.hash => {
                    add(&x.painted);
                    i += 1;
                }
                (Some(_), Some(y)) => {
                    add(&y.painted);
                    j += 1;
                }
                (Some(x), None) => {
                    add(&x.painted);
                    i += 1;
                }
                (None, Some(y)) => {
                    add(&y.painted);
                    j += 1;
                }
                (None, None) => break,
            }
        }
        // A kept primitive keeps its pixels only if every primitive it
        // overlaps keeps its place relative to it. Draw orders shift as a
        // whole when something painted earlier changes (a list row more),
        // which moves nothing relative; primitives that never overlap may
        // swap freely. In the new scene's drawing order, a kept primitive
        // drawn after one it came before in the old scene is checked against
        // those: if it overlaps one, redrawing it redraws their overlap.
        pairs.sort_unstable_by_key(|&(i, _)| a[i].key);
        let mut latest = (0u32, 0u8, 0u32);
        let mut seen: Vec<((u32, u8, u32), Bounds<ScaledPixels>)> = Vec::with_capacity(pairs.len());
        let mut budget: u64 = 4_000_000;
        for &(i, j) in &pairs {
            let (key, painted) = (b[j].key, a[i].painted);
            if key < latest {
                // An inversion: scan what came before for an overlap.
                let mut moved = false;
                for (other, bounds) in seen.iter().rev() {
                    if budget == 0 {
                        return Some(Damage::full(size));
                    }
                    budget -= 1;
                    if *other > key && overlaps(bounds, &painted) {
                        moved = true;
                        break;
                    }
                }
                if moved {
                    add(&painted);
                }
            } else {
                latest = key;
            }
            seen.push((key, painted));
        }
        Damage::merged(changed, size)
    }
}

/// A scissor rectangle in device pixels, inside the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl DamageRect {
    fn covering(b: &Bounds<ScaledPixels>, size: Size<DevicePixels>) -> Option<Self> {
        if is_empty(b) {
            return None;
        }
        let (w, h) = (size.width.0.max(0) as f32, size.height.0.max(0) as f32);
        let x0 = b.origin.x.0.floor().clamp(0.0, w);
        let y0 = b.origin.y.0.floor().clamp(0.0, h);
        let x1 = (b.origin.x.0 + b.size.width.0).ceil().clamp(0.0, w);
        let y1 = (b.origin.y.0 + b.size.height.0).ceil().clamp(0.0, h);
        (x1 > x0 && y1 > y0).then(|| Self {
            x: x0 as u32,
            y: y0 as u32,
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
        })
    }

    pub fn area(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    fn union(&self, other: &Self) -> Self {
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = (self.x + self.width).max(other.x + other.width);
        let y1 = (self.y + self.height).max(other.y + other.height);
        Self { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
    }

    fn touches(&self, other: &Self) -> bool {
        self.x <= other.x + other.width
            && other.x <= self.x + self.width
            && self.y <= other.y + other.height
            && other.y <= self.y + self.height
    }
}

/// What a frame redraws: a few disjoint rectangles (each scissors every
/// draw), or the whole target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    pub rects: SmallVec<[DamageRect; Damage::MAX_RECTS]>,
}

impl Damage {
    /// More rectangles than this merge (each one replays the frame's draws).
    pub const MAX_RECTS: usize = 6;
    /// Past this share of the target, one full rectangle is cheaper.
    const FULL_SHARE: f64 = 0.5;

    pub fn full(size: Size<DevicePixels>) -> Self {
        Self {
            rects: smallvec::smallvec![DamageRect {
                x: 0,
                y: 0,
                width: size.width.0.max(0) as u32,
                height: size.height.0.max(0) as u32,
            }],
        }
    }

    pub fn area(&self) -> u64 {
        self.rects.iter().map(DamageRect::area).sum()
    }

    fn merged(changed: Vec<DamageRect>, size: Size<DevicePixels>) -> Option<Self> {
        if changed.is_empty() {
            return None;
        }
        let total = size.width.0.max(0) as f64 * size.height.0.max(0) as f64;
        // Touching rectangles merge; then the cheapest pairs until few enough.
        // The result never overlaps: a batch draws once per rectangle, so
        // an overlap would blend its translucent primitives twice there.
        let mut rects: Vec<DamageRect> = Vec::new();
        for (k, rect) in changed.iter().enumerate() {
            absorb(&mut rects, *rect);
            if rects.len() > 64 {
                // Many small changes (a scrolled list's rows): their bounding
                // box, one rectangle (the full-target check below still applies).
                let all = changed[k..].iter().fold(rects.iter().fold(*rect, |a, b| a.union(b)), |a, b| a.union(b));
                rects = vec![all];
                break;
            }
        }
        while rects.len() > Self::MAX_RECTS {
            let mut best = (0, 1, u64::MAX);
            for i in 0..rects.len() {
                for j in i + 1..rects.len() {
                    let grow = rects[i].union(&rects[j]).area().saturating_sub(rects[i].area() + rects[j].area());
                    if grow < best.2 {
                        best = (i, j, grow);
                    }
                }
            }
            let (i, j) = (best.0, best.1);
            let joined = rects[i].union(&rects[j]);
            rects.swap_remove(j);
            rects.swap_remove(i);
            absorb(&mut rects, joined);
        }
        let damage = Self { rects: rects.into_iter().collect() };
        if damage.area() as f64 >= Self::FULL_SHARE * total {
            return Some(Self::full(size));
        }
        Some(damage)
    }
}

/// Adds `rect` to disjoint `rects`, merged with every one it touches (and
/// every one the merge then touches), so they stay disjoint.
fn absorb(rects: &mut Vec<DamageRect>, mut rect: DamageRect) {
    while let Some(k) = rects.iter().position(|r| r.touches(&rect)) {
        rect = rect.union(&rects.swap_remove(k));
    }
    rects.push(rect);
}

/// Tests: the rectangles a frame redraws for `changed` rectangles
/// (`x, y, width, height`) in a `width`×`height` target; `None` = nothing.
#[doc(hidden)]
pub fn damage_rects_for_tests(changed: &[(u32, u32, u32, u32)], width: i32, height: i32) -> Option<Vec<(u32, u32, u32, u32)>> {
    let size = Size { width: DevicePixels(width), height: DevicePixels(height) };
    let changed = changed.iter().map(|&(x, y, width, height)| DamageRect { x, y, width, height }).collect();
    Damage::merged(changed, size).map(|d| d.rects.iter().map(|r| (r.x, r.y, r.width, r.height)).collect())
}

/// Exponential patch (#EXP-2555): the device-pixel rectangle a path batch
/// rasterizes into: the paths' clipped bounds inside the redrawn
/// rectangles (`None` = the whole target), inside the target. `None` =
/// nothing of the batch shows, so it is skipped.
pub(crate) fn path_canvas_rect(
    paths: impl IntoIterator<Item = Bounds<ScaledPixels>>,
    redrawn: Option<&[DamageRect]>,
    size: Size<DevicePixels>,
) -> Option<DamageRect> {
    let mut canvas: Option<DamageRect> = None;
    let mut add = |b: Bounds<ScaledPixels>| {
        if let Some(r) = DamageRect::covering(&b, size) {
            canvas = Some(canvas.map_or(r, |c| c.union(&r)));
        }
    };
    for path in paths {
        match redrawn {
            None => add(path),
            Some(rects) => {
                for r in rects {
                    add(clip(path, &rect(r.x as f32, r.y as f32, r.width as f32, r.height as f32)));
                }
            }
        }
    }
    canvas
}

/// Tests: [`path_canvas_rect`] over rectangles (`x, y, width, height`):
/// float path bounds, whole-pixel redrawn rectangles.
#[doc(hidden)]
pub fn path_canvas_for_tests(
    paths: &[(f32, f32, f32, f32)],
    redrawn: Option<&[(u32, u32, u32, u32)]>,
    width: i32,
    height: i32,
) -> Option<(u32, u32, u32, u32)> {
    let size = Size { width: DevicePixels(width), height: DevicePixels(height) };
    let redrawn: Option<Vec<DamageRect>> =
        redrawn.map(|r| r.iter().map(|&(x, y, width, height)| DamageRect { x, y, width, height }).collect());
    path_canvas_rect(paths.iter().map(|&(x, y, w, h)| rect(x, y, w, h)), redrawn.as_deref(), size)
        .map(|r| (r.x, r.y, r.width, r.height))
}

pub(crate) const CLEAR_SHADER: &str = r#"
@vertex
fn vs_clear(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_clear() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}
"#;

/// A pipeline writing the blend constant over the scissor rectangle: the
/// damaged region's `LoadOp::Clear(colour)` (`set_blend_constant(colour)`).
pub(crate) fn clear_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("damage_clear"),
        source: wgpu::ShaderSource::Wgsl(CLEAR_SHADER.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("damage_clear"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("damage_clear"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_clear"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_clear"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Constant,
                        dst_factor: wgpu::BlendFactor::Zero,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Constant,
                        dst_factor: wgpu::BlendFactor::Zero,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

static PARTIAL_REDRAW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

thread_local! {
    static LAST_REDRAWN: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

/// Off (every frame redraws the whole target, as upstream) with
/// `EXP_FULL_REDRAW=1` or [`set_partial_redraw`]`(false)`.
pub fn partial_redraw_enabled() -> bool {
    static ENV_OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    PARTIAL_REDRAW.load(std::sync::atomic::Ordering::Relaxed)
        && !*ENV_OFF.get_or_init(|| std::env::var("EXP_FULL_REDRAW").is_ok_and(|v| v == "1"))
}

/// Tests: compare a partial redraw with a full one.
#[doc(hidden)]
pub fn set_partial_redraw(enabled: bool) {
    PARTIAL_REDRAW.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// The share of the target the last frame drawn on this thread redrew
/// (0 = nothing changed, 1 = everything); `None` before the first frame.
#[doc(hidden)]
pub fn last_redrawn_fraction() -> Option<f64> {
    LAST_REDRAWN.with(|last| last.get())
}

static PATH_CANVAS_WHOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! {
    static LAST_PATH_CANVAS: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

/// Tests (#EXP-2555): every path batch rasterizes into a canvas the size of
/// the target, as upstream's frame-sized intermediate did.
#[doc(hidden)]
pub fn set_path_canvas_whole(whole: bool) {
    PATH_CANVAS_WHOLE.store(whole, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn path_canvas_whole() -> bool {
    PATH_CANVAS_WHOLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The pixels the last frame drawn on this thread rasterized its path
/// batches into, as a share of the target (`None` = no batch drew).
#[doc(hidden)]
pub fn last_path_canvas_fraction() -> Option<f64> {
    LAST_PATH_CANVAS.with(|last| last.get())
}

pub(crate) fn note_path_canvases(pixels: Option<u64>, size: Size<DevicePixels>) {
    let target = (size.width.0.max(1) as u64 * size.height.0.max(1) as u64) as f64;
    LAST_PATH_CANVAS.with(|last| last.set(pixels.map(|p| p as f64 / target)));
}

/// A target's memory of the frame it holds.
#[derive(Default)]
pub(crate) struct KeptFrame {
    /// The scene the target shows; `None` = its pixels are unknown.
    previous: Option<SceneSignature>,
    atlas_epoch: u64,
    clear: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl KeptFrame {
    pub fn reset(&mut self) {
        self.previous = None;
    }

    /// What to redraw of a target that still holds the previous frame
    /// (`kept`; false = a new target), and the scene's signature to hand to
    /// [`Self::drawn`] once it is.
    pub fn plan(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
        atlas_epoch: u64,
        kept: bool,
    ) -> (Option<Damage>, SceneSignature) {
        let signature = SceneSignature::new(scene);
        let previous = self.previous.take();
        let damage = match previous {
            Some(previous) if kept && self.atlas_epoch == atlas_epoch && partial_redraw_enabled() => {
                signature.damage(&previous, size)
            }
            _ => Some(Damage::full(size)),
        };
        self.atlas_epoch = atlas_epoch;
        let total = size.width.0.max(1) as f64 * size.height.0.max(1) as f64;
        let redrawn = damage.as_ref().map_or(0.0, |d| d.area() as f64 / total);
        LAST_REDRAWN.with(|last| last.set(Some(redrawn)));
        (damage, signature)
    }

    /// The target now shows `signature`'s scene.
    pub fn drawn(&mut self, signature: SceneSignature) {
        self.previous = Some(signature);
    }

    pub fn clear_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        if self.clear.as_ref().is_none_or(|(f, _)| *f != format) {
            self.clear = Some((format, clear_pipeline(device, format)));
        }
        &self.clear.as_ref().expect("just made").1
    }
}

/// Exponential patch (#ERR-62): runs `create` and returns the error it
/// raised. wgpu's `create_*` never fail: out of memory they return an invalid
/// object, and every submit that uses it fails.
pub(crate) fn create_checked<T>(device: &wgpu::Device, create: impl FnOnce() -> T) -> Result<T, wgpu::Error> {
    // In a browser an error scope answers only after the frame.
    #[cfg(target_family = "wasm")]
    {
        let _ = device;
        Ok(create())
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let made = create();
        // Popped in reverse; natively each answer is there at once.
        let errors = [
            gpui::block_on(memory.pop()),
            gpui::block_on(validation.pop()),
            gpui::block_on(internal.pop()),
        ];
        match errors.into_iter().flatten().next() {
            Some(error) => Err(error),
            None => Ok(made),
        }
    }
}

/// Exponential patch (#ERR-62): the texture a window's last frame is kept in.
/// It only ever holds one the driver really made. Public for
/// `crates/eui-gpui/tests/kept_texture.rs`.
#[doc(hidden)]
#[derive(Default)]
pub struct KeptTexture {
    texture: Option<wgpu::Texture>,
    /// The last creation failed: logged once, not on every frame.
    failing: bool,
}

impl KeptTexture {
    /// The texture for a surface image of `size` and `format`, and whether it
    /// is the previous frame's (false = a new one). `None` = it can't be made
    /// now; the next frame tries again.
    pub fn ensure(
        &mut self,
        device: &wgpu::Device,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
    ) -> Option<(&wgpu::Texture, bool)> {
        let fits = self
            .texture
            .as_ref()
            .is_some_and(|texture| texture.size() == size && texture.format() == format);
        if !fits {
            // The old one's memory goes first.
            self.texture = None;
            let made = create_checked(device, || {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("kept_frame"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
            });
            match made {
                Ok(texture) => {
                    self.texture = Some(texture);
                    self.failing = false;
                }
                Err(error) => {
                    if !std::mem::replace(&mut self.failing, true) {
                        log::error!(
                            "no {}x{} texture for the kept frame, drawing whole frames without it: {error}",
                            size.width,
                            size.height
                        );
                    }
                }
            }
        }
        self.texture.as_ref().map(|texture| (texture, fits))
    }

    pub fn clear(&mut self) {
        self.texture = None;
    }
}

/// `EXP_REDRAW_CHECK=1` (a diagnostic for a driver the gate never saw):
/// every window frame is also drawn whole and read back, and a kept frame
/// that differs from it is logged.
pub(crate) fn redraw_check_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("EXP_REDRAW_CHECK").is_ok_and(|v| v == "1"))
}

fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Option<Vec<u8>> {
    let (width, height) = (texture.width(), texture.height());
    let row = width * 4;
    let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("redraw_check_readback"),
        size: padded as u64 * height as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("redraw_check") });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) },
        },
        texture.size(),
    );
    let submission = queue.submit(std::iter::once(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: Some(std::time::Duration::from_secs(10)) })
        .ok()?;
    rx.recv_timeout(std::time::Duration::from_secs(10)).ok()?.ok()?;
    let mapped = buffer.slice(..).get_mapped_range().ok()?;
    let mut pixels = Vec::with_capacity((row * height) as usize);
    for chunk in mapped.chunks_exact(padded as usize).take(height as usize) {
        pixels.extend_from_slice(&chunk[..row as usize]);
    }
    drop(mapped);
    buffer.unmap();
    Some(pixels)
}

pub(crate) fn check_redraw(device: &wgpu::Device, queue: &wgpu::Queue, kept: &wgpu::Texture, full: &wgpu::Texture) {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    static BAD: AtomicU64 = AtomicU64::new(0);
    let (Some(a), Some(b)) = (read_texture(device, queue, kept), read_texture(device, queue, full)) else {
        eprintln!("EXP_REDRAW_CHECK: readback failed");
        return;
    };
    let width = kept.width() as usize;
    let (mut differing, mut x0, mut y0, mut x1, mut y1) = (0usize, usize::MAX, usize::MAX, 0usize, 0usize);
    for (i, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        if p != q {
            differing += 1;
            let (x, y) = (i % width, i / width);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let frames = FRAMES.fetch_add(1, Relaxed) + 1;
    if differing > 0 {
        let bad = BAD.fetch_add(1, Relaxed) + 1;
        eprintln!("EXP_REDRAW_CHECK: frame {frames}: {differing} pixels differ from a full redraw in ({x0},{y0})-({x1},{y1}); {bad} bad frames so far");
    }
    if frames % 100 == 0 {
        eprintln!("EXP_REDRAW_CHECK: {frames} frames checked, {} differed", BAD.load(Relaxed));
    }
}
