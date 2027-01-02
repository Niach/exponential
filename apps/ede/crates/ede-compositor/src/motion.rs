//! Motion (#AOS-32): windows open and close with a short fade and a slight
//! zoom, minimize towards their button in the panel and grow into a tile or
//! the whole work area and back, workspaces slide, the shell's popups grow
//! out of their opener and its overlays fade.
//!
//! Nothing here changes what the desktop *is*: places, focus and input are
//! final the moment the person acts, only the picture on their monitors
//! follows. [`Motion::animate`] compares what an output shows with its last
//! frame; what came or went since gets an animation. What went is drawn from
//! the textures of its last frame (a [`Shown`]), so no closed client is
//! needed for it. Captures ([`crate::backend::capture_elements`]) never come
//! through here, and sealed surfaces (the lock, a polkit or consent prompt)
//! are never moved or faded.

use std::{
    any::Any,
    collections::HashMap,
    ops::Range,
    time::{Duration, Instant},
};

use ede_protocol::WindowId;
use smithay::{
    backend::renderer::{
        element::{
            solid::SolidColorRenderElement,
            surface::{WaylandSurfaceRenderElement, WaylandSurfaceTexture},
            Element, Id, Kind, RenderElement, UnderlyingStorage,
        },
        utils::{CommitCounter, DamageSet, OpaqueRegions},
        Color32F, ContextId, Frame, ImportAll, ImportMem, Renderer, Texture,
    },
    output::Output,
    reexports::wayland_server::backend::ObjectId,
    utils::{user_data::UserDataMap, Buffer, Logical, Physical, Point, Rectangle, Scale, Transform},
};

use crate::{
    backend::OutputElements,
    layout::Tile,
    state::{window_state, Ede},
};

/// `motion` in packages/design-tokens/tokens.json, the times and curves of
/// every platform (this workspace has no theme crate; a test compares them).
mod tokens {
    use super::{Curve, Duration};

    pub const FAST: Duration = Duration::from_millis(120);
    pub const STANDARD: Duration = Duration::from_millis(180);
    pub const EASE_STANDARD: Curve = (0.2, 0.0, 0.0, 1.0);
    pub const EASE_DECELERATE: Curve = (0.0, 0.0, 0.2, 1.0);
    pub const EASE_ACCELERATE: Curve = (0.3, 0.0, 1.0, 1.0);
    pub const POPOVER_FROM: f64 = 0.96;
}

/// Coming: a menu, a window.
const IN: Duration = tokens::STANDARD;
/// Going: quicker, the person is done with it.
const OUT: Duration = tokens::FAST;
/// From one place to another: into and out of the panel, one workspace to
/// the next, into a tile, maximized and back.
const MOVE: Duration = tokens::STANDARD;
/// So long after that an app's own new size belongs to it still.
const ANSWER: Duration = Duration::from_millis(500);
/// How large a window or a popup starts.
const ZOOM: f64 = tokens::POPOVER_FROM;

/// A texture at a place: what the compositor draws itself (a window frame,
/// the recovery screen) and what a moving window is made of.
pub struct Piece<T: Texture> {
    pub id: Id,
    pub context: ContextId<T>,
    pub texture: T,
    pub src: Rectangle<f64, Buffer>,
    pub dst: Rectangle<i32, Physical>,
    pub transform: Transform,
    pub alpha: f32,
}

impl<T: Texture + Clone> Clone for Piece<T> {
    fn clone(&self) -> Self {
        Self { id: self.id.clone(), context: self.context.clone(), texture: self.texture.clone(), src: self.src, dst: self.dst, transform: self.transform, alpha: self.alpha }
    }
}

impl<T: Texture> Element for Piece<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.dst
    }

    fn transform(&self) -> Transform {
        self.transform
    }

    fn damage_since(&self, _scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        // Other content is another element ([`Id`]).
        match commit {
            Some(c) if c == self.current_commit() => DamageSet::default(),
            _ => DamageSet::from_slice(&[Rectangle::from_size(self.dst.size)]),
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl<R, T> RenderElement<R> for Piece<T>
where
    R: Renderer<TextureId = T>,
    T: Texture,
{
    fn draw(&self, frame: &mut R::Frame<'_, '_>, src: Rectangle<f64, Buffer>, dst: Rectangle<i32, Physical>, damage: &[Rectangle<i32, Physical>], opaque: &[Rectangle<i32, Physical>], _cache: Option<&UserDataMap>) -> Result<(), R::Error> {
        if frame.context_id() != self.context {
            return Ok(());
        }
        frame.render_texture_from_to(&self.texture, src, dst, damage, opaque, self.transform, self.alpha)
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

/// What can come and go on an output.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Window(WindowId),
    /// A popup of one of the shell's layers.
    Popup(ObjectId),
    Layer(ObjectId),
}

/// The elements `range` of a scene are `key`'s; `moves` = it may be
/// animated (never a sealed surface, the panel or the wallpaper).
pub struct Mark {
    pub key: Key,
    pub range: Range<usize>,
    pub moves: bool,
    /// Where a popup grows from: its point nearest its opener.
    pub opener: Option<Point<f64, Physical>>,
}

/// Where a window is, on screen or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Shown,
    Minimized,
    /// On another workspace.
    Parked,
}

/// How something comes or goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Effect {
    Fade,
    Zoom,
    /// Out of this point, from this size on.
    Popup(Point<f64, Physical>, f64),
    /// Fading at this size about this point: a popup that closes before it
    /// was all there.
    Held(Point<f64, Physical>, f64),
    /// Towards this place on the output (the window's button).
    Minimize(Rectangle<f64, Physical>),
    /// From or to this side (-1 = left, 1 = right).
    Slide(f64),
}

#[derive(Debug, Clone, Copy)]
struct Anim {
    effect: Effect,
    coming: bool,
    /// How far it was there when the animation began (0..=1): one turned
    /// round half way goes on from where it is.
    from: f64,
    start: Instant,
}

impl Anim {
    /// How much of it is there at `now` (0..=1), `None` = done.
    fn at(&self, now: Instant) -> Option<f64> {
        let (all, curve) = match (self.effect, self.coming) {
            // Both sides of a switch move as one.
            (Effect::Slide(_) | Effect::Minimize(_), _) => (MOVE, tokens::EASE_STANDARD),
            (_, true) => (IN, tokens::EASE_DECELERATE),
            (_, false) => (OUT, tokens::EASE_ACCELERATE),
        };
        let t = now.saturating_duration_since(self.start).as_secs_f64() / all.as_secs_f64();
        if t >= 1.0 {
            return None;
        }
        let eased = ease(curve, t);
        Some(if self.coming { self.from + (1.0 - self.from) * eased } else { self.from * (1.0 - eased) })
    }
}

type Curve = (f64, f64, f64, f64);

/// The standard curve at `t` (0..=1).
pub(crate) fn standard(t: f64) -> f64 {
    ease(tokens::EASE_STANDARD, t)
}

/// CSS' `cubic-bezier` at `t`.
fn ease((x1, y1, x2, y2): Curve, t: f64) -> f64 {
    let bezier = |a: f64, b: f64, s: f64| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if bezier(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier(y1, y2, (low + high) / 2.0)
}

/// What the picture of something does `v` of the way in: moved and scaled
/// about a point of it (`centre`), and how opaque it is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    centre: Point<f64, Physical>,
    shift: Point<f64, Physical>,
    zoom: f64,
    alpha: f32,
}

impl Pose {
    fn of(effect: Effect, v: f64, bounds: Rectangle<f64, Physical>, width: f64) -> Self {
        let centre = bounds.loc + bounds.size.to_point().downscale(2.0);
        let still = Self { centre, shift: Point::default(), zoom: 1.0, alpha: v as f32 };
        match effect {
            Effect::Fade => still,
            Effect::Zoom => Self { zoom: ZOOM + (1.0 - ZOOM) * v, ..still },
            Effect::Popup(opener, size) => Self { centre: opener, zoom: size + (1.0 - size) * v, ..still },
            Effect::Held(opener, size) => Self { centre: opener, zoom: size, ..still },
            Effect::Minimize(button) => {
                let to = button.loc + button.size.to_point().downscale(2.0);
                let small = (button.size.w / bounds.size.w.max(1.0)).min(1.0);
                Self { shift: (to - centre).upscale(1.0 - v), zoom: small + (1.0 - small) * v, alpha: (v * 1.5).min(1.0) as f32, ..still }
            }
            Effect::Slide(side) => Self { shift: (side * width * (1.0 - v), 0.0).into(), alpha: 1.0, ..still },
        }
    }

    fn rect(&self, r: Rectangle<f64, Physical>) -> Rectangle<i32, Physical> {
        let corner = |p: Point<f64, Physical>| self.centre + self.shift + (p - self.centre).upscale(self.zoom);
        // Edges are rounded, not sizes: neighbours stay together.
        let (a, b) = (corner(r.loc).to_i32_round::<i32>(), corner(r.loc + r.size.to_point()).to_i32_round::<i32>());
        Rectangle::from_extremities(a, b)
    }
}

/// A window on its way from one rectangle to another: its new picture over
/// the whole way, the one before fading over it.
#[derive(Debug, Clone, Copy)]
struct Morph {
    /// x, y, width, height: after a turn it may lie beyond what a size takes.
    from: [f64; 4],
    to: Rectangle<f64, Physical>,
    start: Instant,
}

impl Morph {
    fn new(from: Rectangle<f64, Physical>, to: Rectangle<f64, Physical>, start: Instant) -> Self {
        Self { from: sides(from), to, start }
    }

    fn seen(&self, v: f64) -> Rectangle<f64, Physical> {
        let [x, y, w, h] = between(self.from, sides(self.to), v);
        Rectangle::new((x, y).into(), (w.max(0.0), h.max(0.0)).into())
    }

    fn far(&self, now: Instant) -> f64 {
        standard((now.saturating_duration_since(self.start).as_secs_f64() / MOVE.as_secs_f64()).min(1.0))
    }

    /// Where it is seen at `now` and how far it has come, `None` = there.
    fn at(&self, now: Instant) -> Option<(Rectangle<f64, Physical>, f64)> {
        let v = self.far(now);
        (now.saturating_duration_since(self.start) < MOVE).then(|| (self.seen(v), v))
    }

    /// It goes to `to` instead (the app drew its new size only now): from
    /// where it is seen, and there at the same time as before, unless most
    /// of the way is behind it.
    fn turn(&mut self, to: Rectangle<f64, Physical>, now: Instant) {
        let v = self.far(now);
        let here = self.seen(v);
        *self = if v > 0.5 { Self::new(here, to, now) } else { Self { from: between(sides(here), sides(to), -v / (1.0 - v)), to, ..*self } };
    }
}

fn sides(r: Rectangle<f64, Physical>) -> [f64; 4] {
    [r.loc.x, r.loc.y, r.size.w, r.size.h]
}

fn between(a: [f64; 4], b: [f64; 4], v: f64) -> [f64; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * v)
}

/// `r`, a part of a window at `from`, with the window at `to`.
fn carried(r: Rectangle<f64, Physical>, from: Rectangle<f64, Physical>, to: Rectangle<f64, Physical>) -> Rectangle<i32, Physical> {
    let (x, y) = (to.size.w / from.size.w.max(1.0), to.size.h / from.size.h.max(1.0));
    let corner = |p: Point<f64, Physical>| Point::<f64, Physical>::from((to.loc.x + (p.x - from.loc.x) * x, to.loc.y + (p.y - from.loc.y) * y)).to_i32_round::<i32>();
    Rectangle::from_extremities(corner(r.loc), corner(r.loc + r.size.to_point()))
}

/// One element of a picture.
enum Part<T: Texture> {
    Texture(Piece<T>),
    Solid(Rectangle<i32, Physical>, Color32F, f32),
}

/// How something looked in the last frame.
struct Shown<T: Texture> {
    key: Key,
    moves: bool,
    parts: Vec<Part<T>>,
    bounds: Rectangle<f64, Physical>,
    opener: Option<Point<f64, Physical>>,
}

impl<T: Texture + Clone> Shown<T> {
    fn draw<R>(&self, pose: Pose) -> impl Iterator<Item = OutputElements<R>> + '_
    where
        R: Renderer<TextureId = T> + ImportAll + ImportMem,
    {
        self.drawn(move |r| pose.rect(r), pose.alpha)
    }

    fn drawn<'a, R>(&'a self, place: impl Fn(Rectangle<f64, Physical>) -> Rectangle<i32, Physical> + 'a, faded: f32) -> impl Iterator<Item = OutputElements<R>> + 'a
    where
        R: Renderer<TextureId = T> + ImportAll + ImportMem,
    {
        self.parts.iter().map(move |part| match part {
            // A new element each frame: its content may have changed too.
            Part::Texture(p) => OutputElements::Texture(Piece { id: Id::new(), dst: place(p.dst.to_f64()), alpha: p.alpha * faded, ..p.clone() }),
            Part::Solid(rect, colour, alpha) => OutputElements::Solid(SolidColorRenderElement::new(Id::new(), place(rect.to_f64()), CommitCounter::default(), *colour * (alpha * faded), Kind::Unspecified)),
        })
    }
}

fn part<R>(element: &OutputElements<R>, context: &ContextId<R::TextureId>, scale: Scale<f64>) -> Option<Part<R::TextureId>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    match element {
        OutputElements::Texture(piece) => Some(Part::Texture(piece.clone())),
        OutputElements::Solid(s) => Some(Part::Solid(s.geometry(scale), s.color(), 1.0)),
        OutputElements::Surface(s) => {
            let dst = Element::geometry(s, scale);
            Some(match WaylandSurfaceRenderElement::texture(s) {
                WaylandSurfaceTexture::Texture(t) => Part::Texture(Piece { id: Id::new(), context: context.clone(), texture: t.clone(), src: Element::src(s), dst, transform: Element::transform(s), alpha: Element::alpha(s) }),
                WaylandSurfaceTexture::SolidColor(c) => Part::Solid(dst, *c, Element::alpha(s)),
            })
        }
        _ => None,
    }
}

/// One output's last frame.
struct Last<T: Texture> {
    context: ContextId<T>,
    /// Front to back.
    shown: Vec<Shown<T>>,
    /// What has gone and is still seen, each above the last key of its list
    /// that still shows.
    going: Vec<(Shown<T>, Anim, Vec<Key>)>,
    /// What changes its size, with the picture before and where that was.
    morphs: HashMap<Key, (Morph, Shown<T>, Rectangle<f64, Physical>)>,
}

/// How a window stood in the last frame.
#[derive(Debug, Clone, Copy)]
struct Stance {
    tile: Option<Tile>,
    fullscreen: bool,
    /// With its frame.
    rect: Rectangle<f64, Physical>,
    /// Since when it has this tile, while the app may still answer.
    changed: Option<Instant>,
}

/// One output's motion.
#[derive(Default)]
struct Seen {
    coming: HashMap<Key, Anim>,
    places: HashMap<WindowId, Place>,
    stances: HashMap<WindowId, Stance>,
    workspace: usize,
    /// A [`Last`] of the renderer's texture type.
    last: Option<Box<dyn Any>>,
    running: bool,
}

#[derive(Default)]
pub struct Motion {
    /// Only a backend with a person in front of it moves anything (a
    /// headless test's frame is the final one).
    pub live: bool,
    /// Where the panel shows each window's button (global, logical), as the
    /// shell tells ([`ede_protocol::Request::SetWindowButtons`]).
    pub buttons: HashMap<WindowId, Rectangle<i32, Logical>>,
    /// The window a drag pulled off its tile, and when: it is under the
    /// pointer at once.
    pub(crate) pulled: Option<(WindowId, Instant)>,
    outputs: HashMap<String, Seen>,
    /// Per output scale, the edge of the active window (`true`) and the others.
    pub(crate) shadows: std::cell::RefCell<HashMap<(u64, bool), crate::shadow::Shadow>>,
}

impl Motion {
    /// Whether `output`'s last frame was in the middle of something: it
    /// draws another one.
    pub fn running(&self, output: &Output) -> bool {
        self.outputs.get(&output.name()).is_some_and(|s| s.running)
    }
}

impl Ede {
    /// `elements` (`output`'s scene, `marks` over it) with what is on its
    /// way in or out moved and faded.
    pub(crate) fn animate<R>(&mut self, renderer: &mut R, output: &Output, elements: Vec<OutputElements<R>>, marks: Vec<Mark>, now: Instant) -> Vec<OutputElements<R>>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if !self.motion.live || !self.config.effects.animations {
            self.motion.outputs.clear();
            return elements;
        }
        let name = output.name();
        let mut seen = self.motion.outputs.remove(&name).unwrap_or_default();
        let workspace = self.desk.workspaces.active;
        let mut places: HashMap<WindowId, Place> = self.desk.space.elements().map(|w| (crate::ipc::window_id(w), Place::Shown)).collect();
        places.extend(self.desk.workspaces.parked.iter().map(|w| (crate::ipc::window_id(w), Place::Parked)));
        places.extend(self.desk.minimized.iter().map(|w| (crate::ipc::window_id(w), if window_state(w).workspace == workspace { Place::Minimized } else { Place::Parked })));
        let before = std::mem::replace(&mut seen.places, places);
        let left = std::mem::replace(&mut seen.workspace, workspace);
        if self.is_locked() {
            // Nothing of the session is kept behind the lock, and it is all
            // simply there again after it.
            seen.last = None;
            seen.coming.clear();
            seen.stances.clear();
            seen.running = false;
            self.motion.outputs.insert(name, seen);
            return elements;
        }

        let scale = Scale::from(output.current_scale().fractional_scale());
        let geometry = self.desk.space.output_geometry(output).unwrap_or_default();
        let width = geometry.size.to_f64().to_physical(scale).w;
        // Towards the workspace's side: the next one comes from the right.
        let side = if workspace >= left { 1.0 } else { -1.0 };
        let into_panel = |id: &WindowId| {
            self.motion.buttons.get(id).filter(|b| geometry.overlaps(**b)).map(|b| {
                let mut b = b.to_f64();
                b.loc -= geometry.loc.to_f64();
                Effect::Minimize(b.to_physical(scale))
            })
        };

        let context = renderer.context_id();
        let last = seen.last.take().and_then(|l| l.downcast::<Last<R::TextureId>>().ok()).filter(|l| l.context == context);
        // The first frame (or another renderer's): all of it is simply there.
        let first = last.is_none();
        let (was, mut going, mut morphs) = last.map(|l| (l.shown, l.going, l.morphs)).unwrap_or_default();

        let mut stances: HashMap<WindowId, Stance> = HashMap::new();
        for w in self.desk.space.elements() {
            let Some(mut rect) = self.framed_geometry(w) else { continue };
            rect.loc -= geometry.loc;
            let (id, state) = (crate::ipc::window_id(w), window_state(w));
            stances.insert(id, Stance { tile: state.tile, fullscreen: state.fullscreen.is_some(), rect: rect.to_f64().to_physical(scale), changed: None });
        }
        let pulled = |id: &WindowId| self.motion.pulled.as_ref().is_some_and(|(p, at)| p == id && now.saturating_duration_since(*at) < ANSWER);
        let dragging = self.desk.seat.get_pointer().is_some_and(|p| p.is_grabbed());

        // This frame's picture of everything marked.
        let shown: Vec<Shown<R::TextureId>> = marks
            .iter()
            .map(|m| {
                let parts: Vec<_> = elements[m.range.clone()].iter().filter_map(|e| part(e, &context, scale)).collect();
                let bounds = elements[m.range.clone()].iter().map(|e| e.geometry(scale)).reduce(|a, b| a.merge(b)).unwrap_or_default().to_f64();
                Shown { key: m.key.clone(), moves: m.moves, parts, bounds, opener: m.opener }
            })
            .collect();

        // What came.
        for s in &shown {
            if let Some(i) = going.iter().position(|(g, ..)| g.key == s.key) {
                // Back before it was gone: from where it is now.
                let (_, anim, _) = going.remove(i);
                if let Some(from) = anim.at(now) {
                    let effect = match anim.effect {
                        // What is left of its size, over what is left of the way.
                        Effect::Held(opener, size) if from < 1.0 => Effect::Popup(opener, ((size - from) / (1.0 - from)).clamp(0.0, 1.0)),
                        effect => effect,
                    };
                    seen.coming.insert(s.key.clone(), Anim { effect, coming: true, from, start: now });
                }
                continue;
            }
            if first || !s.moves || was.iter().any(|w| w.key == s.key) {
                continue;
            }
            let effect = match &s.key {
                Key::Window(id) => match before.get(id) {
                    None => Some(Effect::Zoom),
                    Some(Place::Minimized) => Some(into_panel(id).unwrap_or(Effect::Zoom)),
                    Some(Place::Parked) if workspace != left => Some(Effect::Slide(side)),
                    Some(Place::Parked) => Some(Effect::Zoom),
                    // From under a fullscreen window, or another output.
                    Some(Place::Shown) => None,
                },
                Key::Popup(_) => Some(s.opener.map_or(Effect::Fade, |o| Effect::Popup(o, ZOOM))),
                Key::Layer(_) => Some(Effect::Fade),
            };
            if let Some(effect) = effect {
                seen.coming.insert(s.key.clone(), Anim { effect, coming: true, from: 0.0, start: now });
            }
        }

        // What went.
        let fullscreen = self.fullscreen_on(output).is_some();
        let mapped: Vec<ObjectId> = {
            use smithay::reexports::wayland_server::Resource;
            smithay::desktop::layer_map_for_output(output).layers().map(|l| l.wl_surface().id()).collect()
        };
        let mut below: Vec<Key> = Vec::new();
        let mut gone = Vec::new();
        for s in was.into_iter().rev() {
            let key = s.key.clone();
            let here = shown.iter().any(|n| n.key == key);
            if let (true, true, Key::Window(id)) = (here, s.moves, &key) {
                if let (Some(stance), Some(was)) = (stances.get_mut(id), seen.stances.get(id)) {
                    let turned = stance.tile != was.tile && !stance.fullscreen && !was.fullscreen && !pulled(id);
                    stance.changed = if turned { Some(now) } else { was.changed.filter(|at| now.saturating_duration_since(*at) < ANSWER) };
                    if stance.rect != was.rect {
                        if stance.changed.is_none() || (dragging && !turned) || seen.coming.contains_key(&key) {
                            // A drag, or the app's own doing: it is there.
                            morphs.remove(&key);
                        } else if let Some((morph, ..)) = morphs.get_mut(&key) {
                            morph.turn(stance.rect, now);
                        } else {
                            morphs.insert(key.clone(), (Morph::new(was.rect, stance.rect, now), s, was.rect));
                        }
                    }
                }
                below.push(key);
                continue;
            }
            if !here && s.moves {
                let effect = match &key {
                    Key::Window(id) => match seen.places.get(id) {
                        None => Some(Effect::Zoom),
                        Some(Place::Minimized) => Some(into_panel(id).unwrap_or(Effect::Zoom)),
                        Some(Place::Parked) if workspace != left => Some(Effect::Slide(-side)),
                        Some(Place::Parked) => Some(Effect::Zoom),
                        Some(Place::Shown) => None,
                    },
                    // By fading alone, as large as it is now.
                    Key::Popup(_) => (!fullscreen).then(|| match seen.coming.get(&key).and_then(|a| Some((a.effect, a.at(now)?))) {
                        Some((effect @ Effect::Popup(opener, _), v)) => Effect::Held(opener, Pose::of(effect, v, s.bounds, width).zoom),
                        _ => Effect::Fade,
                    }),
                    Key::Layer(id) => (!mapped.contains(id)).then_some(Effect::Fade),
                };
                let from = seen.coming.get(&key).and_then(|a| a.at(now)).unwrap_or(1.0);
                if let Some(effect) = effect {
                    gone.push((s, Anim { effect, coming: false, from, start: now }, below.clone()));
                }
            }
            below.push(key);
        }
        going.extend(gone);
        going.retain(|(_, anim, _)| anim.at(now).is_some());
        seen.coming.retain(|key, anim| anim.at(now).is_some() && shown.iter().any(|s| s.key == *key));
        morphs.retain(|key, (morph, ..)| morph.at(now).is_some() && shown.iter().any(|s| s.key == *key));
        seen.stances = stances;
        seen.running = !going.is_empty() || !seen.coming.is_empty() || !morphs.is_empty();

        // The new list: everything that stands still as it is.
        let out = if !seen.running {
            elements
        } else {
            let mut out = Vec::with_capacity(elements.len());
            let mut at = 0;
            let mut rest = elements.into_iter();
            let ghost = |key: Option<&Key>, out: &mut Vec<OutputElements<R>>| {
                for (s, anim, below) in going.iter().rev() {
                    let above = below.iter().rev().find(|k| shown.iter().any(|n| n.key == **k));
                    if above == key {
                        out.extend(s.draw(Pose::of(anim.effect, anim.at(now).unwrap_or(0.0), s.bounds, width)));
                    }
                }
            };
            for (mark, s) in marks.iter().zip(&shown) {
                out.extend(rest.by_ref().take(mark.range.start - at));
                at = mark.range.end;
                ghost(Some(&s.key), &mut out);
                let own = rest.by_ref().take(mark.range.len());
                match seen.coming.get(&s.key).and_then(|a| Some((a.effect, a.at(now)?))) {
                    Some((effect, v)) => {
                        own.for_each(drop);
                        out.extend(s.draw(Pose::of(effect, v, s.bounds, width)));
                    }
                    None => match morphs.get(&s.key).and_then(|(m, before, old)| Some((m.to, m.at(now)?, before, *old))) {
                        Some((to, (at, v), before, old)) => {
                            own.for_each(drop);
                            out.extend(before.drawn(move |r| carried(r, old, at), 1.0 - v as f32));
                            out.extend(s.drawn(move |r| carried(r, to, at), 1.0));
                        }
                        None => out.extend(own),
                    },
                }
            }
            out.extend(rest);
            ghost(None, &mut out);
            out
        };
        seen.last = Some(Box::new(Last { context, shown, going, morphs }));
        self.motion.outputs.insert(name, seen);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_runs_from_nothing_to_all() {
        for curve in [tokens::EASE_STANDARD, tokens::EASE_DECELERATE, tokens::EASE_ACCELERATE] {
            assert!(ease(curve, 0.0) < 0.001 && ease(curve, 1.0) > 0.999);
            let steps: Vec<f64> = (0..=20).map(|i| ease(curve, i as f64 / 20.0)).collect();
            assert!(steps.windows(2).all(|w| w[0] <= w[1] + 1e-9), "{steps:?}");
        }
        assert!(ease(tokens::EASE_DECELERATE, 0.5) > 0.7, "arrives early and settles");
        assert!(ease(tokens::EASE_ACCELERATE, 0.5) < 0.5, "leaves late");
    }

    #[test]
    fn one_turned_round_goes_on_from_where_it_is() {
        let now = Instant::now();
        let coming = Anim { effect: Effect::Fade, coming: true, from: 0.0, start: now };
        let half = coming.at(now + IN / 3).unwrap();
        assert!(half > 0.1 && half < 0.99, "{half}");
        let going = Anim { effect: Effect::Fade, coming: false, from: half, start: now };
        assert!((going.at(now).unwrap() - half).abs() < 0.001);
        assert!(going.at(now + OUT).is_none());
        assert!(coming.at(now + IN).is_none());
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rectangle<f64, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_window_grows_from_where_it_was_to_where_it_is() {
        let start = Instant::now();
        let (small, large) = (rect(100.0, 50.0, 400.0, 300.0), rect(0.0, 0.0, 1280.0, 760.0));
        let morph = Morph::new(small, large, start);
        assert_eq!(morph.at(start).unwrap().0.to_i32_round::<i32>(), small.to_i32_round());
        let (half, v) = morph.at(start + MOVE / 3).unwrap();
        assert!(v > 0.0 && v < 1.0 && half.size.w > 400.0 && half.size.w < 1280.0, "{half:?}");
        assert!(morph.at(start + MOVE).is_none());
        // Its parts go with it: the title bar stays the top, edge to edge.
        assert_eq!(carried(rect(0.0, 0.0, 1280.0, 36.0), large, large), rect(0.0, 0.0, 1280.0, 36.0).to_i32_round());
        let bar = carried(rect(0.0, 0.0, 1280.0, 38.0), large, small);
        assert_eq!((bar.loc.x, bar.loc.y, bar.size.w, bar.size.h), (100, 50, 400, 15));
    }

    /// The app answers a frame or two later: no jump, and no longer way.
    #[test]
    fn a_late_answer_does_not_jump() {
        let start = Instant::now();
        for (late, ends) in [(MOVE / 12, start + MOVE), (MOVE * 2 / 3, start + MOVE * 2 / 3 + MOVE)] {
            let mut morph = Morph::new(rect(100.0, 50.0, 400.0, 300.0), rect(0.0, 0.0, 400.0, 300.0), start);
            let now = start + late;
            let (before, _) = morph.at(now).unwrap();
            let large = rect(0.0, 0.0, 1280.0, 760.0);
            morph.turn(large, now);
            let (after, _) = morph.at(now).unwrap();
            for (a, b) in [(before.loc.x, after.loc.x), (before.loc.y, after.loc.y), (before.size.w, after.size.w), (before.size.h, after.size.h)] {
                assert!((a - b).abs() < 0.01, "{before:?} {after:?}");
            }
            assert!(morph.at(ends).is_none() && morph.at(ends - Duration::from_millis(1)).is_some());
            let (last, _) = morph.at(ends - Duration::from_millis(1)).unwrap();
            assert!((last.size.w - large.size.w).abs() < 5.0, "{last:?}");
        }
    }

    #[test]
    fn poses_end_where_the_window_is() {
        let bounds = Rectangle::new((100.0, 50.0).into(), (400.0, 300.0).into());
        let button = Rectangle::new((20.0, 700.0).into(), (36.0, 36.0).into());
        let opener = (120.0, 350.0).into();
        for effect in [Effect::Fade, Effect::Zoom, Effect::Popup(opener, ZOOM), Effect::Minimize(button), Effect::Slide(1.0)] {
            let pose = Pose::of(effect, 1.0, bounds, 1000.0);
            assert_eq!(pose.rect(bounds), bounds.to_i32_round(), "{effect:?}");
            assert_eq!(pose.alpha, 1.0, "{effect:?}");
        }
        // A panel menu keeps the edge it opened from.
        let menu = Pose::of(Effect::Popup(opener, ZOOM), 0.0, bounds, 1000.0).rect(bounds);
        assert_eq!((menu.loc.y + menu.size.h, menu.size.w, menu.loc.x), (350, 384, 101));
        let small = Pose::of(Effect::Minimize(button), 0.0, bounds, 1000.0);
        let r = small.rect(bounds);
        assert_eq!((r.loc.x, r.size.w, small.alpha), (20, 36, 0.0), "as wide as its button, on it");
        assert_eq!(Pose::of(Effect::Slide(-1.0), 0.0, bounds, 1000.0).rect(bounds).loc.x, -900);
    }

    /// The same times and curves on every platform.
    #[test]
    fn the_shared_motion_tokens() {
        let all: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/design-tokens/tokens.json")).unwrap();
        let motion = &all["motion"];
        for (name, ours) in [("fast", tokens::FAST), ("standard", tokens::STANDARD)] {
            assert_eq!(motion["duration"][name].as_u64(), Some(ours.as_millis() as u64), "{name}");
        }
        for (name, (x1, y1, x2, y2)) in [("standard", tokens::EASE_STANDARD), ("decelerate", tokens::EASE_DECELERATE), ("accelerate", tokens::EASE_ACCELERATE)] {
            let theirs: Vec<f64> = motion["ease"][name].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            assert_eq!(theirs, [x1, y1, x2, y2], "{name}");
        }
        assert_eq!(motion["scale"]["popoverFrom"].as_f64(), Some(tokens::POPOVER_FROM));
    }
}
