//! A laid-out surface → its display list. Each placed node paints its
//! resolved visual (fill, border) and, by component, its content: text
//! lines, a label, an icon, ring arcs, the spinner arc or the VoiceWave
//! bars. Colours inherit like CSS (`color`), opacity multiplies down the
//! tree, `overflow: hidden` and scroll containers clip their children.

use std::collections::HashMap;

use eui_core::layout_tree::NodeKind;
use eui_core::style::Visual;
use eui_core::surface::{LayoutOutput, PlacedFrame, PlacedNode, Surface};
use eui_core::theme::{self, Mode, RecipeQuery, ResolvedTheme};
use serde_json::{Map, Value};

use crate::assets::{Assets, Font};
use crate::display::{color, fade, parse_color, Color, DisplayList, Item, Op, Rect, ScreenSpec, SCALE};
use crate::input::{Painted, Target};
use crate::picture::{Picture, Wanted, MAX_AREA, MAX_EDGE, MAX_PICTURES};
use crate::text;

/// The spinner's turn (ms), gpui's.
pub const SPINNER_PERIOD_MS: f64 = 800.0;

fn d(v: f32) -> i32 {
    (v * SCALE).round() as i32
}

fn device(f: &PlacedFrame, dx: f32, dy: f32) -> Rect {
    let (x0, y0, x1, y1) = (d(f.x + dx), d(f.y + dy), d(f.x + dx + f.w), d(f.y + dy + f.h));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// The bounds an op can touch (antialiasing included).
pub fn op_bounds(assets: &Assets, op: &Op) -> Rect {
    match op {
        Op::Fill { rect, .. } | Op::Stroke { rect, .. } | Op::Image { rect, .. } => *rect,
        Op::Arc { cx, cy, r, width, .. } => {
            let e = r + (width + 1) / 2 + 1;
            Rect::new(cx - e, cy - e, 2 * e, 2 * e)
        }
        Op::Text { x, baseline, font, text, .. } => {
            let font = assets.font(*font);
            let (mut x0, mut x1, mut top, mut bottom) = (*x, *x, *baseline - font.ascent as i32, *baseline + font.descent as i32);
            let mut pen = *x;
            for c in text.chars() {
                if let Some(g) = font.glyph(c) {
                    x0 = x0.min(pen + g.left as i32);
                    x1 = x1.max(pen + g.left as i32 + g.w as i32).max(pen + g.advance as i32);
                    top = top.min(*baseline - g.top as i32);
                    bottom = bottom.max(*baseline - g.top as i32 + g.h as i32);
                }
                pen += font.advance(c);
            }
            Rect::new(x0, top, x1 - x0, bottom - top).inflate(1)
        }
        Op::Icon { x, y, size, .. } => Rect::new(*x, *y, *size as i32, *size as i32),
    }
}

/// Whether all of `op` is visible on `screen` (a rounded shape by its round
/// corners).
pub fn on_screen(assets: &Assets, screen: ScreenSpec, op: &Op) -> bool {
    match op {
        Op::Fill { rect, r, .. } | Op::Stroke { rect, r, .. } | Op::Image { rect, r, .. } => screen.shows_rounded(rect, *r),
        _ => screen.shows(&op_bounds(assets, op)),
    }
}

/// What became of each picture, by source and size in device px.
pub type Pictures = HashMap<(String, i32, i32), Picture>;

/// The resolved recipe of `component/part` for a node's props.
pub fn part_props(theme: Option<&ResolvedTheme>, mode: Mode, component: &str, part: &str, props: &Map<String, Value>) -> Map<String, Value> {
    let Some(theme) = theme else { return Map::new() };
    let query = RecipeQuery::new(component, part, eui_core::recipes::native_recipe_props(component, props), Vec::new());
    theme::resolve_recipe(theme, &query, mode)
}

fn prop_color(m: &Map<String, Value>, key: &str) -> Option<Color> {
    m.get(key).and_then(Value::as_str).and_then(parse_color)
}

fn prop_px(m: &Map<String, Value>, key: &str) -> Option<f32> {
    m.get(key).and_then(eui_core::style::px)
}

struct Painter<'a> {
    assets: &'a Assets,
    /// How many icons of the pack the screen has.
    icons: u16,
    /// The whole screen: nothing is painted or hit outside it.
    canvas: Rect,
    round: bool,
    /// `None` = the screen paints no pictures.
    pictures: Option<&'a Pictures>,
    wanted: Vec<Wanted>,
    /// How many pictures the screen has so far, and their pixels.
    count: usize,
    area: i64,
    theme: Option<&'a ResolvedTheme>,
    mode: Mode,
    t_ms: f64,
    nodes: HashMap<u32, &'a PlacedNode>,
    frames: HashMap<u32, PlacedFrame>,
    scrolls: HashMap<u32, (f32, f32)>,
    items: Vec<Item>,
    animates: bool,
    /// The press targets in paint order (`None` = input is off).
    targets: Option<Vec<Target>>,
    /// What [`Target::painted`] compares: the items, with a stand-in for what
    /// an animation paints. Filled only while `targets` is.
    painted: Vec<Painted>,
    /// Inside an animation or a picture: its items are not content.
    moving: bool,
    /// The `default` Buttons on the surface: the node of each.
    defaults: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Cx {
    ink: Color,
    alpha: f32,
    clip: Option<Rect>,
    dx: f32,
    dy: f32,
}

impl Painter<'_> {
    fn push(&mut self, op: Op, cx: &Cx) {
        let c = match &op {
            Op::Fill { color, .. } | Op::Stroke { color, .. } | Op::Arc { color, .. } | Op::Text { color, .. } | Op::Icon { color, .. } => *color,
            Op::Image { .. } => color(0, 0, 0, if cx.alpha > 0.0 { 255 } else { 0 }),
        };
        if crate::display::alpha(c) == 0 {
            return;
        }
        let mut bounds = op_bounds(self.assets, &op).intersect(&self.canvas);
        if let Some(clip) = cx.clip {
            bounds = bounds.intersect(&clip);
        }
        if bounds.is_empty() {
            return;
        }
        let op = match op {
            Op::Fill { rect, r, color } => Op::Fill { rect, r, color: fade(color, cx.alpha) },
            Op::Stroke { rect, r, width, color } => Op::Stroke { rect, r, width, color: fade(color, cx.alpha) },
            Op::Arc { cx: x, cy, r, width, start, sweep, color } => Op::Arc { cx: x, cy, r, width, start, sweep, color: fade(color, cx.alpha) },
            Op::Text { x, baseline, font, color, text } => Op::Text { x, baseline, font, color: fade(color, cx.alpha), text },
            Op::Icon { x, y, icon, size, color } => Op::Icon { x, y, icon, size, color: fade(color, cx.alpha) },
            image @ Op::Image { .. } => image,
        };
        let item = Item { op, clip: cx.clip, bounds };
        if self.targets.is_some() && !self.moving {
            self.painted.push(Painted::Item(item.clone()));
        }
        self.items.push(item);
    }

    /// `paint` draws an animation: in a target's content it counts as `what`,
    /// the same from frame to frame.
    fn animation(&mut self, rect: Rect, what: &str, cx: &Cx, paint: impl FnOnce(&mut Self)) {
        self.animates = true;
        self.stand_in(rect, what, cx, paint);
    }

    /// `paint` draws something that counts as `what` in a target's content,
    /// however far it is.
    fn stand_in(&mut self, rect: Rect, what: &str, cx: &Cx, paint: impl FnOnce(&mut Self)) {
        if self.targets.is_some() {
            self.painted.push(Painted::Animation { rect, clip: cx.clip, color: fade(cx.ink, cx.alpha), what: what.to_string() });
        }
        self.moving = true;
        paint(self);
        self.moving = false;
    }

    /// The node as a press target, before anything of it is painted (so a
    /// child comes after its parent): its place in `targets`.
    fn target(&mut self, s: &Surface, n: &PlacedNode, rect: Rect, cx: &Cx) -> Option<usize> {
        let targets = self.targets.as_mut()?;
        if cx.alpha <= 0.0 {
            return None;
        }
        if n.component == "Button" && n.part.is_none() && n.props.get("variant").and_then(Value::as_str).unwrap_or("default") == "default" {
            self.defaults.push(n.index);
        }
        let rect = cx.clip.map_or(rect, |c| c.intersect(&rect)).intersect(&self.canvas);
        if rect.is_empty() || !n.pressable {
            return None;
        }
        let action = s.press_action(n.index)?;
        targets.push(Target { index: n.index, node: n.id.clone(), rect, primary: false, repeat: false, action, painted: Vec::new() });
        Some(targets.len() - 1)
    }

    fn node(&mut self, s: &Surface, index: u32, cx: Cx) {
        let Some(n) = self.nodes.get(&index).copied() else { return };
        let Some(f) = self.frames.get(&index).copied() else { return };
        if n.hidden || n.removed {
            return;
        }
        let v = s.visual(index).cloned().unwrap_or_default();
        if v.visibility_hidden || v.display_none {
            return;
        }
        let mut cx = Cx { alpha: cx.alpha * v.opacity.unwrap_or(1.0), ..cx };
        let rect = device(&f, cx.dx, cx.dy);
        let target = self.target(s, n, rect, &cx);
        let start = self.painted.len();
        self.boxed(&v, rect, &cx);
        if let Some(c) = v.color.as_deref().and_then(parse_color) {
            cx.ink = c;
        }
        self.content_of(s, index, n, &f, &v, rect, cx);
        if let (Some(at), Some(targets)) = (target, self.targets.as_mut()) {
            targets[at].painted = self.painted[start..].to_vec();
        }
    }

    /// What a node paints over its box: its own content, then its children.
    #[allow(clippy::too_many_arguments)]
    fn content_of(&mut self, s: &Surface, index: u32, n: &PlacedNode, f: &PlacedFrame, v: &Visual, rect: Rect, mut cx: Cx) {
        match n.component.as_str() {
            "Text" => self.text(s, index, n, v, rect, &cx),
            "Icon" => self.icon(n, rect, &cx),
            "Ring" => self.ring(n, rect, &cx),
            "Spinner" => self.spinner(rect, &cx),
            // core-micro: VoiceWave = the bars meter; no child is painted.
            "VoiceWave" => return self.bars(n, f, rect, &cx),
            "Image" => return self.image(n, v, rect, &cx),
            _ if n.kind == NodeKind::Leaf => self.label(s, index, n, v, rect, &cx),
            _ => {}
        }
        if v.overflow_hidden || v.overflow_scroll {
            cx.clip = Some(cx.clip.map_or(rect, |c| c.intersect(&rect)));
        }
        if let Some((ox, oy)) = self.scrolls.get(&index) {
            cx.dx -= ox;
            cx.dy -= oy;
        }
        for child in n.children.clone() {
            self.node(s, child, cx);
        }
    }

    fn boxed(&mut self, v: &Visual, rect: Rect, cx: &Cx) {
        let r = v.border_radius.map_or(0, |r| d(r).min(rect.w.min(rect.h) / 2).max(0));
        let bg = v.background_color.as_deref().and_then(parse_color).or_else(|| v.background_gradient.as_ref().and_then(|g| g.stops.first()).and_then(|s| parse_color(&s.color)));
        if let Some(bg) = bg {
            self.push(Op::Fill { rect, r, color: bg }, cx);
        }
        let bw = v.border_width.unwrap_or(0.0);
        if bw > 0.0 && v.border_widths.is_none() {
            if let Some(c) = v.border_color.as_deref().and_then(parse_color) {
                self.push(Op::Stroke { rect, r, width: d(bw).max(1), color: c }, cx);
            }
        } else if let (Some(w), Some(c)) = (v.border_widths, v.border_color.as_deref().and_then(parse_color)) {
            // Per-side borders: each side a strip (dividers, underlines).
            let [t, rt, b, l] = w.map(|x| if x > 0.0 { d(x).max(1) } else { 0 });
            for strip in [Rect::new(rect.x, rect.y, rect.w, t), Rect::new(rect.right() - rt, rect.y, rt, rect.h), Rect::new(rect.x, rect.bottom() - b, rect.w, b), Rect::new(rect.x, rect.y, l, rect.h)] {
                if !strip.is_empty() {
                    self.push(Op::Fill { rect: strip, r: 0, color: c }, cx);
                }
            }
        }
    }

    fn face(&self, s: &Surface, index: u32, v: &Visual) -> (u8, i32) {
        match s.text_style(index) {
            Some(ts) => text::face(self.assets, ts.font_size, ts.font_weight, ts.line_height),
            None => text::face(self.assets, v.font_size.unwrap_or(14.0), v.font_weight.unwrap_or(400), v.line_height.unwrap_or(20.0)),
        }
    }

    fn content(v: &Visual, rect: Rect) -> Rect {
        let p = v.padding.unwrap_or([0.0; 4]);
        Rect::new(rect.x + d(p[3]), rect.y + d(p[0]), rect.w - d(p[1]) - d(p[3]), rect.h - d(p[0]) - d(p[2]))
    }

    fn text(&mut self, s: &Surface, index: u32, n: &PlacedNode, v: &Visual, rect: Rect, cx: &Cx) {
        let (fid, line_px) = self.face(s, index, v);
        let font = self.assets.font(fid);
        let raw = n.props.get("text").map(|t| match t {
            Value::String(s) => s.clone(),
            other => eui_core::format::display_string(other),
        });
        let Some(raw) = raw.filter(|t| !t.is_empty()) else { return };
        let shown = text::prepare(font, &raw, v.text_transform.as_deref());
        let content = Self::content(v, rect);
        let lines_max = n.lines.or_else(|| n.props.get("lines").and_then(Value::as_u64).map(|l| l as u32));
        let lines = text::wrap(font, &shown, Some(content.w + 1), lines_max);
        let base = text::baseline_in(font, line_px);
        let align = v.text_align.as_deref().unwrap_or("left");
        let ops: Vec<Op> = lines
            .into_iter()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(i, line)| {
                let lw = text::width(font, &line);
                let x = match align {
                    "center" => content.x + (content.w - lw).div_euclid(2),
                    "right" => content.right() - lw,
                    _ => content.x,
                };
                Op::Text { x, baseline: content.y + i as i32 * line_px + base, font: fid, color: cx.ink, text: line }
            })
            .collect();
        for op in ops {
            self.push(op, cx);
        }
    }

    /// A leaf with one label line (Button, a badge part…), centred.
    fn label(&mut self, s: &Surface, index: u32, n: &PlacedNode, v: &Visual, rect: Rect, cx: &Cx) {
        let raw = ["label", "text", "title"].iter().find_map(|k| n.props.get(*k).and_then(Value::as_str)).unwrap_or("");
        if raw.is_empty() {
            return;
        }
        let (fid, line_px) = self.face(s, index, v);
        let font = self.assets.font(fid);
        let content = Self::content(v, rect);
        let shown = text::truncate(font, &text::prepare(font, raw, v.text_transform.as_deref()), content.w.max(rect.w));
        let lw = text::width(font, &shown);
        let x = rect.x + (rect.w - lw).div_euclid(2);
        let baseline = rect.y + (rect.h - line_px).div_euclid(2) + text::baseline_in(font, line_px);
        self.push(Op::Text { x, baseline, font: fid, color: cx.ink, text: shown }, cx);
    }

    fn icon(&mut self, n: &PlacedNode, rect: Rect, cx: &Cx) {
        let Some(name) = n.props.get("name").and_then(Value::as_str) else { return };
        let Some(icon) = self.assets.icon_for(name, self.icons) else { return };
        let size = self.assets.icon_size_for(rect.w.min(rect.h));
        let color = n.props.get("color").and_then(Value::as_str).and_then(|c| self.token_color(c)).unwrap_or(cx.ink);
        self.push(Op::Icon { x: rect.x + (rect.w - size as i32).div_euclid(2), y: rect.y + (rect.h - size as i32).div_euclid(2), icon, size, color }, cx);
    }

    /// A colour prop: a `$color.<name>` token, else a literal.
    fn token_color(&self, value: &str) -> Option<Color> {
        match value.strip_prefix("$color.") {
            Some(name) => self.theme.and_then(|t| t.modes.get(self.mode).color.get(name)).and_then(|c| parse_color(c)),
            None => parse_color(value),
        }
    }

    fn ring(&mut self, n: &PlacedNode, rect: Rect, cx: &Cx) {
        let track = part_props(self.theme, self.mode, "Ring", "track", &n.props);
        let stroke = prop_px(&track, "borderWidth").unwrap_or(2.0);
        let track_color = prop_color(&track, "color").unwrap_or_else(|| fade(cx.ink, 0.15));
        let size = rect.w.min(rect.h) as f32 / SCALE;
        let p = &n.props;
        let arcs = eui_core::data_viz::ring_arcs(size as f64, stroke as f64, p.get("value"), p.get("tone"), p.get("sweep"), p.get("rings"));
        let (ccx, ccy) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
        let width = d(stroke).max(1);
        let start = (arcs.start * 10.0).round() as i32;
        let sweep = (arcs.sweep * 10.0).round() as i32;
        for ring in &arcs.rings {
            let mut owner = p.clone();
            owner.insert("tone".into(), Value::String(ring.tone.clone()));
            let fill = prop_color(&part_props(self.theme, self.mode, "Ring", "fill", &owner), "color").unwrap_or(cx.ink);
            let r = (ring.r as f32 * SCALE).round() as i32;
            self.push(Op::Arc { cx: ccx, cy: ccy, r, width, start, sweep, color: track_color }, cx);
            if ring.fraction > 0.0 {
                let s = (arcs.sweep * ring.fraction * 10.0).round() as i32;
                self.push(Op::Arc { cx: ccx, cy: ccy, r, width, start, sweep: s, color: fill }, cx);
            }
        }
        let label = p.get("label").and_then(Value::as_str).unwrap_or("");
        if !label.is_empty() {
            let lp = part_props(self.theme, self.mode, "Ring", "label", p);
            let fs = prop_px(&lp, "fontSize").unwrap_or(12.0);
            let fw = lp.get("fontWeight").and_then(|w| w.as_u64().or_else(|| w.as_str().and_then(|s| s.parse().ok()))).unwrap_or(500) as u16;
            let lh = prop_px(&lp, "lineHeight").unwrap_or(fs * 1.4);
            let (fid, line_px) = text::face(self.assets, fs, fw, lh);
            let font: &Font = self.assets.font(fid);
            let inner = rect.w.min(rect.h) - 2 * (width + d(4.0));
            let shown = text::truncate(font, &text::prepare(font, label, None), inner.max(0));
            let lw = text::width(font, &shown);
            let color = prop_color(&lp, "color").unwrap_or(cx.ink);
            self.push(Op::Text { x: ccx - lw.div_euclid(2), baseline: ccy - line_px.div_euclid(2) + text::baseline_in(font, line_px), font: fid, color, text: shown }, cx);
        }
    }

    /// A picture in its place: a quiet area, over it the picture once it is
    /// ready. Its description when the screen paints none, it didn't come, it
    /// is too large or one too many.
    fn image(&mut self, n: &PlacedNode, v: &Visual, rect: Rect, cx: &Cx) {
        // Inside the border, like any content.
        let border = v.border_width.filter(|_| v.border_widths.is_none()).map_or(0, |b| if b > 0.0 { d(b).max(1) } else { 0 });
        let rect = rect.inflate(-border);
        if rect.is_empty() || cx.alpha <= 0.0 || cx.clip.map_or(rect, |c| c.intersect(&rect)).intersect(&self.canvas).is_empty() {
            return;
        }
        let half = rect.w.min(rect.h) / 2;
        // A picture that covers a round screen is as round as it.
        let r = if self.round && rect == self.canvas { half } else { v.border_radius.map_or(0, |r| (d(r) - border).clamp(0, half)) };
        let src = n.props.get("src").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let state = match (self.pictures, src) {
            (Some(pictures), Some(src)) if rect.w <= MAX_EDGE && rect.h <= MAX_EDGE && self.count < MAX_PICTURES && self.area + rect.area() <= MAX_AREA => {
                self.count += 1;
                self.area += rect.area();
                if !self.wanted.iter().any(|w| (w.src.as_str(), w.w, w.h) == (src, rect.w, rect.h)) {
                    self.wanted.push(Wanted { src: src.to_string(), w: rect.w, h: rect.h, r });
                }
                pictures.get(&(src.to_string(), rect.w, rect.h)).copied().unwrap_or_default()
            }
            _ => Picture::Failed,
        };
        let pic = match state {
            Picture::Failed => return self.description(n, rect, r, cx),
            Picture::Pending => None,
            Picture::Ready(pic) => Some(pic),
        };
        let quiet = self.token_color("$color.muted").unwrap_or_else(|| fade(cx.ink, 0.04));
        // What a tap was aimed at stays the same when the picture arrives.
        self.stand_in(rect, &format!("picture {}", src.unwrap_or_default()), cx, |p| {
            p.push(Op::Fill { rect, r, color: quiet }, cx);
            if let Some(pic) = pic {
                p.push(Op::Image { rect, r, pic }, cx);
            }
        });
    }

    /// An Image's `alt` in its place: centred, as many lines as fit.
    fn description(&mut self, n: &PlacedNode, rect: Rect, r: i32, cx: &Cx) {
        let Some(alt) = n.props.get("alt").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty()) else { return };
        // The rectangle inscribed in the rounded one.
        let inset = (r as f64 * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).ceil() as i32;
        let room = rect.inflate(-inset);
        let faces = [(14.0, 20.0), (12.0, 16.0)].map(|(size, line)| text::face(self.assets, size, 400, line));
        let lines_in = |fid: u8, line_px: i32| {
            let font = self.assets.font(fid);
            let shown = text::prepare(font, alt, None);
            let max = (room.h / line_px).max(0) as usize;
            let mut lines = text::wrap(font, &shown, Some(room.w), None);
            let whole = lines.len() <= max;
            if !whole && max > 0 {
                lines = text::wrap(font, &shown, Some(room.w), Some(max as u32));
            }
            (max, whole, lines)
        };
        // The larger face when it holds all of it.
        let [large, small] = faces;
        let ((fid, line_px), (max, _, lines)) = match lines_in(large.0, large.1) {
            fits if fits.1 => (large, fits),
            _ => (small, lines_in(small.0, small.1)),
        };
        if max == 0 || room.w <= 0 {
            return;
        }
        let font = self.assets.font(fid);
        let top = room.y + (room.h - lines.len() as i32 * line_px).div_euclid(2);
        let base = text::baseline_in(font, line_px);
        for (i, line) in lines.into_iter().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let x = room.x + (room.w - text::width(font, &line)).div_euclid(2);
            self.push(Op::Text { x, baseline: top + i as i32 * line_px + base, font: fid, color: cx.ink, text: line }, cx);
        }
    }

    /// The loader-circle glyph as an arc: radius 9/24, stroke 2/24 of the
    /// box, 288° from 3 o'clock, turning once per [`SPINNER_PERIOD_MS`].
    fn spinner(&mut self, rect: Rect, cx: &Cx) {
        let size = rect.w.min(rect.h);
        let turn = ((self.t_ms / SPINNER_PERIOD_MS).fract() * 3600.0).round() as i32;
        let r = (size as f32 * 9.0 / 24.0).round() as i32;
        let width = (size as f32 * 2.0 / 24.0).round().max(2.0) as i32;
        let arc = Op::Arc { cx: rect.x + rect.w / 2, cy: rect.y + rect.h / 2, r, width, start: (900 + turn) % 3600, sweep: 2880, color: cx.ink };
        self.animation(rect, "spinner", cx, |p| p.push(arc, cx));
    }

    fn bars(&mut self, n: &PlacedNode, f: &PlacedFrame, box_rect: Rect, cx: &Cx) {
        use eui_core::voice_wave::{voice_wave_bars, Activity, VoiceWaveBarsInput};
        let num = |v: &Value| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        };
        let p = &n.props;
        let activity = Activity::parse(p.get("activity").and_then(Value::as_str).unwrap_or("idle"));
        let input = VoiceWaveBarsInput {
            size: p.get("size").and_then(Value::as_str).unwrap_or("md").to_string(),
            activity,
            level: p.get("level").and_then(num),
            bands: p.get("bands").and_then(Value::as_array).map(|b| b.iter().map(|v| num(v).unwrap_or(0.0)).collect()),
            elapsed: Some(self.t_ms),
            reduced_motion: Some(false),
        };
        let meter = voice_wave_bars(&input);
        let fill = prop_color(&part_props(self.theme, self.mode, "VoiceWave", "bar", p), "color").unwrap_or(cx.ink);
        let ox = f.x + cx.dx + (f.w - meter.width as f32) / 2.0;
        let oy = f.y + cx.dy + (f.h - meter.height as f32) / 2.0;
        let mut ops = Vec::with_capacity(meter.bars.len());
        for b in &meter.bars {
            let (x0, y0) = (d(ox + b.x as f32), d(oy + b.y as f32));
            let (x1, y1) = (d(ox + (b.x + b.width) as f32), d(oy + (b.y + b.height) as f32));
            let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
            ops.push(Op::Fill { rect, r: d(b.radius as f32).min(rect.w.min(rect.h) / 2), color: fill });
        }
        let paint = |p: &mut Self| ops.into_iter().for_each(|op| p.push(op, cx));
        if activity.animates() {
            self.animation(box_rect, p.get("activity").and_then(Value::as_str).unwrap_or(""), cx, paint);
        } else {
            paint(self);
        }
    }
}

/// The surface's background (the theme's `background` for the mode).
pub fn background(s: &Surface) -> Color {
    s.effective_theme().and_then(|t| t.modes.get(s.mode()).color.get("background").and_then(|c| parse_color(c))).unwrap_or(color(0, 0, 0, 255))
}

/// One paint of a surface.
pub struct Frame {
    pub list: DisplayList,
    /// Whether anything on it moves by itself.
    pub animates: bool,
    /// What a tap can hit (only with `input`).
    pub targets: Vec<Target>,
    /// The pictures it shows or waits for (only with `pictures`).
    pub wanted: Vec<Wanted>,
}

/// The display list of a surface laid out for `screen` at time `t_ms` (Spinner,
/// VoiceWave). `pictures`: what became of each, `None` = the screen paints none.
#[allow(clippy::too_many_arguments)]
pub fn display_list(s: &mut Surface, out: &LayoutOutput, assets: &Assets, icons: u16, screen: ScreenSpec, t_ms: f64, input: bool, pictures: Option<&Pictures>) -> Frame {
    let nodes = s.nodes();
    let s: &Surface = s;
    let theme = s.effective_theme().cloned();
    let mut p = Painter {
        assets,
        icons,
        canvas: screen.rect(),
        round: screen.is_round(),
        pictures,
        wanted: Vec::new(),
        count: 0,
        area: 0,
        theme: theme.as_deref(),
        mode: s.mode(),
        t_ms,
        nodes: nodes.iter().map(|n| (n.index, n)).collect(),
        frames: out.frames.iter().map(|f| (f.index, *f)).collect(),
        scrolls: out.scrolls.iter().map(|sc| (sc.index, (sc.offset_x, sc.offset_y))).collect(),
        items: Vec::new(),
        animates: false,
        targets: input.then(Vec::new),
        painted: Vec::new(),
        moving: false,
        defaults: Vec::new(),
    };
    let ink = theme.as_deref().and_then(|t| t.modes.get(s.mode()).color.get("foreground")).and_then(|c| parse_color(c)).unwrap_or(color(255, 255, 255, 255));
    let roots: Vec<u32> = out.frames.iter().filter(|f| p.nodes.get(&f.index).is_some_and(|n| n.parent.is_none() && n.layer == 0)).map(|f| f.index).collect();
    let (lw, lh) = screen.logical();
    for root in roots {
        // #EXP-2764: a root smaller than the screen (an inline Icon, Ring…)
        // sits in its centre; a block root fills it (the safe area insets
        // and centres its content, `Surface::set_root_safe_inset`).
        let f = p.frames[&root];
        let centre = |at: f32, len: f32, edge: f32| if len < edge { (edge - len) / 2.0 - at } else { 0.0 };
        p.node(s, root, Cx { ink, alpha: 1.0, clip: None, dx: centre(f.x, f.w, lw), dy: centre(f.y, f.h, lh) });
    }
    let animates = p.animates;
    let mut targets = p.targets.unwrap_or_default();
    targets.truncate(crate::wire::MAX_ELEMENTS);
    // The action key's: the surface's only `default` Button. A disabled or
    // scrolled-away one counts too, so the key never moves to another action.
    if let [only] = p.defaults[..] {
        if let Some(t) = targets.iter_mut().find(|t| t.index == only) {
            t.primary = true;
        }
    }
    Frame { list: DisplayList { screen, background: background(s), items: p.items }, animates, targets, wanted: p.wanted }
}
