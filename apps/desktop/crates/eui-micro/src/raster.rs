//! The reference painter (tiny-skia): replays DISPLAY messages exactly as
//! the firmware should, into a framebuffer of the screen's size. The goldens
//! are its output with the panel's RGB565 quantisation and, on a round
//! screen, the round mask.
//!
//! Semantics (`docs/micro-display.md` § Painting): source-over blending in
//! sRGB, antialiased shapes, glyph and icon masks blended at their alpha ×
//! the op colour's, everything clipped to the patch ∩ the current clip.

use std::collections::HashMap;

use tiny_skia::{FillRule, LineCap, Mask, Paint, PathBuilder, Pixmap, Rect as SkRect, Stroke, Transform};

use crate::assets::Assets;
use crate::display::{rgba, Color, Op, Rect, ScreenSpec};
use crate::wire::{Message, WireOp};

/// A framebuffer the messages paint into (black at power-on).
pub struct Screen {
    pub pixmap: Pixmap,
    spec: ScreenSpec,
    pictures: HashMap<u32, image::RgbImage>,
}

impl Default for Screen {
    fn default() -> Self {
        Screen::new(ScreenSpec::DEFAULT)
    }
}

fn paint_of(c: Color) -> Paint<'static> {
    let [r, g, b, a] = rgba(c);
    let mut p = Paint::default();
    p.set_color_rgba8(r, g, b, a);
    p.anti_alias = true;
    p
}

fn rect_mask(spec: ScreenSpec, r: Rect) -> Option<Mask> {
    let mut m = Mask::new(spec.width() as u32, spec.height() as u32)?;
    let sk = SkRect::from_xywh(r.x as f32, r.y as f32, r.w as f32, r.h as f32)?;
    m.fill_path(&PathBuilder::from_rect(sk), FillRule::Winding, false, Transform::identity());
    Some(m)
}

fn rrect(pb: &mut PathBuilder, r: Rect, radius: f32) {
    let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
    let k = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    if k <= 0.0 {
        if let Some(sk) = SkRect::from_xywh(x, y, w, h) {
            pb.push_rect(sk);
        }
        return;
    }
    // Circular corners as cubics (κ = 0.5523).
    let c = k * (1.0 - 0.552_284_8);
    pb.move_to(x + k, y);
    pb.line_to(x + w - k, y);
    pb.cubic_to(x + w - c, y, x + w, y + c, x + w, y + k);
    pb.line_to(x + w, y + h - k);
    pb.cubic_to(x + w, y + h - c, x + w - c, y + h, x + w - k, y + h);
    pb.line_to(x + k, y + h);
    pb.cubic_to(x + c, y + h, x, y + h - c, x, y + h - k);
    pb.line_to(x, y + k);
    pb.cubic_to(x, y + c, x + c, y, x + k, y);
    pb.close();
}

/// Blend an alpha8 mask tinted `color` at (x, y), clipped to `clip` (which
/// lies on the pixmap).
fn blit(pixmap: &mut Pixmap, mask: &[u8], w: i32, h: i32, x: i32, y: i32, color: Color, clip: Rect) {
    let [r, g, b, a] = rgba(color);
    let edge = pixmap.width() as i32;
    let area = Rect::new(x, y, w, h).intersect(&clip);
    if area.is_empty() {
        return;
    }
    let data = pixmap.data_mut();
    for py in area.y..area.bottom() {
        for px in area.x..area.right() {
            let m = mask[((py - y) * w + (px - x)) as usize] as u32;
            let sa = m * a as u32 / 255;
            if sa == 0 {
                continue;
            }
            let i = ((py * edge + px) * 4) as usize;
            // Premultiplied source-over.
            let inv = 255 - sa;
            for (k, c) in [r, g, b].iter().enumerate() {
                let s = *c as u32 * sa / 255;
                data[i + k] = (s + data[i + k] as u32 * inv / 255) as u8;
            }
            data[i + 3] = (sa + data[i + 3] as u32 * inv / 255) as u8;
        }
    }
}

impl Screen {
    pub fn new(spec: ScreenSpec) -> Screen {
        let mut pixmap = Pixmap::new(spec.width() as u32, spec.height() as u32).expect("pixmap");
        pixmap.fill(tiny_skia::Color::BLACK);
        Screen { pixmap, spec, pictures: HashMap::new() }
    }

    /// The picture an IMAGE op names `pic` from now on. A device fetches its
    /// file and decodes it; without one the op paints nothing.
    pub fn set_picture(&mut self, pic: u32, picture: image::RgbImage) {
        self.pictures.insert(pic, picture);
    }

    /// `picture` unscaled in the rounded rectangle, its edge antialiased.
    fn picture(&mut self, rect: Rect, r: i32, pic: u32, clip: Rect) {
        let Some(picture) = self.pictures.get(&pic).filter(|p| (p.width() as i32, p.height() as i32) == (rect.w, rect.h)) else { return };
        let area = rect.intersect(&clip);
        let (Some(mut shape), false) = (Mask::new(self.pixmap.width(), self.pixmap.height()), area.is_empty()) else { return };
        let mut pb = PathBuilder::new();
        rrect(&mut pb, rect, r as f32);
        if let Some(path) = pb.finish() {
            shape.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        let edge = self.pixmap.width() as i32;
        let data = self.pixmap.data_mut();
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let at = (y * edge + x) as usize;
                let a = shape.data()[at] as u32;
                let px = picture.get_pixel((x - rect.x) as u32, (y - rect.y) as u32).0;
                for (k, c) in px.into_iter().chain([255]).enumerate() {
                    data[at * 4 + k] = ((c as u32 * a + data[at * 4 + k] as u32 * (255 - a)) / 255) as u8;
                }
            }
        }
    }

    /// Paint one message.
    pub fn apply(&mut self, assets: &Assets, m: &Message) {
        for patch in &m.patches {
            let base = patch.rect.intersect(&self.spec.rect());
            if base.is_empty() {
                continue;
            }
            if let Some(sk) = SkRect::from_xywh(base.x as f32, base.y as f32, base.w as f32, base.h as f32) {
                let mut p = paint_of(patch.background);
                p.anti_alias = false;
                self.pixmap.fill_rect(sk, &p, Transform::identity(), None);
            }
            let mut clip = base;
            let mut mask = rect_mask(self.spec, clip);
            for op in &patch.ops {
                match op {
                    WireOp::Clip(c) => {
                        clip = c.map_or(base, |c| c.intersect(&base));
                        mask = rect_mask(self.spec, clip);
                    }
                    WireOp::Draw(op) => {
                        if clip.is_empty() {
                            continue;
                        }
                        self.draw(assets, op, clip, mask.as_ref());
                    }
                }
            }
        }
    }

    fn draw(&mut self, assets: &Assets, op: &Op, clip: Rect, mask: Option<&Mask>) {
        let id = Transform::identity();
        match op {
            Op::Fill { rect, r, color } => {
                let mut pb = PathBuilder::new();
                rrect(&mut pb, *rect, *r as f32);
                if let Some(path) = pb.finish() {
                    self.pixmap.fill_path(&path, &paint_of(*color), FillRule::Winding, id, mask);
                }
            }
            Op::Stroke { rect, r, width, color } => {
                let mut pb = PathBuilder::new();
                rrect(&mut pb, *rect, *r as f32);
                let inner = Rect::new(rect.x + width, rect.y + width, rect.w - 2 * width, rect.h - 2 * width);
                if !inner.is_empty() {
                    rrect(&mut pb, inner, (*r - *width).max(0) as f32);
                }
                if let Some(path) = pb.finish() {
                    self.pixmap.fill_path(&path, &paint_of(*color), FillRule::EvenOdd, id, mask);
                }
            }
            Op::Arc { cx, cy, r, width, start, sweep, color } => {
                let full = sweep.abs() >= 3600;
                let steps = ((sweep.abs().min(3600) as f32 / 3600.0) * 128.0).ceil().max(2.0) as usize;
                let a0 = (*start as f32 / 10.0 - 90.0).to_radians();
                let span = ((*sweep).clamp(-3600, 3600) as f32 / 10.0).to_radians();
                let mut pb = PathBuilder::new();
                for i in 0..=steps {
                    let a = a0 + span * i as f32 / steps as f32;
                    let (x, y) = (*cx as f32 + *r as f32 * a.cos(), *cy as f32 + *r as f32 * a.sin());
                    if i == 0 {
                        pb.move_to(x, y);
                    } else {
                        pb.line_to(x, y);
                    }
                }
                if full {
                    pb.close();
                }
                if let Some(path) = pb.finish() {
                    let stroke = Stroke { width: *width as f32, line_cap: if full { LineCap::Butt } else { LineCap::Round }, ..Stroke::default() };
                    self.pixmap.stroke_path(&path, &paint_of(*color), &stroke, id, mask);
                }
            }
            Op::Text { x, baseline, font, color, text } => {
                let font = assets.font(*font);
                let mut pen = *x;
                for c in text.chars() {
                    let g = font.glyph(c).or_else(|| font.glyph(crate::assets::REPLACEMENT));
                    if let Some(g) = g {
                        if g.w > 0 && g.h > 0 {
                            let m = assets.mask(g.bitmap, g.w as usize * g.h as usize);
                            blit(&mut self.pixmap, &m, g.w as i32, g.h as i32, pen + g.left as i32, baseline - g.top as i32, *color, clip);
                        }
                        pen += g.advance as i32;
                    }
                }
            }
            Op::Image { rect, r, pic } => self.picture(*rect, *r, *pic, clip),
            Op::Icon { x, y, icon, size, color } => {
                if let Some(m) = assets.icon_mask(*icon, *size) {
                    blit(&mut self.pixmap, &m, *size as i32, *size as i32, *x, *y, *color, clip);
                }
            }
        }
    }

    /// What the panel shows: RGB565-quantised, a round screen's mask applied
    /// (outside the circle transparent, its edge antialiased).
    pub fn golden(&self) -> image::RgbaImage {
        let (w, h) = (self.spec.width() as u32, self.spec.height() as u32);
        let mut shape = Mask::new(w, h).expect("mask");
        let half = w as f32 / 2.0;
        if !self.spec.is_round() {
            shape.data_mut().fill(255);
        } else if let Some(path) = PathBuilder::from_circle(half, half, half) {
            shape.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        let mut out = image::RgbaImage::new(w, h);
        let data = self.pixmap.data();
        let m = shape.data();
        for (i, px) in out.pixels_mut().enumerate() {
            let (r, g, b) = (data[i * 4], data[i * 4 + 1], data[i * 4 + 2]);
            let q = rgba(crate::display::color(r, g, b, 255));
            *px = image::Rgba([q[0], q[1], q[2], m[i]]);
        }
        out
    }
}
