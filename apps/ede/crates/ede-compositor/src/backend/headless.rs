//! Headless: virtual outputs drawn in software (pixman) into memory. No GPU,
//! no display server, so CI can run a real compositor, connect real Wayland
//! clients and look at the pixels.

use std::{
    os::unix::net::UnixStream,
    sync::{mpsc, Arc},
    thread::JoinHandle,
    time::Duration,
};

use smithay::{
    backend::renderer::pixman::PixmanRenderer,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{
            channel::{self, Event as ChannelEvent},
            timer::{TimeoutAction, Timer},
            EventLoop,
        },
        wayland_server::Display,
    },
    utils::Transform,
};

use crate::{
    config::Config,
    state::{ClientState, Ede},
};

pub struct Headless {
    pub renderer: PixmanRenderer,
    pub outputs: Vec<Output>,
}

/// One rendered output: `pixels` are `0xAARRGGBB`, row-major.
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

impl Frame {
    /// The wire's `argb8888`: each pixel's bytes little-endian (B, G, R, A).
    pub fn wire_bytes(&self) -> Vec<u8> {
        #[cfg(target_endian = "little")]
        {
            // Safety: `u32`s are initialised bytes; a `u8` slice over them
            // needs no alignment. Little-endian, they are the wire's bytes.
            unsafe { std::slice::from_raw_parts(self.pixels.as_ptr().cast::<u8>(), self.pixels.len() * 4) }.to_vec()
        }
        #[cfg(not(target_endian = "little"))]
        {
            self.pixels.iter().flat_map(|p| p.to_le_bytes()).collect()
        }
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        self.pixels[(y * self.width + x) as usize]
    }
}

/// The extra modes a headless output offers besides its own size.
pub const VIRTUAL_MODES: [(i32, i32); 3] = [(1024, 768), (1600, 900), (1920, 1080)];

impl Headless {
    /// Adds a virtual output of `size` to the right of the existing ones.
    pub fn add_output(&mut self, state: &mut Ede, name: &str, size: (i32, i32)) -> Output {
        let output = Output::new(
            name.to_string(),
            PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Exponential".into(), model: "Desktop (headless)".into(), serial_number: "Unknown".into() },
        );
        let mode = Mode { size: size.into(), refresh: 60_000 };
        state.announce_output(&output);
        output.change_current_state(Some(mode), Some(Transform::Normal), None, None);
        output.set_preferred(mode);
        // Like a VM's virtual GPU, a few more sizes to switch to (#EDE-65:
        // a VirtualBox window resize is a mode change under the shell).
        for (w, h) in VIRTUAL_MODES {
            if (w, h) != size {
                output.add_mode(Mode { size: (w, h).into(), refresh: 60_000 });
            }
        }
        state.add_output(&output);
        self.outputs.push(output.clone());
        let _ = state.settle_outputs_off();
        output
    }

    /// Unplugs output `index`.
    pub fn remove_output(&mut self, state: &mut Ede, index: usize) {
        let output = self.outputs.remove(index);
        if is_on(state, &output) {
            state.remove_output(&output);
        } else {
            state.forget_off_output(&output);
        }
        // Clients see it go, as they do when a monitor is unplugged.
        state.withdraw_output(&output);
        let _ = state.settle_outputs_off();
    }

    /// A full repaint of output `index`, as the monitor shows it.
    pub fn capture(&mut self, state: &mut Ede, index: usize) -> Result<Frame, String> {
        self.draw(state, index, false)
    }

    /// Output `index` as a screen capture sees it: protected windows black,
    /// a locked session all black.
    pub fn capture_shared(&mut self, state: &mut Ede, index: usize) -> Result<Frame, String> {
        self.draw(state, index, true)
    }

    fn draw(&mut self, state: &mut Ede, index: usize, shared: bool) -> Result<Frame, String> {
        let output = self.outputs.get(index).ok_or("no such output")?.clone();
        super::draw_output(&mut self.renderer, state, &output, shared)
    }
}

/// The headless outputs' refresh (60 Hz), the period of their virtual vblank.
pub const REFRESH: Duration = Duration::from_nanos(16_666_667);

/// #EXP-2567: the headless outputs' frame pacing, udev's semantics on a
/// virtual vblank: [`Pacing::vblank`] at a fixed rate shows every queued
/// frame, then renders each output (as udev's vblank does) and sends the
/// frame callbacks; between vblanks a render hint ([`Ede::render_hint`])
/// renders an output with no frame on the way at once (udev: queues its
/// flip), so new content never waits for the clock's phase. One frame per
/// output per refresh; a clean render shows nothing. #EXP-2568: a frame's
/// presentation feedback is marked presented at the vblank that shows it.
#[derive(Default)]
pub struct Pacing {
    /// Outputs whose frame waits for the next vblank, with the feedback of
    /// the surfaces it drew.
    queued: std::collections::HashMap<String, smithay::desktop::utils::OutputPresentationFeedback>,
    /// Virtual vblanks so far (wp_presentation's `seq`).
    seq: u64,
}

/// One output's render: `Some` = a frame with new content, with its
/// surfaces' presentation feedback ([`super::take_presentation_feedback`]).
pub type Rendered = Option<smithay::desktop::utils::OutputPresentationFeedback>;

fn is_on(state: &Ede, output: &Output) -> bool {
    state.desk.space.outputs().any(|o| o == output)
}

impl Pacing {
    pub fn vblank(&mut self, state: &mut Ede, outputs: &[Output], mut render: impl FnMut(&mut Ede, &Output) -> Rendered) {
        use smithay::{reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind, wayland::presentation::Refresh};
        self.seq += 1;
        let now = super::presentation_now();
        // Dropped feedback (an output gone) is discarded.
        for (_, mut feedback) in std::mem::take(&mut self.queued) {
            feedback.presented(now, Refresh::fixed(REFRESH), self.seq, Kind::Vsync);
        }
        for output in outputs {
            // #AOS-22: switched off, it shows nothing.
            if !is_on(state, output) {
                continue;
            }
            let rendered = render(state, output);
            let presented = rendered.is_some();
            if let Some(feedback) = rendered {
                self.queued.insert(output.name(), feedback);
            }
            super::frame_done(state, output, presented);
        }
    }

    /// The loop turn's end: on a render hint, each output with no frame
    /// queued renders now; a clean render waits for the next vblank.
    pub fn hinted(&mut self, state: &mut Ede, outputs: &[Output], mut render: impl FnMut(&mut Ede, &Output) -> Rendered) {
        if !state.take_render_hint() {
            return;
        }
        for output in outputs {
            if self.queued.contains_key(&output.name()) || !is_on(state, output) {
                continue;
            }
            if let Some(feedback) = render(state, output) {
                self.queued.insert(output.name(), feedback);
                super::frame_done(state, output, true);
            }
        }
    }
}

/// #EXP-2567: calls `vblank` every [`REFRESH`] on fixed deadlines (not
/// re-armed after the work, which ran the clock slow), skipping the
/// deadlines a stalled loop missed.
pub fn insert_vblank_clock(handle: &smithay::reexports::calloop::LoopHandle<'static, Ede>, mut vblank: impl FnMut(&mut Ede) + 'static) -> Result<(), String> {
    let mut due = std::time::Instant::now() + REFRESH;
    handle
        .insert_source(Timer::from_deadline(due), move |_, _, state| {
            vblank(state);
            due = next_deadline(due, std::time::Instant::now());
            TimeoutAction::ToInstant(due)
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The first deadline after `now` on the grid of `due` + n × [`REFRESH`].
pub fn next_deadline(due: std::time::Instant, now: std::time::Instant) -> std::time::Instant {
    let mut next = due + REFRESH;
    if next <= now {
        let behind = now.duration_since(next).as_nanos() / REFRESH.as_nanos() + 1;
        next += REFRESH * behind as u32;
    }
    next
}

/// The headless frame clock: an output's frame counts as presented when
/// its scene changed since its last frame (#EDE-100: a `since` capture of
/// an idle output is unchanged). Paced by [`Pacing`].
pub struct FrameClock {
    renderer: PixmanRenderer,
    trackers: std::collections::HashMap<String, smithay::backend::renderer::damage::OutputDamageTracker>,
    pacing: Pacing,
}

impl FrameClock {
    pub fn new() -> Result<Self, String> {
        Ok(Self { renderer: PixmanRenderer::new().map_err(|e| e.to_string())?, trackers: Default::default(), pacing: Pacing::default() })
    }

    pub fn tick(&mut self, state: &mut Ede, outputs: &[Output]) {
        self.trackers.retain(|name, _| outputs.iter().any(|o| o.name() == *name));
        let Self { renderer, trackers, pacing } = self;
        pacing.vblank(state, outputs, |state, output| Self::render(renderer, trackers, state, output));
    }

    pub fn hinted(&mut self, state: &mut Ede, outputs: &[Output]) {
        let Self { renderer, trackers, pacing } = self;
        pacing.hinted(state, outputs, |state, output| Self::render(renderer, trackers, state, output));
    }

    fn render(renderer: &mut PixmanRenderer, trackers: &mut std::collections::HashMap<String, smithay::backend::renderer::damage::OutputDamageTracker>, state: &mut Ede, output: &Output) -> Rendered {
        let tracker = trackers.entry(output.name()).or_insert_with(|| smithay::backend::renderer::damage::OutputDamageTracker::from_output(output));
        let elements = state.zoom_on(output).show(super::output_elements(state, output, renderer));
        match tracker.damage_output(1, &elements) {
            Ok((Some(damage), states)) if !damage.is_empty() => Some(super::take_presentation_feedback(state, output, &states)),
            _ => None,
        }
    }
}

type Command = Box<dyn FnOnce(&mut Ede, &mut Headless) + Send>;

/// A desk no compositor ever has: what [`Harness::connect_foreign`] is on.
pub const FOREIGN_DESK: crate::desk::DeskId = crate::desk::DeskId::numbered(u32::MAX);

/// A headless compositor on its own thread. Tests talk Wayland to it over
/// [`Harness::connect`] and inspect it through [`Harness::with`].
pub struct Harness {
    tx: channel::Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Harness {
    /// Starts a compositor with one virtual output per entry of `outputs`.
    pub fn start(config: Config, outputs: &[(i32, i32)]) -> Self {
        let (tx, rx) = channel::channel::<Command>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let outputs = outputs.to_vec();
        let thread = std::thread::Builder::new()
            .name("ede-headless".into())
            .spawn(move || {
                let mut event_loop: EventLoop<'static, Ede> = EventLoop::try_new().expect("event loop");
                let display: Display<Ede> = Display::new().expect("display");
                let mut state = Ede::new(display, event_loop.handle(), event_loop.get_signal(), config);
                let mut headless = Headless { renderer: PixmanRenderer::new().expect("pixman"), outputs: Vec::new() };
                for (i, size) in outputs.into_iter().enumerate() {
                    headless.add_output(&mut state, &format!("HEADLESS-{}", i + 1), size);
                }
                let headless = std::rc::Rc::new(std::cell::RefCell::new(headless));

                let h = headless.clone();
                event_loop
                    .handle()
                    .insert_source(rx, move |event, _, state| match event {
                        ChannelEvent::Msg(cmd) => cmd(state, &mut h.borrow_mut()),
                        ChannelEvent::Closed => state.loop_signal.stop(),
                    })
                    .expect("command channel");

                // 60 Hz frame clock: without frame callbacks clients stall.
                let h = headless.clone();
                let clock = std::rc::Rc::new(std::cell::RefCell::new(FrameClock::new().expect("pixman")));
                let c = clock.clone();
                insert_vblank_clock(&event_loop.handle(), move |state| {
                    let outputs = h.borrow().outputs.clone();
                    c.borrow_mut().tick(state, &outputs);
                })
                .expect("frame timer");

                ready_tx.send(()).ok();
                event_loop
                    .run(None, &mut state, |state| {
                        state.typing_aids_prompts();
                        let outputs = headless.borrow().outputs.clone();
                        clock.borrow_mut().hinted(state, &outputs);
                        state.spaces_after_frames();
                        // #EDE-315: every desk's new selection, to the clipboard manager.
                        state.clipboard_announce();
                        let _ = state.display_handle.flush_clients();
                    })
                    .expect("event loop");
            })
            .expect("spawn the compositor thread");
        ready_rx.recv().expect("compositor thread started");
        Self { tx, thread: Some(thread) }
    }

    /// Runs `f` on the compositor thread and returns its result.
    pub fn with<R: Send + 'static>(&self, f: impl FnOnce(&mut Ede) -> R + Send + 'static) -> R {
        self.with_backend(move |state, _| f(state))
    }

    pub fn with_backend<R: Send + 'static>(&self, f: impl FnOnce(&mut Ede, &mut Headless) -> R + Send + 'static) -> R {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Box::new(move |state, headless| {
                tx.send(f(state, headless)).ok();
            }))
            .expect("compositor thread gone");
        rx.recv().expect("compositor thread dropped the command")
    }

    /// A new in-process client connection.
    pub fn connect(&self) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().expect("socketpair");
        self.with(move |state| {
            state.display_handle.insert_client(theirs, Arc::new(ClientState::default())).expect("insert client");
        });
        ours
    }

    /// A new in-process client connection that belongs to [`FOREIGN_DESK`],
    /// not to the person: it sees none of the person's globals (#EDE-125).
    pub fn connect_foreign(&self) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().expect("socketpair");
        self.with(move |state| {
            let client = ClientState { desk: FOREIGN_DESK, ..Default::default() };
            state.display_handle.insert_client(theirs, Arc::new(client)).expect("insert client");
        });
        ours
    }

    /// #EDE-172 (P3): a new in-process client connection of the person
    /// taken for an installed input method: it sees the virtual keyboard
    /// and input-method managers (a real one is known by its file,
    /// [`crate::InputMethods`]).
    pub fn connect_input_method(&self) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().expect("socketpair");
        self.with(move |state| {
            let client = ClientState { input_method: true, ..Default::default() };
            state.display_handle.insert_client(theirs, Arc::new(client)).expect("insert client");
        });
        ours
    }

    /// An `ede-protocol` connection with the root grant (every capability).
    pub fn ipc(&self) -> ede_protocol::Client {
        let (ours, theirs) = UnixStream::pair().expect("socketpair");
        let token = self.with(move |state| {
            state.ipc_insert(theirs);
            state.ipc.root_grant().token
        });
        ede_protocol::Client::over(ours, token).expect("ede-protocol hello")
    }

    /// #EDE-172: a connection holding the root grant from the start (what
    /// `--control-fd` hands over): its hello names no token.
    pub fn root_channel(&self) -> ede_protocol::Client {
        let (ours, theirs) = UnixStream::pair().expect("socketpair");
        assert!(self.with(move |state| state.ipc_insert_root_channel(theirs)), "the root channel");
        ede_protocol::Client::from_fd(ours.into()).expect("ede-protocol hello")
    }

    /// An `ede-protocol` connection with `token`.
    pub fn ipc_with(&self, token: ede_protocol::Token) -> Result<ede_protocol::Client, ede_protocol::Error> {
        let (ours, theirs) = UnixStream::pair().expect("socketpair");
        self.with(move |state| state.ipc_insert(theirs));
        ede_protocol::Client::over(ours, token)
    }

    pub fn capture(&self, output: usize) -> Frame {
        self.with_backend(move |state, headless| headless.capture(state, output)).expect("capture")
    }

    pub fn capture_shared(&self, output: usize) -> Frame {
        self.with_backend(move |state, headless| headless.capture_shared(state, output)).expect("capture")
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.tx.send(Box::new(|state, _| state.loop_signal.stop()));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// #EDE-162, a dev and proof rig: `EDE_HEADLESS_GLES=/dev/dri/renderDN`
/// draws the headless person's outputs every tick on GLES on that render
/// node, as udev draws a monitor (render what changed, then wait for the
/// GPU before the frame counts as shown), and offers the person's clients
/// linux-dmabuf on it. The person's frame times are recorded as udev's are
/// (`EXP_FRAME_STATS=1`), so the cost of agent spaces to the person can be
/// measured without a display or a seat. Not a mode for people.
#[cfg(feature = "gpu")]
pub struct GlesClock {
    renderer: smithay::backend::renderer::gles::GlesRenderer,
    /// Per output: its buffer, damage tracker, buffer age and size.
    targets: std::collections::HashMap<String, (smithay::backend::renderer::gles::GlesRenderbuffer, smithay::backend::renderer::damage::OutputDamageTracker, usize, (i32, i32))>,
    pacing: Pacing,
}

#[cfg(feature = "gpu")]
impl GlesClock {
    /// The rig on `node`, installed on `state`: the person's dmabuf global
    /// and importer, and captures of the person's outputs on it.
    pub fn start(node: &std::path::Path, state: &mut Ede) -> Result<std::rc::Rc<std::cell::RefCell<GlesClock>>, String> {
        use smithay::{
            backend::renderer::{gles::GlesRenderer, ImportDma},
            wayland::dmabuf::DmabufFeedbackBuilder,
        };
        let context = crate::spaces::frames::gpu::open_context(node)?;
        // Safety: the context is ours and used on this thread only.
        let renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| e.to_string())?;
        let formats = renderer.dmabuf_formats();
        let dev = smithay::backend::drm::DrmNode::from_path(node).map_err(|e| e.to_string())?.dev_id();
        let feedback = DmabufFeedbackBuilder::new(dev, formats).build().map_err(|e| e.to_string())?;
        state.dmabuf_state.create_global_with_filter_and_default_feedback::<Ede, _>(&state.display_handle, &feedback, crate::desk::on_person);
        let clock = std::rc::Rc::new(std::cell::RefCell::new(GlesClock { renderer, targets: Default::default(), pacing: Pacing::default() }));
        let importer = clock.clone();
        state.dmabuf_importer = Some(Box::new(move |dmabuf| importer.borrow_mut().renderer.import_dmabuf(dmabuf, None).is_ok()));
        let capturer = clock.clone();
        state.capture_renderer = Some(Box::new(move |state, what| super::capture_on_gles(&mut capturer.borrow_mut().renderer, state, what)));
        // #PERF-24: and lent for the asynchronous ones.
        let lender = clock.clone();
        state.capture_gles = Some(Box::new(move |state, f| {
            f(&mut lender.borrow_mut().renderer, state);
            Ok(())
        }));
        tracing::warn!("EDE_HEADLESS_GLES: the person's headless outputs draw on {} (a measuring rig)", node.display());
        Ok(clock)
    }

    pub fn tick(&mut self, state: &mut Ede, outputs: &[Output]) {
        self.targets.retain(|name, _| outputs.iter().any(|o| o.name() == *name));
        let Self { renderer, targets, pacing } = self;
        pacing.vblank(state, outputs, |state, output| Self::render(renderer, targets, state, output));
    }

    pub fn hinted(&mut self, state: &mut Ede, outputs: &[Output]) {
        let Self { renderer, targets, pacing } = self;
        pacing.hinted(state, outputs, |state, output| Self::render(renderer, targets, state, output));
    }

    #[allow(clippy::type_complexity)]
    fn render(
        renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
        targets: &mut std::collections::HashMap<String, (smithay::backend::renderer::gles::GlesRenderbuffer, smithay::backend::renderer::damage::OutputDamageTracker, usize, (i32, i32))>,
        state: &mut Ede,
        output: &Output,
    ) -> Rendered {
        use smithay::backend::{
            allocator::Fourcc,
            renderer::{damage::OutputDamageTracker, gles::GlesRenderbuffer, Bind, Offscreen},
        };
        let Some(mode) = output.current_mode() else { return None };
        let started = std::time::Instant::now();
        let elements = state.zoom_on(output).show(super::output_elements(state, output, renderer));
        let size = (mode.size.w, mode.size.h);
        if targets.get(&output.name()).is_none_or(|t| t.3 != size) {
            let Ok(buffer) = Offscreen::<GlesRenderbuffer>::create_buffer(renderer, Fourcc::Abgr8888, size.into()) else { return None };
            targets.insert(output.name(), (buffer, OutputDamageTracker::from_output(output), 0, size));
        }
        let (buffer, tracker, age, _) = targets.get_mut(&output.name()).expect("just made");
        let Ok(mut fb) = renderer.bind(buffer) else { return None };
        let presented = match tracker.render_output(renderer, &mut fb, *age, &elements, state.clear_color()) {
            Ok(result) => {
                // As udev: the frame is shown once the GPU finished it.
                let waited = std::time::Instant::now();
                let _ = result.sync.wait();
                if waited.elapsed() > std::time::Duration::from_millis(50) {
                    tracing::warn!("EDE_HEADLESS_GLES: {} waited {:?} for the GPU", output.name(), waited.elapsed());
                }
                result.damage.is_some().then(|| result.states)
            }
            Err(e) => {
                tracing::warn!("EDE_HEADLESS_GLES: {e:?}");
                None
            }
        };
        *age = 1;
        drop(fb);
        let states = presented?;
        ede_observability::record_frame(&output.name(), started.elapsed());
        Some(super::take_presentation_feedback(state, output, &states))
    }
}

#[cfg(test)]
mod tests {
    use super::{next_deadline, REFRESH};
    use std::time::{Duration, Instant};

    /// #EXP-2567: the clock keeps its grid whatever the work took (it ran
    /// at ~57 Hz re-armed after it) and skips the vblanks a stall missed.
    #[test]
    fn the_vblank_clock_keeps_a_fixed_grid() {
        let t0 = Instant::now();
        assert_eq!(next_deadline(t0, t0 + Duration::from_millis(3)), t0 + REFRESH, "work within the refresh: the next grid point");
        assert_eq!(next_deadline(t0, t0 + REFRESH), t0 + REFRESH * 2, "a deadline that already passed is skipped");
        assert_eq!(next_deadline(t0, t0 + Duration::from_millis(100)), t0 + REFRESH * 6, "a 100 ms stall: the first grid point after it");
    }
}
