//! #EDE-162 headless: a space's clock asks whether its scene changed with
//! no renderer (nothing is imported, so a GPU client's buffers count as a
//! software client's do). Its serial moves with what the space shows and
//! with nothing else.

mod common;

use std::{os::unix::net::UnixStream, time::Duration};

use common::{
    space::{start_with_spaces, wait_for},
    Session,
};
use ede_compositor::{backend::headless::Harness, desk::DeskId};
use ede_protocol::SessionId;

const RED: u32 = 0xffff_0000;
const GREEN: u32 = 0xff00_ff00;
const BLUE: u32 = 0xff00_00ff;
const BLACK: u32 = 0xff00_0000;

/// A 640x480 space and a client of it.
fn space_with_a_client(h: &Harness) -> (DeskId, Session) {
    let (desk, socket) = h.with(|state| {
        let desk = state.create_space(SessionId::new("run-1").unwrap(), 640, 480).expect("a space");
        (desk, state.spaces.get(desk).unwrap().socket())
    });
    (desk, Session::connect(UnixStream::connect(socket).expect("the space's socket")))
}

/// The space's serial once its clock rests.
fn settled(h: &Harness, desk: DeskId) -> u64 {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let (scheduled, serial) = h.with(move |state| state.spaces.get(desk).map(|s| (s.scheduled, s.serial)).unwrap());
        if !scheduled {
            return serial;
        }
        assert!(std::time::Instant::now() < deadline, "the space's clock never rests");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn capture(h: &Harness, desk: DeskId) -> ede_compositor::backend::headless::Frame {
    h.with(move |state| state.capture_space(desk)).expect("a capture")
}

/// New pixels move the serial: a new buffer, a subsurface that maps or
/// moves, a popup. A commit that only asks for the next frame does not.
#[test]
fn a_spaces_serial_moves_with_what_it_shows_only() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let (desk, mut b) = space_with_a_client(&h);
    let window = b.toplevel("b");
    wait_for(&mut b, |b| b.state.toplevels[0].size.0 > 0);
    b.draw_configured(&window, 64, 64, RED);
    let drawn = settled(&h, desk);
    assert!(drawn > 0);

    // An animation that draws nothing new.
    assert!(b.count_frames(&window.surface, Duration::from_millis(400)) > 0);
    assert_eq!(settled(&h, desk), drawn, "frame callbacks alone change nothing");

    // A subsurface shows with its parent's commit, then moves.
    let (_sub, subsurface) = b.subsurface(&window.surface, (10, 10), (20, 20), GREEN);
    let mapped = settled(&h, desk);
    assert!(mapped > drawn, "a mapped subsurface is new pixels");
    assert_eq!(capture(&h, desk).at(15, 15), GREEN);
    subsurface.set_position(100, 100);
    window.surface.commit();
    b.roundtrip();
    let moved = settled(&h, desk);
    assert!(moved > mapped, "a moved subsurface is new pixels");
    let frame = capture(&h, desk);
    assert_eq!((frame.at(15, 15), frame.at(105, 105)), (RED, GREEN));

    // A popup of the window.
    let _popup = b.window_popup(&window, (200, 200), (30, 30), false, BLUE);
    let popped = settled(&h, desk);
    assert!(popped > moved, "a mapped popup is new pixels");
    assert!(capture(&h, desk).pixels.contains(&BLUE));

    // Looking changes nothing either.
    assert_eq!(settled(&h, desk), popped);
}

/// A protected window is black in its space's capture, and its space's
/// serial stands still while it is the only thing that changes: its black
/// box is the same element on every tick (it was a new one each time, so
/// every tick moved the serial and a `since` capture always drew).
#[test]
fn a_protected_window_in_a_space_is_black_and_keeps_its_serial_still() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let (desk, mut b) = space_with_a_client(&h);
    let secret = b.toplevel("vault");
    secret.toplevel.set_app_id("org.keepassxc.KeePassXC".into());
    wait_for(&mut b, |b| b.state.toplevels[0].size.0 > 0);
    b.draw_configured(&secret, 64, 64, RED);
    let drawn = settled(&h, desk);

    assert!(b.count_frames(&secret.surface, Duration::from_millis(400)) > 0);
    assert_eq!(settled(&h, desk), drawn, "a still protected window is no damage");
    let frame = capture(&h, desk);
    assert_eq!(frame.at(320, 240), BLACK);
    assert!(!frame.pixels.contains(&RED), "nothing of the protected window shows");
    assert_eq!(settled(&h, desk), drawn);

    // Its new pixels are not shown, so they are no damage either.
    b.draw_configured(&secret, 64, 64, GREEN);
    assert_eq!(settled(&h, desk), drawn, "what a capture cannot show does not move the serial");
    assert!(!capture(&h, desk).pixels.contains(&GREEN));
}

/// #EDE-310: an empty space is the person's ground, dimmed, with an Idle
/// label, never a black screen; its first window covers it (new pixels),
/// and the ground comes back when the last window goes. With
/// `EDE_IDLE_SHOT=<png>` the idle capture is written there (the picture).
#[test]
fn an_empty_space_shows_the_dimmed_ground_and_its_label() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let (desk, mut b) = space_with_a_client(&h);
    assert!(h.with(move |state| state.space_is_idle(desk)));
    let idle = capture(&h, desk);
    if let Some(path) = std::env::var_os("EDE_IDLE_SHOT") {
        let mut canvas = ede_compositor::text::Canvas::new(idle.width as u32, idle.height as u32);
        for (px, out) in idle.pixels.iter().zip(canvas.data.chunks_exact_mut(4)) {
            out.copy_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8, 255]);
        }
        ede_compositor::fallback::write_png(path.to_str().unwrap(), &canvas).unwrap();
    }
    let grey = |p: u32| (p >> 16) & 0xff;
    let (edge, panel) = (idle.at(2, 2), idle.at(40, 40));
    assert_eq!(edge, 0xff0a_0a0a, "outside the panel: the person's background");
    assert!(grey(panel) > grey(edge) + 8 && grey(panel) < 38, "the dimmed panel: {panel:#x}");
    assert!(!idle.pixels.iter().all(|p| *p & 0x00ff_ffff == 0), "never black");
    // The label, centred: lighter ink than the panel around it.
    let ink = (300..340).flat_map(|x| (230..250).map(move |y| (x, y))).map(|(x, y)| grey(idle.at(x, y))).max().unwrap();
    assert!(ink > 100, "the Idle label shows ({ink})");
    let still = settled(&h, desk);
    assert_eq!(capture(&h, desk).pixels, idle.pixels, "the same ground every time");
    assert_eq!(settled(&h, desk), still, "an unchanged ground is no damage");

    // The first window covers it: new pixels, no ground under it.
    let window = b.toplevel("b");
    wait_for(&mut b, |b| b.state.toplevels[0].size.0 > 0);
    b.draw_configured(&window, 64, 64, RED);
    let drawn = settled(&h, desk);
    assert!(drawn > still);
    assert!(!h.with(move |state| state.space_is_idle(desk)));
    let busy = capture(&h, desk);
    assert_eq!(busy.at(320, 240), RED);
    assert_ne!(busy.at(40, 40), panel, "the ground goes with the first window");

    // The last window goes: the ground is back.
    window.toplevel.destroy();
    window.xdg_surface.destroy();
    window.surface.destroy();
    b.roundtrip();
    wait_for(&mut b, |_| h.with(move |state| state.space_is_idle(desk)));
    assert!(settled(&h, desk) > drawn, "the ground coming back is new pixels");
    assert_eq!(capture(&h, desk).at(40, 40), panel);
}

/// #EDE-369: a space's capture shows the space's own cursor, the built-in
/// arrow with its hotspot (1, 1) under the pointer, once the pointer was
/// moved there; never before. A move of it is new pixels: the serial moves
/// (a `since` capture draws again), a still one moves nothing.
#[test]
fn a_spaces_capture_shows_its_own_cursor_once_its_pointer_moved() {
    const WHITE_ENOUGH: u32 = 0xf0;
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let (desk, mut b) = space_with_a_client(&h);
    let window = b.toplevel("b");
    wait_for(&mut b, |b| b.state.toplevels[0].size.0 > 0);
    b.draw_configured(&window, 64, 64, RED);
    let drawn = settled(&h, desk);
    // Its pointer never moved: no cursor at all.
    assert!(capture(&h, desk).pixels.iter().all(|p| *p == RED), "no cursor before the pointer moved");

    let drive = |x: f64, y: f64| h.with(move |state| state.drive_pointer_motion(desk, (x, y).into(), 0).expect("a driven motion"));
    let white = |p: u32| [p >> 16, p >> 8, p].iter().all(|c| c & 0xff >= WHITE_ENOUGH);
    drive(100.0, 80.0);
    let placed = settled(&h, desk);
    assert!(placed > drawn, "the cursor showing is new pixels");
    let frame = capture(&h, desk);
    // The arrow's outline (white) at the hotspot, its fill (black) inside.
    assert!(white(frame.at(100, 80)), "the arrow's tip under the pointer: {:#x}", frame.at(100, 80));
    assert_eq!(frame.at(104, 89), BLACK, "the arrow's fill");
    assert_eq!(frame.at(98, 78), RED, "nothing above and left of the hotspot");
    assert_eq!(frame.at(300, 300), RED);
    assert_eq!(settled(&h, desk), placed, "a still cursor is no damage");

    drive(300.0, 200.0);
    let moved = settled(&h, desk);
    assert!(moved > placed, "a moved cursor is new pixels");
    let frame = capture(&h, desk);
    assert_eq!((frame.at(100, 80), frame.at(104, 89)), (RED, RED), "nothing left where it was");
    assert!(white(frame.at(300, 200)));
    assert_eq!(frame.at(304, 209), BLACK);
    assert_eq!(settled(&h, desk), moved);
}
