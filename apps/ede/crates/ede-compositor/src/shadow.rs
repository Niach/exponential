//! The active window's shadow and thin edge (#AOS-32), and the quieter edge
//! of the others (dark windows over each other stay apart): one small picture
//! drawn once per scale and stretched to the window in eight pieces. Only a
//! floating window with the compositor's own frame has one; an app that
//! draws its title bar draws its shadow too.

use std::collections::HashMap;

use ede_protocol::WindowId;
use smithay::{
    backend::renderer::{element::Id, ImportMem, Renderer},
    desktop::Window,
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::{
    frames,
    motion::Piece,
    state::{window_state, Ede},
    text::{self, Canvas, TextureCache},
};

/// Down, blur (as CSS: twice the sigma) and strength.
const DROP: f32 = 8.0;
const BLUR: f32 = 16.0;
const STRENGTH: f32 = 0.4;
/// How far it reaches past the window.
const REACH: i32 = 32;
/// The corner of the picture that is never stretched, inside the window.
const INSIDE: i32 = 40;
/// The stretched middle.
const MIDDLE: i32 = 8;
/// `borderStrong` of the desktop's theme (`apps/ede/ui/theme.json`).
const EDGE: [u8; 4] = [0x4b, 0x4b, 0x53, 255];
/// `border`: a window without the focus.
const QUIET: [u8; 4] = [0x34, 0x34, 0x39, 255];

#[derive(Default)]
pub(crate) struct Shadow {
    cache: TextureCache,
    /// Each window's eight.
    ids: HashMap<WindowId, Vec<Id>>,
    drawn: u64,
}

/// How much of a blurred span `0..length` is at `x`.
fn blurred(x: f32, length: f32, sigma: f32) -> f32 {
    // A logistic stand-in for the error function (within 1 %).
    let edge = |d: f32| 1.0 / (1.0 + (-1.702 * d / sigma).exp());
    edge(x) - edge(x - length)
}

/// The picture for a window of `INSIDE * 2 + MIDDLE` a side.
fn draw(scale: f64, edge: [u8; 4], soft: bool) -> Canvas {
    let s = scale.max(0.5) as f32;
    let side = (INSIDE * 2 + MIDDLE) as f32;
    let whole = ((side + 2.0 * REACH as f32) * s).round() as u32;
    let mut c = Canvas::new(whole, whole);
    let radius = frames::RADIUS;
    // How far a point is outside the window (its top corners are round).
    let outside = |x: f32, y: f32| {
        let r = if y < radius { radius } else { 0.0 };
        let (dx, dy) = ((x - x.clamp(r, side - r)).abs(), (y - y.clamp(r, side)).abs());
        if dx == 0.0 && dy == 0.0 {
            -x.min(side - x).min(y).min(side - y)
        } else {
            (dx * dx + dy * dy).sqrt() - r
        }
    };
    for py in 0..whole as i32 {
        for px in 0..whole as i32 {
            let (x, y) = ((px as f32 + 0.5) / s - REACH as f32, (py as f32 + 0.5) / s - REACH as f32);
            let d = outside(x, y);
            if soft {
                let dark = STRENGTH * blurred(x, side, BLUR / 2.0) * blurred(y - DROP, side, BLUR / 2.0);
                c.blend(px, py, [0, 0, 0, 255], (dark * 255.0).round() as u8);
            }
            // One logical px round the window, no thinner than a pixel.
            let line = ((1.0 - d) * s + 0.5).clamp(0.0, 1.0) * (d * s + 0.5).clamp(0.0, 1.0);
            c.blend(px, py, edge, (line * 255.0) as u8);
        }
    }
    c
}

/// The eight pieces round a `size` window at the origin: where each is taken
/// from in the picture and where it goes, both logical.
fn pieces(size: Size<i32, Logical>) -> Vec<(Rectangle<i32, Logical>, Rectangle<i32, Logical>)> {
    let corner = REACH + INSIDE;
    // From, to: the start, the middle and the end of each side.
    let spans = |length: i32| {
        let inside = INSIDE.min(length / 2);
        let part = REACH + inside;
        [((0, part), (-REACH, part)), ((corner + MIDDLE / 4, MIDDLE / 2), (inside, length - 2 * inside)), ((corner + MIDDLE + INSIDE - inside, part), (length - inside, part))]
    };
    let (across, down) = (spans(size.w), spans(size.h));
    let mut out = Vec::with_capacity(8);
    for (j, (from_y, to_y)) in down.iter().enumerate() {
        for (i, (from_x, to_x)) in across.iter().enumerate() {
            if (i, j) == (1, 1) || to_x.1 <= 0 || to_y.1 <= 0 {
                continue;
            }
            out.push((Rectangle::new((from_x.0, from_y.0).into(), (from_x.1, from_y.1).into()), Rectangle::new((to_x.0, to_y.0).into(), (to_x.1, to_y.1).into())));
        }
    }
    out
}

impl Ede {
    /// The shadow and edge of `window` at `loc` (output-local), right under
    /// it; one without the focus has its edge alone.
    pub(crate) fn shadow_elements<R>(&self, renderer: &mut R, window: &Window, loc: Point<i32, Logical>, scale: f64, active: bool) -> Vec<Piece<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if !self.is_decorated(window) || window_state(window).tile.is_some() {
            return vec![];
        }
        let mut size = window.geometry().size;
        size.w = size.w.min(frames::MAX_WIDTH);
        size.h += frames::HEIGHT;
        if size.w <= 0 {
            return vec![];
        }
        let (edge, soft) = if active { (EDGE, self.config.effects.window_shadows) } else { (QUIET, false) };
        let mut shadows = self.motion.shadows.borrow_mut();
        let shadow = shadows.entry((scale.to_bits(), active)).or_default();
        let key = text::key_of(&(scale.to_bits(), soft));
        let whole = INSIDE * 2 + MIDDLE + 2 * REACH;
        let Some(picture) = shadow.cache.element(renderer, key, (whole, whole).into(), Point::default(), scale, || draw(scale, edge, soft)) else { return vec![] };
        // Another picture, or the ids of many windows long gone: new ones.
        if shadow.drawn != key || shadow.ids.len() > 256 {
            shadow.drawn = key;
            shadow.ids.clear();
        }
        let ids = shadow.ids.entry(crate::ipc::window_id(window)).or_insert_with(|| (0..8).map(|_| Id::new()).collect());
        let origin = Point::<i32, Logical>::from((loc.x, loc.y - frames::HEIGHT));
        let per_px = picture.src.size.w / whole as f64;
        let place = |p: Point<i32, Logical>| (origin + p).to_f64().to_physical(scale).to_i32_round::<i32>();
        pieces(size)
            .into_iter()
            .zip(ids.iter())
            .map(|((from, to), id)| {
                let src = Rectangle::new((from.loc.x as f64 * per_px, from.loc.y as f64 * per_px).into(), (from.size.w as f64 * per_px, from.size.h as f64 * per_px).into());
                let dst: Rectangle<i32, Physical> = Rectangle::from_extremities(place(to.loc), place(to.loc + to.size.to_point()));
                Piece { id: id.clone(), context: picture.context.clone(), texture: picture.texture.clone(), src, dst, transform: Transform::Normal, alpha: 1.0 }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_below_clear_far_off_and_one_line_round_it() {
        let c = draw(1.0, EDGE, true);
        let at = |x: i32, y: i32| {
            let i = (((y + REACH) as u32 * c.width + (x + REACH) as u32) * 4) as usize;
            [c.data[i], c.data[i + 1], c.data[i + 2], c.data[i + 3]]
        };
        let side = INSIDE * 2 + MIDDLE;
        let middle = side / 2;
        assert_eq!(at(middle, -1), EDGE, "the edge, right above the window");
        assert_eq!(at(-1, middle), EDGE);
        assert_eq!(at(middle, side), EDGE);
        let (below, above) = (at(middle, side + 4)[3], at(middle, -5)[3]);
        assert!(below > 2 * above, "it falls: {below} below, {above} above");
        assert!(at(middle, -REACH)[3] <= 2 && at(-REACH, middle)[3] <= 2, "it ends within its reach");
        assert_eq!(draw(1.0, EDGE, false).data[((side + REACH + 4) as usize * c.width as usize + middle as usize) * 4 + 3], 0, "off: the edge alone");
    }

    #[test]
    fn the_pieces_surround_the_window() {
        for size in [(800, 600), (60, 40), (81, 500)] {
            let size = Size::<i32, Logical>::from(size);
            let pieces = pieces(size);
            let all = pieces.iter().map(|(_, to)| *to).reduce(|a, b| a.merge(b)).unwrap();
            assert_eq!(all, Rectangle::new((-REACH, -REACH).into(), (size.w + 2 * REACH, size.h + 2 * REACH).into()));
            for (i, (_, a)) in pieces.iter().enumerate() {
                assert!(pieces[i + 1..].iter().all(|(_, b)| !a.overlaps(*b)), "{size:?}: none twice");
            }
        }
    }
}
