//! Zoom (#AOS-28): the monitor the pointer is on shows its picture larger,
//! around the pointer. The point under the pointer stays where it is, so
//! nothing about input changes: what the person points at is what they see
//! under the pointer, and the monitor's edges are reached by moving there.
//!
//! Only the picture on the person's own monitors: captures
//! ([`crate::backend::capture_elements`]) show the desktop as it is.

use std::time::{Duration, Instant};

use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
        Renderer,
    },
    output::Output,
    utils::{user_data::UserDataMap, Buffer, Physical, Point, Rectangle, Scale, Transform},
};

use crate::{config, state::Ede};

/// One step in or out.
const STEP: Duration = Duration::from_millis(150);
/// As large as it gets.
pub const MAX: f64 = 10.0;

/// How large the picture is now, and on its way to.
#[derive(Debug, Clone, Copy)]
pub struct Zoom {
    from: f64,
    to: f64,
    since: Instant,
    /// What the key that switches it goes back to.
    last: f64,
}

impl Zoom {
    pub fn new(config: &config::Zoom) -> Self {
        let to = if config.enabled { config.factor() } else { 1.0 };
        Self { from: to, to, since: Instant::now(), last: config.factor() }
    }

    /// The factor at `now`.
    fn at(&self, now: Instant) -> f64 {
        let t = now.saturating_duration_since(self.since).as_secs_f64() / STEP.as_secs_f64();
        if t >= 1.0 {
            return self.to;
        }
        // Each step looks as large as the one before it.
        self.from * (self.to / self.from).powf(crate::motion::standard(t))
    }

    fn go(&mut self, to: f64, animated: bool, now: Instant) {
        let to = to.clamp(1.0, MAX);
        self.from = if animated { self.at(now) } else { to };
        self.to = to;
        self.since = now;
        if to > 1.0 {
            self.last = to;
        }
    }
}

/// The next factor in (`true`) or out: halves up to 4, then whole ones.
fn step(from: f64, closer: bool) -> f64 {
    let by = if from < 4.0 || (from <= 4.0 && !closer) { 0.5 } else { 1.0 };
    ((if closer { from + by } else { from - by }) / 0.5).round() * 0.5
}

/// What the zoom keys do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Toggle,
    In,
    Out,
}

impl Ede {
    pub(crate) fn zoom_key(&mut self, key: Key) {
        let to = match key {
            Key::Toggle if self.zoom.to > 1.0 => 1.0,
            Key::Toggle => self.zoom.last,
            Key::In => step(self.zoom.to, true),
            Key::Out => step(self.zoom.to, false),
        };
        self.zoom_to(to);
        // #AOS-15: kept as the setting it is; the shell writes it down.
        let to = self.zoom.to;
        let was = self.config.zoom.clone();
        self.config.zoom.enabled = to > 1.0;
        if to > 1.0 {
            self.config.zoom.percent = (to * 100.0).round() as u32;
        }
        if self.config.zoom != was {
            let now = ede_protocol::Magnifier { enabled: self.config.zoom.enabled, percent: self.config.zoom.percent };
            self.emit(ede_protocol::events::MAGNIFIER, serde_json::json!(now));
        }
    }

    /// A config reload: what the person set there, when it changed.
    pub(crate) fn zoom_configured(&mut self, before: &config::Zoom) {
        let set = self.config.zoom.clone();
        if set == *before {
            return;
        }
        self.zoom.last = set.factor();
        self.zoom_to(if set.enabled { set.factor() } else { 1.0 });
    }

    fn zoom_to(&mut self, to: f64) {
        self.zoom.go(to, self.motion.live && self.config.effects.animations, Instant::now());
        self.render_hint = true;
    }

    /// Whether the picture is on its way to another size: another frame.
    pub fn zooming(&self) -> bool {
        self.zoom.at(Instant::now()) != self.zoom.to
    }

    /// How `output` shows its scene: the factor and the point that stays
    /// (its pixels), 1 where the pointer is not.
    pub fn zoom_on(&self, output: &Output) -> View {
        let factor = self.zoom.at(Instant::now());
        let pointer = self.desk.seat.get_pointer().map(|p| p.current_location());
        match (self.desk.space.output_geometry(output), pointer) {
            (Some(geo), Some(pointer)) if factor > 1.0 && geo.to_f64().contains(pointer) => {
                let scale = output.current_scale().fractional_scale();
                View { factor, still: (pointer - geo.loc.to_f64()).to_physical(scale).to_i32_round() }
            }
            _ => View::default(),
        }
    }
}

/// An output's picture `factor` times as large around `still`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub factor: f64,
    pub still: Point<i32, Physical>,
}

impl Default for View {
    fn default() -> Self {
        Self { factor: 1.0, still: Point::default() }
    }
}

impl View {
    /// Edge by edge, so that what touches still touches.
    fn rect(&self, r: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        if self.factor == 1.0 {
            return r;
        }
        let at = |v: i32, still: i32| ((v - still) as f64 * self.factor).round() as i32 + still;
        let (x, y) = (at(r.loc.x, self.still.x), at(r.loc.y, self.still.y));
        let (right, bottom) = (at(r.loc.x + r.size.w, self.still.x), at(r.loc.y + r.size.h, self.still.y));
        Rectangle::new((x, y).into(), (right - x, bottom - y).into())
    }

    pub fn show<E>(self, elements: impl IntoIterator<Item = E>) -> Vec<Zoomed<E>> {
        elements.into_iter().map(|element| Zoomed { element, view: self }).collect()
    }
}

/// An element as a [`View`] shows it.
pub struct Zoomed<E> {
    element: E,
    view: View,
}

impl<E: Element> Zoomed<E> {
    /// A part of the element (relative to it), at least (`grow` = 1) or at
    /// most (-1) as large as it is drawn.
    fn part(&self, scale: Scale<f64>, r: Rectangle<i32, Physical>, grow: i32) -> Rectangle<i32, Physical> {
        if self.view.factor == 1.0 {
            return r;
        }
        let origin = self.element.geometry(scale).loc;
        let mut part = self.view.rect(Rectangle::new(r.loc + origin, r.size));
        part.loc -= self.geometry(scale).loc;
        Rectangle::new((part.loc.x - grow, part.loc.y - grow).into(), ((part.size.w + 2 * grow).max(0), (part.size.h + 2 * grow).max(0)).into())
    }
}

impl<E: Element> Element for Zoomed<E> {
    fn id(&self) -> &Id {
        self.element.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.element.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.element.src()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.view.rect(self.element.geometry(scale))
    }

    fn transform(&self) -> Transform {
        self.element.transform()
    }

    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        // One more pixel: a stretched picture blends with its neighbour.
        self.element.damage_since(scale, commit).into_iter().map(|r| self.part(scale, r, 1)).collect()
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let whole = Rectangle::from_size(self.element.geometry(scale).size);
        // All of it stays all of it; a part of it loses its blended edge.
        self.element.opaque_regions(scale).into_iter().map(|r| self.part(scale, r, if r == whole { 0 } else { -1 })).collect()
    }

    fn alpha(&self) -> f32 {
        self.element.alpha()
    }

    fn kind(&self) -> Kind {
        self.element.kind()
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.element.is_framebuffer_effect()
    }
}

impl<R: Renderer, E: RenderElement<R>> RenderElement<R> for Zoomed<E> {
    fn draw(&self, frame: &mut R::Frame<'_, '_>, src: Rectangle<f64, Buffer>, dst: Rectangle<i32, Physical>, damage: &[Rectangle<i32, Physical>], opaque: &[Rectangle<i32, Physical>], cache: Option<&UserDataMap>) -> Result<(), R::Error> {
        self.element.draw(frame, src, dst, damage, opaque, cache)
    }

    fn underlying_storage(&self, renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        // Enlarged it is always drawn: no display plane is asked to stretch it.
        if self.view.factor != 1.0 {
            return None;
        }
        self.element.underlying_storage(renderer)
    }

    fn capture_framebuffer(&self, frame: &mut R::Frame<'_, '_>, src: Rectangle<f64, Buffer>, dst: Rectangle<i32, Physical>, cache: &UserDataMap) -> Result<(), R::Error> {
        self.element.capture_framebuffer(frame, src, dst, cache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn the_point_under_the_pointer_stays() {
        let view = View { factor: 2.0, still: (100, 50).into() };
        assert_eq!(view.rect(rect(100, 50, 10, 10)), rect(100, 50, 20, 20));
        assert_eq!(view.rect(rect(90, 50, 10, 10)), rect(80, 50, 20, 20));
        // At an edge the picture ends there.
        let corner = View { factor: 3.0, still: (0, 0).into() };
        assert_eq!(corner.rect(rect(0, 0, 640, 480)).loc, (0, 0).into());
        assert_eq!(View::default().rect(rect(7, 8, 9, 10)), rect(7, 8, 9, 10));
    }

    #[test]
    fn neighbours_still_touch() {
        for factor in [1.1, 1.25, 1.5, 2.5, 3.7] {
            let view = View { factor, still: (33, 71).into() };
            for x in 0..200 {
                let (a, b) = (view.rect(rect(x, 0, 7, 5)), view.rect(rect(x + 7, 0, 3, 5)));
                assert_eq!(a.loc.x + a.size.w, b.loc.x, "{factor} at {x}");
            }
        }
    }

    #[test]
    fn steps_go_in_and_out_the_same_way() {
        let mut f = 1.0;
        let mut seen = vec![f];
        for _ in 0..12 {
            f = step(f, true);
            seen.push(f);
        }
        assert_eq!(&seen[..9], &[1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0]);
        for before in seen.iter().rev().skip(1) {
            f = step(f, false);
            assert_eq!(f, *before);
        }
    }

    #[test]
    fn it_keeps_within_its_limits_and_remembers_the_last_size() {
        let now = Instant::now();
        let mut zoom = Zoom::new(&config::Zoom::default());
        assert_eq!((zoom.at(now), zoom.last), (1.0, 2.0));
        zoom.go(50.0, false, now);
        assert_eq!(zoom.at(now), MAX);
        zoom.go(3.0, true, now);
        assert!((zoom.at(now) - MAX).abs() < 1e-9, "from where it was");
        assert_eq!(zoom.at(now + STEP), 3.0);
        zoom.go(0.5, true, now + STEP);
        assert_eq!((zoom.at(now + STEP * 2), zoom.last), (1.0, 3.0));
    }
}
