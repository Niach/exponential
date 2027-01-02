//! How much memory an SVG takes while `resvg` paints it, told from the parsed
//! tree: the canvases held at the same time. It follows `resvg`'s renderer
//! (`render.rs`, `path.rs`, `mask.rs`, `clip.rs`, `filter/mod.rs`) and rounds
//! up everywhere.

use usvg::{filter, ClipPath, Group, Image, ImageKind, Mask, Node, NonZeroRect, Paint, Path, Pattern, Transform, Tree};

/// How deep an SVG may be, patterns, masks and the SVGs in it included: the
/// parser and the renderer call themselves for each level, and have to manage
/// on the 512 KB of stack a thread of the system's pool has.
pub const MAX_DEPTH: u32 = 100;
/// The most nodes painted. One that is used twice counts twice.
const MAX_NODES: u32 = 1_000_000;
/// The pictures a filter holds besides the results of its steps: the inputs,
/// and what it works on.
const FILTER_EXTRA: f64 = 4.0;
/// The most work all filters may take, in pixels looked at for a pixel: about
/// a nanosecond or a few each.
const MAX_WORK: f64 = 1.5e9;
/// What an octave of noise takes in them.
const OCTAVE: f64 = 40.0;

/// The pixels held at the same time while `tree` is painted at `scale`, the
/// picture itself included, and how many are its own. `None` = too deep, too
/// much, or no number at all.
pub fn held(tree: &Tree, scale: f32) -> Option<(f64, f64)> {
    let size = tree.size();
    let canvas = Canvas { w: f64::from((size.width() * scale).ceil()), h: f64::from((size.height() * scale).ceil()) };
    let mut walk = Walk { nodes: 0, depth: 0, work: 0.0 };
    let inside = walk.nodes(tree.root(), canvas.reach(), Transform::from_scale(scale, scale), canvas)?;
    let all = canvas.pixels() + inside;
    all.is_finite().then_some((all, canvas.pixels()))
}

#[derive(Clone, Copy)]
struct Canvas {
    w: f64,
    h: f64,
}

impl Canvas {
    fn pixels(self) -> f64 {
        self.w * self.h
    }

    /// The largest layer on it.
    fn reach(self) -> Canvas {
        Canvas { w: self.w * 5.0, h: self.h * 5.0 }
    }

    fn within(self, max: Canvas) -> Canvas {
        Canvas { w: self.w.min(max.w), h: self.h.min(max.h) }
    }

    fn larger(self, other: Canvas) -> Canvas {
        Canvas { w: self.w.max(other.w), h: self.h.max(other.h) }
    }
}

/// `rect` as it is painted, a few pixels larger for what is rounded.
fn painted(rect: NonZeroRect, ts: Transform) -> Option<Canvas> {
    let [x, y, w, h] = [rect.x(), rect.y(), rect.width(), rect.height()].map(|v| f64::from(v).abs());
    let side = |a: f32, b: f32, t: f32| {
        let (a, b, t) = (f64::from(a).abs(), f64::from(b).abs(), f64::from(t).abs());
        // The renderer counts in `f32`: far from the corner it is less exact.
        let far = a * (x + w) + b * (y + h) + t;
        a * w + b * h + 6.0 + far * 1e-6
    };
    let canvas = Canvas { w: side(ts.sx, ts.kx, ts.tx), h: side(ts.ky, ts.sy, ts.ty) };
    (canvas.w.is_finite() && canvas.h.is_finite()).then_some(canvas)
}

/// What a step of a filter does for each pixel, if that isn't always the same.
fn work(step: &filter::Kind, region: Canvas, (sx, sy): (f32, f32)) -> f64 {
    match step {
        filter::Kind::ConvolveMatrix(step) => 2.0 * f64::from(step.matrix().columns()) * f64::from(step.matrix().rows()),
        filter::Kind::Morphology(step) => {
            let side = |radius: f32, scale: f32, most: f64| (f64::from(radius * scale).ceil() * 2.0).min(most);
            side(step.radius_x().get(), sx, region.w) * side(step.radius_y().get(), sy, region.h)
        }
        filter::Kind::Turbulence(step) => f64::from(step.num_octaves()) * OCTAVE,
        _ => 0.0,
    }
}

struct Walk {
    nodes: u32,
    depth: u32,
    work: f64,
}

/// Each answers what is held besides the canvas it paints on. `reach` = the
/// largest a layer gets.
impl Walk {
    fn nodes(&mut self, parent: &Group, reach: Canvas, ts: Transform, canvas: Canvas) -> Option<f64> {
        self.deeper(|walk| {
            let mut most = 0.0f64;
            for node in parent.children() {
                walk.count()?;
                most = most.max(match node {
                    Node::Group(group) => walk.group(group, reach, ts, canvas)?,
                    Node::Path(path) => walk.path(path, reach, ts)?,
                    Node::Image(image) => walk.image(image, ts, canvas)?,
                    Node::Text(text) => walk.group(text.flattened(), reach, ts, canvas)?,
                });
            }
            Some(most)
        })
    }

    fn group(&mut self, group: &Group, reach: Canvas, ts: Transform, canvas: Canvas) -> Option<f64> {
        let ts = ts.pre_concat(group.transform());
        if !group.should_isolate() {
            return self.nodes(group, reach, ts, canvas);
        }
        let layer = painted(group.layer_bounding_box(), ts)?.within(reach);
        let mut most = self.nodes(group, reach, ts, layer)?;
        for filter in group.filters() {
            most = most.max(self.filter(filter, ts, layer)?);
        }
        if let Some(clip) = group.clip_path() {
            most = most.max(self.clip(clip, reach, ts, layer)?);
        }
        if let Some(mask) = group.mask() {
            most = most.max(self.mask(mask, reach, ts, layer)?);
        }
        Some(layer.pixels() + most)
    }

    fn path(&mut self, path: &Path, reach: Canvas, ts: Transform) -> Option<f64> {
        let mut most = 0.0f64;
        for paint in [path.fill().map(|f| f.paint()), path.stroke().map(|s| s.paint())].into_iter().flatten() {
            if let Paint::Pattern(pattern) = paint {
                most = most.max(self.pattern(pattern, reach, ts)?);
            }
        }
        Some(most)
    }

    /// A canvas of its own size, whatever it is painted on.
    fn pattern(&mut self, pattern: &Pattern, reach: Canvas, ts: Transform) -> Option<f64> {
        let (sx, sy) = ts.pre_concat(pattern.transform()).get_scale();
        let rect = pattern.rect();
        let canvas = Canvas { w: f64::from(rect.width() * sx) + 1.0, h: f64::from(rect.height() * sy) + 1.0 };
        if !canvas.pixels().is_finite() {
            return None;
        }
        Some(canvas.pixels() + self.nodes(pattern.root(), reach, Transform::from_scale(sx, sy), canvas)?)
    }

    fn image(&mut self, image: &Image, ts: Transform, canvas: Canvas) -> Option<f64> {
        match image.kind() {
            // A canvas as large as the one it is painted on.
            ImageKind::SVG(tree) => Some(canvas.pixels() + self.nodes(tree.root(), canvas.reach(), ts, canvas)?),
            // Counted while parsing.
            _ => Some(0.0),
        }
    }

    /// The results of all steps are held until the last one. They are as large
    /// as the filter, which no layer limits.
    fn filter(&mut self, filter: &filter::Filter, ts: Transform, layer: Canvas) -> Option<f64> {
        let region = painted(filter.rect(), ts)?;
        let mut most = 0.0f64;
        for step in filter.primitives() {
            self.count()?;
            let (sx, sy) = ts.get_scale();
            self.work += region.pixels() * work(step.kind(), region, (sx, sy));
            if !(self.work <= MAX_WORK) {
                return None;
            }
            if let filter::Kind::Image(image) = step.kind() {
                most = most.max(self.nodes(image.root(), region, Transform::from_scale(sx, sy), region)?);
            }
        }
        Some(region.larger(layer).pixels() * (filter.primitives().len() as f64 + FILTER_EXTRA) + most)
    }

    fn mask(&mut self, mask: &Mask, reach: Canvas, ts: Transform, layer: Canvas) -> Option<f64> {
        let mut most = self.nodes(mask.root(), reach, ts, layer)?;
        if let Some(mask) = mask.mask() {
            most = most.max(self.deeper(|walk| walk.mask(mask, reach, ts, layer))?);
        }
        // Its canvas, and its shape in a byte per pixel.
        Some(layer.pixels() * 1.25 + most)
    }

    fn clip(&mut self, clip: &ClipPath, reach: Canvas, ts: Transform, layer: Canvas) -> Option<f64> {
        let mut most = self.clipped(clip.root(), reach, ts.pre_concat(clip.transform()), layer)?;
        if let Some(clip) = clip.clip_path() {
            most = most.max(self.deeper(|walk| walk.clip(clip, reach, ts, layer))?);
        }
        Some(layer.pixels() * 1.25 + most)
    }

    /// The shapes of a clip path: only a group with one of its own has a layer.
    fn clipped(&mut self, parent: &Group, reach: Canvas, ts: Transform, layer: Canvas) -> Option<f64> {
        self.deeper(|walk| {
            let mut most = 0.0f64;
            for node in parent.children() {
                walk.count()?;
                most = most.max(match node {
                    Node::Path(path) => walk.path(path, reach, ts)?,
                    Node::Text(text) => walk.clipped(text.flattened(), reach, ts, layer)?,
                    Node::Group(group) => {
                        let ts = ts.pre_concat(group.transform());
                        let inside = walk.clipped(group, reach, ts, layer)?;
                        match group.clip_path() {
                            Some(clip) => layer.pixels() + inside.max(walk.clip(clip, reach, ts, layer)?),
                            None => inside,
                        }
                    }
                    Node::Image(_) => 0.0,
                });
            }
            Some(most)
        })
    }

    fn count(&mut self) -> Option<()> {
        self.nodes += 1;
        (self.nodes <= MAX_NODES).then_some(())
    }

    fn deeper(&mut self, walk: impl FnOnce(&mut Self) -> Option<f64>) -> Option<f64> {
        if self.depth == MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let held = walk(self);
        self.depth -= 1;
        held
    }
}
