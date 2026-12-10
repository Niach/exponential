//! Motion: a node whose resolved style carries a `transition` animates its
//! colours, opacity, radii and transform (and a leaf its size) from the
//! style it SHOWED to the new one, eased by the transition's cubic bezier;
//! a newly opened overlay fades and rises in over the theme's
//! `motion.standard` (decelerate), a closed one fades out — opacity only —
//! over the faster `motion.fast` (accelerate), the EXP-1243 rules
//! (`tokens.json` `motion.rules`). gpui has no element scale, so an overlay
//! never scales: the short rise stands in for the web's `scale 0.96 → 1`.
//! Reduced motion: the core resolves every transition to 0 ms and the view
//! starts no enter or exit animation, so nothing here runs.

use std::collections::HashMap;
use std::time::Instant;

use eui_core::style::Transition;
use eui_core::tab_indicator::{indicator_at, IndicatorBox};
use eui_core::surface::Frame;

use crate::paint::{cubic_bezier, PaintStyle};

struct StyleAnim {
    from: PaintStyle,
    start: Instant,
    duration_ms: f32,
    easing: [f32; 4],
}

/// A frame tween. `from` is in the PARENT's coordinates (x/y from its
/// origin) so a slide stays put when an ancestor moves; `position` = x/y
/// tween too (#EXP-2696: the sliding indicator), else only the size.
struct FrameAnim {
    from: Frame,
    start: Instant,
    duration_ms: f32,
    easing: [f32; 4],
    position: bool,
}

/// The enter animation of an overlay layer (fade + a short rise): the
/// `decelerate` curve.
pub(crate) const ENTER_EASING: [f32; 4] = [0.0, 0.0, 0.2, 1.0];

/// A closed layer's fade: the `accelerate` curve (exits are faster and
/// opacity only).
pub(crate) const EXIT_EASING: [f32; 4] = [0.3, 0.0, 1.0, 1.0];

/// The theme's `motion.standard` (ms) when a theme names none.
pub(crate) const ENTER_FALLBACK_MS: f64 = 180.0;
/// The theme's `motion.fast` (ms) when a theme names none.
pub(crate) const EXIT_FALLBACK_MS: f64 = 120.0;

/// A HOST-driven entrance of named nodes (the embedding app's own enter
/// animation, e.g. a chat card staggering its root's children in): from
/// [`Self::started`], each node in [`Self::ids`] fades in from
/// `from_opacity` and rises `from_translate_y` px into place over
/// `duration_ms` (`easing` = a cubic bezier), after its own delay
/// (`delays_ms[i]`, the last delay for any node past the list). Paint-only:
/// layout never moves. Ignored under the surface's reduced motion.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeEntrance {
    pub started: Instant,
    pub ids: Vec<String>,
    pub from_opacity: f32,
    pub from_translate_y: f32,
    pub duration_ms: f32,
    pub easing: [f32; 4],
    pub delays_ms: Vec<f32>,
}

impl NodeEntrance {
    /// Node `id`'s (opacity, translate y) at `now`; `None` once it settled
    /// or for a node the entrance does not name.
    pub fn frame(&self, id: &str, now: Instant) -> Option<(f32, f32)> {
        let index = self.ids.iter().position(|n| n == id)?;
        let delay = self.delays_ms.get(index).or(self.delays_ms.last()).copied().unwrap_or(0.0);
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32() * 1000.0 - delay;
        if elapsed < 0.0 {
            return Some((self.from_opacity, self.from_translate_y));
        }
        let t = elapsed / self.duration_ms.max(1.0);
        if t >= 1.0 {
            return None;
        }
        let p = cubic_bezier(self.easing, t);
        Some((self.from_opacity + (1.0 - self.from_opacity) * p, self.from_translate_y * (1.0 - p)))
    }

    /// Whether any node still moves at `now`.
    pub fn running(&self, now: Instant) -> bool {
        self.ids.iter().any(|id| self.frame(id, now).is_some())
    }
}

/// #EXP-2696: a single Segmented's sliding indicator (a painter leaf: the
/// core has no item boxes, so the painter slides it by
/// `eui_core::tab_indicator`). `items` = each item's box in the row's
/// coordinates from the last prepaint (`placed` = where the indicator box
/// was put in that paint: its prepainted origin minus `placed` is the
/// row's); `from` → `to` = the slide in flight since `start`.
#[derive(Debug, Clone, Default)]
pub(crate) struct SegSlide {
    pub items: Vec<IndicatorBox>,
    pub placed: (f32, f32),
    pub from: Option<IndicatorBox>,
    pub to: Option<IndicatorBox>,
    pub start: Option<Instant>,
}

impl SegSlide {
    /// The box shown at `now` heading for `target` (a new target starts a
    /// slide from what was shown; the first one shows at once). Second =
    /// still sliding.
    pub fn at(&mut self, target: IndicatorBox, now: Instant, duration_ms: f64, easing: [f64; 4], reduced: bool) -> (IndicatorBox, bool) {
        let elapsed = |start: Option<Instant>| start.map_or(f64::MAX, |s| now.saturating_duration_since(s).as_secs_f64() * 1000.0);
        if self.to != Some(target) {
            let shown = self.to.map(|to| indicator_at(self.from, to, elapsed(self.start), duration_ms, easing, reduced));
            self.from = shown;
            self.to = Some(target);
            self.start = Some(now);
        }
        let e = elapsed(self.start);
        (indicator_at(self.from, target, e, duration_ms, easing, reduced), self.from.is_some() && !reduced && e < duration_ms)
    }
}

#[derive(Default)]
pub(crate) struct Motion {
    styles: HashMap<u32, StyleAnim>,
    frames: HashMap<u32, FrameAnim>,
    layers: HashMap<String, (Instant, f32)>,
    /// The instant the frame being built paints at.
    pub now: Option<Instant>,
}

fn progress(start: Instant, duration_ms: f32, easing: [f32; 4], now: Instant) -> Option<f32> {
    if duration_ms <= 0.0 {
        return None;
    }
    let t = now.saturating_duration_since(start).as_secs_f32() * 1000.0 / duration_ms;
    (t < 1.0).then(|| cubic_bezier(easing, t))
}

impl Motion {
    /// #EXP-2569: slot `index` holds a node that just entered: whatever
    /// eased there was the previous holder's.
    pub fn entered(&mut self, index: u32) {
        self.styles.remove(&index);
        self.frames.remove(&index);
    }

    /// A node's resolved style changed: animate from what it showed.
    pub fn style_changed(&mut self, index: u32, old: &PaintStyle, new: &PaintStyle, now: Instant) {
        let Some(t) = new.transition.or(old.transition) else {
            self.styles.remove(&index);
            return;
        };
        if old == new || t.duration_ms <= 0.0 {
            return;
        }
        let from = self.style(index, old, now);
        self.styles.insert(index, StyleAnim { from, start: now, duration_ms: t.duration_ms, easing: t.easing });
    }

    /// The style node `index` shows at `now` (its target when idle).
    pub fn style(&self, index: u32, target: &PaintStyle, now: Instant) -> PaintStyle {
        match self.styles.get(&index) {
            Some(a) => match progress(a.start, a.duration_ms, a.easing, now) {
                Some(p) => a.from.lerp(target, p),
                None => target.clone(),
            },
            None => target.clone(),
        }
    }

    /// A transitioned node's frame changed: its size (a progress fill), or
    /// with `position` its place in its parent too (#EXP-2696: the sliding
    /// indicator). `old` / `new` are in the parent's coordinates; the tween
    /// starts from the frame the node SHOWS now (a retarget mid-slide never
    /// jumps).
    pub fn frame_changed(&mut self, index: u32, old: Frame, new: Frame, t: Transition, now: Instant, position: bool) {
        if t.duration_ms <= 0.0 || old == new {
            return;
        }
        let from = self.shown_rel(index, old, now);
        let position = position || self.frames.get(&index).is_some_and(|a| a.position && progress(a.start, a.duration_ms, a.easing, now).is_some());
        self.frames.insert(index, FrameAnim { from, start: now, duration_ms: t.duration_ms, easing: t.easing, position });
    }

    /// The frame (parent coordinates) node `index` shows at `now` while
    /// heading for `target` (parent coordinates).
    fn shown_rel(&self, index: u32, target: Frame, now: Instant) -> Frame {
        match self.frames.get(&index).and_then(|a| progress(a.start, a.duration_ms, a.easing, now).map(|p| (a, p))) {
            Some((a, p)) => {
                let lerp = |from: f32, to: f32| from + (to - from) * p;
                let (x, y) = if a.position { (lerp(a.from.x, target.x), lerp(a.from.y, target.y)) } else { (target.x, target.y) };
                Frame { x, y, w: lerp(a.from.w, target.w), h: lerp(a.from.h, target.h) }
            }
            None => target,
        }
    }

    /// The frame node `index` shows at `now` (surface coordinates), its
    /// parent's frame origin at `origin`.
    pub fn frame(&self, index: u32, target: Frame, origin: (f32, f32), now: Instant) -> Frame {
        if !self.frames.contains_key(&index) {
            return target;
        }
        let rel = Frame { x: target.x - origin.0, y: target.y - origin.1, ..target };
        let f = self.shown_rel(index, rel, now);
        Frame { x: f.x + origin.0, y: f.y + origin.1, ..f }
    }

    /// An overlay opened: it enters over `duration_ms`.
    pub fn layer_opened(&mut self, owner: &str, duration_ms: f32, now: Instant) {
        if duration_ms > 0.0 {
            self.layers.insert(owner.to_string(), (now, duration_ms));
        }
    }

    /// An open layer's enter progress (`None` = fully in).
    pub fn layer_progress(&self, owner: &str, now: Instant) -> Option<f32> {
        let (start, d) = self.layers.get(owner)?;
        progress(*start, *d, ENTER_EASING, now)
    }

    /// Drop finished animations; whether any still runs.
    pub fn active(&mut self, now: Instant) -> bool {
        self.styles.retain(|_, a| progress(a.start, a.duration_ms, a.easing, now).is_some());
        self.frames.retain(|_, a| progress(a.start, a.duration_ms, a.easing, now).is_some());
        self.layers.retain(|_, (s, d)| progress(*s, *d, ENTER_EASING, now).is_some());
        !(self.styles.is_empty() && self.frames.is_empty() && self.layers.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_style_change_eases_from_what_was_shown() {
        let mut m = Motion::default();
        let t0 = Instant::now();
        let a = PaintStyle { opacity: Some(0.0), ..Default::default() };
        let b = PaintStyle { opacity: Some(1.0), transition: Some(Transition { duration_ms: 100.0, easing: [0.0, 0.0, 1.0, 1.0] }), ..Default::default() };
        m.style_changed(1, &a, &b, t0);
        let mid = m.style(1, &b, t0 + Duration::from_millis(50)).opacity.unwrap();
        assert!((mid - 0.5).abs() < 0.05, "{mid}");
        assert_eq!(m.style(1, &b, t0 + Duration::from_millis(150)), b);
        assert!(m.active(t0 + Duration::from_millis(10)));
        assert!(!m.active(t0 + Duration::from_millis(200)));
        // No transition: a jump.
        let plain = PaintStyle { opacity: Some(1.0), ..Default::default() };
        m.style_changed(2, &a, &plain, t0);
        assert_eq!(m.style(2, &plain, t0), plain);
    }

    #[test]
    fn a_node_entrance_staggers_and_settles() {
        let t0 = Instant::now();
        let e = NodeEntrance {
            started: t0,
            ids: vec!["a".into(), "b".into()],
            from_opacity: 0.0,
            from_translate_y: 6.0,
            duration_ms: 100.0,
            easing: [0.0, 0.0, 1.0, 1.0],
            delays_ms: vec![0.0, 50.0],
        };
        // Before its delay a node holds its `from` look.
        assert_eq!(e.frame("b", t0 + Duration::from_millis(20)), Some((0.0, 6.0)));
        let (o, y) = e.frame("a", t0 + Duration::from_millis(50)).unwrap();
        assert!((o - 0.5).abs() < 0.02 && (y - 3.0).abs() < 0.2, "{o} {y}");
        assert_eq!(e.frame("other", t0), None);
        assert!(e.running(t0 + Duration::from_millis(120)));
        assert!(!e.running(t0 + Duration::from_millis(200)));
    }

    #[test]
    fn frames_and_layers_enter() {
        let mut m = Motion::default();
        let t0 = Instant::now();
        let t = Transition { duration_ms: 100.0, easing: [0.0, 0.0, 1.0, 1.0] };
        m.frame_changed(3, Frame { x: 0.0, y: 0.0, w: 0.0, h: 8.0 }, Frame { x: 0.0, y: 0.0, w: 100.0, h: 8.0 }, t, t0, false);
        let f = m.frame(3, Frame { x: 0.0, y: 0.0, w: 100.0, h: 8.0 }, (0.0, 0.0), t0 + Duration::from_millis(50));
        assert!((f.w - 50.0).abs() < 5.0, "{}", f.w);
        // #EXP-2696: a position tween slides x and y, in the parent's
        // coordinates (the parent moving does not restart it), and a
        // retarget mid-slide starts from the shown frame.
        m.frame_changed(4, Frame { x: 0.0, y: 0.0, w: 40.0, h: 20.0 }, Frame { x: 100.0, y: 10.0, w: 60.0, h: 20.0 }, t, t0, true);
        let f = m.frame(4, Frame { x: 1100.0, y: 510.0, w: 60.0, h: 20.0 }, (1000.0, 500.0), t0 + Duration::from_millis(50));
        assert!((f.x - 1050.0).abs() < 1.0 && (f.y - 505.0).abs() < 1.0 && (f.w - 50.0).abs() < 1.0, "{f:?}");
        let mid = t0 + Duration::from_millis(50);
        m.frame_changed(4, Frame { x: 100.0, y: 10.0, w: 60.0, h: 20.0 }, Frame { x: 0.0, y: 0.0, w: 40.0, h: 20.0 }, t, mid, true);
        let f = m.frame(4, Frame { x: 0.0, y: 0.0, w: 40.0, h: 20.0 }, (0.0, 0.0), mid);
        assert!((f.x - 50.0).abs() < 1.0, "no jump on a retarget: {f:?}");
        m.layer_opened("dlg", 120.0, t0);
        assert!(m.layer_progress("dlg", t0 + Duration::from_millis(60)).is_some());
        assert!(m.layer_progress("dlg", t0 + Duration::from_millis(200)).is_none());
    }
}
