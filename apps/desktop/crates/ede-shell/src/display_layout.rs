//! The Display page's arrangement (#EDE-313, the #EDE-301 design): every
//! person's output drawn to scale at its logical position on a genUI
//! `Canvas`, numbered like Cinnamon's and named like Plasma's. A press
//! selects a screen (the inspector below follows it) and picks it up; moves
//! drag it, its edges snapping to the others' edges and centres; a drop that
//! would overlap goes back to the last legal place, and a screen that ends
//! up touching nothing is glued to the nearest edge. The layout is staged:
//! Apply sends it (with the page's 15 s "Keep these display settings?"),
//! Reset drops it. Arrows nudge the selected screen, Shift+arrow jumps to
//! the next snap.
//!
//! Pure: the shell feeds `/display/layout` from [`Layout::json`] and hands
//! the Canvas's `press` / `move` / `release` / `leave` to it.

use serde_json::{json, Value};

/// The Canvas's drawing units.
pub const CANVAS: [f64; 2] = [720.0, 300.0];
/// Margin around the fitted layout, drawing units.
const MARGIN: f64 = 28.0;
/// Snap reach, drawing units (the README's 8 canvas px).
const SNAP: f64 = 8.0;

/// One output as the page knows it (logical px).
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// #EDE-318: the primary output (the taskbar's): drawn with a bar
    /// along its bottom edge.
    pub primary: bool,
}

impl Screen {
    fn rect(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.width, h: self.height }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn at(self, x: i32, y: i32) -> Rect {
        Rect { x, y, ..self }
    }
    fn right(self) -> i32 {
        self.x + self.w
    }
    fn bottom(self) -> i32 {
        self.y + self.h
    }
    /// The interiors intersect (touching edges do not overlap).
    fn overlaps(self, o: Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
    /// They share an edge segment longer than a point (a corner-only join
    /// does not connect, as the design says).
    fn touches(self, o: Rect) -> bool {
        let vertical = (self.right() == o.x || o.right() == self.x) && self.y.max(o.y) < self.bottom().min(o.bottom());
        let horizontal = (self.bottom() == o.y || o.bottom() == self.y) && self.x.max(o.x) < self.right().min(o.right());
        vertical || horizontal
    }
}

/// A screen being dragged.
#[derive(Debug, Clone, PartialEq)]
struct Drag {
    index: usize,
    /// Where the pointer took it, logical px from its top-left.
    grab: (f64, f64),
    /// The canvas mapping frozen at the press (the view never jumps under
    /// the pointer).
    fit: Fit,
    moved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Fit {
    scale: f64,
    ox: f64,
    oy: f64,
}

/// The arrangement: the outputs as they are, the staged positions, the
/// selection and a drag.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    /// As the compositor has them.
    current: Vec<Screen>,
    /// As the person arranged them (= `current` until a drag).
    staged: Vec<Screen>,
    /// #AOS-22: connected and switched off: under the canvas, never on it.
    off: Vec<String>,
    selected: Option<String>,
    drag: Option<Drag>,
}

/// What a press, move, release or key did.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Nothing to redraw.
    None,
    /// Redraw the canvas (selection or a staged move changed).
    Redraw,
}

impl Layout {
    /// The compositor's outputs changed (an applied layout, a hotplug):
    /// the staged layout follows unless the person is arranging one.
    pub fn set_outputs(&mut self, screens: Vec<Screen>, off: Vec<String>) {
        self.off = off;
        let staged_dirty = self.dirty();
        let names_same = screens.iter().map(|s| &s.name).eq(self.current.iter().map(|s| &s.name));
        self.current = screens;
        if !staged_dirty || !names_same {
            self.staged = self.current.clone();
            self.drag = None;
        } else {
            // #EDE-317/318: a staged arrangement keeps its places; a rotated
            // screen's size and the primary follow the compositor.
            for (staged, now) in self.staged.iter_mut().zip(&self.current) {
                (staged.width, staged.height, staged.primary, staged.label) = (now.width, now.height, now.primary, now.label.clone());
            }
        }
        if self.selected.as_ref().is_none_or(|n| !self.knows(n)) {
            self.selected = self.staged.first().map(|s| s.name.clone());
        }
    }

    fn knows(&self, name: &str) -> bool {
        self.staged.iter().any(|s| s.name == name) || self.off.iter().any(|n| n == name)
    }

    /// Each screen on the canvas: its number, name and label.
    pub fn numbered(&self) -> Vec<(String, String, String)> {
        self.staged.iter().enumerate().map(|(i, s)| ((i + 1).to_string(), s.name.clone(), s.label.clone())).collect()
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The staged layout differs from the compositor's.
    pub fn dirty(&self) -> bool {
        self.staged.len() == self.current.len() && self.staged.iter().zip(&self.current).any(|(a, b)| (a.x, a.y) != (b.x, b.y))
    }

    /// Apply: the outputs whose position changes, normalised so the layout's
    /// top-left is (0, 0) (Xwayland wants no negative coordinates).
    pub fn changes(&self) -> Vec<(String, (i32, i32))> {
        let min_x = self.staged.iter().map(|s| s.x).min().unwrap_or(0);
        let min_y = self.staged.iter().map(|s| s.y).min().unwrap_or(0);
        self.staged
            .iter()
            .zip(&self.current)
            .filter_map(|(s, c)| {
                let p = (s.x - min_x, s.y - min_y);
                (p != (c.x, c.y)).then(|| (s.name.clone(), p))
            })
            .collect()
    }

    /// Reset: back to the compositor's layout.
    pub fn reset(&mut self) {
        self.staged = self.current.clone();
        self.drag = None;
    }

    pub fn select(&mut self, name: &str) -> Outcome {
        if self.knows(name) && self.selected.as_deref() != Some(name) {
            self.selected = Some(name.to_string());
            return Outcome::Redraw;
        }
        Outcome::None
    }

    fn fit(&self) -> Fit {
        let (x0, y0, x1, y1) = bounds(&self.staged);
        let (w, h) = ((x1 - x0).max(1) as f64, (y1 - y0).max(1) as f64);
        let scale = ((CANVAS[0] - 2.0 * MARGIN) / w).min((CANVAS[1] - 2.0 * MARGIN) / h);
        Fit { scale, ox: (CANVAS[0] - w * scale) / 2.0 - x0 as f64 * scale, oy: (CANVAS[1] - h * scale) / 2.0 - y0 as f64 * scale }
    }

    fn fit_now(&self) -> Fit {
        self.drag.as_ref().map_or_else(|| self.fit(), |d| d.fit)
    }

    /// The Canvas's `press {x, y}`: select the screen under it and pick it up.
    pub fn press(&mut self, at: [f64; 2]) -> Outcome {
        // A renderer without `release` (or a press after a lost one): the
        // second press drops what the first picked up.
        if self.drag.is_some() {
            return self.release();
        }
        let fit = self.fit_now();
        let (lx, ly) = ((at[0] - fit.ox) / fit.scale, (at[1] - fit.oy) / fit.scale);
        let Some(index) = self.staged.iter().rposition(|s| {
            let r = s.rect();
            lx >= r.x as f64 && lx < r.right() as f64 && ly >= r.y as f64 && ly < r.bottom() as f64
        }) else {
            return Outcome::None;
        };
        let s = &self.staged[index];
        self.selected = Some(s.name.clone());
        self.drag = Some(Drag { index, grab: (lx - s.x as f64, ly - s.y as f64), fit, moved: false });
        Outcome::Redraw
    }

    /// The Canvas's `move {x, y}` while a screen is held: the nearest legal
    /// place, edges snapped.
    pub fn move_to(&mut self, at: [f64; 2]) -> Outcome {
        let Some(drag) = self.drag.clone() else { return Outcome::None };
        let f = drag.fit;
        let want = ((at[0] - f.ox) / f.scale - drag.grab.0, (at[1] - f.oy) / f.scale - drag.grab.1);
        let me = self.staged[drag.index].rect();
        let others: Vec<Rect> = self.others(drag.index);
        let reach = (SNAP / f.scale).ceil() as i32;
        let x = snap_axis(want.0.round() as i32, me.w, others.iter().map(|o| (o.x, o.right())), reach);
        let y = snap_axis(want.1.round() as i32, me.h, others.iter().map(|o| (o.y, o.bottom())), reach);
        let candidate = me.at(x, y);
        if others.iter().any(|o| candidate.overlaps(*o)) || (candidate.x, candidate.y) == (me.x, me.y) {
            return Outcome::None;
        }
        let s = &mut self.staged[drag.index];
        (s.x, s.y) = (x, y);
        if let Some(d) = self.drag.as_mut() {
            d.moved = true;
        }
        Outcome::Redraw
    }

    /// The Canvas's `release`: drop. A screen touching nothing is glued to
    /// the nearest free edge of another.
    pub fn release(&mut self) -> Outcome {
        let Some(drag) = self.drag.take() else { return Outcome::None };
        if !drag.moved {
            return Outcome::Redraw;
        }
        self.glue(drag.index);
        Outcome::Redraw
    }

    /// The pointer left the canvas without a release: drop there (a renderer
    /// that captures the pointer never sends this mid-drag).
    pub fn leave(&mut self) -> Outcome {
        if self.drag.is_some() { self.release() } else { Outcome::None }
    }

    /// Arrow keys on the selected screen: `step` logical px (Shift: to the
    /// next snap = the next edge of another screen in that direction).
    pub fn nudge(&mut self, dx: i32, dy: i32, to_edge: bool) -> Outcome {
        let Some(index) = self.selected.as_ref().and_then(|n| self.staged.iter().position(|s| &s.name == n)) else { return Outcome::None };
        let me = self.staged[index].rect();
        let others = self.others(index);
        let candidates: Vec<(i32, i32)> = if !to_edge {
            vec![(me.x + dx, me.y + dy)]
        } else if dx != 0 {
            edges_toward(me.x, me.w, dx.signum(), others.iter().map(|o| (o.x, o.right()))).into_iter().map(|x| (x, me.y)).collect()
        } else {
            edges_toward(me.y, me.h, dy.signum(), others.iter().map(|o| (o.y, o.bottom()))).into_iter().map(|y| (me.x, y)).collect()
        };
        // The nearest one that overlaps nothing (Shift+arrow jumps past a
        // screen to its far edge).
        let Some(candidate) = candidates.into_iter().map(|(x, y)| me.at(x, y)).find(|c| !others.iter().any(|o| c.overlaps(*o))) else {
            return Outcome::None;
        };
        let (x, y) = (candidate.x, candidate.y);
        let s = &mut self.staged[index];
        (s.x, s.y) = (x, y);
        if !others.is_empty() && !others.iter().any(|o| candidate.touches(*o)) {
            self.glue(index);
        }
        Outcome::Redraw
    }

    fn others(&self, index: usize) -> Vec<Rect> {
        self.staged.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, s)| s.rect()).collect()
    }

    fn glue(&mut self, index: usize) {
        let me = self.staged[index].rect();
        let others = self.others(index);
        if others.is_empty() || others.iter().any(|o| me.touches(*o)) {
            return;
        }
        let mut best: Option<(i64, Rect)> = None;
        for o in &others {
            // The four sides of `o`, the other axis clamped so they share
            // at least a third of the shorter edge.
            let min_y = o.y - me.h + me.h.min(o.h) / 3;
            let max_y = o.bottom() - me.h.min(o.h) / 3;
            let min_x = o.x - me.w + me.w.min(o.w) / 3;
            let max_x = o.right() - me.w.min(o.w) / 3;
            for c in [
                me.at(o.right(), me.y.clamp(min_y, max_y)),
                me.at(o.x - me.w, me.y.clamp(min_y, max_y)),
                me.at(me.x.clamp(min_x, max_x), o.bottom()),
                me.at(me.x.clamp(min_x, max_x), o.y - me.h),
            ] {
                if others.iter().any(|p| c.overlaps(*p)) {
                    continue;
                }
                let d = ((c.x - me.x) as i64).pow(2) + ((c.y - me.y) as i64).pow(2);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, c));
                }
            }
        }
        if let Some((_, c)) = best {
            let s = &mut self.staged[index];
            (s.x, s.y) = (c.x, c.y);
        }
    }

    /// `/display/layout`: the Canvas's shapes, the screens' numbers and
    /// names, the selection and whether Apply/Reset show.
    pub fn json(&self) -> Value {
        let f = self.fit_now();
        let mut shapes = Vec::new();
        let mut screens = Vec::new();
        for (i, s) in self.staged.iter().enumerate() {
            let selected = self.selected.as_deref() == Some(s.name.as_str());
            let (x, y, w, h) = (f.ox + s.x as f64 * f.scale, f.oy + s.y as f64 * f.scale, s.width as f64 * f.scale, s.height as f64 * f.scale);
            let (x, y, w, h) = (x + 2.0, y + 2.0, (w - 4.0).max(1.0), (h - 4.0).max(1.0));
            shapes.push(json!({"type": "group", "shapes": [
                {"type": "rect", "position": [x + w / 2.0, y + h / 2.0], "size": [w, h], "radius": 8},
                {"type": "fill", "color": if selected { "$color.secondary" } else { "$color.muted" }},
                {"type": "stroke", "color": if selected { "$color.ring" } else { "$color.border" }, "width": if selected { 2 } else { 1 }},
            ]}));
            if s.primary {
                // #EDE-318: the taskbar's screen: a bar where the taskbar stands.
                let bar = (h * 0.08).clamp(3.0, 8.0);
                shapes.push(json!({"type": "group", "shapes": [
                    {"type": "rect", "position": [x + w / 2.0, y + h - bar / 2.0 - 6.0], "size": [(w - 16.0).max(1.0), bar], "radius": bar / 2.0},
                    {"type": "fill", "color": "$color.primary"},
                ]}));
            }
            let number = (i + 1).to_string();
            shapes.push(json!({"type": "text", "text": number, "position": [x + w / 2.0, y + h / 2.0 - 4.0], "size": (h * 0.28).clamp(16.0, 44.0), "weight": "semibold", "align": "center", "baseline": "alphabetic", "color": "$color.foreground"}));
            shapes.push(json!({"type": "text", "text": s.label, "position": [x + w / 2.0, y + h / 2.0 + 4.0], "size": 12, "align": "center", "baseline": "top", "color": "$color.mutedForeground"}));
            screens.push(json!({"name": s.name, "number": number, "label": s.label, "selected": selected, "primary": s.primary, "position": format!("{}, {}", s.x, s.y)}));
        }
        json!({
            "size": CANVAS,
            "shapes": shapes,
            "screens": screens,
            "selected": self.selected.clone().unwrap_or_default(),
            "dirty": self.dirty(),
            "multiple": self.staged.len() + self.off.len() > 1,
            // #AOS-22: the only one that is on can't be switched off.
            "last": self.staged.len() == 1,
        })
    }
}

fn bounds(screens: &[Screen]) -> (i32, i32, i32, i32) {
    let x0 = screens.iter().map(|s| s.x).min().unwrap_or(0);
    let y0 = screens.iter().map(|s| s.y).min().unwrap_or(0);
    let x1 = screens.iter().map(|s| s.x + s.width).max().unwrap_or(1);
    let y1 = screens.iter().map(|s| s.y + s.height).max().unwrap_or(1);
    (x0, y0, x1, y1)
}

/// One axis: `start` of a span `len` snapped to the nearest of the others'
/// edges (start↔end, end↔start, start↔start, end↔end) and centres within
/// `reach`.
fn snap_axis(start: i32, len: i32, others: impl Iterator<Item = (i32, i32)>, reach: i32) -> i32 {
    let mut best = (reach + 1, start);
    for (a, b) in others {
        let centre = (a + b) / 2 - len / 2;
        for target in [b, a - len, a, b - len, centre] {
            let d = (target - start).abs();
            if d < best.0 {
                best = (d, target);
            }
        }
    }
    best.1
}

/// Shift+arrow: the edge positions in `dir` (−1/+1) on one axis, nearest
/// first.
fn edges_toward(start: i32, len: i32, dir: i32, others: impl Iterator<Item = (i32, i32)>) -> Vec<i32> {
    let mut targets: Vec<i32> = others.flat_map(|(a, b)| [b, a - len, a, b - len]).filter(|t| (t - start).signum() == dir).collect();
    targets.sort_unstable_by_key(|t| (t - start).abs());
    targets.dedup();
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The drawing must compile as a genUI Canvas: one refused value
    /// (e.g. a numeric `weight`) blanks the whole canvas.
    #[test]
    fn the_drawing_compiles_as_a_canvas() {
        let mut l = mint();
        l.staged[0].primary = true;
        l.select("DP-1");
        let doc = l.json();
        let text = serde_json::to_string(&doc).unwrap();
        // Theme tokens resolve before the leaf compiles; stand in a colour.
        let text = without_tokens(&text);
        let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut props = serde_json::Map::new();
        props.insert("size".into(), doc["size"].clone());
        props.insert("shapes".into(), doc["shapes"].clone());
        if let Err(e) = eui_gpui::canvas::CanvasPlayer::compile(&props) {
            panic!("canvas refused: {e}");
        }
        // A rect's `position` is its centre: every screen lies inside the
        // drawing.
        for g in doc["shapes"].as_array().unwrap().iter().filter(|s| s["type"] == "group") {
            let r = &g["shapes"][0];
            let (cx, cy, w, h) = (r["position"][0].as_f64().unwrap(), r["position"][1].as_f64().unwrap(), r["size"][0].as_f64().unwrap(), r["size"][1].as_f64().unwrap());
            assert!(cx - w / 2.0 >= 0.0 && cy - h / 2.0 >= 0.0 && cx + w / 2.0 <= CANVAS[0] && cy + h / 2.0 <= CANVAS[1], "{r}");
        }
    }

    fn without_tokens(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("\"$color.") {
            out.push_str(&rest[..i]);
            let tail = &rest[i + 1..];
            let end = tail.find('"').unwrap();
            out.push_str("\"#808080\"");
            rest = &tail[end + 1..];
        }
        out.push_str(rest);
        out
    }

    /// mint: a 4K screen at 150 % (2560×1440 logical) left of a 1440p one.
    fn mint() -> Layout {
        let mut l = Layout::default();
        l.set_outputs(vec![
            Screen { name: "HDMI-A-1".into(), label: "LG 4K".into(), x: 0, y: 0, width: 2560, height: 1440, primary: false },
            Screen { name: "DP-1".into(), label: "Dell".into(), x: 2560, y: 0, width: 2560, height: 1440, primary: false },
        ], vec![]);
        l
    }

    fn centre_of(l: &Layout, name: &str) -> [f64; 2] {
        let f = l.fit();
        let s = l.staged.iter().find(|s| s.name == name).unwrap();
        [f.ox + (s.x as f64 + s.width as f64 / 2.0) * f.scale, f.oy + (s.y as f64 + s.height as f64 / 2.0) * f.scale]
    }

    fn pos(l: &Layout, name: &str) -> (i32, i32) {
        let s = l.staged.iter().find(|s| s.name == name).unwrap();
        (s.x, s.y)
    }

    #[test]
    fn equal_logical_sizes_draw_equal() {
        let l = mint();
        let v = l.json();
        let a = &v["shapes"][0]["shapes"][0]["size"];
        let b = &v["shapes"][3]["shapes"][0]["size"];
        assert_eq!(a, b, "4K at 150 % and 1440p at 100 % are the same logical size");
        assert_eq!(v["screens"][1]["number"], "2");
        assert_eq!(v["dirty"], false);
    }

    #[test]
    fn a_press_selects_and_a_drag_moves_below_snapping_to_the_edge() {
        let mut l = mint();
        let start = centre_of(&l, "DP-1");
        assert_eq!(l.press(start), Outcome::Redraw);
        assert_eq!(l.selected(), Some("DP-1"));
        // Drag it under the first screen, a little off the edge.
        let f = l.fit();
        let target = [start[0] - 2560.0 * f.scale - 3.0, start[1] + 1440.0 * f.scale + 2.0];
        assert_eq!(l.move_to(target), Outcome::Redraw);
        l.release();
        assert_eq!(pos(&l, "DP-1"), (0, 1440), "snapped to the left edge and the bottom");
        assert!(l.dirty());
        assert_eq!(l.changes(), vec![("DP-1".to_string(), (0, 1440))]);
    }

    #[test]
    fn an_overlapping_move_keeps_the_last_legal_place() {
        let mut l = mint();
        let start = centre_of(&l, "DP-1");
        l.press(start);
        let f = l.fit();
        // Half onto the first screen: refused.
        assert_eq!(l.move_to([start[0] - 1280.0 * f.scale, start[1]]), Outcome::None);
        l.release();
        assert_eq!(pos(&l, "DP-1"), (2560, 0));
        assert!(!l.dirty());
    }

    #[test]
    fn a_screen_dropped_far_away_is_glued_to_the_nearest_edge() {
        let mut l = mint();
        let start = centre_of(&l, "DP-1");
        l.press(start);
        // Up and right, clear of everything (the fit is frozen, so the
        // pointer may leave the drawing).
        let f = l.fit();
        l.move_to([start[0] + 900.0 * f.scale, start[1] - 3000.0 * f.scale]);
        l.release();
        let (x, y) = pos(&l, "DP-1");
        let me = Rect { x, y, w: 2560, h: 1440 };
        assert!(me.touches(Rect { x: 0, y: 0, w: 2560, h: 1440 }), "glued: {x},{y}");
    }

    #[test]
    fn apply_normalises_to_the_origin() {
        let mut l = mint();
        // Move DP-1 to the left of HDMI-A-1: x = −2560 → everything shifts.
        l.select("DP-1");
        assert_eq!(l.nudge(-1, 0, true), Outcome::Redraw);
        assert_eq!(pos(&l, "DP-1"), (-2560, 0), "past the first screen to its far edge");
        let mut c = l.changes();
        c.sort();
        assert_eq!(c, vec![("DP-1".to_string(), (0, 0)), ("HDMI-A-1".to_string(), (2560, 0))]);
    }

    #[test]
    fn reset_and_a_new_output_list_drop_the_staged_layout() {
        let mut l = mint();
        l.select("DP-1");
        l.nudge(0, 1, false);
        assert!(l.dirty());
        l.reset();
        assert!(!l.dirty());
        l.nudge(0, 1, false);
        l.set_outputs(vec![Screen { name: "HDMI-A-1".into(), label: "LG 4K".into(), x: 0, y: 0, width: 2560, height: 1440, primary: false }], vec![]);
        assert!(!l.dirty());
        assert_eq!(l.selected(), Some("HDMI-A-1"), "the unplugged screen's selection moves on");
    }

    /// #EDE-317/318: a screen turned while an arrangement is staged takes
    /// its new size in place; the primary one carries its taskbar bar.
    #[test]
    fn a_rotation_resizes_a_staged_screen_and_the_primary_is_marked() {
        let mut l = mint();
        let bars = |l: &Layout| l.json()["shapes"].as_array().unwrap().iter().filter(|s| s["shapes"][1]["color"] == "$color.primary").count();
        assert_eq!(bars(&l), 0);
        let mut screens = l.current.clone();
        screens[0].primary = true;
        l.set_outputs(screens, vec![]);
        assert_eq!(bars(&l), 1);
        assert_eq!(l.json()["screens"][0]["primary"], true);
        l.select("DP-1");
        l.nudge(0, 1, false);
        let turned = vec![
            Screen { name: "HDMI-A-1".into(), label: "LG 4K".into(), x: 0, y: 0, width: 2560, height: 1440, primary: false },
            Screen { name: "DP-1".into(), label: "Dell".into(), x: 2560, y: 0, width: 1440, height: 2560, primary: true },
        ];
        l.set_outputs(turned, vec![]);
        assert!(l.dirty(), "the staged place stays");
        let dp = l.staged.iter().find(|s| s.name == "DP-1").unwrap();
        assert_eq!((dp.width, dp.height, dp.primary), (1440, 2560, true));
        assert_eq!(l.json()["screens"][1]["primary"], true);
        assert_eq!(bars(&l), 1);
    }

    #[test]
    fn corner_only_joins_do_not_connect() {
        let a = Rect { x: 0, y: 0, w: 10, h: 10 };
        assert!(!a.touches(Rect { x: 10, y: 10, w: 10, h: 10 }));
        assert!(a.touches(Rect { x: 10, y: 5, w: 10, h: 10 }));
        assert!(!a.overlaps(Rect { x: 10, y: 0, w: 10, h: 10 }));
    }

    /// #AOS-22: a screen that is off can be selected, is no drawing, and the
    /// last one that is on is said to be that.
    #[test]
    fn an_off_screen_is_beside_the_canvas() {
        let on = Screen { name: "DP-1".into(), label: "Dell".into(), x: 0, y: 0, width: 2560, height: 1440, primary: true };
        let mut l = Layout::default();
        l.set_outputs(vec![on.clone()], vec!["HDMI-A-1".into()]);
        assert_eq!(l.selected(), Some("DP-1"));
        assert_eq!(l.select("HDMI-A-1"), Outcome::Redraw);
        let v = l.json();
        assert_eq!((v["multiple"].clone(), v["last"].clone(), v["selected"].clone(), v["screens"].as_array().unwrap().len()), (json!(true), json!(true), json!("HDMI-A-1"), 1));
        assert_eq!(l.numbered(), [("1".to_string(), "DP-1".to_string(), "Dell".to_string())]);
        l.set_outputs(vec![on], vec![]);
        assert_eq!(l.selected(), Some("DP-1"), "unplugged while it was selected");
        assert_eq!(l.json()["multiple"], false);
    }
}
