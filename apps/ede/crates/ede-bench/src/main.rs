//! eDE's latency and frame pacing bench (#EXP-2555): how long an input event
//! takes to reach a client and to be on screen, and how evenly frames come,
//! measured against a PRIVATE compositor (never a person's session).
//!
//! Two kinds of runs, both driven through ede-protocol's person input
//! (`Request::Input { bindings: true }`, the path a real keyboard or mouse
//! takes inside the compositor; root token from `XDG_RUNTIME_DIR`):
//!
//! - `pace`, `motion`, `scroll`, `key`: the bench is the client. It maps a
//!   wl_shm toplevel and, per sample, injects one event, waits for it on its
//!   wl_pointer / wl_keyboard, redraws (a full-window shm write + commit)
//!   and waits for the frame callback that follows the compositor's next
//!   frame (`to_present_ms`; eDE sends it right after the frame that
//!   showed the commit was rendered, `backend::frame_done`). Where
//!   wp_presentation is advertised (eDE since #EXP-2568), the commit also
//!   asks for presentation feedback: `to_presented_ms` = input -> the
//!   frame's presentation timestamp (CLOCK_MONOTONIC: udev's vblank,
//!   headless's virtual one), `discarded` counts feedback that was dropped.
//!   `pace` redraws on every callback for `--seconds` and reports the
//!   callback intervals (missed frames = an interval over 1.5 refreshes).
//! - `probe-motion`, `probe-key`, `probe-scroll`: someone else draws (the
//!   shell, Chromium on Xwayland or Wayland). Per sample the bench injects
//!   an event and polls `Capture { since }` on the output until a new frame
//!   was presented (`frame_serial` moves only with a presented frame). The
//!   detecting poll carries a full capture, so its cost (timed again right
//!   after) is taken off: `net_paint_ms` = input -> presented frame.
//!   `--region X,Y,W,H` (output pixels) counts only a presented frame whose
//!   pixels in that rectangle changed (#EXP-2555: an app's spinner or caret
//!   elsewhere never ends a sample). `probe-click` moves to `--at` point i,
//!   presses the left button there and times its release `--hold` ms
//!   (default 80) later.
//!
//! Every sample starts after a random 0..1 refresh pause, so the frame
//! clock's phase is sampled evenly. Output: one summary line per metric on
//! stdout, and with `--json FILE` one JSON object per run appended to FILE.

use std::{
    fs::File,
    os::{
        fd::{AsFd, AsRawFd, FromRawFd},
        unix::fs::FileExt,
    },
    time::{Duration, Instant},
};

use ede_protocol::{CaptureTarget, Client, InputEvent};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface},
    Connection, Dispatch, EventQueue, QueueHandle, WEnum,
};
use wayland_protocols::{
    wp::presentation_time::client::{wp_presentation, wp_presentation_feedback},
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

const APP_ID: &str = "ede-latency-bench";
const REFRESH_MS: f64 = 1000.0 / 60.0;
const KEY_A: u32 = 30;
/// #EDE-290: `probe-click`'s default hold, a person's press-to-release.
/// Timed from the press with the release right after it, a release that
/// came late (the bench preempted under load) found the app drawing a frame
/// for the press alone, which changes nothing: the click looked a frame late.
const CLICK_HOLD_MS: f64 = 80.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Motion,
    Axis,
    Key,
    KeyUp,
}

struct State {
    configured: bool,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keyboard_focus: bool,
    pointer_focus: bool,
    arrivals: Vec<(Kind, Instant)>,
    frames: u64,
    last_done: Option<Instant>,
    busy: Vec<bool>,
    /// #EXP-2568: wp_presentation, the last presented timestamp (CLOCK_MONOTONIC ns)
    /// and how many feedbacks came back discarded.
    presentation: Option<wp_presentation::WpPresentation>,
    presented: Option<u64>,
    discarded: u64,
    /// The draw whose feedback counts (an earlier one's may still arrive).
    draw: u64,
}

/// CLOCK_MONOTONIC now, in ns (wp_presentation's clock in eDE).
fn monotonic_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Safety: a valid out pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

delegate_noop!(State: ignore wp_presentation::WpPresentation);

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, u64> for State {
    fn event(state: &mut Self, _: &wp_presentation_feedback::WpPresentationFeedback, event: wp_presentation_feedback::Event, draw: &u64, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wp_presentation_feedback::Event::Presented { .. } if *draw != state.draw => {}
            wp_presentation_feedback::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, .. } => {
                let secs = ((tv_sec_hi as u64) << 32) | tv_sec_lo as u64;
                state.presented = Some(secs * 1_000_000_000 + tv_nsec as u64);
            }
            wp_presentation_feedback::Event::Discarded => state.discarded += 1,
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore xdg_toplevel::XdgToplevel);

impl Dispatch<wl_buffer::WlBuffer, usize> for State {
    fn event(state: &mut Self, _: &wl_buffer::WlBuffer, event: wl_buffer::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            state.busy[*index] = false;
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(state: &mut Self, surface: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            state.configured = true;
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(state: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let now = Instant::now();
        match event {
            wl_pointer::Event::Enter { .. } => {
                state.pointer_focus = true;
                state.arrivals.push((Kind::Motion, now));
            }
            wl_pointer::Event::Leave { .. } => state.pointer_focus = false,
            wl_pointer::Event::Motion { .. } => state.arrivals.push((Kind::Motion, now)),
            wl_pointer::Event::Axis { .. } => state.arrivals.push((Kind::Axis, now)),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(state: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let now = Instant::now();
        match event {
            wl_keyboard::Event::Enter { .. } => state.keyboard_focus = true,
            wl_keyboard::Event::Leave { .. } => state.keyboard_focus = false,
            wl_keyboard::Event::Key { state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => state.arrivals.push((Kind::Key, now)),
            wl_keyboard::Event::Key { state: WEnum::Value(wl_keyboard::KeyState::Released), .. } => state.arrivals.push((Kind::KeyUp, now)),
            // The keymap's fd closes when the event drops.
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(state: &mut Self, _: &wl_callback::WlCallback, event: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            state.frames += 1;
            state.last_done = Some(Instant::now());
        }
    }
}

/// Dispatches until `cond` holds or `timeout` passes (false then).
fn dispatch_until(queue: &mut EventQueue<State>, state: &mut State, timeout: Duration, cond: impl Fn(&State) -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        queue.dispatch_pending(state).expect("wayland dispatch");
        if cond(state) {
            return true;
        }
        queue.flush().expect("wayland flush");
        let Some(guard) = queue.prepare_read() else { continue };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let mut fds = [libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        // Safety: one valid pollfd.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 1, ms) };
        if n > 0 {
            let _ = guard.read();
        }
    }
}

/// A toplevel of `width` x `height` filled from three shm buffers.
struct Window {
    surface: wl_surface::WlSurface,
    buffers: Vec<wl_buffer::WlBuffer>,
    file: File,
    size: (i32, i32),
    rows: Vec<Vec<u8>>,
    next: usize,
}

impl Window {
    fn new(globals: &wayland_client::globals::GlobalList, qh: &QueueHandle<State>, state: &mut State, size: (i32, i32)) -> Self {
        let compositor: wl_compositor::WlCompositor = globals.bind(qh, 4..=6, ()).expect("wl_compositor");
        let shm: wl_shm::WlShm = globals.bind(qh, 1..=1, ()).expect("wl_shm");
        let wm: xdg_wm_base::XdgWmBase = globals.bind(qh, 1..=6, ()).expect("xdg_wm_base");
        state.seat = Some(globals.bind(qh, 5..=9, ()).expect("wl_seat"));
        state.presentation = globals.bind(qh, 1..=2, ()).ok();
        let surface = compositor.create_surface(qh, ());
        let xdg = wm.get_xdg_surface(&surface, qh, ());
        let toplevel = xdg.get_toplevel(qh, ());
        toplevel.set_app_id(APP_ID.into());
        toplevel.set_title(APP_ID.into());
        surface.commit();
        let (w, h) = size;
        let stride = w * 4;
        let len = (stride * h) as usize;
        // Safety: a fresh memfd we own.
        let fd = unsafe { libc::memfd_create(c"ede-bench".as_ptr(), libc::MFD_CLOEXEC) };
        assert!(fd >= 0, "memfd_create");
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len((len * 3) as u64).expect("shm size");
        let pool = shm.create_pool(file.as_fd(), (len * 3) as i32, qh, ());
        let buffers = (0..3).map(|i| pool.create_buffer((i * len) as i32, w, h, stride, wl_shm::Format::Argb8888, qh, i)).collect();
        state.busy = vec![false; 3];
        // Two colours, a full window of each, written per frame like a
        // client that repaints its whole window.
        let rows = [0xff20_4080u32, 0xff80_4020].iter().map(|c| c.to_le_bytes().repeat(len / 4)).collect();
        Self { surface, buffers, file, size, rows, next: 0 }
    }

    /// Writes the next colour into a free buffer, commits it with a frame
    /// callback; the instant the commit was flushed.
    fn draw(&mut self, conn: &Connection, qh: &QueueHandle<State>, state: &mut State) -> Instant {
        let len = (self.size.0 * 4 * self.size.1) as usize;
        let index = (0..3).map(|k| (self.next + k) % 3).find(|i| !state.busy[*i]).unwrap_or(self.next % 3);
        self.file.write_all_at(&self.rows[self.next % 2], (index * len) as u64).expect("shm write");
        self.next += 1;
        self.surface.attach(Some(&self.buffers[index]), 0, 0);
        self.surface.damage_buffer(0, 0, self.size.0, self.size.1);
        state.draw += 1;
        state.presented = None;
        if let Some(presentation) = &state.presentation {
            presentation.feedback(&self.surface, qh, state.draw);
        }
        self.surface.frame(qh, ());
        self.surface.commit();
        conn.flush().expect("flush");
        Instant::now()
    }
}

#[derive(Default)]
struct Series {
    values: Vec<f64>,
}

impl Series {
    fn push(&mut self, d: Duration) {
        self.values.push(d.as_secs_f64() * 1000.0);
    }

    fn pct(sorted: &[f64], p: f64) -> f64 {
        if sorted.is_empty() {
            return f64::NAN;
        }
        let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
        sorted[rank.min(sorted.len()) - 1]
    }

    fn summary(&self) -> serde_json::Value {
        let mut s = self.values.clone();
        s.sort_by(|a, b| a.total_cmp(b));
        let mean = if s.is_empty() { f64::NAN } else { s.iter().sum::<f64>() / s.len() as f64 };
        let r = |v: f64| (v * 100.0).round() / 100.0;
        serde_json::json!({
            "n": s.len(),
            "p50": r(Self::pct(&s, 50.0)),
            "p95": r(Self::pct(&s, 95.0)),
            "p99": r(Self::pct(&s, 99.0)),
            "max": r(s.last().copied().unwrap_or(f64::NAN)),
            "mean": r(mean),
        })
    }
}

/// A tiny xorshift for the per-sample pause (no rand dependency), plus a
/// fixed settle before it (`--settle MS`, #EXP-2567: with one refresh or
/// more every sample starts on an idle output, no frame of the last
/// sample still waiting for its vblank).
struct Jitter(u64, Duration);

impl Jitter {
    fn pause(&mut self) {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let us = (self.0 % (REFRESH_MS * 1000.0) as u64) + 2000;
        std::thread::sleep(self.1 + Duration::from_micros(us));
    }
}

struct Args {
    mode: String,
    samples: usize,
    seconds: f64,
    settle_ms: f64,
    label: String,
    json: Option<String>,
    output: Option<String>,
    points: Vec<(f64, f64)>,
    keys: Vec<u32>,
    region: Option<(usize, usize, usize, usize)>,
    size: (i32, i32),
    /// `probe-click`: how long the button is held before the timed release.
    hold_ms: f64,
}

fn parse() -> Args {
    let mut a = Args { mode: String::new(), samples: 300, seconds: 10.0, settle_ms: 0.0, label: String::new(), json: None, output: None, points: Vec::new(), keys: Vec::new(), region: None, size: (800, 600), hold_ms: CLICK_HOLD_MS };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().unwrap_or_else(|| panic!("{arg} needs a value"));
        match arg.as_str() {
            "--samples" => a.samples = val().parse().expect("--samples N"),
            "--seconds" => a.seconds = val().parse().expect("--seconds S"),
            "--settle" => a.settle_ms = val().parse().expect("--settle MS"),
            "--hold" => a.hold_ms = val().parse().expect("--hold MS"),
            "--label" => a.label = val(),
            "--json" => a.json = Some(val()),
            "--output" => a.output = Some(val()),
            "--at" => {
                let v = val();
                let (x, y) = v.split_once(',').expect("--at X,Y");
                a.points.push((x.parse().expect("x"), y.parse().expect("y")));
            }
            "--key" => a.keys.push(val().parse().expect("--key EVDEV")),
            "--region" => {
                let v: Vec<usize> = val().split(',').map(|n| n.parse().expect("--region X,Y,W,H")).collect();
                assert_eq!(v.len(), 4, "--region X,Y,W,H");
                a.region = Some((v[0], v[1], v[2], v[3]));
            }
            "--size" => {
                let v = val();
                let (w, h) = v.split_once('x').expect("--size WxH");
                a.size = (w.parse().expect("w"), h.parse().expect("h"));
            }
            "-h" | "--help" => {
                println!("usage: ede-latency-bench pace|motion|scroll|key|probe-motion|probe-key|probe-scroll|probe-click [--samples N] [--seconds S] [--settle MS] [--label L] [--json FILE] [--at X,Y]... [--key EVDEV]... [--output NAME] [--size WxH] [--region X,Y,W,H]");
                std::process::exit(0);
            }
            m if a.mode.is_empty() && !m.starts_with('-') => a.mode = m.to_string(),
            other => panic!("unknown argument {other}"),
        }
    }
    assert!(!a.mode.is_empty(), "name a mode (try --help)");
    if a.keys.is_empty() {
        a.keys.push(KEY_A);
    }
    a
}

fn report(args: &Args, metrics: Vec<(&str, &Series)>, extra: serde_json::Value) {
    let mut obj = serde_json::json!({ "mode": args.mode, "label": args.label, "extra": extra });
    for (name, s) in metrics {
        let sum = s.summary();
        println!(
            "{:<14} {:<22} {:<16} n={:<5} p50={:>7.2} p95={:>7.2} p99={:>7.2} max={:>7.2} mean={:>7.2} ms",
            args.label, args.mode, name, sum["n"], sum["p50"].as_f64().unwrap_or(f64::NAN), sum["p95"].as_f64().unwrap_or(f64::NAN), sum["p99"].as_f64().unwrap_or(f64::NAN), sum["max"].as_f64().unwrap_or(f64::NAN), sum["mean"].as_f64().unwrap_or(f64::NAN)
        );
        obj[name] = sum;
    }
    if !extra.is_null() {
        println!("{:<14} {:<22} {}", args.label, args.mode, extra);
    }
    if let Some(path) = &args.json {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).expect("--json file");
        writeln!(f, "{obj}").expect("write json");
    }
}

fn main() {
    let args = parse();
    let mut ipc = Client::connect_env().expect("ede-protocol: the private compositor's root token (XDG_RUNTIME_DIR, WAYLAND_DISPLAY)");
    let mut jitter = Jitter(0x9e37_79b9_7f4a_7c15 ^ std::process::id() as u64, Duration::from_secs_f64(args.settle_ms / 1000.0));
    if args.mode.starts_with("probe-") {
        probe(&args, &mut ipc, &mut jitter);
    } else {
        own_client(&args, &mut ipc, &mut jitter);
    }
}

fn own_client(args: &Args, ipc: &mut Client, jitter: &mut Jitter) {
    let conn = Connection::connect_to_env().expect("WAYLAND_DISPLAY");
    let (globals, mut queue) = registry_queue_init::<State>(&conn).expect("registry");
    let qh = queue.handle();
    let mut state = State { configured: false, seat: None, pointer: None, keyboard: None, keyboard_focus: false, pointer_focus: false, arrivals: Vec::new(), frames: 0, last_done: None, busy: Vec::new(), presentation: None, presented: None, discarded: 0, draw: 0 };
    let mut win = Window::new(&globals, &qh, &mut state, args.size);
    assert!(dispatch_until(&mut queue, &mut state, Duration::from_secs(10), |s| s.configured), "never configured");
    win.draw(&conn, &qh, &mut state);
    let frames = state.frames;
    assert!(dispatch_until(&mut queue, &mut state, Duration::from_secs(10), |s| s.frames > frames), "the first frame never came");
    let w = ipc.windows().expect("windows").into_iter().find(|w| w.app_id.as_deref() == Some(APP_ID)).expect("our window in the list");
    let centre = ((w.x + w.width / 2) as f64, (w.y + w.height / 2) as f64);
    // Pointer on the window, a click for the keyboard focus.
    ipc.input_as_person(InputEvent::PointerMotion { x: centre.0, y: centre.1 }).expect("motion");
    if !state.keyboard_focus {
        let _ = ipc.input_as_person(InputEvent::PointerButton { button: 0x110, pressed: true });
        let _ = ipc.input_as_person(InputEvent::PointerButton { button: 0x110, pressed: false });
    }
    assert!(dispatch_until(&mut queue, &mut state, Duration::from_secs(5), |s| s.pointer_focus && s.keyboard_focus), "no pointer and keyboard focus on the bench window");

    if args.mode == "pace" {
        let mut intervals = Series::default();
        let mut work = Series::default();
        let end = Instant::now() + Duration::from_secs_f64(args.seconds);
        let mut last = state.last_done.unwrap_or_else(Instant::now);
        while Instant::now() < end {
            let frames = state.frames;
            let started = Instant::now();
            win.draw(&conn, &qh, &mut state);
            work.push(started.elapsed());
            if !dispatch_until(&mut queue, &mut state, Duration::from_secs(2), |s| s.frames > frames) {
                panic!("a frame callback never came");
            }
            let done = state.last_done.expect("done");
            intervals.push(done - last);
            last = done;
        }
        let missed = intervals.values.iter().filter(|v| **v > REFRESH_MS * 1.5).count();
        let lost: f64 = intervals.values.iter().map(|v| (v / REFRESH_MS).round() - 1.0).filter(|v| *v > 0.0).sum();
        report(args, vec![("interval_ms", &intervals), ("client_draw_ms", &work)], serde_json::json!({ "missed_intervals": missed, "missed_refreshes": lost, "seconds": args.seconds }));
        return;
    }

    let (kind, events): (Kind, Vec<InputEvent>) = match args.mode.as_str() {
        "motion" => (Kind::Motion, vec![InputEvent::PointerMotion { x: centre.0 + 20.0, y: centre.1 }, InputEvent::PointerMotion { x: centre.0 - 20.0, y: centre.1 + 5.0 }]),
        "scroll" => (Kind::Axis, vec![InputEvent::PointerAxis { dx: 0.0, dy: 15.0 }, InputEvent::PointerAxis { dx: 0.0, dy: -15.0 }]),
        "key" => (Kind::Key, vec![InputEvent::Key { key: args.keys[0], pressed: true }]),
        other => panic!("unknown mode {other}"),
    };
    let mut ack = Series::default();
    let mut deliver = Series::default();
    let mut present = Series::default();
    let mut commit_present = Series::default();
    let mut presented = Series::default();
    let mut lost = 0;
    for i in 0..args.samples {
        jitter.pause();
        // Drain whatever came in the pause (a late callback, a release).
        let _ = dispatch_until(&mut queue, &mut state, Duration::ZERO, |_| false);
        state.arrivals.clear();
        let frames = state.frames;
        let t0 = Instant::now();
        let t0_ns = monotonic_ns();
        ipc.input_as_person(events[i % events.len()].clone()).expect("inject");
        ack.push(t0.elapsed());
        if !dispatch_until(&mut queue, &mut state, Duration::from_secs(1), |s| s.arrivals.iter().any(|(k, _)| *k == kind)) {
            lost += 1;
            continue;
        }
        let t1 = state.arrivals.iter().find(|(k, _)| *k == kind).unwrap().1;
        deliver.push(t1 - t0);
        let t2 = win.draw(&conn, &qh, &mut state);
        if !dispatch_until(&mut queue, &mut state, Duration::from_secs(1), |s| s.frames > frames) {
            lost += 1;
            continue;
        }
        let t3 = state.last_done.unwrap();
        present.push(t3 - t0);
        commit_present.push(t3 - t2);
        if state.presentation.is_some() && dispatch_until(&mut queue, &mut state, Duration::from_secs(1), |s| s.presented.is_some()) {
            presented.push(Duration::from_nanos(state.presented.unwrap().saturating_sub(t0_ns)));
        }
        if kind == Kind::Key {
            ipc.input_as_person(InputEvent::Key { key: args.keys[0], pressed: false }).expect("release");
            let _ = dispatch_until(&mut queue, &mut state, Duration::from_secs(1), |s| s.arrivals.iter().any(|(k, _)| *k == Kind::KeyUp));
        }
    }
    report(
        args,
        vec![("inject_ack_ms", &ack), ("to_client_ms", &deliver), ("to_present_ms", &present), ("commit_present_ms", &commit_present), ("to_presented_ms", &presented)],
        serde_json::json!({ "lost": lost, "discarded": state.discarded }),
    );
}

/// Someone else draws: inject, then poll captures until a new frame shows.
/// #EDE-290: the event `probe-click` starts its clock at: the release
/// (apps act on it) after a press `hold_ms` before; with no hold the press,
/// its release sent right after it.
fn click_timed(hold_ms: f64) -> InputEvent {
    InputEvent::PointerButton { button: 0x110, pressed: hold_ms <= 0.0 }
}

fn probe(args: &Args, ipc: &mut Client, jitter: &mut Jitter) {
    let output = match &args.output {
        Some(o) => o.clone(),
        None => ipc.outputs().expect("outputs").first().expect("an output").name.clone(),
    };
    let target = || CaptureTarget::Output { name: output.clone() };
    // What one poll that finds a new frame costs (render + transfer).
    let mut capture = Series::default();
    for _ in 0..10 {
        let t = Instant::now();
        let _ = ipc.capture(target()).expect("capture");
        capture.push(t.elapsed());
    }
    // The rectangle's bytes of a capture (all of it without `--region`).
    let cut = |c: &ede_protocol::Capture| -> Vec<u8> {
        let Some((x, y, w, h)) = args.region else { return Vec::new() };
        let stride = c.info.stride as usize;
        let (x, w) = (x.min(c.info.width as usize), w.min((c.info.width as usize).saturating_sub(x)));
        let rows = y.min(c.info.height as usize)..(y + h).min(c.info.height as usize);
        rows.flat_map(|r| c.pixels[r * stride + x * 4..r * stride + (x + w) * 4].iter().copied()).collect()
    };
    let first = ipc.capture(target()).expect("capture");
    let mut serial = first.info.serial;
    let mut seen = cut(&first);
    let at = |i: usize| args.points[i % args.points.len().max(1)];
    let events: Vec<InputEvent> = match args.mode.as_str() {
        "probe-motion" => {
            assert!(args.points.len() >= 2, "probe-motion needs two --at X,Y (hover targets)");
            (0..args.points.len()).map(|i| InputEvent::PointerMotion { x: at(i).0, y: at(i).1 }).collect()
        }
        "probe-scroll" => {
            if let Some(p) = args.points.first() {
                ipc.input_as_person(InputEvent::PointerMotion { x: p.0, y: p.1 }).expect("motion");
            }
            vec![InputEvent::PointerAxis { dx: 0.0, dy: 30.0 }, InputEvent::PointerAxis { dx: 0.0, dy: -30.0 }]
        }
        "probe-click" => {
            assert!(!args.points.is_empty(), "probe-click needs --at X,Y (click targets)");
            vec![click_timed(args.hold_ms)]
        }
        "probe-key" => {
            if let Some(p) = args.points.first() {
                ipc.input_as_person(InputEvent::PointerMotion { x: p.0, y: p.1 }).expect("motion");
                ipc.input_as_person(InputEvent::PointerButton { button: 0x110, pressed: true }).expect("click");
                ipc.input_as_person(InputEvent::PointerButton { button: 0x110, pressed: false }).expect("click");
            }
            args.keys.iter().map(|k| InputEvent::Key { key: *k, pressed: true }).collect()
        }
        other => panic!("unknown mode {other}"),
    };
    std::thread::sleep(Duration::from_millis(500));
    let mut paint = Series::default();
    let mut net = Series::default();
    let mut polls_n = Series::default();
    let mut lost = 0;
    let mut skipped = 0u64;
    for i in 0..args.samples {
        if args.mode == "probe-click" {
            ipc.input_as_person(InputEvent::PointerMotion { x: at(i).0, y: at(i).1 }).expect("motion");
            if args.hold_ms > 0.0 {
                ipc.input_as_person(InputEvent::PointerButton { button: 0x110, pressed: true }).expect("press");
                std::thread::sleep(Duration::from_secs_f64(args.hold_ms / 1e3));
            }
        }
        jitter.pause();
        // Catch up with frames drawn in the pause (a blinking caret, an
        // animation's tail): only frames after the injection count.
        while let Some(c) = ipc.capture_since(target(), Some(serial)).expect("capture") {
            serial = c.info.serial;
            seen = cut(&c);
        }
        let t0 = Instant::now();
        ipc.input_as_person(events[i % events.len()].clone()).expect("inject");
        // A click is a press and its release (apps act on the release).
        if let InputEvent::PointerButton { button, pressed: true } = events[i % events.len()] {
            ipc.input_as_person(InputEvent::PointerButton { button, pressed: false }).expect("release");
        }
        let mut polls = 0u32;
        let found = loop {
            polls += 1;
            if let Some(c) = ipc.capture_since(target(), Some(serial)).expect("capture") {
                let found = t0.elapsed();
                serial = c.info.serial;
                let now = cut(&c);
                if args.region.is_none() || now != seen {
                    seen = now;
                    break Some(found);
                }
                // A frame, but not one that changed the region.
                skipped += 1;
            }
            if t0.elapsed() > Duration::from_secs(1) {
                break None;
            }
            // A poll is a round trip on the compositor's own thread: leave
            // it room (the poll cost is in the reported numbers anyway).
            std::thread::sleep(Duration::from_micros(250));
        };
        if let InputEvent::Key { key, .. } = events[i % events.len()] {
            ipc.input_as_person(InputEvent::Key { key, pressed: false }).expect("release");
        }
        match found {
            Some(d) => {
                // The detecting poll carried a full capture (render +
                // transfer); one more right after estimates its cost, so
                // `net_paint_ms` = when the frame was presented.
                let t = Instant::now();
                let _ = ipc.capture(target()).expect("capture");
                let cost = t.elapsed();
                net.push(d.saturating_sub(cost));
                paint.push(d);
                polls_n.values.push(polls as f64);
            }
            None => lost += 1,
        }
    }
    report(args, vec![("net_paint_ms", &net), ("to_paint_ms", &paint), ("capture_ms", &capture), ("polls", &polls_n)], serde_json::json!({ "lost": lost, "output": output, "region": args.region, "skipped_frames": skipped }));
}

#[cfg(test)]
mod tests {
    use super::{click_timed, InputEvent, CLICK_HOLD_MS};

    /// #EDE-290: a click is timed from its release, the press held before
    /// it; a release sent right after the press came late under load and
    /// the app drew the press alone first.
    #[test]
    fn a_click_is_timed_from_its_release() {
        assert!(CLICK_HOLD_MS > 0.0);
        assert!(matches!(click_timed(CLICK_HOLD_MS), InputEvent::PointerButton { pressed: false, .. }));
        assert!(matches!(click_timed(0.0), InputEvent::PointerButton { pressed: true, .. }));
    }
}
