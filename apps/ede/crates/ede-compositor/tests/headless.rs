//! The compositor end to end, headless: a real Wayland client over a socket,
//! real input calls, and the pixels pixman drew. Runs in CI without a GPU.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, desk::DeskId, layout::Tile, state::window_state, Config};
use smithay::{
    backend::input::{ButtonState, KeyState},
    utils::Rectangle,
};
use wayland_protocols::xdg::shell::client::xdg_toplevel::State as XdgState;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BACKGROUND: u32 = 0xff0a_0a0a;

// evdev codes + 8 = xkb keycodes
const KEY_LEFTALT: u32 = 56 + 8;
const KEY_LEFTMETA: u32 = 125 + 8;
const KEY_F4: u32 = 62 + 8;
// #EDE-243: Cinnamon maximizes with Alt+F10 and unmaximizes with Alt+F5 (Super+Up/Down tile halves).
const KEY_F5: u32 = 63 + 8;
const KEY_F10: u32 = 68 + 8;
const KEY_LEFT: u32 = 105 + 8;
const BTN_LEFT: u32 = 0x110;

fn harness(outputs: &[(i32, i32)]) -> Harness {
    // Compositor warnings (an Xwayland that won't start) show in failures.
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    // Flush with the screen: the IDE look's panel margin (#EDE-48) has its
    // own test below; every other geometry here reads off the output.
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    let h = Harness::start(config, outputs);
    // #EDE-341: these tests start many person Xwaylands in parallel on a
    // shared host where :0 is the system's, which exhausts the one-digit
    // range production confines the person to. Widen it for the test — there
    // is no person to protect and no space guard, so a two-digit display is
    // harmless; the guard rule (one-digit only) is unchanged.
    #[cfg(feature = "xwayland")]
    h.with(|ede| ede.set_person_x_display_max_for_tests(99));
    h
}

/// Window geometries in the space, back to front, with their titles.
fn windows(h: &Harness) -> Vec<(String, Rectangle<i32, smithay::utils::Logical>)> {
    h.with(|ede| {
        ede.desk.space
            .elements()
            .map(|w| {
                let title = smithay::wayland::compositor::with_states(w.toplevel().unwrap().wl_surface(), |s| {
                    s.data_map
                        .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                        .unwrap()
                        .lock()
                        .unwrap()
                        .title
                        .clone()
                        .unwrap_or_default()
                });
                (title, ede.desk.space.element_geometry(w).unwrap())
            })
            .collect()
    })
}

#[track_caller]
fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

fn key(h: &Harness, code: u32, state: KeyState) {
    h.with(move |ede| ede.keyboard_key(code.into(), state, 0));
}

fn chord(h: &Harness, modifier: u32, code: u32) {
    key(h, modifier, KeyState::Pressed);
    key(h, code, KeyState::Pressed);
    key(h, code, KeyState::Released);
    key(h, modifier, KeyState::Released);
}

/// Alt+drag from `from` to `to` in a few steps.
fn alt_drag(h: &Harness, from: (f64, f64), to: (f64, f64)) {
    key(h, KEY_LEFTALT, KeyState::Pressed);
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        for i in 1..=4 {
            let t = i as f64 / 4.0;
            ede.pointer_motion_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t).into(), 1 + i);
        }
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 10);
    });
    key(h, KEY_LEFTALT, KeyState::Released);
}

#[test]
fn a_client_window_opens_centred_and_is_drawn() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("calculator");
    assert_eq!(c.state.toplevels[0].configures, 1, "initial configure");
    // Not mapped before its first buffer.
    assert!(windows(&h).is_empty());

    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    assert_eq!(windows(&h), vec![("calculator".into(), Rectangle::new((440, 250).into(), (400, 300).into()))]);
    // It got keyboard focus, and the configure says so.
    wait_for(&mut c, |c| c.state.toplevels[0].states.contains(&XdgState::Activated));

    let frame = h.capture(0);
    assert_eq!((frame.width, frame.height), (1280, 800));
    assert_eq!(frame.at(640, 400), RED, "the window's pixels are on screen");
    assert_eq!(frame.at(440, 250), RED);
    assert_eq!(frame.at(439, 250), BACKGROUND);
    assert_eq!(frame.at(10, 10), BACKGROUND, "the design-token background elsewhere");
}

#[test]
fn new_windows_cascade_and_stack() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let a = c.toplevel("a");
    c.draw(&a, 400, 300, RED);
    let b = c.toplevel("b");
    c.draw(&b, 400, 300, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 2);
    let w = windows(&h);
    assert_eq!(w[1], ("b".into(), Rectangle::new((472, 282).into(), (400, 300).into())));
    // b is on top where they overlap.
    assert_eq!(h.capture(0).at(600, 400), BLUE);
}

#[test]
fn dropping_a_window_on_the_left_edge_tiles_it_and_dragging_it_off_restores_it() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("editor");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());

    alt_drag(&h, (640.0, 400.0), (0.0, 400.0));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (640, 800));
    assert!(c.state.toplevels[0].states.contains(&XdgState::TiledLeft));
    assert_eq!(h.with(|ede| window_state(ede.desk.space.elements().next().unwrap()).tile), Some(Tile::Left));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1 == Rectangle::new((0, 0).into(), (640, 800).into()));
    let frame = h.capture(0);
    assert_eq!((frame.at(0, 0), frame.at(639, 799), frame.at(640, 400)), (RED, RED, BACKGROUND));

    // Pulled off the tile: back to 400×300 under the pointer.
    alt_drag(&h, (320.0, 10.0), (700.0, 300.0));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (400, 300));
    assert!(!c.state.toplevels[0].states.contains(&XdgState::TiledLeft));
    assert_eq!(h.with(|ede| window_state(ede.desk.space.elements().next().unwrap()).tile), None);
}

#[test]
fn window_edges_stick_to_the_screen_edge() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    // Dropped 7 px from the left edge: it sticks flush.
    alt_drag(&h, (640.0, 400.0), (207.0, 400.0));
    assert_eq!(windows(&h)[0].1.loc, (0, 250).into());
    // 30 px away is outside the 12 px threshold: no snap.
    alt_drag(&h, (200.0, 400.0), (230.0, 400.0));
    assert_eq!(windows(&h)[0].1.loc, (30, 250).into());
}

#[test]
fn alt_f10_maximizes_and_alt_f5_restores() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());

    chord(&h, KEY_LEFTALT, KEY_F10);
    wait_for(&mut c, |c| c.state.toplevels[0].states.contains(&XdgState::Maximized));
    assert_eq!(c.state.toplevels[0].size, (1280, 800));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1 == Rectangle::new((0, 0).into(), (1280, 800).into()));

    chord(&h, KEY_LEFTALT, KEY_F5);
    wait_for(&mut c, |c| !c.state.toplevels[0].states.contains(&XdgState::Maximized));
    assert_eq!(c.state.toplevels[0].size, (400, 300));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1 == Rectangle::new((440, 250).into(), (400, 300).into()));
}

#[test]
fn a_client_maximize_request_fills_the_work_area() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    t.toplevel.set_maximized();
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800));
    t.toplevel.unset_maximized();
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (400, 300));
}

/// #EDE-64: the Exponential app asks to be maximized before its first
/// frame on eDE; it maps filling the ground, never floating centred.
#[test]
fn a_window_maximized_before_it_maps_opens_filling_the_work_area() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    t.toplevel.set_maximized();
    c.roundtrip();
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |c| c.state.toplevels[0].states.contains(&XdgState::Maximized) && c.state.toplevels[0].size == (1280, 800));
    c.draw_configured(&t, 400, 300, RED);
    wait_for(&mut c, |_| windows(&h).first().is_some_and(|w| w.1 == Rectangle::new((0, 0).into(), (1280, 800).into())));
}

#[test]
fn alt_f4_asks_the_focused_window_to_close_and_focus_falls_to_the_next() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let a = c.toplevel("a");
    c.draw(&a, 400, 300, RED);
    let b = c.toplevel("b");
    c.draw(&b, 400, 300, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 2);

    chord(&h, KEY_LEFTALT, KEY_F4);
    wait_for(&mut c, |c| c.state.toplevels[1].closed);
    assert!(!c.state.toplevels[0].closed);

    // The client obeys; a regains focus.
    b.toplevel.destroy();
    b.xdg_surface.destroy();
    b.surface.destroy();
    c.roundtrip();
    wait_for(&mut c, |_| windows(&h).len() == 1);
    wait_for(&mut c, |c| c.state.toplevels[0].states.contains(&XdgState::Activated));
}

/// #EDE-60: a top layer (Settings, the switcher, a notification) is drawn
/// above every window, also after the window repaints, is raised or gets
/// the focus under it.
#[test]
fn a_top_layer_stays_above_the_windows_under_it() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("calculator");
    c.draw(&t, 1000, 600, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    assert_eq!(h.capture(0).at(640, 400), RED);

    // Settings: a 600x400 top layer, centred (no anchor).
    let settings = c.layer("settings", Anchor::empty(), (600, 400), 0);
    c.draw_layer(&settings, GREEN);
    wait_for(&mut c, |_| h.capture(0).at(640, 400) == GREEN);
    let frame = h.capture(0);
    assert_eq!(frame.at(340, 200), GREEN, "the layer's top-left corner");
    assert_eq!(frame.at(939, 599), GREEN);
    assert_eq!(frame.at(200, 150), RED, "the window shows around it");

    // The window repaints under it (GTK redraws on focus loss): still below.
    c.draw(&t, 1000, 600, BLUE);
    wait_for(&mut c, |_| h.capture(0).at(200, 150) == BLUE);
    assert_eq!(h.capture(0).at(640, 400), GREEN, "a repaint under the layer does not bring the window over it");

    // A click on the window raises and focuses it: still below.
    h.with(|ede| {
        ede.pointer_motion_to((200.0, 150.0).into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    c.draw(&t, 1000, 600, RED);
    wait_for(&mut c, |_| h.capture(0).at(200, 150) == RED);
    assert_eq!(h.capture(0).at(640, 400), GREEN, "focusing the window does not bring it over the layer");
    assert_eq!(h.capture(0).at(939, 599), GREEN);

    // A window that opens while the layer is up (Settings open, an app
    // launched from it) maps below it too.
    let later = c.toplevel("files");
    c.draw(&later, 800, 500, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 2);
    eprintln!("windows: {:?}", windows(&h));
    let frame = h.capture(0);
    eprintln!("after mapping files: centre {:#x}, corner {:#x}, (300,250) {:#x}", frame.at(640, 400), frame.at(939, 599), frame.at(300, 250));
    assert_eq!(frame.at(640, 400), GREEN, "a window opened under the layer stays under it");
    assert_eq!(frame.at(939, 599), GREEN);
}

/// #EDE-65: a click on a shell layer over a window (an Alt-Tab tile, with
/// Alt still held) is the layer's: the window under it is neither focused
/// nor dragged by Alt+drag.
#[test]
fn an_alt_click_on_a_layer_over_a_window_leaves_the_window_alone() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let under = c.toplevel("under");
    c.draw(&under, 1000, 600, RED);
    let focused = c.toplevel("focused");
    c.draw(&focused, 300, 200, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 2);
    let focus_title = || h.with(|ede| ede.desk.space.elements().find(|w| w.toplevel().is_some_and(|t| t.with_pending_state(|s| s.states.contains(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Activated)))).and_then(|w| smithay::wayland::compositor::with_states(w.toplevel().unwrap().wl_surface(), |s| s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().unwrap().lock().unwrap().title.clone())));
    assert_eq!(focus_title().as_deref(), Some("focused"));
    let before = windows(&h);

    let switcher = c.layer("switcher", Anchor::empty(), (600, 200), 0);
    c.draw_layer(&switcher, GREEN);
    wait_for(&mut c, |_| h.capture(0).at(640, 400) == GREEN);
    key(&h, KEY_LEFTALT, KeyState::Pressed);
    h.with(|ede| {
        ede.pointer_motion_to((500.0, 400.0).into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_motion_to((700.0, 450.0).into(), 2);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 3);
    });
    key(&h, KEY_LEFTALT, KeyState::Released);
    c.roundtrip();
    assert_eq!(focus_title().as_deref(), Some("focused"), "the window under the layer took the focus");
    assert_eq!(windows(&h), before, "an Alt+drag started on the window under the layer");
}

/// #EDE-48: the IDE look. With the default `[windows] panel_margin` (10)
/// the work area is the output minus the panel's zone, inset on every
/// side: maximize, Super+Left and a new window all keep off the frame.
#[test]
fn the_panel_margin_keeps_windows_off_the_frame() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    c.draw_layer(&panel, GREEN);
    wait_for(&mut c, |_| h.with(|ede| ede.work_area(ede.desk.space.outputs().next().unwrap()).unwrap()) == Rectangle::new((10, 10).into(), (1260, 740).into()));

    let t = c.toplevel("w");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    assert_eq!(windows(&h)[0].1.loc, (440, 230).into(), "centred in the inset area");

    chord(&h, KEY_LEFTALT, KEY_F10);
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1260, 740));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1 == Rectangle::new((10, 10).into(), (1260, 740).into()));
    let frame = h.capture(0);
    assert_eq!(frame.at(640, 400), RED);
    assert_eq!(frame.at(5, 400), BACKGROUND, "the frame's left margin shows the background");
    assert_eq!(frame.at(640, 755), BACKGROUND, "and the margin above the panel");
    assert_eq!(frame.at(640, 770), GREEN, "the panel itself is untouched");

    chord(&h, KEY_LEFTMETA, KEY_LEFT);
    wait_for(&mut c, |c| c.state.toplevels[0].size == (630, 740));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1 == Rectangle::new((10, 10).into(), (630, 740).into()));
}

#[test]
fn a_panel_layer_reserves_its_zone_and_windows_place_and_tile_around_it() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    assert_eq!(c.state.layers[0].size, (1280, 40), "stretched across the output");
    c.draw_layer(&panel, GREEN);
    wait_for(&mut c, |_| h.with(|ede| ede.work_area(ede.desk.space.outputs().next().unwrap()).unwrap().size.h) == 760);

    let t = c.toplevel("w");
    // The initial configure bounds it to the work area.
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    assert_eq!(windows(&h)[0].1.loc, (440, 230).into(), "centred in the 760 px above the panel");

    chord(&h, KEY_LEFTALT, KEY_F10);
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 760));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1.size == (1280, 760).into());

    let frame = h.capture(0);
    assert_eq!(frame.at(640, 759), RED);
    assert_eq!(frame.at(640, 760), GREEN, "the panel is drawn below the window's work area");
    assert_eq!(frame.at(5, 795), GREEN);
}

/// #EDE-139: a window maximized or snapped before the taskbar's zone is
/// there (at login the app can map first; the shell restarting) fills the
/// work area once it comes, again when it changes and when it goes, in
/// place: who is in front stays.
#[test]
fn tiled_windows_follow_a_panels_exclusive_zone_as_it_comes_changes_and_goes() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let max = c.toplevel("max");
    c.draw(&max, 400, 300, RED);
    let left = c.toplevel("left");
    c.draw(&left, 300, 200, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 2);
    max.toplevel.set_maximized();
    c.roundtrip();
    h.with(|ede| {
        let w = ede.desk.space.elements().last().cloned().unwrap();
        ede.tile(&w, Tile::Left);
    });
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800) && c.state.toplevels[1].size == (640, 800));
    c.draw_configured(&max, 0, 0, RED);
    c.draw_configured(&left, 0, 0, BLUE);
    let sizes = |c: &Session| (c.state.toplevels[0].size, c.state.toplevels[1].size);

    let mut shell = Session::connect(h.connect());
    let panel = shell.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    shell.draw_layer(&panel, GREEN);
    wait_for(&mut c, |c| sizes(c) == ((1280, 760), (640, 760)));
    c.draw_configured(&max, 0, 0, RED);
    c.draw_configured(&left, 0, 0, BLUE);
    let fitted = |h: &Harness| windows(h).into_iter().map(|(t, g)| (t, (g.loc.x, g.loc.y, g.size.w, g.size.h))).collect::<Vec<_>>();
    wait_for(&mut c, |_| fitted(&h) == [("max".into(), (0, 0, 1280, 760)), ("left".into(), (0, 0, 640, 760))]);
    assert_eq!(h.capture(0).at(640, 780), GREEN, "the panel is drawn below the windows");

    // The panel grows to 60 px.
    panel.layer.set_size(0, 60);
    panel.layer.set_exclusive_zone(60);
    panel.surface.commit();
    shell.roundtrip();
    shell.draw_layer(&panel, GREEN);
    wait_for(&mut c, |c| sizes(c) == ((1280, 740), (640, 740)));

    // And goes (the shell quit).
    panel.layer.destroy();
    panel.surface.destroy();
    shell.roundtrip();
    wait_for(&mut c, |c| sizes(c) == ((1280, 800), (640, 800)));
    c.draw_configured(&max, 0, 0, RED);
    c.draw_configured(&left, 0, 0, BLUE);
    wait_for(&mut c, |_| fitted(&h) == [("max".into(), (0, 0, 1280, 800)), ("left".into(), (0, 0, 640, 800))]);
}

#[test]
fn outputs_line_up_left_to_right_and_windows_open_on_the_pointers_output() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let geos = h.with(|ede| ede.desk.space.outputs().map(|o| ede.desk.space.output_geometry(o).unwrap()).collect::<Vec<_>>());
    assert_eq!(geos, vec![Rectangle::new((0, 0).into(), (1280, 800).into()), Rectangle::new((1280, 0).into(), (1920, 1080).into())]);

    let mut c = Session::connect(h.connect());
    assert_eq!(c.state.outputs.len(), 2, "both wl_outputs advertised");
    h.with(|ede| ede.pointer_motion_to((2000.0, 500.0).into(), 0));
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, BLUE);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    assert_eq!(windows(&h)[0].1.loc, (1280 + 760, 390).into());
    let second = h.capture(1);
    assert_eq!(second.at(960, 540), BLUE);
    assert_eq!(h.capture(0).at(640, 400), BACKGROUND);

    // The pointer can't leave the outputs.
    h.with(|ede| ede.pointer_motion_to((9000.0, -50.0).into(), 1));
    let p = h.with(|ede| ede.desk.seat.get_pointer().unwrap().current_location());
    assert_eq!((p.x, p.y), (3199.0, 0.0));
}

#[test]
fn unplugging_an_output_moves_its_windows_onto_the_remaining_one() {
    let h = harness(&[(1280, 800), (1920, 1080), (1280, 800)]);
    let mut c = Session::connect(h.connect());
    h.with(|ede| ede.pointer_motion_to((2000.0, 500.0).into(), 0));
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, BLUE);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    assert_eq!(windows(&h)[0].1.loc, (2040, 390).into());

    h.with_backend(|ede, headless| headless.remove_output(ede, 1));
    let geos = h.with(|ede| ede.desk.space.outputs().map(|o| ede.desk.space.output_geometry(o).unwrap()).collect::<Vec<_>>());
    assert_eq!(geos, vec![Rectangle::new((0, 0).into(), (1280, 800).into()), Rectangle::new((1280, 0).into(), (1280, 800).into())], "no gap left");
    assert_eq!(windows(&h)[0].1.loc, (440, 250).into(), "rescued onto the first output");
    assert_eq!(h.capture(0).at(640, 400), BLUE);
}

#[test]
fn fullscreen_covers_the_panel_and_the_output_shows_only_that_window() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    c.draw_layer(&panel, GREEN);
    let behind = c.toplevel("behind");
    c.draw(&behind, 300, 200, BLUE);
    let t = c.toplevel("game");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| windows(&h).len() == 2);

    t.toplevel.set_fullscreen(None);
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[1].states.contains(&XdgState::Fullscreen));
    assert_eq!(c.state.toplevels[1].size, (1280, 800), "the whole output, not the work area");
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[1].1 == Rectangle::new((0, 0).into(), (1280, 800).into()));
    let frame = h.capture(0);
    assert_eq!((frame.at(640, 790), frame.at(0, 0)), (RED, RED), "over the panel");

    // Alt+F10 does nothing to a fullscreen window; leaving restores it.
    chord(&h, KEY_LEFTALT, KEY_F10);
    t.toplevel.unset_fullscreen();
    c.roundtrip();
    wait_for(&mut c, |c| !c.state.toplevels[1].states.contains(&XdgState::Fullscreen));
    assert_eq!(c.state.toplevels[1].size, (400, 300));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[1].1.size == (400, 300).into());
    assert_eq!(h.capture(0).at(640, 790), GREEN, "the panel is back");
}

/// #EDE-100: frame callbacks go to what an output shows. A window under a
/// fullscreen window or behind the lock gets at most one a second, not one
/// per refresh; the window on top keeps the refresh rate.
#[test]
fn hidden_windows_get_frame_callbacks_at_most_once_a_second() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let behind = c.toplevel("behind");
    c.draw(&behind, 300, 200, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 1);
    let shown = c.count_frames(&behind.surface, Duration::from_millis(500));
    assert!(shown >= 10, "a shown window gets one per refresh: {shown}");

    let t = c.toplevel("game");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| windows(&h).len() == 2);
    t.toplevel.set_fullscreen(None);
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[1].states.contains(&XdgState::Fullscreen));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[1].1 == Rectangle::new((0, 0).into(), (1280, 800).into()));
    let covered = c.count_frames(&behind.surface, Duration::from_millis(1500));
    assert!(covered <= 2, "under a fullscreen window: {covered} in 1.5 s");
    let top = c.count_frames(&t.surface, Duration::from_millis(500));
    assert!(top >= 10, "the fullscreen window gets one per refresh: {top}");

    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    wait_for(&mut locker, |c| c.state.locked);
    let locked = c.count_frames(&t.surface, Duration::from_millis(1500));
    assert!(locked <= 2, "behind the lock: {locked} in 1.5 s");
}

/// #EXP-2568: wp_presentation. Each frame's feedback is marked presented
/// at the vblank that shows it (headless: the virtual one, on its 60 Hz
/// grid), after its commit, never discarded; one vblank per frame.
#[test]
fn each_frame_gets_its_presentation_time() {
    use common::Paced;
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("app");
    c.draw(&t, 300, 200, BLUE);
    wait_for(&mut c, |_| windows(&h).len() == 1);
    let mut shown = Vec::new();
    for i in 0..8 {
        let committed = monotonic_ns();
        let events = c.draw_paced(&t, 300, 200, if i % 2 == 0 { RED } else { BLUE });
        let presented: Vec<_> = events.iter().filter(|e| !matches!(e, Paced::Done)).collect();
        let [Paced::Presented { at_ns, refresh_ns, seq }] = presented[..] else {
            panic!("frame {i}: one presented feedback: {events:?}");
        };
        assert_eq!(*refresh_ns, 16_666_667, "the headless refresh");
        assert!(*at_ns >= committed, "frame {i}: presented after its commit");
        shown.push((*at_ns, *seq));
    }
    for pair in shown.windows(2) {
        let ((t0, s0), (t1, s1)) = (pair[0], pair[1]);
        assert!(s1 > s0, "one vblank each: {shown:?}");
        assert!(t1 - t0 >= 12_000_000, "at least a refresh apart: {shown:?}");
    }
}

fn monotonic_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Safety: a valid out pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// #EDE-100: a capture on GLES (what udev and winit capture on, so GPU
/// clients' dmabufs are in it) is the software capture, pixel for pixel:
/// same scene, same orientation, same colours. Runs on Mesa's software EGL
/// device (llvmpipe); skipped where there is none.
#[test]
fn a_gles_capture_is_the_software_capture() {
    use ede_compositor::backend::{capture_on_gles, capture_output, capture_window, CaptureOf};
    use smithay::backend::{
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::gles::GlesRenderer,
    };
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    // Not symmetric top to bottom: a flipped readback cannot pass.
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    c.draw_layer(&panel, GREEN);
    let t = c.toplevel("app");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| windows(&h).len() == 1);
    let frames = h.with_backend(|state, headless| {
        let device = EGLDevice::enumerate().ok()?.find(|d| d.is_software())?;
        let display = unsafe { EGLDisplay::new(device) }.ok()?;
        let mut gles = unsafe { GlesRenderer::new(EGLContext::new(&display).ok()?) }.ok()?;
        let output = headless.outputs[0].clone();
        let window = state.desk.space.elements().next().cloned().unwrap();
        Some((
            capture_on_gles(&mut gles, state, CaptureOf::Output(&output)).unwrap(),
            capture_output(state, &output).unwrap(),
            capture_on_gles(&mut gles, state, CaptureOf::Window(&window)).unwrap(),
            capture_window(state, &window).unwrap(),
        ))
    });
    let Some((gles, software, gles_window, software_window)) = frames else {
        eprintln!("no software EGL device: skipped");
        return;
    };
    assert_eq!((software.at(640, 790), software.at(640, 400)), (GREEN, RED));
    assert_eq!((gles.width, gles.height), (software.width, software.height));
    assert!(gles.pixels == software.pixels, "output: GLES {:#x} {:#x}, software {:#x} {:#x} (bottom, centre)", gles.at(640, 790), gles.at(640, 400), software.at(640, 790), software.at(640, 400));
    assert_eq!((gles_window.width, gles_window.height), (software_window.width, software_window.height));
    assert!(gles_window.pixels == software_window.pixels, "window: GLES {:#x}, software {:#x}", gles_window.at(10, 10), software_window.at(10, 10));
}

/// Xwayland must be installed (CI installs it); skipped otherwise.
///
/// #EXP-1806: with `EDE_XWAYLAND_VERDICT=<file>` a missing Xwayland fails
/// instead of skipping, and the test writes `passed` to that file as its
/// last step. build-ede reads that verdict: Xwayland shares our stderr, so
/// its `(EE)` lines can land inside libtest's `test … ok` line and a grep
/// over the log is a race.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_window_through_xwayland_opens_centred_takes_focus_and_is_drawn() {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, WindowClass},
        wrapper::ConnectionExt as _,
    };
    let verdict = std::env::var_os("EDE_XWAYLAND_VERDICT");
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        assert!(verdict.is_none(), "no Xwayland binary on PATH, and EDE_XWAYLAND_VERDICT requires one");
        eprintln!("skipped: no Xwayland binary");
        return;
    }
    let h = harness(&[(1280, 800)]);
    h.with(|ede| ede.start_xwayland());
    let deadline = Instant::now() + Duration::from_secs(30);
    let display = loop {
        if let Some(n) = h.with(|ede| ede.xdisplay) {
            break n;
        }
        assert!(Instant::now() < deadline, "Xwayland never became ready");
        std::thread::sleep(Duration::from_millis(20));
    };

    let (conn, screen) = (common::x11_connect(display, h.with(|ede| ede.xauthority(ede_compositor::desk::DeskId::PERSON)).as_deref()).expect("connect to Xwayland"), 0usize);
    let root = conn.setup().roots[screen].root;
    let win = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        320,
        240,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(0x00ff_0000),
    )
    .unwrap();
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"xclient").unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();

    let deadline = Instant::now() + Duration::from_secs(30);
    let geo = loop {
        let w = h.with(|ede| ede.desk.space.elements().find(|w| w.x11_surface().is_some()).and_then(|w| ede.desk.space.element_geometry(w)));
        if let Some(g) = w.filter(|g| g.size.w > 0) {
            break g;
        }
        assert!(Instant::now() < deadline, "the X11 window never mapped");
        std::thread::sleep(Duration::from_millis(20));
    };
    // Its title bar (#EDE-88) counts in the centring, as a Wayland window's.
    assert_eq!(geo, Rectangle::new((480, 298).into(), (320, 240).into()), "centred like a Wayland window");
    // The focus follows the map asynchronously (the X11 WM handshake), so
    // wait for it instead of racing it: CI runners lost the race.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.with(|ede| ede.focused_window(DeskId::PERSON).is_some_and(|w| w.x11_surface().is_some())) {
        assert!(Instant::now() < deadline, "it has keyboard focus");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Xwayland draws the background pixel once the frame commits.
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.capture(0).at(640, 400) != RED {
        assert!(Instant::now() < deadline, "the X11 window's pixels never showed");
        std::thread::sleep(Duration::from_millis(50));
    }
    // One pixel beside it is the active window's edge (#AOS-28).
    assert_eq!(h.capture(0).at(479, 400), 0xff4b_4b53);
    if let Some(path) = verdict {
        std::fs::write(path, "passed\n").expect("write the verdict");
    }
}

/// Xwayland on `h`, or `None` (skipped) without the binary.
#[cfg(feature = "xwayland")]
fn xwayland(h: &Harness) -> Option<x11rb::rust_connection::RustConnection> {
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        eprintln!("skipped: no Xwayland binary");
        return None;
    }
    h.with(|ede| ede.start_xwayland());
    let deadline = Instant::now() + Duration::from_secs(30);
    let display = loop {
        if let Some(n) = h.with(|ede| ede.xdisplay) {
            break n;
        }
        assert!(Instant::now() < deadline, "Xwayland never became ready");
        std::thread::sleep(Duration::from_millis(20));
    };
    Some(common::x11_connect(display, h.with(|ede| ede.xauthority(ede_compositor::desk::DeskId::PERSON)).as_deref()).expect("connect to Xwayland"))
}

/// Maps a 320×240 X11 window (key presses selected) with `motif` as its
/// `_MOTIF_WM_HINTS` and waits until the compositor maps it.
#[cfg(feature = "xwayland")]
fn map_x11(h: &Harness, conn: &x11rb::rust_connection::RustConnection, motif: Option<[u32; 5]>) -> u32 {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, WindowClass},
        wrapper::ConnectionExt as _,
    };
    let root = conn.setup().roots[0].root;
    let win = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new().background_pixel(0x00ff_0000).event_mask(EventMask::KEY_PRESS | EventMask::FOCUS_CHANGE);
    conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, win, root, 0, 0, 320, 240, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"xclient").unwrap();
    if let Some(hints) = motif {
        let atom = conn.intern_atom(false, b"_MOTIF_WM_HINTS").unwrap().reply().unwrap().atom;
        conn.change_property32(PropMode::REPLACE, win, atom, atom, &hints).unwrap();
    }
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.with(move |ede| ede.desk.space.elements().any(|w| w.x11_surface().is_some_and(|x| x.window_id() == win) && smithay::wayland::seat::WaylandFocus::wl_surface(w).is_some())) {
        assert!(Instant::now() < deadline, "the X11 window never mapped");
        std::thread::sleep(Duration::from_millis(20));
    }
    win
}

/// #EDE-88 (`ede-core-5`): the first X11 window of a session takes the
/// keys typed next without a click, wherever the pointer is: the X side
/// of the focus (SetInputFocus) follows the compositor's.
#[cfg(feature = "xwayland")]
#[test]
fn the_first_x11_window_takes_keys_without_a_click() {
    use x11rb::{connection::Connection, protocol::Event};
    // Two outputs: the window opens centred on the right one, away from
    // where X's own pointer starts (the middle of the whole X screen), so
    // keys that follow X's pointer miss it.
    let h = harness(&[(1280, 800), (1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    h.with(|ede| ede.pointer_motion_to((2500.0, 5.0).into(), 0));
    let win = map_x11(&h, &conn, None);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.with(|ede| ede.focused_window(DeskId::PERSON).is_some_and(|w| w.x11_surface().is_some())) {
        assert!(Instant::now() < deadline, "it has keyboard focus");
        std::thread::sleep(Duration::from_millis(20));
    }
    const KEY_A: u32 = 30 + 8;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut sent = Instant::now() - Duration::from_secs(1);
    loop {
        // Xwayland may still be taking the focus in: type again until it lands.
        if sent.elapsed() > Duration::from_millis(500) {
            key(&h, KEY_A, KeyState::Pressed);
            key(&h, KEY_A, KeyState::Released);
            sent = Instant::now();
        }
        match conn.poll_for_event().unwrap() {
            Some(Event::KeyPress(e)) if e.event == win && u32::from(e.detail) == KEY_A => break,
            Some(_) => continue,
            None => {}
        }
        assert!(Instant::now() < deadline, "the X11 window never got the key");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What still keeps the X11 window `win` from being typed into, or `None`:
/// the seat's keyboard is on its live surface, `windows` lists it focused,
/// and X's own input focus is the window.
#[cfg(feature = "xwayland")]
fn x11_keyboard_gap(h: &Harness, conn: &x11rb::rust_connection::RustConnection, ipc: &mut ede_protocol::Client, win: u32) -> Option<String> {
    use smithay::{utils::IsAlive, wayland::seat::WaylandFocus};
    use x11rb::protocol::xproto::ConnectionExt as _;
    let seat = h.with(move |ede| {
        let focus = ede.desk.seat.get_keyboard().unwrap().current_focus().filter(|f| f.alive());
        let surface = ede.desk.space.elements().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == win)).and_then(|w| w.wl_surface().map(|s| s.into_owned()));
        focus.is_some() && focus == surface
    });
    if !seat {
        return Some("the seat's keyboard is not on its surface".into());
    }
    if !ipc.windows().unwrap().iter().any(|w| w.focused && w.title.as_deref() == Some("xclient")) {
        return Some("`windows` does not list it focused".into());
    }
    let x = conn.get_input_focus().unwrap().reply().unwrap().focus;
    (x != win).then(|| format!("X's input focus is {x:#x}, not the window {win:#x}"))
}

#[cfg(feature = "xwayland")]
fn wait_for_x11_keyboard(h: &Harness, conn: &x11rb::rust_connection::RustConnection, ipc: &mut ede_protocol::Client, win: u32, when: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Some(gap) = x11_keyboard_gap(h, conn, ipc, win) {
        assert!(Instant::now() < deadline, "{when}: {gap}");
        std::thread::sleep(Duration::from_millis(20));
    }
    // And it stays: nothing that arrives late (the surface Xwayland
    // associates after a restore) takes it away again.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(x11_keyboard_gap(h, conn, ipc, win), None, "{when}");
}

/// #EDE-122: an X11 window that is the only window, minimized and brought
/// back (the taskbar's click = `focus_window`, or `restore_window`), has
/// the keyboard again without a click. Xwayland
/// gives a restored window a new surface, so the focus has to wait for it.
#[cfg(feature = "xwayland")]
#[test]
fn a_restored_x11_window_that_is_the_only_window_has_the_keyboard_again() {
    use ede_protocol::Request;
    use x11rb::{connection::Connection, protocol::Event};
    let h = harness(&[(1280, 800), (1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    // Away from the window, as in the first-window test: keys that follow
    // X's pointer would miss it.
    h.with(|ede| ede.pointer_motion_to((2500.0, 5.0).into(), 0));
    let win = map_x11(&h, &conn, None);
    let mut ipc = h.ipc();
    wait_for_x11_keyboard(&h, &conn, &mut ipc, win, "the first X11 window");
    let id = ipc.windows().unwrap()[0].id.clone();
    let minimize = |ipc: &mut ede_protocol::Client| {
        ipc.call(Request::MinimizeWindow { window: id.clone() }).unwrap();
        // Until Xwayland has taken the unmap in (its surface is gone).
        let deadline = Instant::now() + Duration::from_secs(10);
        while h.with(|ede| ede.desk.minimized.iter().any(|w| smithay::wayland::seat::WaylandFocus::wl_surface(w).is_some_and(|s| smithay::utils::IsAlive::alive(&*s)))) {
            assert!(Instant::now() < deadline, "the minimized X11 window kept its surface");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(h.with(|ede| (ede.desk.space.elements().count(), ede.desk.minimized.len())), (0, 1));
    };

    minimize(&mut ipc);
    ipc.call(Request::FocusWindow { window: id.clone() }).unwrap();
    wait_for_x11_keyboard(&h, &conn, &mut ipc, win, "back by focus_window (the taskbar's click)");

    minimize(&mut ipc);
    ipc.call(Request::RestoreWindow { window: id.clone() }).unwrap();
    wait_for_x11_keyboard(&h, &conn, &mut ipc, win, "back by restore_window");

    // Right after the minimize, before Xwayland answered it.
    ipc.call(Request::MinimizeWindow { window: id.clone() }).unwrap();
    ipc.call(Request::FocusWindow { window: id.clone() }).unwrap();
    wait_for_x11_keyboard(&h, &conn, &mut ipc, win, "back at once after the minimize");

    // The key typed next arrives.
    const KEY_A: u32 = 30 + 8;
    while conn.poll_for_event().unwrap().is_some() {}
    key(&h, KEY_A, KeyState::Pressed);
    key(&h, KEY_A, KeyState::Released);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match conn.poll_for_event().unwrap() {
            Some(Event::KeyPress(e)) if e.event == win && u32::from(e.detail) == KEY_A => break,
            Some(_) => continue,
            None => {}
        }
        assert!(Instant::now() < deadline, "the restored X11 window never got the key");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// #EDE-122, the cases that worked: with a second window the restored X11
/// window takes the keyboard from it, and a Wayland window alone comes
/// back focused.
#[cfg(feature = "xwayland")]
#[test]
fn a_restored_window_takes_the_keyboard_beside_another_and_as_a_wayland_window() {
    use ede_protocol::Request;
    let h = harness(&[(1280, 800)]);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, BLUE);
    let mut ipc = h.ipc();
    let notes = ipc.windows().unwrap()[0].id.clone();
    let focused = |ipc: &mut ede_protocol::Client| ipc.windows().unwrap().into_iter().find(|w| w.focused).map(|w| w.id);
    assert_eq!(focused(&mut ipc), Some(notes.clone()));
    for restore in [Request::FocusWindow { window: notes.clone() }, Request::RestoreWindow { window: notes.clone() }] {
        ipc.call(Request::MinimizeWindow { window: notes.clone() }).unwrap();
        assert_eq!(focused(&mut ipc), None);
        ipc.call(restore).unwrap();
        assert_eq!(focused(&mut ipc), Some(notes.clone()), "a Wayland window alone comes back focused");
    }

    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, None);
    let x = ipc.windows().unwrap().into_iter().find(|w| w.title.as_deref() == Some("xclient")).unwrap().id;
    for restore in [Request::FocusWindow { window: x.clone() }, Request::RestoreWindow { window: x.clone() }] {
        ipc.call(Request::FocusWindow { window: x.clone() }).unwrap();
        wait_for_x11_keyboard(&h, &conn, &mut ipc, win, "focused beside the Wayland window");
        ipc.call(Request::MinimizeWindow { window: x.clone() }).unwrap();
        assert_eq!(focused(&mut ipc), Some(notes.clone()), "the keyboard falls to the window left");
        std::thread::sleep(Duration::from_millis(200));
        ipc.call(restore).unwrap();
        wait_for_x11_keyboard(&h, &conn, &mut ipc, win, "restored beside the Wayland window");
    }
}

/// #EDE-88 (`ede-core-9`): an X11 window gets the compositor's title bar
/// (the same frame as a Wayland window's); one whose Motif hints ask for
/// no decorations keeps none.
#[cfg(feature = "xwayland")]
#[test]
fn x11_windows_get_the_title_bar_unless_motif_hints_say_none() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let plain = map_x11(&h, &conn, None);
    // flags = MWM_HINTS_DECORATIONS, decorations = none.
    let bare = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let framed = move |id: u32| {
        h.with(move |ede| {
            let w = ede.desk.space.elements().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == id)).cloned().unwrap();
            ede.frame_rect(&w).map(|r| (r, ede.desk.space.element_geometry(&w).unwrap()))
        })
    };
    let (bar, geo) = framed(plain).expect("a plain X11 window has the title bar");
    assert_eq!((bar.loc.y + bar.size.h, bar.size.w), (geo.loc.y, geo.size.w), "it sits right above the window");
    assert_eq!(framed(bare), None, "Motif no-decorations keeps none");
}

/// The compositor's geometry of the X11 window `win`.
#[cfg(feature = "xwayland")]
fn x11_geometry(h: &Harness, win: u32) -> Rectangle<i32, smithay::utils::Logical> {
    h.with(move |ede| {
        let w = ede.desk.space.elements().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == win)).cloned().unwrap();
        ede.desk.space.element_geometry(&w).unwrap()
    })
}

/// The size the X server holds for `win`: what the client was told.
#[cfg(feature = "xwayland")]
fn x_server_size(conn: &x11rb::rust_connection::RustConnection, win: u32) -> (i32, i32) {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let g = conn.get_geometry(win).unwrap().reply().unwrap();
    (g.width as i32, g.height as i32)
}

/// A client drawing its own chrome (Steam) under a press at `from`:
/// `_NET_WM_MOVERESIZE` in `direction` (0 = top-left … 4 = bottom-right,
/// 8 = move), then the pointer drags to `to` until the window is `want`,
/// and lets go.
#[cfg(feature = "xwayland")]
fn x11_moveresize(h: &Harness, conn: &x11rb::rust_connection::RustConnection, win: u32, direction: u32, from: (f64, f64), to: (f64, f64), want: Rectangle<i32, smithay::utils::Logical>) {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask},
    };
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    let root = conn.setup().roots[0].root;
    let atom = conn.intern_atom(false, b"_NET_WM_MOVERESIZE").unwrap().reply().unwrap().atom;
    let msg = ClientMessageEvent::new(32, win, atom, [from.0 as u32, from.1 as u32, direction, 1, 1]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, msg).unwrap();
    conn.flush().unwrap();
    // The message arrives asynchronously: moving to `to` again is the same
    // gesture (the grab reads from its start), so repeat until it lands.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut step = 0;
    loop {
        step += 1;
        h.with(move |ede| ede.pointer_motion_to(to.into(), 1 + step));
        let geo = x11_geometry(h, win);
        if geo == want {
            break;
        }
        assert!(Instant::now() < deadline, "the window never became {want:?}: {geo:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 1000));
}

/// Waits until the X server holds `size` for `win`.
#[cfg(feature = "xwayland")]
#[track_caller]
fn wait_for_x_size(conn: &x11rb::rust_connection::RustConnection, win: u32, size: (i32, i32)) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while x_server_size(conn, win) != size {
        assert!(Instant::now() < deadline, "the client was never told {size:?}: {:?}", x_server_size(conn, win));
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// #EDE-222: Steam draws its own chrome and asks for a resize with
/// `_NET_WM_MOVERESIZE`; from the bottom-right corner the window grows
/// with the pointer, its top-left corner stays.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_client_resizes_itself_from_the_bottom_right_corner() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    assert_eq!(geo.size, (320, 240).into());
    let from = ((geo.loc.x + geo.size.w - 3) as f64, (geo.loc.y + geo.size.h - 3) as f64);
    let want = Rectangle::new(geo.loc, (420, 300).into());
    x11_moveresize(&h, &conn, win, 4, from, (from.0 + 100.0, from.1 + 60.0), want);
    wait_for_x_size(&conn, win, (420, 300));
    assert_eq!(x11_geometry(&h, win), want, "it stays after the release");
}

/// #EDE-222: from the top-left corner the opposite corner stays put; the
/// window moves as it grows (X11 has no commit to fix the place up after).
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_client_resizes_itself_from_the_top_left_corner() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 3) as f64, (geo.loc.y + 3) as f64);
    let want = Rectangle::new((geo.loc.x - 50, geo.loc.y - 40).into(), (370, 280).into());
    x11_moveresize(&h, &conn, win, 0, from, (from.0 - 50.0, from.1 - 40.0), want);
    wait_for_x_size(&conn, win, (370, 280));
}

/// #EDE-222: the client's `WM_NORMAL_HINTS` minimum holds; shrinking from
/// the top-left stops there with the bottom-right corner where it was.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_resize_stops_at_the_clients_minimum_size() {
    use x11rb::{connection::Connection, properties::WmSizeHints};
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let mut hints = WmSizeHints::new();
    hints.min_size = Some((300, 200));
    hints.set_normal_hints(&conn, win).unwrap().check().unwrap();
    conn.flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.with(move |ede| ede.desk.space.elements().find_map(|w| w.x11_surface().filter(|x| x.window_id() == win).and_then(|x| x.min_size()))) != Some((300, 200).into()) {
        assert!(Instant::now() < deadline, "the compositor never read the hints");
        std::thread::sleep(Duration::from_millis(20));
    }
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 3) as f64, (geo.loc.y + 3) as f64);
    let want = Rectangle::new((geo.loc.x + 20, geo.loc.y + 40).into(), (300, 200).into());
    x11_moveresize(&h, &conn, win, 0, from, (from.0 + 100.0, from.1 + 100.0), want);
    wait_for_x_size(&conn, win, (300, 200));
}

/// #EDE-222: direction 8 of the same message still moves the window.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_client_still_moves_itself() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 100) as f64, (geo.loc.y + 10) as f64);
    let want = Rectangle::new((geo.loc.x - 120, geo.loc.y + 70).into(), geo.size);
    x11_moveresize(&h, &conn, win, 8, from, (from.0 - 120.0, from.1 + 70.0), want);
}

/// Sends the X11 client message `name` about `win` to the root window, as
/// a client asks its window manager.
#[cfg(feature = "xwayland")]
fn x11_ask(conn: &x11rb::rust_connection::RustConnection, win: u32, name: &[u8], data: [u32; 5]) {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask},
    };
    let root = conn.setup().roots[0].root;
    let atom = conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ClientMessageEvent::new(32, win, atom, data)).unwrap();
    conn.flush().unwrap();
}

/// `_NET_WM_STATE` `action` (0 = remove, 1 = add) of both maximized atoms.
#[cfg(feature = "xwayland")]
fn x11_maximize(conn: &x11rb::rust_connection::RustConnection, win: u32, action: u32) {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let vert = conn.intern_atom(false, b"_NET_WM_STATE_MAXIMIZED_VERT").unwrap().reply().unwrap().atom;
    let horz = conn.intern_atom(false, b"_NET_WM_STATE_MAXIMIZED_HORZ").unwrap().reply().unwrap().atom;
    x11_ask(conn, win, b"_NET_WM_STATE", [action, vert, horz, 1, 0]);
}

/// Waits until the compositor holds `want` for `win`.
#[cfg(feature = "xwayland")]
#[track_caller]
fn wait_for_x11_geometry(h: &Harness, win: u32, want: Rectangle<i32, smithay::utils::Logical>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while x11_geometry(h, win) != want {
        assert!(Instant::now() < deadline, "the window never became {want:?}: {:?}", x11_geometry(h, win));
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Steam on eDE 0.2.38: after a drag of its own title bar ends, the
/// window stays where it was let go; the pointer moves alone.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_drag_ends_on_the_release() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 100) as f64, (geo.loc.y + 10) as f64);
    let want = Rectangle::new((geo.loc.x + 60, geo.loc.y + 40).into(), geo.size);
    x11_moveresize(&h, &conn, win, 8, from, (from.0 + 60.0, from.1 + 40.0), want);
    for step in 0..5 {
        h.with(move |ede| ede.pointer_motion_to((from.0 + 300.0 + step as f64, from.1 + 200.0).into(), 2000 + step));
    }
    assert_eq!(x11_geometry(&h, win), want, "the window stays where it was let go");
    assert!(!h.with(|ede| ede.desk.seat.get_pointer().unwrap().is_grabbed()), "nothing holds the pointer");
}

/// Steam on eDE 0.2.38: a quick click on its title bar asks for a move
/// that arrives after the button is up. No drag starts (it would glue the
/// window to the pointer), and the maximize asked next holds.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_move_asked_after_the_release_starts_no_drag_and_maximize_holds() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 100) as f64, (geo.loc.y + 10) as f64);
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    x11_ask(&conn, win, b"_NET_WM_MOVERESIZE", [from.0 as u32, from.1 as u32, 8, 1, 1]);
    // In order after the move: once it is maximized, the move was handled.
    x11_maximize(&conn, win, 1);
    let full = Rectangle::new((0, 0).into(), (1280, 800).into());
    wait_for_x11_geometry(&h, win, full);
    wait_for_x_size(&conn, win, (1280, 800));
    for step in 0..5 {
        h.with(move |ede| ede.pointer_motion_to((from.0 + 200.0 + 10.0 * step as f64, from.1 + 150.0).into(), 10 + step));
    }
    assert_eq!(x11_geometry(&h, win), full, "no drag pulled it off");
    assert!(!h.with(|ede| ede.desk.seat.get_pointer().unwrap().is_grabbed()), "nothing holds the pointer");
    x11_maximize(&conn, win, 0);
    wait_for_x11_geometry(&h, win, geo);
    wait_for_x_size(&conn, win, (geo.size.w, geo.size.h));
}

/// Steam's maximize while its own title bar drag still runs (a double
/// click's second press): the drag ends, the window stays maximized as
/// the pointer goes on moving.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_maximize_mid_drag_ends_the_drag() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 100) as f64, (geo.loc.y + 10) as f64);
    let moved = Rectangle::new((geo.loc.x + 30, geo.loc.y + 20).into(), geo.size);
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    x11_ask(&conn, win, b"_NET_WM_MOVERESIZE", [from.0 as u32, from.1 as u32, 8, 1, 1]);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut step = 0;
    while x11_geometry(&h, win) != moved {
        step += 1;
        h.with(move |ede| ede.pointer_motion_to((from.0 + 30.0, from.1 + 20.0).into(), 1 + step));
        assert!(Instant::now() < deadline, "the drag never started: {:?}", x11_geometry(&h, win));
        std::thread::sleep(Duration::from_millis(20));
    }
    x11_maximize(&conn, win, 1);
    let full = Rectangle::new((0, 0).into(), (1280, 800).into());
    wait_for_x11_geometry(&h, win, full);
    for i in 0..5 {
        h.with(move |ede| ede.pointer_motion_to((from.0 + 200.0 + 10.0 * i as f64, from.1 + 150.0).into(), 1000 + i));
    }
    assert_eq!(x11_geometry(&h, win), full, "the ended drag pulls it off no more");
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 2000));
    assert_eq!(x11_geometry(&h, win), full);
}

/// #EDE-222: an X11 window in eDE's frame resizes from the band around it,
/// as a Wayland one does (README, Tier A).
#[cfg(feature = "xwayland")]
#[test]
fn a_framed_x11_window_resizes_from_the_band() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, None);
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + geo.size.w + 3) as f64, (geo.loc.y + geo.size.h / 2) as f64);
    let hit = h.with(move |ede| ede.frame_under(from.into()).map(|(_, hit)| hit));
    assert_eq!(hit, Some(ede_compositor::frames::Hit::Edge(ede_compositor::grabs::ResizeEdge::RIGHT)), "3 px outside the right edge is the band");
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    drag_to(&h, from, (from.0 + 80.0, from.1 + 30.0));
    // The geometry follows the X server's ConfigureNotify, asynchronously.
    wait_for_x_size(&conn, win, (400, 240));
    let want = Rectangle::new(geo.loc, (400, 240).into());
    let deadline = Instant::now() + Duration::from_secs(10);
    while x11_geometry(&h, win) != want {
        assert!(Instant::now() < deadline, "only the width follows a right-edge drag: {:?}", x11_geometry(&h, win));
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// #EDE-16: a window that leaves decorations to the compositor gets a
/// title bar above its geometry, tiles under it, closes from its button;
/// one that insists on its own gets none.
#[test]
fn server_side_frames_sit_above_the_window_and_their_buttons_work() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let h = harness(&[(800, 600)]);
    let mut app = Session::connect(h.connect());
    assert!(app.state.globals.iter().any(|g| g == "zxdg_decoration_manager_v1"));
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    let (geo, framed) = h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        (ede.desk.space.element_geometry(&w).unwrap(), ede.framed_geometry(&w).unwrap())
    });
    assert_eq!(framed.size.h, geo.size.h + ede_compositor::frames::HEIGHT);
    assert_eq!(framed.loc.y + ede_compositor::frames::HEIGHT, geo.loc.y);
    assert!(framed.loc.y >= 0, "the frame is on screen: {framed:?}");
    // The bar is the card colour, drawn by the compositor.
    let frame = h.capture(0);
    let bar = frame.at(geo.loc.x + 10, geo.loc.y - 10);
    assert_eq!(bar & 0x00ff_ffff, 0x0017_1717, "{bar:08x}");
    assert_eq!(frame.at(geo.loc.x + 10, geo.loc.y + 10), BLUE);

    // Maximized: the frame stays, the window fills the rest of the work area.
    let max_x = (geo.loc.x + geo.size.w - 2 * 28 - 4 + 10) as f64;
    h.with(move |ede| {
        ede.pointer_motion_to((max_x, (geo.loc.y - 18) as f64).into(), 0);
        ede.pointer_button(0x110, smithay::backend::input::ButtonState::Pressed, 0);
        ede.pointer_button(0x110, smithay::backend::input::ButtonState::Released, 0);
    });
    wait_for(&mut app, |c| c.state.toplevels[t.index].size.1 > 0 && c.state.toplevels[t.index].size.1 < 600);
    let (max_geo, tile) = h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        (ede.desk.space.element_geometry(&w).unwrap(), window_state(&w).tile)
    });
    assert_eq!(tile, Some(Tile::Maximized));
    assert_eq!(max_geo.loc.y, ede_compositor::frames::HEIGHT, "the bar sits at the top of the work area");

    // The close button asks the app to close.
    let close_x = (max_geo.loc.x + max_geo.size.w - 28 - 4 + 10) as f64;
    h.with(move |ede| {
        ede.pointer_motion_to((close_x, (max_geo.loc.y - 18) as f64).into(), 0);
        ede.pointer_button(0x110, smithay::backend::input::ButtonState::Pressed, 0);
        ede.pointer_button(0x110, smithay::backend::input::ButtonState::Released, 0);
    });
    wait_for(&mut app, |c| c.state.toplevels[t.index].closed);

    // Client-side decorations: no frame.
    let csd = app.toplevel("Browser");
    app.decorate(&csd, Some(Mode::ClientSide));
    app.draw(&csd, 300, 200, RED);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&csd.index) == Some(&(Mode::ClientSide as u32)));
    assert!(h.with(|ede| {
        let w = ede.desk.space.elements().last().cloned().unwrap();
        ede.frame_height(&w) == 0
    }));
}

/// #EDE-16: with no shell subscribed the compositor draws the recovery
/// screen; a shell that subscribes clears it.
#[test]
fn the_recovery_screen_shows_without_a_shell() {
    let h = harness(&[(800, 600)]);
    assert_ne!(h.capture(0).at(400, 300) & 0x00ff_ffff, 0x0017_1717, "still within the start grace");
    h.with(|ede| ede.recovery.start_grace = Duration::ZERO);
    assert_eq!(h.capture(0).at(400, 300) & 0x00ff_ffff, 0x0017_1717, "the card in the middle");
    let mut shell = h.ipc();
    shell.subscribe().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(h.capture(0).at(400, 300), BACKGROUND);
    drop(shell);
    std::thread::sleep(Duration::from_millis(100));
    h.with(|ede| ede.recovery.return_grace = Duration::ZERO);
    assert_eq!(h.capture(0).at(400, 300) & 0x00ff_ffff, 0x0017_1717, "gone for longer than the grace");
}

/// Presses the left button at `at` and hands the press serial back, as a
/// client-side title bar does before it asks for a move or a resize.
fn press_on_window(h: &Harness, c: &mut Session, at: (f64, f64)) -> u32 {
    c.state.press_serial = None;
    h.with(move |ede| {
        ede.pointer_motion_to(at.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    wait_for(c, |c| c.state.press_serial.is_some());
    c.state.press_serial.unwrap()
}

/// Drags the held button to `to` in a few steps and lets go.
fn drag_to(h: &Harness, from: (f64, f64), to: (f64, f64)) {
    h.with(move |ede| {
        for i in 1..=4 {
            let t = i as f64 / 4.0;
            ede.pointer_motion_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t).into(), 1 + i);
        }
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 10);
    });
}

/// #EDE-65: a client that draws its own title bar (GTK, gpui) moves and
/// resizes through xdg_toplevel's requests: the drag follows the pointer,
/// a resize respects the edge and the client's minimum size, and a
/// maximized window dragged off its tile stays under the pointer even
/// though the client asked only past its own drag threshold.
#[test]
fn a_client_side_title_bar_moves_resizes_and_unmaximizes_its_window() {
    use wayland_protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let _pointer = c.pointer();
    let seat = c.state.seat.clone().unwrap();
    let t = c.toplevel("csd");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    let start = windows(&h)[0].1;
    assert_eq!(h.with(|ede| ede.frame_height(ede.desk.space.elements().next().unwrap())), 0, "no xdg-decoration: the client draws its own bar");

    // Move: the header drag.
    let grab = ((start.loc.x + 150) as f64, (start.loc.y + 10) as f64);
    let serial = press_on_window(&h, &mut c, grab);
    t.toplevel._move(&seat, serial);
    c.roundtrip();
    drag_to(&h, grab, (grab.0 - 100.0, grab.1 + 140.0));
    c.roundtrip();
    let moved = windows(&h)[0].1;
    assert_eq!(moved.loc, (start.loc.x - 100, start.loc.y + 140).into());

    // Resize from the bottom-right corner.
    let corner = ((moved.loc.x + 399) as f64, (moved.loc.y + 299) as f64);
    let serial = press_on_window(&h, &mut c, corner);
    t.toplevel.resize(&seat, serial, ResizeEdge::BottomRight);
    c.roundtrip();
    h.with(move |ede| ede.pointer_motion_to((corner.0 + 100.0, corner.1 + 50.0).into(), 2));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (500, 350) && c.state.toplevels[0].states.contains(&XdgState::Resizing));
    c.draw_configured(&t, 0, 0, RED);
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 3));
    wait_for(&mut c, |c| !c.state.toplevels[0].states.contains(&XdgState::Resizing));
    c.draw_configured(&t, 0, 0, RED);
    assert_eq!(windows(&h)[0].1, Rectangle::new(moved.loc, (500, 350).into()));

    // From the top-left corner, past the client's minimum size: clamped,
    // and the bottom-right corner stays put.
    t.toplevel.set_min_size(200, 150);
    c.draw_configured(&t, 0, 0, RED);
    let top_left = ((moved.loc.x + 1) as f64, (moved.loc.y + 1) as f64);
    let serial = press_on_window(&h, &mut c, top_left);
    t.toplevel.resize(&seat, serial, ResizeEdge::TopLeft);
    c.roundtrip();
    h.with(|ede| ede.pointer_motion_to((1200.0, 780.0).into(), 2));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (200, 150));
    c.draw_configured(&t, 0, 0, RED);
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 3));
    c.roundtrip();
    c.draw_configured(&t, 0, 0, RED);
    let small = windows(&h)[0].1;
    assert_eq!(small, Rectangle::new((moved.loc.x + 300, moved.loc.y + 200).into(), (200, 150).into()));

    // Double-click on its header = the client's maximize request.
    t.toplevel.set_maximized();
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800) && c.state.toplevels[0].states.contains(&XdgState::Maximized));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| windows(&h)[0].1.size == (1280, 800).into());

    // Dragged off by its header: the client asks for the move only after
    // its threshold, the window comes back floating under the pointer.
    let header = (640.0, 10.0);
    let serial = press_on_window(&h, &mut c, header);
    h.with(|ede| ede.pointer_motion_to((646.0, 30.0).into(), 2));
    t.toplevel._move(&seat, serial);
    c.roundtrip();
    drag_to(&h, (646.0, 30.0), (700.0, 300.0));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (200, 150) && !c.state.toplevels[0].states.contains(&XdgState::Maximized));
    c.draw_configured(&t, 0, 0, RED);
    let floating = windows(&h)[0].1;
    assert_eq!(h.with(|ede| window_state(ede.desk.space.elements().next().unwrap()).tile), None);
    assert_eq!(300 - floating.loc.y, 10, "the pointer holds the header where it grabbed it: {floating:?}");
    assert!(floating.to_f64().contains((700.0, 300.0)), "{floating:?}");
}

/// #EDE-65: the server-side bar has the IDE's controls (minimize next to
/// maximize and close), and a client-decorated window stacked over that bar
/// takes a press there itself.
#[test]
fn the_frame_minimizes_and_a_window_above_it_keeps_its_own_presses() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let h = harness(&[(800, 600)]);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    let geo = windows(&h)[0].1;
    let bar_y = (geo.loc.y - 18) as f64;

    // A client-decorated window over the bar's title.
    let mut other = Session::connect(h.connect());
    let _pointer = other.pointer();
    let csd = other.toplevel("Calculator");
    other.draw(&csd, 200, 200, RED);
    wait_for(&mut other, |_| windows(&h).len() == 2);
    let over = (geo.loc.x - 50, geo.loc.y - 100);
    h.with(move |ede| {
        // Another app's window opens behind (#EDE-82): bring it in front.
        let w = ede.desk.space.elements().next().cloned().unwrap();
        ede.desk.space.map_element(w, over, true);
    });
    other.state.press_serial = None;
    let title = ((geo.loc.x + 20) as f64, bar_y);
    h.with(move |ede| {
        ede.pointer_motion_to(title.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    wait_for(&mut other, |c| c.state.press_serial.is_some());
    assert_eq!(windows(&h)[0].1, geo, "the frame under it did not start a move");

    // Minimize: third from the right; the window leaves the screen and
    // comes back where it was.
    let min_x = (geo.loc.x + geo.size.w - 4 - 2 * 28 - 14) as f64;
    h.with(move |ede| {
        ede.pointer_motion_to((min_x, bar_y).into(), 3);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 4);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 5);
    });
    assert!(h.with(|ede| ede.desk.space.elements().count() == 1 && ede.desk.minimized.len() == 1));
    let restored = h.with(|ede| {
        let w = ede.desk.minimized[0].clone();
        ede.restore_window(&w);
        ede.desk.space.element_geometry(&w)
    });
    assert_eq!(restored, Some(geo));
}

/// #EDE-103: a press on a server-side bar's button is the frame's: the
/// other app's window under the bar never sees it.
#[test]
fn a_press_on_a_title_bar_button_never_reaches_the_window_under_the_bar() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let h = harness(&[(800, 600)]);
    let mut under = Session::connect(h.connect());
    let _pointer = under.pointer();
    let b = under.toplevel("Browser");
    under.draw(&b, 700, 500, RED);
    wait_for(&mut under, |_| windows(&h).len() == 1);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    wait_for(&mut app, |_| windows(&h).len() == 2);
    // The terminal in front (another app's window opens behind, #EDE-82).
    let (geo, browser) = h.with(|ede| {
        let terminal = ede.desk.space.elements().find(|w| ede.is_decorated(w)).cloned().unwrap();
        let browser = ede.desk.space.elements().find(|w| !ede.is_decorated(w)).cloned().unwrap();
        ede.focus(DeskId::PERSON, Some(terminal.clone()));
        (ede.desk.space.element_geometry(&terminal).unwrap(), ede.desk.space.element_geometry(&browser).unwrap())
    });
    let close = ((geo.loc.x + geo.size.w - 18) as f64, (geo.loc.y - 18) as f64);
    assert!(browser.to_f64().contains(close), "the bar's close button lies over the browser");
    h.with(move |ede| {
        ede.pointer_motion_to(close.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    wait_for(&mut app, |c| c.state.toplevels[t.index].closed);
    under.roundtrip();
    assert_eq!(under.state.press_serial, None, "the browser under the bar got the press");
}

/// #EDE-103: a fullscreen window is all its output draws, so it alone
/// takes the pointer: a click where the hidden panel lies is the window's.
#[test]
fn a_fullscreen_window_takes_the_click_where_the_hidden_panel_lies() {
    let h = harness(&[(1280, 800)]);
    let mut shell = Session::connect(h.connect());
    let _shell_pointer = shell.pointer();
    let panel = shell.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    shell.draw_layer(&panel, GREEN);
    let mut c = Session::connect(h.connect());
    let _pointer = c.pointer();
    let t = c.toplevel("video");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| windows(&h).len() == 1);
    t.toplevel.set_fullscreen(None);
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].states.contains(&XdgState::Fullscreen));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| h.capture(0).at(640, 790) == RED);
    h.with(|ede| {
        ede.pointer_motion_to((640.0, 790.0).into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    c.roundtrip();
    shell.roundtrip();
    assert_eq!(shell.state.press_serial, None, "the hidden panel took the click");
    assert!(c.state.press_serial.is_some(), "the fullscreen window did not get the click");
}

/// #EDE-119: a press on a shell layer drawn above the windows (a toast)
/// is the layer's: the title bar under it neither closes nor moves its
/// window.
#[test]
fn a_press_on_a_layer_over_a_title_bar_is_the_layers() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let h = harness(&[(800, 600)]);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    wait_for(&mut app, |_| windows(&h).len() == 1);
    let geo = windows(&h)[0].1;
    let bar_y = geo.loc.y - 18;
    let close = (geo.loc.x + geo.size.w - 18, bar_y);
    let title = (geo.loc.x + 20, bar_y);

    // A toast: a top layer over the whole bar.
    let mut shell = Session::connect(h.connect());
    let _pointer = shell.pointer();
    let toast = shell.layer("toast", Anchor::empty(), (700, 500), 0);
    shell.draw_layer(&toast, GREEN);
    wait_for(&mut shell, |_| h.capture(0).at(close.0, close.1) == GREEN);
    assert_eq!(h.capture(0).at(title.0, title.1), GREEN, "the layer covers the bar's title too");

    // The bar's close button lies under the layer.
    h.with(move |ede| {
        ede.pointer_motion_to((close.0 as f64, close.1 as f64).into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    app.roundtrip();
    assert!(!app.state.toplevels[t.index].closed, "the bar under the layer closed its window");
    wait_for(&mut shell, |c| c.state.press_serial.is_some());

    // So does its title: no move starts.
    shell.state.press_serial = None;
    h.with(move |ede| {
        ede.pointer_motion_to((title.0 as f64, title.1 as f64).into(), 3);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 4);
        ede.pointer_motion_to((title.0 as f64 + 60.0, title.1 as f64 + 40.0).into(), 5);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 6);
    });
    wait_for(&mut shell, |c| c.state.press_serial.is_some());
    assert_eq!(windows(&h)[0].1, geo, "the bar under the layer moved its window");
}

/// A decorated window whose bar's close button lies at (100, 450), under a
/// popup of the bottom panel (the start menu under the taskbar); a click
/// there. Returns whether the window was closed and whether the popup's
/// client got the press.
fn click_a_panel_popup_over_a_close_button(grab: bool) -> (bool, bool) {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let h = harness(&[(800, 600)]);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    wait_for(&mut app, |_| windows(&h).len() == 1);
    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        ede.desk.space.map_element(w, (100 + 18 - 300, 450 + 18), true);
    });
    let geo = windows(&h)[0].1;
    assert_eq!((geo.loc.x + geo.size.w - 18, geo.loc.y - 18), (100, 450), "the bar's close button");

    let mut shell = Session::connect(h.connect());
    let _pointer = shell.pointer();
    let panel = shell.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    shell.draw_layer(&panel, GREEN);
    let _menu = shell.layer_popup(&panel, (300, 300), grab, RED);
    wait_for(&mut shell, |_| h.capture(0).at(100, 450) == RED);

    h.with(|ede| {
        ede.pointer_motion_to((100.0, 450.0).into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    app.roundtrip();
    shell.roundtrip();
    (app.state.toplevels[t.index].closed, shell.state.press_serial.is_some())
}

/// #EDE-123: a press inside the start menu (a popup of the panel) where a
/// window lies beneath is the menu's: that window is neither focused nor
/// raised, and the menu keeps the keyboard it had.
#[test]
fn a_press_on_a_layer_popup_over_a_window_leaves_the_window_and_the_keyboard_alone() {
    let h = harness(&[(800, 600)]);
    let mut under = Session::connect(h.connect());
    let _under_pointer = under.pointer();
    under.keyboard();
    let b = under.toplevel("Browser");
    under.draw(&b, 300, 200, RED);
    wait_for(&mut under, |_| windows(&h).len() == 1);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Terminal");
    app.draw(&t, 200, 100, BLUE);
    wait_for(&mut app, |_| windows(&h).len() == 2);
    // The browser where the menu will open, the terminal beside it, in
    // front and typed into.
    h.with(|ede| {
        let title = |w: &smithay::desktop::Window| smithay::wayland::compositor::with_states(w.toplevel().unwrap().wl_surface(), |s| s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().unwrap().lock().unwrap().title.clone());
        let browser = ede.desk.space.elements().find(|w| title(w).as_deref() == Some("Browser")).cloned().unwrap();
        let terminal = ede.desk.space.elements().find(|w| title(w).as_deref() == Some("Terminal")).cloned().unwrap();
        ede.desk.space.map_element(browser, (50, 300), false);
        ede.desk.space.map_element(terminal.clone(), (500, 50), false);
        ede.focus(DeskId::PERSON, Some(terminal));
    });
    let order = |h: &Harness| windows(h).into_iter().map(|(title, _)| title).collect::<Vec<_>>();
    assert_eq!(order(&h), ["Browser", "Terminal"]);

    let mut shell = Session::connect(h.connect());
    let _pointer = shell.pointer();
    shell.keyboard();
    let panel = shell.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 40), 40);
    shell.draw_layer(&panel, GREEN);
    let menu = shell.layer_popup(&panel, (300, 300), true, 0xffff_ff00);
    wait_for(&mut shell, |_| h.capture(0).at(100, 450) == 0xffff_ff00);
    wait_for(&mut shell, |c| c.state.keyboard_focus.as_ref() == Some(&menu.surface));
    assert!(windows(&h)[0].1.to_f64().contains((100.0, 450.0)), "the browser lies under that spot of the menu");

    h.with(|ede| {
        ede.pointer_motion_to((100.0, 450.0).into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 2);
    });
    wait_for(&mut shell, |c| c.state.press_serial.is_some());
    under.roundtrip();
    app.roundtrip();
    shell.roundtrip();
    assert_eq!(under.state.press_serial, None, "the window under the menu got the press");
    assert_eq!(order(&h), ["Browser", "Terminal"], "the window under the menu was raised");
    assert!(h.with(|ede| ede.focused_window(DeskId::PERSON).is_none()), "a window took the keyboard from the menu");
    assert_eq!(shell.state.keyboard_focus.as_ref(), Some(&menu.surface), "the menu lost the keyboard");
    assert_eq!(under.state.keyboard_focus, None, "the window under the menu took the keyboard");
}

/// #EDE-119: the same for a popup of a layer above the windows.
#[test]
fn a_press_on_a_layer_popup_over_a_title_bar_is_the_popups() {
    assert_eq!(click_a_panel_popup_over_a_close_button(false), (false, true), "(window closed, popup got the press)");
}

/// #EDE-119: and for one that holds the keyboard grab, as the start menu does.
#[test]
fn a_press_on_a_grabbing_layer_popup_over_a_title_bar_is_the_popups() {
    assert_eq!(click_a_panel_popup_over_a_close_button(true), (false, true), "(window closed, popup got the press)");
}

/// #EDE-250: at 200 % X11 apps draw at the full resolution and know it.
/// Xwayland's root is the output in physical pixels, its windows show at
/// half their X size (sharp, not stretched), and X11 apps are told the
/// scale (`Xft.dpi` and `_XWAYLAND_GLOBAL_OUTPUT_SCALE`); a change of the
/// scale reaches them live.
#[cfg(feature = "xwayland")]
#[test]
fn x11_apps_draw_at_the_outputs_scale() {
    use x11rb::{connection::Connection, protocol::xproto::{AtomEnum, ConnectionExt as _}};
    let h = harness(&[(1280, 800)]);
    h.ipc().set_output("HEADLESS-1", None, Some(2.0), None).unwrap();
    let Some(conn) = xwayland(&h) else { return };
    let root = conn.setup().roots[0].root;
    let resources = |conn: &x11rb::rust_connection::RustConnection| {
        let reply = conn.get_property(false, root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 1 << 16).unwrap().reply().unwrap();
        String::from_utf8_lossy(&reply.value).to_string()
    };
    let wait = |what: &str, mut ok: Box<dyn FnMut() -> bool + '_>| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait("Xft.dpi 192", Box::new(|| resources(&conn).contains("Xft.dpi:\t192")));
    let atom = conn.intern_atom(false, b"_XWAYLAND_GLOBAL_OUTPUT_SCALE").unwrap().reply().unwrap().atom;
    // The compositor writes RESOURCE_MANAGER first and the scale atom after a
    // round trip (scaling.rs `write_root_resources`): wait for it too, or a
    // slow runner reads it before it lands.
    let global_scale = |conn: &x11rb::rust_connection::RustConnection| conn.get_property(false, root, atom, AtomEnum::CARDINAL, 0, 1).unwrap().reply().unwrap().value32().and_then(|mut v| v.next());
    wait("_XWAYLAND_GLOBAL_OUTPUT_SCALE 2", Box::new(|| global_scale(&conn) == Some(2)));
    wait("the root in physical pixels", Box::new(|| conn.get_geometry(root).unwrap().reply().unwrap().width == 1280));

    let win = map_x11(&h, &conn, None);
    let logical = h.with(move |ede| ede.desk.space.elements().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == win)).and_then(|w| ede.desk.space.element_geometry(w)).unwrap().size);
    assert_eq!((logical.w, logical.h), (160, 120), "a 320×240 X window is 160×120 on a 200 % output");

    h.ipc().set_output("HEADLESS-1", None, Some(1.5), None).unwrap();
    wait("Xft.dpi 144 after the change", Box::new(|| resources(&conn).contains("Xft.dpi:\t144")));
    // Same size on screen, more X pixels per logical one: 160×120 at 1.5.
    wait("the window keeps its size on screen", Box::new(|| conn.get_geometry(win).unwrap().reply().unwrap().width == 240));
}

/// Alt+drag from `from` to `to` with the button still held (the release
/// is the caller's, [`release`]).
fn alt_drag_hold(h: &Harness, from: (f64, f64), to: (f64, f64)) {
    key(h, KEY_LEFTALT, KeyState::Pressed);
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
        for i in 1..=4 {
            let t = i as f64 / 4.0;
            ede.pointer_motion_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t).into(), 1 + i);
        }
    });
}

fn release(h: &Harness) {
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 100));
    key(h, KEY_LEFTALT, KeyState::Released);
}

fn first_tile(h: &Harness) -> Option<Tile> {
    h.with(|ede| window_state(ede.desk.space.elements().next().unwrap()).tile)
}

fn preview(h: &Harness) -> Option<Rectangle<i32, smithay::utils::Logical>> {
    h.with(|ede| ede.desk.tile_preview.shown.as_ref().map(|(_, r)| *r))
}

/// Muffin's edge tiling while a window moves: the tile a release would
/// fill shows under it (a ring around a translucent fill) as soon as the
/// pointer reaches the edge, and goes when it leaves; a release there
/// tiles: the top edge maximizes, a side takes half, a corner a quarter.
#[test]
fn a_move_to_an_edge_previews_the_tile_and_the_release_tiles_it() {
    // The palette ring (#EDE-301: #a1a1aa; `text::colour::RING`).
    const RING: u32 = 0xffa1_a1aa;
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());

    // The left edge: the left half, previewed under the window.
    alt_drag_hold(&h, (640.0, 400.0), (0.0, 400.0));
    assert_eq!(preview(&h), Some(Rectangle::new((0, 0).into(), (640, 800).into())));
    let frame = h.capture(0);
    assert_eq!(frame.at(639, 400), RING, "the preview's ring");
    let fill = frame.at(400, 100);
    assert!(fill != BACKGROUND && fill != RING, "a translucent fill: {fill:08x}");
    assert_eq!(frame.at(100, 400), RED, "the window stays above its preview");
    assert_eq!(first_tile(&h), None, "nothing tiles before the release");
    // Back off the edge: the preview goes.
    h.with(|ede| ede.pointer_motion_to((300.0, 400.0).into(), 50));
    assert_eq!(preview(&h), None);
    assert_ne!(h.capture(0).at(639, 400), RING);
    h.with(|ede| ede.pointer_motion_to((0.0, 400.0).into(), 51));
    release(&h);
    assert_eq!(preview(&h), None, "the release clears it");
    assert_eq!(first_tile(&h), Some(Tile::Left));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (640, 800));

    // A quarter from the top-right corner (pulled off the half first).
    c.draw_configured(&t, 0, 0, RED);
    alt_drag_hold(&h, (320.0, 400.0), (1279.0, 0.0));
    assert_eq!(preview(&h), Some(Rectangle::new((640, 0).into(), (640, 400).into())));
    release(&h);
    assert_eq!(first_tile(&h), Some(Tile::TopRight));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (640, 400));

    // The top edge maximizes.
    c.draw_configured(&t, 0, 0, RED);
    alt_drag_hold(&h, (960.0, 200.0), (640.0, 0.0));
    assert_eq!(preview(&h), Some(Rectangle::new((0, 0).into(), (1280, 800).into())));
    release(&h);
    assert_eq!(first_tile(&h), Some(Tile::Maximized));
    wait_for(&mut c, |c| c.state.toplevels[0].states.contains(&XdgState::Maximized));
}

/// A maximized window dragged away comes back at its floating size with
/// the pointer at the same fraction of its width it grabbed the
/// maximized one at (Muffin).
#[test]
fn a_maximized_window_dragged_away_floats_under_the_pointer_at_the_same_grab_point() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    c.draw(&t, 400, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    chord(&h, KEY_LEFTALT, KEY_F10);
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800));
    c.draw_configured(&t, 0, 0, RED);
    // Grabbed at a quarter of its width, 20 px down.
    alt_drag(&h, (320.0, 20.0), (500.0, 420.0));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (400, 300));
    c.draw_configured(&t, 0, 0, RED);
    assert_eq!(first_tile(&h), None);
    let geo = windows(&h)[0].1;
    assert_eq!(geo, Rectangle::new((400, 400).into(), (400, 300).into()), "a quarter of 400 left of the pointer, 20 px above it");
}

/// Muffin's size rules for tiling: a window whose minimum width is more
/// than half the screen takes no half (no preview either) but still
/// maximizes; one of a fixed size (minimum = maximum) neither maximizes
/// nor tiles, whether asked by a key, its own request or the frame.
#[test]
fn tiling_respects_the_clients_minimum_and_fixed_sizes() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = c.toplevel("w");
    c.draw(&t, 700, 300, RED);
    t.toplevel.set_min_size(700, 300);
    c.draw_configured(&t, 700, 300, RED);
    wait_for(&mut c, |_| !windows(&h).is_empty());
    alt_drag_hold(&h, (640.0, 400.0), (0.0, 400.0));
    assert_eq!(preview(&h), None, "640 px can't hold its 700 px minimum");
    release(&h);
    assert_eq!(first_tile(&h), None);
    chord(&h, KEY_LEFTMETA, KEY_LEFT);
    assert_eq!(first_tile(&h), None, "Super+Left neither");
    chord(&h, KEY_LEFTALT, KEY_F10);
    assert_eq!(first_tile(&h), Some(Tile::Maximized), "the whole screen holds it");
    chord(&h, KEY_LEFTALT, KEY_F5);
    wait_for(&mut c, |c| c.state.toplevels[0].size == (700, 300));
    c.draw_configured(&t, 0, 0, RED);

    // Fixed size.
    t.toplevel.set_max_size(700, 300);
    c.draw_configured(&t, 0, 0, RED);
    chord(&h, KEY_LEFTALT, KEY_F10);
    assert_eq!(first_tile(&h), None, "a fixed size never maximizes");
    let configures = c.state.toplevels[0].configures;
    t.toplevel.set_maximized();
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].configures > configures);
    assert!(!c.state.toplevels[0].states.contains(&XdgState::Maximized), "its own request is answered, unmaximized");
    assert_eq!(first_tile(&h), None);
    let from = { let g = windows(&h)[0].1; ((g.loc.x + 350) as f64, (g.loc.y + 150) as f64) };
    alt_drag(&h, from, (640.0, 0.0));
    assert_eq!(first_tile(&h), None, "nor from the top edge");
}

/// Muffin: a double click on the title bar maximizes, another restores.
#[test]
fn a_double_click_on_the_title_bar_maximizes_and_restores() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let h = harness(&[(1280, 800)]);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 400, 300, BLUE);
    wait_for(&mut app, |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    let geo = windows(&h)[0].1;
    let click = |at: (f64, f64)| {
        h.with(move |ede| {
            ede.pointer_motion_to(at.into(), 0);
            ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
            ede.pointer_button(BTN_LEFT, ButtonState::Released, 0);
        })
    };
    let title = ((geo.loc.x + 60) as f64, (geo.loc.y - 18) as f64);
    click(title);
    click(title);
    assert_eq!(first_tile(&h), Some(Tile::Maximized));
    wait_for(&mut app, |c| c.state.toplevels[0].states.contains(&XdgState::Maximized));
    app.draw_configured(&t, 0, 0, BLUE);
    let max = windows(&h)[0].1;
    let title = ((max.loc.x + 60) as f64, (max.loc.y - 18) as f64);
    click(title);
    click(title);
    assert_eq!(first_tile(&h), None);
    wait_for(&mut app, |c| c.state.toplevels[0].size == (400, 300));
    app.draw_configured(&t, 0, 0, BLUE);
    assert_eq!(windows(&h)[0].1, geo, "back where it was");
}

/// The X11 window `win` as the compositor's window.
#[cfg(feature = "xwayland")]
fn x11_tile(h: &Harness, win: u32) -> Option<Tile> {
    h.with(move |ede| {
        let w = ede.desk.space.elements().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == win)).cloned().unwrap();
        window_state(&w).tile
    })
}

#[cfg(feature = "xwayland")]
fn x11_atom(conn: &x11rb::rust_connection::RustConnection, name: &[u8]) -> u32 {
    use x11rb::protocol::xproto::ConnectionExt as _;
    conn.intern_atom(false, name).unwrap().reply().unwrap().atom
}

/// EWMH lets a client name one maximized atom per message: the two
/// halves as two messages maximize, either one removed restores (Muffin
/// keeps the half state; eDE has none, so a lone half restores).
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_maximize_named_one_atom_at_a_time_holds() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let (vert, horz) = (x11_atom(&conn, b"_NET_WM_STATE_MAXIMIZED_VERT"), x11_atom(&conn, b"_NET_WM_STATE_MAXIMIZED_HORZ"));
    let full = Rectangle::new((0, 0).into(), (1280, 800).into());
    // Two messages, each one atom (add).
    x11_ask(&conn, win, b"_NET_WM_STATE", [1, vert, 0, 1, 0]);
    x11_ask(&conn, win, b"_NET_WM_STATE", [1, horz, 0, 1, 0]);
    wait_for_x11_geometry(&h, win, full);
    assert_eq!(x11_tile(&h, win), Some(Tile::Maximized));
    // Removing one restores.
    x11_ask(&conn, win, b"_NET_WM_STATE", [0, horz, 0, 1, 0]);
    wait_for_x11_geometry(&h, win, geo);
    x11_ask(&conn, win, b"_NET_WM_STATE", [0, vert, 0, 1, 0]);
    // Toggles, one atom each (a double click on an app's own title bar).
    x11_ask(&conn, win, b"_NET_WM_STATE", [2, vert, 0, 1, 0]);
    x11_ask(&conn, win, b"_NET_WM_STATE", [2, horz, 0, 1, 0]);
    wait_for_x11_geometry(&h, win, full);
    x11_ask(&conn, win, b"_NET_WM_STATE", [2, vert, 0, 1, 0]);
    x11_ask(&conn, win, b"_NET_WM_STATE", [2, horz, 0, 1, 0]);
    wait_for_x11_geometry(&h, win, geo);
    // In order after them: once maximized again, the toggles are all in.
    x11_maximize(&conn, win, 1);
    wait_for_x11_geometry(&h, win, full);
}

/// A double click on Steam's own title bar: the second press starts a
/// move, then the unmaximize toggle arrives. The drag ends; the window
/// floats where it was, not where the maximized one stood.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_unmaximize_mid_drag_ends_the_drag_and_restores_in_place() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    x11_maximize(&conn, win, 1);
    let full = Rectangle::new((0, 0).into(), (1280, 800).into());
    wait_for_x11_geometry(&h, win, full);
    let from = (600.0, 10.0);
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    x11_ask(&conn, win, b"_NET_WM_MOVERESIZE", [600, 10, 8, 1, 1]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !moving(&h) {
        assert!(Instant::now() < deadline, "the move never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    x11_maximize(&conn, win, 2);
    wait_for_x11_geometry(&h, win, geo);
    for i in 0..5 {
        h.with(move |ede| ede.pointer_motion_to((from.0 + 3.0 + i as f64, from.1 + 2.0).into(), 10 + i));
    }
    assert_eq!(x11_geometry(&h, win), geo, "no drag pulled it");
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 100));
}

/// Is a move grab running?
fn moving(h: &Harness) -> bool {
    h.with(|ede| ede.desk.seat.get_pointer().unwrap().with_grab(|_, g| g.downcast_ref::<ede_compositor::grabs::MoveSurfaceGrab>().is_some()).unwrap_or(false))
}

/// `_NET_WM_MOVERESIZE_CANCEL` (11): the client's own drag ends where the
/// window is, with the button still held.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_moveresize_cancel_ends_the_drag() {
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 100) as f64, (geo.loc.y + 10) as f64);
    let moved = Rectangle::new((geo.loc.x + 30, geo.loc.y + 20).into(), geo.size);
    h.with(move |ede| {
        ede.pointer_motion_to(from.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    x11_ask(&conn, win, b"_NET_WM_MOVERESIZE", [from.0 as u32, from.1 as u32, 8, 1, 1]);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut step = 0;
    while x11_geometry(&h, win) != moved {
        step += 1;
        h.with(move |ede| ede.pointer_motion_to((from.0 + 30.0, from.1 + 20.0).into(), 1 + step));
        assert!(Instant::now() < deadline, "the drag never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    x11_ask(&conn, win, b"_NET_WM_MOVERESIZE", [0, 0, 11, 1, 1]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while moving(&h) {
        assert!(Instant::now() < deadline, "the cancel never ended the drag");
        std::thread::sleep(Duration::from_millis(20));
    }
    for i in 0..5 {
        h.with(move |ede| ede.pointer_motion_to((from.0 + 200.0 + i as f64, from.1 + 100.0).into(), 1000 + i));
    }
    assert_eq!(x11_geometry(&h, win), moved, "it stays where the drag was cancelled");
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 2000));
}

/// Steam's own title bar dragged to the left edge: the preview shows,
/// the release tiles it to the left half; dragged off again it floats at
/// its old size under the pointer. A `WM_NORMAL_HINTS` minimum wider than
/// half the screen takes no half.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_client_drag_tiles_at_the_edge_and_respects_its_minimum() {
    use x11rb::{connection::Connection, properties::WmSizeHints};
    let h = harness(&[(1280, 800)]);
    let Some(conn) = xwayland(&h) else { return };
    let win = map_x11(&h, &conn, Some([2, 0, 0, 0, 0]));
    let geo = x11_geometry(&h, win);
    let from = ((geo.loc.x + 80) as f64, (geo.loc.y + 10) as f64);
    let at_edge = Rectangle::new((geo.loc.x - from.0 as i32, geo.loc.y + 100).into(), geo.size);
    x11_moveresize(&h, &conn, win, 8, from, (0.0, from.1 + 100.0), at_edge);
    // x11_moveresize released: the window took the left half.
    let half = Rectangle::new((0, 0).into(), (640, 800).into());
    wait_for_x11_geometry(&h, win, half);
    wait_for_x_size(&conn, win, (640, 800));
    assert_eq!(x11_tile(&h, win), Some(Tile::Left));

    // Off the tile, grabbed at a quarter of the half: a quarter of 320.
    let grab = (160.0, 10.0);
    h.with(move |ede| {
        ede.pointer_motion_to(grab.into(), 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 1);
    });
    x11_ask(&conn, win, b"_NET_WM_MOVERESIZE", [160, 10, 8, 1, 1]);
    let want = Rectangle::new((600 - 80, 300 - 10).into(), geo.size);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut step = 0;
    while x11_geometry(&h, win) != want {
        step += 1;
        h.with(move |ede| ede.pointer_motion_to((600.0, 300.0).into(), 1 + step));
        assert!(Instant::now() < deadline, "never floated under the pointer: {:?}", x11_geometry(&h, win));
        std::thread::sleep(Duration::from_millis(20));
    }
    h.with(|ede| ede.pointer_button(BTN_LEFT, ButtonState::Released, 1000));
    wait_for_x_size(&conn, win, (geo.size.w, geo.size.h));
    assert_eq!(x11_tile(&h, win), None);

    // A minimum wider than half: the left edge takes nothing.
    let mut hints = WmSizeHints::new();
    hints.min_size = Some((700, 200));
    hints.set_normal_hints(&conn, win).unwrap().check().unwrap();
    conn.flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.with(move |ede| ede.desk.space.elements().find_map(|w| w.x11_surface().filter(|x| x.window_id() == win).and_then(|x| x.min_size()))) != Some((700, 200).into()) {
        assert!(Instant::now() < deadline, "the compositor never read the hints");
        std::thread::sleep(Duration::from_millis(20));
    }
    let now = x11_geometry(&h, win);
    let from = ((now.loc.x + 80) as f64, (now.loc.y + 10) as f64);
    let at_edge = Rectangle::new((now.loc.x - from.0 as i32, now.loc.y).into(), now.size);
    x11_moveresize(&h, &conn, win, 8, from, (0.0, from.1), at_edge);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(x11_tile(&h, win), None, "no half for a 700 px minimum");
    assert_eq!(x11_geometry(&h, win), at_edge);
}
