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
    hash: u64,
    painted: Bounds<ScaledPixels>,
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
    path.order.hash(&mut hasher);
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
        let mut push = |hash: u64, painted: Bounds<ScaledPixels>, mask: &Bounds<ScaledPixels>| {
            let painted = clip(dilate(painted, AA_MARGIN), &dilate(*mask, AA_MARGIN));
            entries.push(Entry { hash, painted });
        };
        for q in &scene.quads {
            push(hash_bytes(1, q), q.bounds, &q.content_mask.bounds);
        }
        for s in &scene.shadows {
            // The shadow shader's geometry: the element (inset) or the
            // shadow rect plus its gaussian tail.
            let geometry = if s.inset != 0 {
                s.element_bounds
            } else {
                dilate(s.bounds, 3.0 * s.blur_radius.0)
            };
            push(hash_bytes(2, s), geometry, &s.content_mask.bounds);
        }
        for p in &scene.paths {
            push(hash_path(p), p.clipped_bounds(), &p.content_mask.bounds);
        }
        for u in &scene.underlines {
            push(hash_bytes(3, u), u.bounds, &u.content_mask.bounds);
        }
        for s in &scene.monochrome_sprites {
            push(hash_bytes(4, s), transformed(s.bounds, &s.transformation), &s.content_mask.bounds);
        }
        for s in &scene.subpixel_sprites {
            push(hash_bytes(5, s), transformed(s.bounds, &s.transformation), &s.content_mask.bounds);
        }
        for s in &scene.polychrome_sprites {
            push(hash_bytes(6, s), s.bounds, &s.content_mask.bounds);
        }
        entries.sort_unstable_by_key(|e| e.hash);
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
        let (a, b) = (&self.entries, &previous.entries);
        let (mut i, mut j) = (0, 0);
        loop {
            match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if x.hash == y.hash => {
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
        let mut rects: Vec<DamageRect> = Vec::new();
        for mut rect in changed {
            while let Some(k) = rects.iter().position(|r| r.touches(&rect)) {
                rect = rect.union(&rects.swap_remove(k));
            }
            rects.push(rect);
            if rects.len() > 64 {
                return Some(Self::full(size));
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
            let (i, j, _) = best;
            let joined = rects[i].union(&rects[j]);
            rects.swap_remove(j);
            rects[i] = joined;
        }
        let damage = Self { rects: rects.into_iter().collect() };
        if damage.area() as f64 >= Self::FULL_SHARE * total {
            return Some(Self::full(size));
        }
        Some(damage)
    }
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
