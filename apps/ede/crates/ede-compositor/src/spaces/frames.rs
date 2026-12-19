//! #EDE-125: a space's frame clock and its capture. Nothing draws a space
//! per frame: a commit arms one tick, the tick asks the damage tracker
//! whether the scene changed (drawing nothing and importing nothing,
//! [`damage`], #EDE-162), counts that in the space's serial and sends the
//! frame callbacks. An idle space arms nothing. A capture is drawn when it
//! is asked for, in software, on the thread that serves the person's
//! frames: hence the size limit, the slow clock of a space nobody looks
//! at, and the captures' turns after the person's frames ([`queue`]).

mod damage;
pub mod idle;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod net;
pub mod pace;
#[cfg(feature = "gpu")]
mod passes;
mod queue;
mod stats;

pub use queue::{BUDGET, FLOOR, WINDOW};
pub use stats::PROBE;
#[cfg(feature = "gpu")]
pub use passes::IMPORTS_PER_SECOND;

use std::time::{Duration, Instant};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::SolidColorRenderElement,
                surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement},
                AsRenderElements, Id, Kind,
            },
            pixman::PixmanRenderer,
            utils::CommitCounter,
            ImportAll, ImportMem, Renderer,
        },
    },
    desktop::Window,
    input::pointer::{CursorImageAttributes, CursorImageStatus},
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::{protocol::wl_surface::WlSurface, Resource},
    },
    utils::{Logical, Physical, Point, Rectangle, Transform},
    wayland::compositor::with_states,
};

use crate::{
    backend::{cursor_placement, draw_offscreen, headless::Frame, OutputElements},
    desk::DeskId,
    state::Ede,
};

/// What the spaces' clock and captures keep between turns of the loop.
#[derive(Default)]
pub(crate) struct Frames {
    queue: queue::Queue,
    stats: stats::Stats,
    /// What catches a GPU app that fails ([`net`]).
    net: net::Net,
    /// Per space, the surfaces that hold a commit for a tick ([`pace`]).
    pacing: std::collections::HashMap<DeskId, Vec<smithay::reexports::wayland_server::protocol::wl_surface::WlSurface>>,
    /// The spaces' GPU renderer, the spaces captured on it, the passes on
    /// their way back ([`passes`]).
    #[cfg(feature = "gpu")]
    gpu: passes::Gpu,
    #[cfg(feature = "gpu")]
    on_gpu: std::collections::HashMap<DeskId, bool>,
    #[cfg(feature = "gpu")]
    passes: std::collections::HashMap<u64, passes::Pass>,
    #[cfg(feature = "gpu")]
    next_pass: u64,
    #[cfg(feature = "gpu")]
    sweeping: bool,
    /// The spaces' linux-dmabuf global, on the spaces' renderer, and each
    /// client's recent imports (a budget, [`passes`]).
    #[cfg(feature = "gpu")]
    dmabuf: Option<smithay::wayland::dmabuf::DmabufGlobal>,
    #[cfg(feature = "gpu")]
    imports: std::collections::HashMap<smithay::reexports::wayland_server::backend::ClientId, std::collections::VecDeque<Instant>>,
    /// #EDE-369: the arrow a space's cursor shows ([`ARROW`]), once made,
    /// and the id the damage check knows it by.
    arrow: std::sync::OnceLock<MemoryRenderBuffer>,
    arrow_id: std::sync::OnceLock<Id>,
}

/// #EDE-369: a space's default (and named) cursor, the built-in arrow
/// (anvil's, as the person's cursor falls back to): the same pixels on
/// every machine, whatever the person's xcursor theme.
static ARROW: &[u8] = include_bytes!("../../resources/cursor.rgba");
const ARROW_SIZE: (i32, i32) = (64, 64);
const ARROW_HOTSPOT: (f64, f64) = (1.0, 1.0);

/// Where a space's cursor shows, in its output's pixels (scale 1): the top
/// left of its image.
enum SpaceCursor {
    Arrow(Point<i32, Physical>),
    Surface(WlSurface, Point<i32, Physical>),
}

/// Without the `gpu` feature every space draws in software.
#[cfg(not(feature = "gpu"))]
impl Ede {
    pub fn start_space_gpu(&mut self, _safe_mode: bool) {}

    pub fn space_on_gpu(&mut self, _desk: DeskId) -> bool {
        false
    }

    fn space_gpu_busy(&self, _desk: DeskId) -> bool {
        false
    }

    fn space_gpu_capture(&mut self, _desk: DeskId, jobs: Vec<queue::Waiting>) -> Result<Duration, Vec<queue::Waiting>> {
        Err(jobs)
    }

    fn space_offers_gpu_buffers(&self) -> bool {
        false
    }

    pub(crate) fn space_gpu_driver(&self) -> Option<&str> {
        None
    }
}

/// A tick this long after a commit while the space is in use: driven or
/// captured within [`IN_USE`].
pub const FAST: Duration = Duration::from_millis(16);
/// Otherwise: an animation nobody looks at costs a tenth.
pub const SLOW: Duration = Duration::from_millis(100);
pub const IN_USE: Duration = Duration::from_secs(2);

impl Ede {
    /// Space `id` was driven or looked at: its clock runs fast for a while.
    pub(crate) fn space_used(&mut self, id: DeskId) {
        if let Some(space) = self.spaces.get_mut(id) {
            space.last_use = Some(Instant::now());
        }
    }

    /// Arms one tick of space `id`'s clock, unless one is due.
    pub(crate) fn space_schedule(&mut self, id: DeskId) {
        let Some(space) = self.spaces.get_mut(id) else { return };
        if space.scheduled {
            return;
        }
        let after = if space.last_use.is_some_and(|at| at.elapsed() < IN_USE) { FAST } else { SLOW };
        let armed = self.loop_handle.insert_source(Timer::from_duration(after), move |_, _, state| {
            state.space_tick(id);
            TimeoutAction::Drop
        });
        if let Some(space) = self.spaces.get_mut(id) {
            (space.scheduled, space.pace) = (armed.is_ok(), after);
        }
    }

    fn space_tick(&mut self, id: DeskId) {
        let cpu = stats::thread_cpu();
        self.space_tick_inner(id);
        self.spaces.frames.stats.tick(stats::thread_cpu().saturating_sub(cpu));
    }

    fn space_tick_inner(&mut self, id: DeskId) {
        // The space may have closed since the tick was armed.
        let Some(space) = self.spaces.get_mut(id) else { return };
        space.scheduled = false;
        space.ticks += 1;
        // A held commit goes through now, so its frame callbacks go with
        // this tick's (#EDE-162, [`pace`]).
        self.space_pace_tick(id);
        self.space_damage(id);
        let now = self.start_time.elapsed();
        let Some(space) = self.spaces.get_mut(id) else { return };
        let output = space.output.clone();
        // #EXP-2568: a space shows its scene at its tick (no display).
        use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
        let mut feedback = smithay::desktop::utils::OutputPresentationFeedback::new(&output);
        for window in space.desk.space.elements() {
            window.take_presentation_feedback(&mut feedback, |_, _| Some(output.clone()), |_, _| Kind::empty());
            window.send_frame(&output, now, None, |_, _| Some(output.clone()));
        }
        feedback.presented(crate::backend::presentation_now(), smithay::wayland::presentation::Refresh::Unknown, space.ticks, Kind::empty());
        space.desk.space.refresh();
        self.popups.cleanup();
        let _ = self.display_handle.flush_clients();
    }

    /// The loop fired a timer `by` late (`EXP_FRAME_STATS=1`): the delay a
    /// person's vblank would wait behind everything else on this thread.
    pub fn spaces_loop_late(&mut self, by: std::time::Duration) {
        self.spaces.frames.stats.late(by);
    }

    /// Whether space stats are being kept (`EXP_FRAME_STATS=1`).
    pub fn spaces_stats_on(&self) -> bool {
        self.spaces.frames.stats.on
    }

    /// Did space `id`'s scene change since this was last asked? Then its
    /// serial moves. Nothing is drawn, no buffer is imported: a GPU
    /// client's commits count as a software client's do.
    fn space_damage(&mut self, id: DeskId) {
        let elements = self.space_damage_elements(id);
        if let Some(space) = self.spaces.get_mut(id) {
            if matches!(space.tracker.damage_output(1, &elements), Ok((Some(damage), _)) if !damage.is_empty()) {
                space.serial += 1;
            }
        }
    }

    /// Space `id`'s serial, counting what changed up to now.
    pub(crate) fn space_serial(&mut self, id: DeskId) -> Option<u64> {
        self.space_damage(id);
        self.spaces.get(id).map(|s| s.serial)
    }

    /// The spaces' one software renderer, taken out while it is used.
    fn space_renderer(&mut self) -> Option<PixmanRenderer> {
        self.spaces.renderer.take().or_else(|| PixmanRenderer::new().map_err(|e| tracing::warn!("no software renderer for spaces: {e}")).ok())
    }

    /// Space `id` as its output shows it: its windows and their popups on
    /// the configured background, a protected window black, and on top
    /// the space's own cursor once its pointer was moved (#EDE-369). No
    /// lock screen, no layers, no frames, no person's cursor: those are
    /// the person's.
    /// A capture is not use (#EXP-2024: a person watching a space does not
    /// speed it up): the queue marks a space used for its own grant's
    /// captures ([`Self::spaces_after_frames`]).
    pub fn capture_space(&mut self, id: DeskId) -> Result<Frame, String> {
        let size = self.spaces.get(id).and_then(|s| s.output.current_mode()).map(|m| (m.size.w, m.size.h)).ok_or("no such space")?;
        self.space_damage(id);
        let clear = self.space_clear();
        let mut renderer = self.space_renderer().ok_or("no software renderer")?;
        // A space's output is always at scale 1 and its scene is built at 1
        // ([`Self::space_elements`]): the tracker's scale matches (#EDE-113).
        let mut undrawable = None;
        let frame = draw_offscreen(&mut renderer, size, 1.0, clear, |renderer| {
            let (elements, failed) = self.space_elements(id, renderer);
            undrawable = failed;
            elements
        });
        self.spaces.renderer = Some(renderer);
        if let Some(app) = undrawable {
            self.space_undrawable(id, &app);
        }
        frame
    }

    /// What a space clears to: the person's background (the configured
    /// colour their output clears to under the ground).
    pub(crate) fn space_clear(&self) -> [f32; 4] {
        self.config.background_rgba().unwrap_or([0.04, 0.04, 0.04, 1.0])
    }

    /// #EDE-310: an empty space's size, while it has no window: it shows
    /// the dimmed ground ([`idle`]) instead of a black screen.
    fn space_idle(&self, id: DeskId) -> Option<(i32, i32)> {
        let desk = self.try_desk(id)?;
        if desk.space.elements().next().is_some() {
            return None;
        }
        self.spaces.get(id)?.output.current_mode().map(|m| (m.size.w, m.size.h))
    }

    /// Whether space `id` has no window and shows the idle ground.
    pub fn space_is_idle(&self, id: DeskId) -> bool {
        self.space_idle(id).is_some()
    }

    /// Front to back, in the space's output's pixels (scale 1, at (0, 0)).
    /// Also names the first window whose buffers `renderer` could not
    /// draw (#EDE-162): it is a grey placeholder, never blank. An empty
    /// space is the dimmed ground with its label (#EDE-310).
    fn space_elements<R>(&self, id: DeskId, renderer: &mut R) -> (Vec<OutputElements<R>>, Option<String>)
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        let mut elements = Vec::new();
        match self.space_cursor(id) {
            Some(SpaceCursor::Arrow(at)) => {
                let arrow = self.spaces.frames.arrow.get_or_init(|| MemoryRenderBuffer::from_slice(ARROW, Fourcc::Abgr8888, ARROW_SIZE, 1, Transform::Normal, None));
                match MemoryRenderBufferRenderElement::from_buffer(renderer, at.to_f64(), arrow, None, None, None, Kind::Cursor) {
                    Ok(element) => elements.push(OutputElements::Memory(element)),
                    Err(e) => tracing::warn!("a space's cursor cannot be drawn: {e:?}"),
                }
            }
            Some(SpaceCursor::Surface(surface, at)) => {
                let drawn: Vec<WaylandSurfaceRenderElement<R>> = render_elements_from_surface_tree(renderer, &surface, at, 1.0, 1.0, Kind::Cursor);
                elements.extend(drawn.into_iter().map(OutputElements::Surface));
            }
            None => {}
        }
        if let Some(size) = self.space_idle(id) {
            elements.extend(idle::label(renderer, size).map(OutputElements::Texture));
            elements.extend(idle::solids(size, self.space_clear()).into_iter().map(OutputElements::Solid));
            return (elements, None);
        }
        let mut undrawable = None;
        self.space_walk(id, |window, at, protected| {
            if protected {
                elements.push(OutputElements::Solid(protected_black(window, at)));
                return;
            }
            let drawn: Vec<WaylandSurfaceRenderElement<R>> = AsRenderElements::<R>::render_elements(window, renderer, at.to_physical(1), 1.0.into(), 1.0);
            let mut wanted = Vec::new();
            damage::window_damage(window, at.to_physical(1), &mut wanted);
            if drawn.len() < wanted.len() {
                undrawable.get_or_insert_with(|| crate::ipc::window_title(window).1.or(crate::ipc::window_title(window).0).unwrap_or_else(|| "an app".into()));
                elements.push(OutputElements::Solid(placeholder(window, at)));
                return;
            }
            elements.extend(drawn.into_iter().map(OutputElements::Surface));
        });
        (elements, undrawable)
    }

    /// The same scene as [`Self::space_elements`], as the damage tracker
    /// sees it, without a renderer.
    fn space_damage_elements(&self, id: DeskId) -> Vec<damage::SpaceDamage> {
        let mut elements = Vec::new();
        // The arrow never changes: a box of its size stands for it (not
        // opaque, so it hides no damage under it).
        match self.space_cursor(id) {
            Some(SpaceCursor::Arrow(at)) => {
                let id = self.spaces.frames.arrow_id.get_or_init(Id::new).clone();
                let geometry = Rectangle::new(at, ARROW_SIZE.into());
                elements.push(damage::SpaceDamage::Solid(SolidColorRenderElement::new(id, geometry, CommitCounter::default(), [0.0, 0.0, 0.0, 0.5], Kind::Cursor)));
            }
            Some(SpaceCursor::Surface(surface, at)) => damage::surface_tree(&surface, at, 1.0, &mut elements),
            None => {}
        }
        if let Some(size) = self.space_idle(id) {
            // The label never changes: the panel stands for it.
            elements.extend(idle::solids(size, self.space_clear()).into_iter().map(damage::SpaceDamage::Solid));
            return elements;
        }
        self.space_walk(id, |window, at, protected| match protected.then(|| protected_black(window, at)) {
            Some(black) => elements.push(damage::SpaceDamage::Solid(black)),
            None => damage::window_damage(window, at.to_physical(1), &mut elements),
        });
        elements
    }

    /// Space `id`'s own cursor, once its pointer was moved: its seat's
    /// pointer in its output, as its `cursor_status` says (a client's
    /// surface, hidden = none, a named or the default icon = the arrow).
    fn space_cursor(&self, id: DeskId) -> Option<SpaceCursor> {
        let space = self.spaces.get(id).filter(|s| s.pointer_placed)?;
        let pos = space.desk.seat.get_pointer()?.current_location();
        match &space.desk.cursor_status {
            CursorImageStatus::Hidden => None,
            CursorImageStatus::Surface(surface) if !surface.is_alive() => None,
            CursorImageStatus::Surface(surface) => {
                let hotspot = with_states(surface, |s| s.data_map.get::<std::sync::Mutex<CursorImageAttributes>>().map(|a| a.lock().unwrap().hotspot).unwrap_or_default());
                Some(SpaceCursor::Surface(surface.clone(), cursor_placement(pos, hotspot.to_f64(), 1.0).0))
            }
            CursorImageStatus::Named(_) => Some(SpaceCursor::Arrow(cursor_placement(pos, ARROW_HOTSPOT.into(), 1.0).0)),
        }
    }

    /// Space `id`'s windows front to back: `f(window, where its surface
    /// goes, whether it is protected)`.
    fn space_walk(&self, id: DeskId, mut f: impl FnMut(&Window, Point<i32, Logical>, bool)) {
        let Some(desk) = self.try_desk(id) else { return };
        for window in desk.space.elements().rev() {
            let Some(at) = desk.space.element_location(window) else { continue };
            f(window, at - window.geometry().loc, self.is_protected_window(window));
        }
    }
}

/// A window whose buffers cannot be drawn: solid grey over its box, never
/// blank ([`net::PLACEHOLDER`]).
fn placeholder(window: &Window, at: Point<i32, Logical>) -> SolidColorRenderElement {
    let mut bbox = window.bbox();
    bbox.loc += at;
    SolidColorRenderElement::new(damage::protected_id(window), bbox.to_physical(1), CommitCounter::default(), net::PLACEHOLDER, Kind::Unspecified)
}

/// A protected window: solid black over its whole box, with the same id on
/// every call ([`damage::protected_id`]).
fn protected_black(window: &Window, at: Point<i32, Logical>) -> SolidColorRenderElement {
    let mut bbox = window.bbox();
    bbox.loc += at;
    let geometry: Rectangle<i32, Physical> = bbox.to_physical(1);
    SolidColorRenderElement::new(damage::protected_id(window), geometry, CommitCounter::default(), [0.0, 0.0, 0.0, 1.0], Kind::Unspecified)
}
