//! #PERF-24: the person's captures over `ede-protocol` (`Capture { Output }`,
//! `Capture { Window }`) on the backend's GLES renderer, answered when the
//! GPU is done. A capture used to be drawn whole, read back with a
//! blocking map and turned into bytes twice, all on the loop: 13-18 ms a
//! capture idle, up to 78 ms under CPU load, and the shell's previews,
//! the screenshot portal and ePilot poll it (over 100 ms loop stalls in
//! the #EXP-2560 bench). Now:
//!
//! - an output's capture draws into a target kept per output (damage
//!   tracked: only what changed since its last capture is drawn again);
//!   a window's into a target of its own, freed once read;
//! - the readback goes into a pixel-pack buffer, BGRA where the driver
//!   reads it (the wire's bytes as they come), with a fence; the loop
//!   waits on the fence's fd, never in a map, and the caller is answered
//!   then ([`Ede::ipc_reply_later_with`]);
//! - callers of one output at one frame share one pass; a caller while a
//!   pass of its target is on its way gets the next pass;
//! - the screen copy protocols ([`crate::screencopy`]) wait the same way.
//!
//! The same GL steps serve the agent spaces' GPU renderer
//! ([`crate::spaces::frames`]). Without fences (or a backend renderer: the
//! pixman headless backend), captures stay synchronous.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use ede_protocol::{CaptureInfo, ErrorCode, Failure, WindowId};
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::fence::EGLFence,
        renderer::{
            damage::OutputDamageTracker,
            gles::{ffi, Capability, GlesError, GlesRenderer, GlesTexture},
            Bind, Offscreen,
        },
    },
    reexports::calloop::{
        generic::Generic,
        timer::{TimeoutAction, Timer},
        Interest, Mode, PostAction,
    },
    utils::{Buffer, Size, Transform},
};

use super::OutputElements;
use crate::{spaces::scope::Caller, state::Ede};

/// A backend's GLES renderer, lent to `f` (udev's primary GPU, winit's,
/// the headless GLES rig). `Err` = it has none now.
pub type GlesAccess = Box<dyn FnMut(&mut Ede, &mut dyn FnMut(&mut GlesRenderer, &mut Ede)) -> Result<(), String>>;

/// Runs `f` on the backend's GLES renderer; `None` = it has none.
pub(crate) fn with_gles<T>(state: &mut Ede, f: impl FnOnce(&mut GlesRenderer, &mut Ede) -> T) -> Option<Result<T, String>> {
    let mut access = state.capture_gles.take()?;
    let mut f = Some(f);
    let mut out = None;
    let ran = access(state, &mut |renderer, state| {
        if let Some(f) = f.take() {
            out = Some(f(renderer, state));
        }
    });
    state.capture_gles = Some(access);
    Some(ran.and_then(|()| out.ok_or_else(|| "the renderer was not lent".to_string())))
}

/// How long a pass may take before its fence is given up on.
const FENCE_TIMEOUT: Duration = Duration::from_secs(2);
/// The poll of a fence that has no fd (no EGL_ANDROID_native_fence_sync).
const FENCE_POLL: Duration = Duration::from_millis(1);
/// An output target not captured for this long gives its GPU memory back.
const TARGET_IDLE: Duration = Duration::from_secs(30);

/// What a capture is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Output(String),
    Window(WindowId),
}

/// An output's pixels as the wire carries them: little-endian 0xAARRGGBB
/// words, `width * 4` bytes a row, top row first.
pub(crate) struct Shot<'a> {
    pub width: i32,
    pub height: i32,
    pub bytes: &'a [u8],
}

/// Who waits for a pass.
pub(crate) enum Waiter {
    /// A call over ede-protocol.
    Call(Caller),
    /// A screen copy (grim, a recorder): it puts the pixels into its
    /// client's buffer and says so, or says that it failed.
    Copy(Box<dyn FnOnce(Result<Shot<'_>, &str>)>),
}

/// An offscreen target: its texture, a framebuffer on it and the
/// pixel-pack buffer it is read into.
struct Target {
    texture: GlesTexture,
    fbo: u32,
    pbo: u32,
    tracker: OutputDamageTracker,
    size: (i32, i32),
    scale: f64,
    /// 0 = never drawn (a full pass), then 1.
    age: usize,
    /// The background its last pass cleared to (the lock's black is no
    /// element: a change draws it whole).
    clear: [f32; 4],
    used: Instant,
}

/// One pass on its way back, and who waits for it.
struct Flight {
    key: Key,
    fence: EGLFence,
    pbo: u32,
    size: (i32, i32),
    /// The readback came as RGBA: swap to the wire's BGRA.
    swizzle: bool,
    /// The frame serial its pixels show.
    serial: u64,
    waiters: Vec<Waiter>,
    /// A window's target, freed once read.
    own: Option<Target>,
    /// The elements (and the clients' buffers) are held until the GPU read them.
    _elements: Vec<OutputElements<GlesRenderer>>,
}

/// The person's captures on the GPU ([`Ede::readbacks`]).
#[derive(Default)]
pub struct Readbacks {
    /// The renderer the targets are on (its EGL context); another one
    /// (a GPU gone, a new primary) starts over.
    context: Option<usize>,
    /// `None` = not asked yet; `Some(None)` = no fences here (synchronous).
    bgra: Option<Option<bool>>,
    outputs: HashMap<String, Target>,
    flights: HashMap<u64, Flight>,
    /// Callers that came while a pass of their target was on its way.
    queued: Vec<(Key, Waiter)>,
    next: u64,
    sweeping: bool,
    /// Passes answered (tests: the asynchronous path ran).
    pub answered: u64,
}

/// What [`Ede::capture_later`] made of a call.
pub(crate) enum Later {
    /// Answered when the GPU is done.
    Waiting,
    /// No fences on this renderer: capture synchronously.
    Synchronous,
}

impl Ede {
    /// A capture of `key` for `waiters` on the GPU, answered when its fence
    /// fires. The caller checked the target exists and may be captured.
    /// They are taken only by [`Later::Waiting`]: otherwise the caller
    /// still has them to answer.
    pub(crate) fn capture_later(&mut self, key: Key, waiters: &mut Vec<Waiter>) -> Result<Later, Failure> {
        if let Some(flight) = self.readbacks.flights.values_mut().find(|f| f.key == key) {
            if matches!(key, Key::Output(_)) && flight.serial == self.frame_serial {
                flight.waiters.append(waiters);
            } else {
                self.readbacks.queued.extend(waiters.drain(..).map(|w| (key.clone(), w)));
            }
            return Ok(Later::Waiting);
        }
        self.readback_submit(key, waiters)
    }

    /// Draws `key` and starts its readback for `waiters` (taken as in
    /// [`Self::capture_later`]).
    fn readback_submit(&mut self, key: Key, waiters: &mut Vec<Waiter>) -> Result<Later, Failure> {
        let internal = |e: String| Failure::new(ErrorCode::Internal, &e);
        let window = match &key {
            Key::Window(id) => Some(self.any_window_by_id(id)?),
            Key::Output(_) => None,
        };
        let output = match &key {
            Key::Output(name) => Some(self.desk.space.outputs().find(|o| o.name() == *name).cloned().ok_or_else(|| Failure::new(ErrorCode::NotFound, "no such output"))?),
            Key::Window(_) => None,
        };
        let serial = self.frame_serial;
        let mut readbacks = std::mem::take(&mut self.readbacks);
        let submitted = with_gles(self, |renderer, state| -> Result<Option<Flight>, String> {
            let context = renderer.egl_context().get_context_handle() as usize;
            if readbacks.context != Some(context) {
                // The old renderer's names are gone with it.
                readbacks.outputs.clear();
                readbacks.context = Some(context);
                readbacks.bgra = None;
            }
            let bgra = *readbacks.bgra.get_or_insert_with(|| renderer.capabilities().contains(&Capability::Fencing).then(|| reads_bgra(renderer)));
            let Some(bgra) = bgra else { return Ok(None) };
            let mut own: Option<Target> = None;
            let (elements, clear) = match (&output, &window) {
                (Some(output), _) => {
                    let size = super::upright_size(output).ok_or("output has no mode")?;
                    let scale = super::output_scale(output);
                    let name = output.name();
                    if readbacks.outputs.get(&name).is_none_or(|t| t.size != size || t.scale != scale) {
                        if let Some(old) = readbacks.outputs.remove(&name) {
                            free(renderer, old.fbo, old.pbo);
                        }
                        readbacks.outputs.insert(name, target(renderer, size, scale).map_err(|e| e.to_string())?);
                    }
                    (super::capture_elements(state, output, renderer), state.clear_color())
                }
                (None, Some(window)) => {
                    let (size, at) = super::window_capture_place(window);
                    own = Some(target(renderer, size, super::WINDOW_SCALE).map_err(|e| e.to_string())?);
                    (super::window_capture_elements(window, renderer, at), [0.0, 0.0, 0.0, 0.0])
                }
                (None, None) => unreachable!("a key is an output or a window"),
            };
            let target = match &output {
                Some(output) => readbacks.outputs.get_mut(&output.name()).expect("just made"),
                None => own.as_mut().expect("just made"),
            };
            target.used = Instant::now();
            if target.clear != clear {
                target.clear = clear;
                target.age = 0;
            }
            let drawn = (|| -> Result<EGLFence, String> {
                {
                    let mut fb = renderer.bind(&mut target.texture).map_err(|e| e.to_string())?;
                    target.tracker.render_output(renderer, &mut fb, target.age, &elements, clear).map_err(|e| format!("{e:?}"))?;
                }
                target.age = 1;
                start_read(renderer, target.fbo, target.pbo, target.size, bgra).map_err(|e| e.to_string())
            })();
            let (pbo, size) = (target.pbo, target.size);
            let fence = match drawn {
                Ok(fence) => fence,
                Err(e) => {
                    if let Some(own) = own {
                        free(renderer, own.fbo, own.pbo);
                    }
                    return Err(e);
                }
            };
            Ok(Some(Flight { key: key.clone(), fence, pbo, size, swizzle: !bgra, serial, waiters: Vec::new(), own, _elements: elements }))
        });
        self.readbacks = readbacks;
        let mut flight = match submitted {
            None => return Ok(Later::Synchronous),
            Some(Err(e)) | Some(Ok(Err(e))) => {
                self.readback_reset();
                return Err(internal(e));
            }
            Some(Ok(Ok(None))) => return Ok(Later::Synchronous),
            Some(Ok(Ok(Some(flight)))) => flight,
        };
        let id = self.readbacks.next;
        self.readbacks.next += 1;
        let waiting = match flight.fence.export() {
            Ok(fd) => self
                .loop_handle
                .insert_source(Generic::new(fd, Interest::READ, Mode::OneShot), move |_, _, state| {
                    state.readback_done(id);
                    Ok(PostAction::Remove)
                })
                .map(|_| ())
                .map_err(|e| e.to_string()),
            // No fence fd: look again every millisecond.
            Err(_) => self
                .loop_handle
                .insert_source(Timer::from_duration(FENCE_POLL), move |_, _, state| match state.readback_signalled(id) {
                    true => {
                        state.readback_done(id);
                        TimeoutAction::Drop
                    }
                    false => TimeoutAction::ToDuration(FENCE_POLL),
                })
                .map(|_| ())
                .map_err(|e| e.to_string()),
        };
        // A GPU that never answers does not hold the callers: the pass is
        // given up, without reading it (that would wait).
        let deadline = self.loop_handle.insert_source(Timer::from_duration(FENCE_TIMEOUT), move |_, _, state| {
            state.readback_given_up(id);
            TimeoutAction::Drop
        });
        if let Err(e) = waiting.and(deadline.map(|_| ()).map_err(|e| e.to_string())) {
            tracing::warn!("a capture's fence cannot be waited on: {e}");
            return Ok(Later::Synchronous);
        }
        flight.waiters = std::mem::take(waiters);
        self.readbacks.flights.insert(id, flight);
        self.readback_sweep_later();
        Ok(Later::Waiting)
    }

    /// The pass's fence fired (or the pass is gone: nothing to poll for).
    fn readback_signalled(&mut self, id: u64) -> bool {
        let Some(flight) = self.readbacks.flights.get(&id) else { return true };
        flight.fence.client_wait(Some(Duration::ZERO), false).unwrap_or(true)
    }

    /// Pass `id` took [`FENCE_TIMEOUT`]: its callers get an error, every
    /// target draws whole next time.
    fn readback_given_up(&mut self, id: u64) {
        let Some(mut flight) = self.readbacks.flights.remove(&id) else { return };
        tracing::warn!("a capture's fence did not fire within {FENCE_TIMEOUT:?}");
        self.readback_reset();
        self.waiters_fail(std::mem::take(&mut flight.waiters), &Failure::new(ErrorCode::Internal, "the GPU did not answer"));
        self.readback_finished(flight);
    }

    /// The GPU finished pass `id`: its pixels go to everyone who waited.
    fn readback_done(&mut self, id: u64) {
        let Some(mut flight) = self.readbacks.flights.remove(&id) else { return };
        let waiters = std::mem::take(&mut flight.waiters);
        let len = (flight.size.0 * flight.size.1 * 4) as usize;
        let (pbo, swizzle) = (flight.pbo, flight.swizzle);
        let pixels = match with_gles(self, |renderer, _| read(renderer, pbo, len, swizzle).map_err(|e| e.to_string())) {
            Some(Ok(pixels)) => pixels,
            Some(Err(e)) => Err(e),
            None => Err("the renderer is gone".to_string()),
        };
        self.readbacks.answered += 1;
        match pixels {
            Ok(bytes) => {
                let (w, h) = flight.size;
                let info = serde_json::to_value(CaptureInfo { width: w, height: h, stride: w * 4, format: "argb8888".into(), serial: flight.serial, unchanged: false, notice: None }).unwrap();
                let mut callers = Vec::new();
                for waiter in waiters {
                    match waiter {
                        Waiter::Call(caller) => callers.push(caller),
                        Waiter::Copy(copy) => copy(Ok(Shot { width: w, height: h, bytes: &bytes })),
                    }
                }
                let last = callers.len().saturating_sub(1);
                let mut bytes = Some(bytes);
                for (i, caller) in callers.iter().enumerate() {
                    let bytes = if i == last { bytes.take() } else { bytes.clone() };
                    self.ipc_reply_later_with(caller.conn, caller.call, Ok((info.clone(), bytes)));
                }
            }
            Err(e) => {
                tracing::warn!("reading a capture back: {e}");
                self.readback_reset();
                self.waiters_fail(waiters, &Failure::new(ErrorCode::Internal, &e));
            }
        }
        self.readback_finished(flight);
    }

    fn waiters_fail(&mut self, waiters: Vec<Waiter>, failure: &Failure) {
        for waiter in waiters {
            match waiter {
                Waiter::Call(c) => self.ipc_reply_later(c.conn, c.call, Err(failure.clone())),
                Waiter::Copy(copy) => copy(Err(&failure.message)),
            }
        }
    }

    /// Hands `output`'s pixels to `copy`: when the GPU is done where the
    /// backend draws on one, else at once.
    pub(crate) fn copy_output(&mut self, output: &smithay::output::Output, copy: Box<dyn FnOnce(Result<Shot<'_>, &str>)>) {
        let mut waiters = vec![Waiter::Copy(copy)];
        let key = Key::Output(output.name());
        if self.capture_gles.is_some() {
            match self.capture_later(key.clone(), &mut waiters) {
                Ok(Later::Waiting) => return,
                Ok(Later::Synchronous) => {}
                Err(e) => return self.waiters_fail(waiters, &e),
            }
        }
        self.waiters_now(&key, waiters);
    }

    /// Answers `waiters` with synchronous captures of `key`.
    fn waiters_now(&mut self, key: &Key, waiters: Vec<Waiter>) {
        for waiter in waiters {
            match waiter {
                Waiter::Call(c) => {
                    let reply = self.capture_now(key);
                    self.ipc_reply_later_with(c.conn, c.call, reply);
                }
                Waiter::Copy(copy) => match self.frame_now(key) {
                    Ok(frame) => copy(Ok(Shot { width: frame.width, height: frame.height, bytes: &frame.wire_bytes() })),
                    Err(e) => copy(Err(&e.message)),
                },
            }
        }
    }

    /// A pass is over: a window's target is freed, and the callers that
    /// came meanwhile get the next pass of its target.
    fn readback_finished(&mut self, flight: Flight) {
        let Flight { key, own, _elements, .. } = flight;
        // The clients' buffers go back now.
        drop(_elements);
        if let Some(own) = own {
            let _ = with_gles(self, |renderer, _| free(renderer, own.fbo, own.pbo));
        }
        let (next, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.readbacks.queued).into_iter().partition(|(k, _)| *k == key);
        self.readbacks.queued = rest;
        let mut waiters: Vec<Waiter> = next.into_iter().map(|(_, w)| w).collect();
        if waiters.is_empty() {
            return;
        }
        // The window may be gone or protected since.
        if let Key::Window(id) = &key {
            if self.any_window_by_id(id).is_ok_and(|w| !self.may_capture(&w)) {
                return self.waiters_fail(waiters, &Failure::new(ErrorCode::Forbidden, "a protected window is never captured"));
            }
        }
        match self.readback_submit(key.clone(), &mut waiters) {
            Ok(Later::Waiting) => {}
            Ok(Later::Synchronous) => self.waiters_now(&key, waiters),
            Err(e) => self.waiters_fail(waiters, &e),
        }
    }

    /// Every target draws whole next time (a GL error: the GPU may have
    /// lost what it held).
    fn readback_reset(&mut self) {
        for t in self.readbacks.outputs.values_mut() {
            t.age = 0;
        }
    }

    /// Every [`TARGET_IDLE`] while output targets exist: the idle ones and
    /// those of outputs gone give their GPU memory back.
    fn readback_sweep_later(&mut self) {
        if self.readbacks.sweeping {
            return;
        }
        let armed = self.loop_handle.insert_source(Timer::from_duration(TARGET_IDLE), |_, _, state| {
            let live: Vec<String> = state.desk.space.outputs().map(|o| o.name()).collect();
            let busy: Vec<Key> = state.readbacks.flights.values().map(|f| f.key.clone()).collect();
            let gone: Vec<String> = state.readbacks.outputs.iter().filter(|(name, t)| !busy.contains(&Key::Output((*name).clone())) && (!live.contains(name) || t.used.elapsed() >= TARGET_IDLE)).map(|(name, _)| name.clone()).collect();
            let gone: Vec<Target> = gone.iter().filter_map(|name| state.readbacks.outputs.remove(name)).collect();
            if !gone.is_empty() {
                let _ = with_gles(state, |renderer, _| {
                    for t in gone {
                        free(renderer, t.fbo, t.pbo);
                    }
                });
            }
            let again = !state.readbacks.outputs.is_empty();
            state.readbacks.sweeping = again;
            if again {
                TimeoutAction::ToDuration(TARGET_IDLE)
            } else {
                TimeoutAction::Drop
            }
        });
        self.readbacks.sweeping = armed.is_ok();
    }

    /// A synchronous capture of `key`, as the wire carries it.
    pub(crate) fn capture_now(&mut self, key: &Key) -> Result<(serde_json::Value, Option<Vec<u8>>), Failure> {
        let frame = self.frame_now(key)?;
        let info = CaptureInfo { width: frame.width, height: frame.height, stride: frame.width * 4, format: "argb8888".into(), serial: self.frame_serial, unchanged: false, notice: None };
        Ok((serde_json::to_value(info).unwrap(), Some(frame.wire_bytes())))
    }

    fn frame_now(&mut self, key: &Key) -> Result<super::headless::Frame, Failure> {
        match key {
            Key::Output(name) => {
                let output = self.desk.space.outputs().find(|o| o.name() == *name).cloned().ok_or_else(|| Failure::new(ErrorCode::NotFound, "no such output"))?;
                super::capture_output(self, &output)
            }
            Key::Window(id) => {
                let w = self.any_window_by_id(id)?;
                super::capture_window(self, &w)
            }
        }
        .map_err(|e| Failure::new(ErrorCode::Internal, &e))
    }

    /// Tests: the person's captures go through a GLES renderer on Mesa's
    /// software EGL device, as udev's and winit's go through theirs.
    pub fn capture_on_gles_for_tests(&mut self) -> Result<(), String> {
        use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
        let device = EGLDevice::enumerate().map_err(|e| e.to_string())?.find(|d| d.is_software()).ok_or("no software EGL device")?;
        // Safety: the display and context are used on this thread only.
        let display = unsafe { EGLDisplay::new(device) }.map_err(|e| e.to_string())?;
        let context = EGLContext::new(&display).map_err(|e| e.to_string())?;
        let renderer = std::rc::Rc::new(std::cell::RefCell::new(unsafe { GlesRenderer::new(context) }.map_err(|e| e.to_string())?));
        let sync = renderer.clone();
        self.capture_renderer = Some(Box::new(move |state, what| super::capture_on_gles(&mut sync.borrow_mut(), state, what)));
        self.capture_gles = Some(Box::new(move |state, f| {
            f(&mut renderer.borrow_mut(), state);
            Ok(())
        }));
        Ok(())
    }

    /// How many captures came back from the GPU asynchronously.
    pub fn captures_read_back(&self) -> u64 {
        self.readbacks.answered
    }
}

// ---------------------------------------------------------------------------
// The GL steps (shared with the spaces' GPU renderer)
// ---------------------------------------------------------------------------

/// A target of `size` drawn at `scale`.
fn target(renderer: &mut GlesRenderer, size: (i32, i32), scale: f64) -> Result<Target, GlesError> {
    let (texture, fbo, pbo) = pack_target(renderer, size)?;
    Ok(Target { texture, fbo, pbo, tracker: OutputDamageTracker::new(size, scale, Transform::Normal), size, scale, age: 0, clear: [0.0; 4], used: Instant::now() })
}

/// A texture of `size`, a framebuffer on it and a pixel-pack buffer it is
/// read into: `GL_STREAM_READ`, so the driver keeps it in memory the CPU
/// reads fast (smithay's `copy_framebuffer` makes a new `STREAM_DRAW` one
/// per call: write-combined memory on a discrete GPU).
pub(crate) fn pack_target(renderer: &mut GlesRenderer, (w, h): (i32, i32)) -> Result<(GlesTexture, u32, u32), GlesError> {
    let size: Size<i32, Buffer> = (w, h).into();
    let texture = Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, size)?;
    let tex = texture.tex_id();
    let (fbo, pbo) = renderer.with_context(|gl| unsafe {
        let (mut fbo, mut pbo) = (0, 0);
        gl.GenFramebuffers(1, &mut fbo);
        gl.BindFramebuffer(ffi::FRAMEBUFFER, fbo);
        gl.FramebufferTexture2D(ffi::FRAMEBUFFER, ffi::COLOR_ATTACHMENT0, ffi::TEXTURE_2D, tex, 0);
        gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        gl.GenBuffers(1, &mut pbo);
        gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, pbo);
        gl.BufferData(ffi::PIXEL_PACK_BUFFER, (w * h * 4) as isize, std::ptr::null(), ffi::STREAM_READ);
        gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
        (fbo, pbo)
    })?;
    Ok((texture, fbo, pbo))
}

/// Starts reading `fbo` into `pbo`, asynchronously, and fences it. The
/// fence is flushed, or its fd is not exportable and a wait on it may
/// never end.
pub(crate) fn start_read(renderer: &mut GlesRenderer, fbo: u32, pbo: u32, (w, h): (i32, i32), bgra: bool) -> Result<EGLFence, GlesError> {
    let display = renderer.egl_context().display().clone();
    let fence = renderer.with_context(|gl| unsafe {
        gl.BindFramebuffer(ffi::FRAMEBUFFER, fbo);
        gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, pbo);
        gl.PixelStorei(ffi::PACK_ALIGNMENT, 4);
        gl.ReadPixels(0, 0, w, h, if bgra { ffi::BGRA_EXT } else { ffi::RGBA }, ffi::UNSIGNED_BYTE, std::ptr::null_mut());
        gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
        gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        let fence = EGLFence::create(&display);
        gl.Flush();
        fence
    })?;
    fence.map_err(|_| GlesError::FramebufferBindingError)
}

/// The `len` bytes of `pbo` once its fence signalled, as the wire's
/// `argb8888` (B, G, R, A bytes); `swizzle` = they were read as RGBA.
pub(crate) fn read(renderer: &mut GlesRenderer, pbo: u32, len: usize, swizzle: bool) -> Result<Vec<u8>, GlesError> {
    let mut out = renderer
        .with_context(|gl| unsafe {
            gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, pbo);
            let ptr = gl.MapBufferRange(ffi::PIXEL_PACK_BUFFER, 0, len as isize, ffi::MAP_READ_BIT);
            let out = (!ptr.is_null()).then(|| std::slice::from_raw_parts(ptr as *const u8, len).to_vec());
            if !ptr.is_null() {
                gl.UnmapBuffer(ffi::PIXEL_PACK_BUFFER);
            }
            gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
            out
        })?
        .ok_or(GlesError::MappingError)?;
    if swizzle {
        for px in out.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
    }
    Ok(out)
}

/// Deletes a target's framebuffer and pack buffer (its texture goes with
/// smithay's cleanup).
pub(crate) fn free(renderer: &mut GlesRenderer, fbo: u32, pbo: u32) {
    let _ = renderer.with_context(|gl| unsafe {
        gl.DeleteFramebuffers(1, &fbo);
        gl.DeleteBuffers(1, &pbo);
    });
}

/// Whether glReadPixels takes BGRA here (GL_EXT_read_format_bgra).
pub(crate) fn reads_bgra(renderer: &mut GlesRenderer) -> bool {
    renderer
        .with_context(|gl| unsafe {
            let s = gl.GetString(ffi::EXTENSIONS);
            !s.is_null() && std::ffi::CStr::from_ptr(s as *const std::ffi::c_char).to_string_lossy().split_whitespace().any(|e| e == "GL_EXT_read_format_bgra")
        })
        .unwrap_or(false)
}
