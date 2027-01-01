//! The display list: what one frame of a micro screen paints, as flat ops in
//! device pixels. `docs/micro-display.md` (packages/exponential-ui) is the
//! spec; this module is its reference.
//!
//! Every op is self-contained (absolute coordinates, its own colour), so a
//! painter replays any subset of the list against a rectangle (a patch) and
//! gets the same pixels as a full repaint there.

/// The edge of the default screen ([`ScreenSpec::DEFAULT`]): 466 device px.
pub const SCREEN: i32 = 466;
/// Device px per logical px, on every screen: the default lays out at
/// 233 × 233, a 368 × 448 one at 184 × 224.
pub const SCALE: f32 = 2.0;
/// #ARC-43: a rectangular screen's safe area, in logical px: the root's
/// minimum padding on every side.
pub const RECT_INSET: f32 = 8.0;

/// #ARC-43: the screen a surface is laid out for: its size in device px and
/// whether it is round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScreenSpec {
    w: i32,
    h: i32,
    round: bool,
}

impl Default for ScreenSpec {
    fn default() -> Self {
        ScreenSpec::DEFAULT
    }
}

impl ScreenSpec {
    /// 466 × 466, round.
    pub const DEFAULT: ScreenSpec = ScreenSpec { w: SCREEN, h: SCREEN, round: true };
    /// The smallest and the largest edge.
    pub const MIN: u32 = 128;
    pub const MAX: u32 = 1024;

    /// Refuses an edge outside [`Self::MIN`]..=[`Self::MAX`] and a round
    /// screen that is not square.
    pub fn new(w: u32, h: u32, round: bool) -> Result<ScreenSpec, String> {
        let edges = Self::MIN..=Self::MAX;
        if !edges.contains(&w) || !edges.contains(&h) {
            return Err(format!("a {w} × {h} screen (each edge is {} to {})", Self::MIN, Self::MAX));
        }
        if round && w != h {
            return Err(format!("a round {w} × {h} screen is not square"));
        }
        Ok(ScreenSpec { w: w as i32, h: h as i32, round })
    }

    /// Device px.
    pub fn width(&self) -> i32 {
        self.w
    }

    /// Device px.
    pub fn height(&self) -> i32 {
        self.h
    }

    pub fn is_round(&self) -> bool {
        self.round
    }

    /// The whole screen: what a keyframe's patches tile.
    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    /// The size eui-core lays out at.
    pub fn logical(&self) -> (f32, f32) {
        (self.w as f32 / SCALE, self.h as f32 / SCALE)
    }

    /// The safe area, in logical px: the root's minimum padding per side.
    /// Round (#EXP-2764): the content box is the square inscribed in the
    /// circle, rounded inwards to a device pixel (34.5 at 466). Rectangular:
    /// [`RECT_INSET`].
    pub fn safe_inset(&self) -> f32 {
        if self.round {
            (self.w as f64 * (1.0 - std::f64::consts::FRAC_1_SQRT_2) / 2.0).ceil() as f32 / SCALE
        } else {
            RECT_INSET
        }
    }

    /// Whether `rect` (device px) is fully visible: on the screen and, on a
    /// round one, every pixel centre it covers lies inside the circle.
    pub fn shows(&self, rect: &Rect) -> bool {
        rect.intersect(&self.rect()) == *rect && (!self.round || inside_circle(rect, self.w))
    }

    /// [`Self::shows`] of a rectangle with corner radius `r`: a circle as
    /// large as a round screen is fully visible.
    pub fn shows_rounded(&self, rect: &Rect, r: i32) -> bool {
        let r = r.min(rect.w.min(rect.h) / 2);
        if r <= 0 || !self.round {
            return self.shows(rect);
        }
        rect.intersect(&self.rect()) == *rect && rounded_inside_circle(rect, r, self.w)
    }
}

fn inside_circle(rect: &Rect, edge: i32) -> bool {
    let c = edge as f32 / 2.0;
    let (x0, y0, x1, y1) = (rect.x as f32 + 0.5, rect.y as f32 + 0.5, (rect.x + rect.w) as f32 - 0.5, (rect.y + rect.h) as f32 - 0.5);
    [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().all(|(x, y)| (x - c).powi(2) + (y - c).powi(2) <= c * c)
}

/// [`inside_circle`] of a rounded rectangle: its corner circles lie inside.
fn rounded_inside_circle(rect: &Rect, r: i32, edge: i32) -> bool {
    let c = edge as f32 / 2.0;
    let (r, half) = (r as f32, 0.5);
    let (x0, y0, x1, y1) = (rect.x as f32 + r, rect.y as f32 + r, rect.right() as f32 - r, rect.bottom() as f32 - r);
    [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().all(|(x, y)| (x - c).hypot(y - c) + r <= c + half)
}

/// A colour on the wire: RGB565 in the low 16 bits, `255 − alpha` in bits
/// 16..24 (an opaque colour is a plain RGB565 value, the common case).
pub type Color = u32;

/// RGBA8 → wire colour (RGB quantised to 565).
pub fn color(r: u8, g: u8, b: u8, a: u8) -> Color {
    let rgb = ((r as u32 >> 3) << 11) | ((g as u32 >> 2) << 5) | (b as u32 >> 3);
    ((255 - a as u32) << 16) | rgb
}

/// Wire colour → RGBA8 (565 expanded by bit replication, the panel's colour).
pub fn rgba(c: Color) -> [u8; 4] {
    let rgb = c & 0xffff;
    let (r5, g6, b5) = ((rgb >> 11) & 0x1f, (rgb >> 5) & 0x3f, rgb & 0x1f);
    [((r5 << 3) | (r5 >> 2)) as u8, ((g6 << 2) | (g6 >> 4)) as u8, ((b5 << 3) | (b5 >> 2)) as u8, 255 - ((c >> 16) & 0xff) as u8]
}

/// The alpha of a wire colour.
pub fn alpha(c: Color) -> u8 {
    255 - ((c >> 16) & 0xff) as u8
}

/// `c` with its alpha multiplied by `k` (0..1): a subtree's opacity.
pub fn fade(c: Color, k: f32) -> Color {
    let a = (alpha(c) as f32 * k.clamp(0.0, 1.0)).round() as u32;
    ((255 - a) << 16) | (c & 0xffff)
}

/// A theme colour (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`) → wire colour.
pub fn parse_color(spec: &str) -> Option<Color> {
    let hex = spec.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let nib = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok().map(|v| v * 17);
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let (r, g, b, a) = match hex.len() {
        3 => (nib(0)?, nib(1)?, nib(2)?, 255),
        4 => (nib(0)?, nib(1)?, nib(2)?, nib(3)?),
        6 => (byte(0)?, byte(2)?, byte(4)?, 255),
        8 => (byte(0)?, byte(2)?, byte(4)?, byte(6)?),
        _ => return None,
    };
    Some(color(r, g, b, a))
}

/// An integer rectangle in device px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.w as i64 * self.h as i64
        }
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        if r <= x || b <= y {
            Rect::default()
        } else {
            Rect::new(x, y, r - x, b - y)
        }
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        !self.intersect(o).is_empty()
    }

    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    pub fn inflate(&self, d: i32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2 * d, self.h + 2 * d)
    }
}

/// One drawing operation (`docs/micro-display.md` § Ops). Coordinates and
/// sizes are device px, angles tenths of a degree clockwise from 12 o'clock.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Op {
    /// `1`: a filled rounded rectangle (`r` clamped to half the shorter edge).
    Fill { rect: Rect, r: i32, color: Color },
    /// `2`: a border INSIDE the rounded rectangle: the outer shape minus the
    /// same shape inset by `width` (radius `max(r − width, 0)`).
    Stroke { rect: Rect, r: i32, width: i32, color: Color },
    /// `3`: an arc stroked `width` wide centred on radius `r`, from `start`
    /// over `sweep` (negative = counter-clockwise), round caps; |sweep| ≥
    /// 3600 = a full circle without caps.
    Arc { cx: i32, cy: i32, r: i32, width: i32, start: i32, sweep: i32, color: Color },
    /// `4`: one line of text: the pen starts at `x` on the `baseline`, each
    /// glyph advances it by its baked advance (no kerning).
    Text { x: i32, baseline: i32, font: u8, color: Color, text: String },
    /// `5`: an icon's baked `size` px alpha mask at (`x`, `y`), tinted.
    Icon { x: i32, y: i32, icon: u16, size: u8, color: Color },
    /// `7`: a picture, unscaled, in a rounded rectangle (`r` clamped to half
    /// the shorter edge) of exactly its own size. `pic` = the first 4 bytes of
    /// its file's SHA-256, big endian. The painter gets the file another way;
    /// until it has it, it paints nothing here.
    Image { rect: Rect, r: i32, pic: u32 },
}

impl Op {
    pub fn code(&self) -> u8 {
        match self {
            Op::Fill { .. } => 1,
            Op::Stroke { .. } => 2,
            Op::Arc { .. } => 3,
            Op::Text { .. } => 4,
            Op::Icon { .. } => 5,
            Op::Image { .. } => 7,
        }
    }
}

/// The clip op's code: `[6, x, y, w, h]` sets the clip (∩ the patch),
/// `[6]` resets it to the patch.
pub const CLIP: u8 = 6;

/// One op with the clip it paints under and its (conservative) device
/// bounds, already clipped: everything it can touch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Item {
    pub op: Op,
    /// `None` = the whole screen.
    pub clip: Option<Rect>,
    pub bounds: Rect,
}

/// A frame: the background every patch starts from and the items in paint
/// order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DisplayList {
    /// The screen it was laid out for; every item's bounds lie on it.
    pub screen: ScreenSpec,
    pub background: Color,
    pub items: Vec<Item>,
}
