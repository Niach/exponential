//! #EDE-139 headless: windows after a display change. A scale or mode
//! change, a resize under the session and an unplug leave every window on
//! an output: the outputs close ranks and their windows go along, tiled and
//! fullscreen windows fill their output again, a window parked on another
//! workspace comes back on one, and who is in front stays.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, desk::DeskId, layout::Tile, Config, Ede};
use smithay::{
    desktop::Window,
    utils::{Logical, Rectangle},
};
use wayland_protocols::xdg::shell::client::xdg_toplevel::State as XdgState;

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;

type Rect = Rectangle<i32, Logical>;

fn harness(outputs: &[(i32, i32)]) -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    Harness::start(config, outputs)
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn title(w: &Window) -> String {
    smithay::wayland::compositor::with_states(w.toplevel().unwrap().wl_surface(), |s| {
        s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().unwrap().lock().unwrap().title.clone().unwrap_or_default()
    })
}

fn window(ede: &Ede, name: &str) -> Window {
    ede.all_windows().into_iter().find(|w| title(w) == name).unwrap_or_else(|| panic!("no window {name}"))
}

/// Window geometries in the space, back to front, with their titles.
fn windows(h: &Harness) -> Vec<(String, Rect)> {
    h.with(|ede| ede.desk.space.elements().map(|w| (title(w), ede.desk.space.element_geometry(w).unwrap())).collect())
}

fn geometry(h: &Harness, name: &'static str) -> Rect {
    windows(h).into_iter().find(|(t, _)| t == name).unwrap_or_else(|| panic!("{name} is not on screen")).1
}

fn outputs(h: &Harness) -> Vec<Rect> {
    h.with(|ede| ede.desk.space.outputs().map(|o| ede.desk.space.output_geometry(o).unwrap()).collect())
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

/// A 400×300 window called `name` opens where the pointer is, on `c`.
fn open(h: &Harness, c: &mut Session, name: &'static str, argb: u32) -> common::Toplevel {
    let t = c.toplevel(name);
    c.draw(&t, 400, 300, argb);
    wait_for(c, |_| windows(h).iter().any(|(n, _)| n == name));
    t
}

/// #EDE-139 (1): re-fitting tiled windows after a scale change (the
/// Displays page) puts none above the window being typed into.
#[test]
fn a_display_change_leaves_the_focused_window_in_front_and_activated() {
    let h = harness(&[(1280, 800)]);
    let mut browser = Session::connect(h.connect());
    let b = open(&h, &mut browser, "browser", BLUE);
    b.toplevel.set_maximized();
    browser.roundtrip();
    wait_for(&mut browser, |c| c.state.toplevels[0].size == (1280, 800));
    browser.draw_configured(&b, 0, 0, BLUE);
    let mut term = Session::connect(h.connect());
    term.keyboard();
    let t = open(&h, &mut term, "terminal", RED);
    h.with(|ede| {
        let w = window(ede, "terminal");
        ede.focus(DeskId::PERSON, Some(w));
    });
    wait_for(&mut term, |c| c.state.keyboard_focus.as_ref() == Some(&t.surface) && c.state.toplevels[0].states.contains(&XdgState::Activated));

    h.ipc().set_output("HEADLESS-1", None, Some(1.25), None).unwrap();
    wait_for(&mut browser, |c| c.state.toplevels[0].size == (1024, 640));
    browser.draw_configured(&b, 0, 0, BLUE);
    term.roundtrip();
    let stack: Vec<_> = h.ipc().windows().unwrap().into_iter().map(|w| (w.title.unwrap_or_default(), w.focused)).collect();
    assert_eq!(stack, [("browser".to_string(), false), ("terminal".to_string(), true)], "the maximized window came in front");
    assert!(term.state.toplevels[0].states.contains(&XdgState::Activated));
    assert!(!browser.state.toplevels[0].states.contains(&XdgState::Activated));
}

/// #EDE-139 (2a): scale 2 on a 1920×1080 output leaves 960×540 of it; a
/// window that was at (1300, 700) comes back onto it.
#[test]
fn a_scale_change_brings_back_a_window_it_would_leave_off_screen() {
    let h = harness(&[(1920, 1080)]);
    let mut c = Session::connect(h.connect());
    open(&h, &mut c, "w", BLUE);
    h.with(|ede| {
        let w = window(ede, "w");
        ede.move_window(&w, (1300, 700).into(), false);
    });

    h.ipc().set_output("HEADLESS-1", None, Some(2.0), None).unwrap();
    assert_eq!(outputs(&h), [rect(0, 0, 960, 540)]);
    let g = geometry(&h, "w");
    assert!(rect(0, 0, 960, 540).contains_rect(g), "left off the output at {g:?}");
}

/// #EDE-139 (2b): the left output goes from scale 1 to 1.5. The right one
/// closes up (no gap the pointer cannot cross), its window goes along, and
/// the left output's windows stay on it: a tiled one fills its half again,
/// one near the edge it lost comes back inside it.
#[test]
fn outputs_close_ranks_after_a_scale_change_and_each_keeps_its_windows() {
    let h = harness(&[(1920, 1080), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    open(&h, &mut c, "right", BLUE);
    open(&h, &mut c, "edge", RED);
    let half = open(&h, &mut c, "half", GREEN);
    h.with(|ede| {
        let (right, edge, half) = (window(ede, "right"), window(ede, "edge"), window(ede, "half"));
        ede.move_window(&right, (2020, 100).into(), false);
        ede.move_window(&edge, (1500, 600).into(), false);
        ede.tile(&half, Tile::Right);
    });
    wait_for(&mut c, |c| c.state.toplevels[2].size == (960, 1080));
    c.draw_configured(&half, 0, 0, GREEN);
    wait_for(&mut c, |_| geometry(&h, "half") == rect(960, 0, 960, 1080));

    h.ipc().set_output("HEADLESS-1", None, Some(1.5), None).unwrap();
    assert_eq!(outputs(&h), [rect(0, 0, 1280, 720), rect(1280, 0, 1920, 1080)], "a gap between the outputs");
    assert_eq!(geometry(&h, "right").loc, (1380, 100).into(), "the right output's window went along");
    let edge = geometry(&h, "edge");
    assert!(rect(0, 0, 1280, 720).contains_rect(edge), "the window near the edge left its output: {edge:?}");
    wait_for(&mut c, |c| c.state.toplevels[2].size == (640, 720));
    c.draw_configured(&half, 0, 0, GREEN);
    wait_for(&mut c, |_| geometry(&h, "half") == rect(640, 0, 640, 720));

    // The pointer crosses onto the right output.
    let p = h.with(|ede| {
        ede.pointer_motion_to((1300.0, 500.0).into(), 0);
        ede.desk.seat.get_pointer().unwrap().current_location()
    });
    assert_eq!((p.x, p.y), (1300.0, 500.0));
}

/// #EDE-139 (2): the right output's mode shrinks under the session (a VM
/// window resized). The window it no longer holds comes back inside it,
/// not onto the first output.
#[test]
fn a_resize_under_the_session_keeps_a_window_on_its_own_output() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    open(&h, &mut c, "w", BLUE);
    h.with(|ede| {
        let w = window(ede, "w");
        ede.move_window(&w, (1280 + 1500, 700).into(), false);
        let output = ede.output_named("HEADLESS-2").unwrap();
        output.change_current_state(Some(smithay::output::Mode { size: (1024, 768).into(), refresh: 60_000 }), None, None, None);
        ede.output_resized(&output);
    });
    assert_eq!(outputs(&h), [rect(0, 0, 1280, 800), rect(1280, 0, 1024, 768)]);
    let g = geometry(&h, "w");
    assert!(rect(1280, 0, 1024, 768).contains_rect(g), "left its output: {g:?}");
}

/// #EDE-139 (2c): a fullscreen window fills its output again when the
/// output's mode changes, through the Displays page and under the session
/// (a VM window resized).
#[test]
fn a_fullscreen_window_follows_its_outputs_mode() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = open(&h, &mut c, "game", RED);
    t.toplevel.set_fullscreen(None);
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800));
    c.draw_configured(&t, 0, 0, RED);

    h.ipc().set_output("HEADLESS-1", Some("1600x900"), None, None).unwrap();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1600, 900) && c.state.toplevels[0].states.contains(&XdgState::Fullscreen));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| geometry(&h, "game") == rect(0, 0, 1600, 900));
    assert_eq!(h.capture(0).at(1590, 890), RED);

    h.with(|ede| {
        let output = ede.output_named("HEADLESS-1").unwrap();
        output.change_current_state(Some(smithay::output::Mode { size: (1920, 1080).into(), refresh: 60_000 }), None, None, None);
        ede.output_resized(&output);
    });
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1920, 1080));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| geometry(&h, "game") == rect(0, 0, 1920, 1080));
}

/// #EDE-139 (2c): unplugged under a fullscreen window, it is fullscreen on
/// the output left, and leaving fullscreen puts it back on that output.
#[test]
fn a_fullscreen_window_on_an_unplugged_output_is_fullscreen_on_the_one_left() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    h.with(|ede| ede.pointer_motion_to((2000.0, 500.0).into(), 0));
    let t = open(&h, &mut c, "game", RED);
    t.toplevel.set_fullscreen(None);
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1920, 1080));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| geometry(&h, "game") == rect(1280, 0, 1920, 1080));

    h.with_backend(|ede, headless| headless.remove_output(ede, 1));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800) && c.state.toplevels[0].states.contains(&XdgState::Fullscreen));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| geometry(&h, "game") == rect(0, 0, 1280, 800));
    assert_eq!(h.capture(0).at(640, 400), RED);

    t.toplevel.unset_fullscreen();
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (400, 300) && !c.state.toplevels[0].states.contains(&XdgState::Fullscreen));
    c.draw_configured(&t, 0, 0, RED);
    wait_for(&mut c, |_| geometry(&h, "game").size == (400, 300).into());
    let g = geometry(&h, "game");
    assert!(rect(0, 0, 1280, 800).contains_rect(g), "left fullscreen onto the unplugged output: {g:?}");
}

/// #EDE-139 (2d): a window parked on another workspace while its output
/// went away comes back on the output left.
#[test]
fn a_window_parked_while_its_output_went_away_comes_back_on_an_output() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    h.with(|ede| ede.pointer_motion_to((2000.0, 500.0).into(), 0));
    open(&h, &mut c, "parked", BLUE);
    assert_eq!(geometry(&h, "parked").loc, (2040, 390).into());
    h.with(|ede| ede.switch_workspace(1));
    h.with_backend(|ede, headless| headless.remove_output(ede, 1));

    h.with(|ede| ede.switch_workspace(0));
    let g = geometry(&h, "parked");
    assert!(rect(0, 0, 1280, 800).contains_rect(g), "came back off screen at {g:?}");
    assert_eq!(h.capture(0).at(g.loc.x + 200, g.loc.y + 150), BLUE);
}

/// #EDE-139 (2d): a maximized window parked on another workspace while
/// its output's scale changed fills the output again when it comes back.
#[test]
fn a_maximized_window_parked_during_a_scale_change_fills_its_output_when_it_comes_back() {
    let h = harness(&[(1280, 800)]);
    let mut c = Session::connect(h.connect());
    let t = open(&h, &mut c, "max", BLUE);
    t.toplevel.set_maximized();
    c.roundtrip();
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800));
    c.draw_configured(&t, 0, 0, BLUE);
    wait_for(&mut c, |_| geometry(&h, "max") == rect(0, 0, 1280, 800));
    h.with(|ede| ede.switch_workspace(1));

    h.ipc().set_output("HEADLESS-1", None, Some(2.0), None).unwrap();
    h.with(|ede| ede.switch_workspace(0));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (640, 400) && c.state.toplevels[0].states.contains(&XdgState::Maximized));
    c.draw_configured(&t, 0, 0, BLUE);
    wait_for(&mut c, |_| geometry(&h, "max") == rect(0, 0, 640, 400));
}

/// #EDE-250: clients learn where each output is. Every output said (0, 0)
/// before: Xwayland stacked Danny's two monitors on each other. A scale
/// change moves the second one and both tell their clients; the scaled one
/// says its integer scale.
#[test]
fn clients_learn_each_outputs_place_and_scale() {
    let h = harness(&[(1920, 1080), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    c.roundtrip();
    assert_eq!(c.state.output_positions, [(0, 0), (1920, 0)]);
    h.ipc().set_output("HEADLESS-1", None, Some(1.5), None).unwrap();
    wait_for(&mut c, |c| c.state.output_positions.ends_with(&[(1280, 0)]));
    assert_eq!(c.state.output_scales.last(), Some(&2), "1.5 rounds up for wl_output.scale");
}

/// #EDE-250: a layer surface (the taskbar) on the second output takes that
/// output's fractional scale, not the first output's.
#[test]
fn a_panel_takes_its_own_outputs_scale() {
    let h = harness(&[(1920, 1080), (2560, 1440)]);
    h.ipc().set_output("HEADLESS-2", None, Some(2.0), None).unwrap();
    let mut c = Session::connect(h.connect());
    c.roundtrip();
    let second = c.state.outputs[1].clone();
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;
    let layer = c.layer_on("panel", Some(&second), Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 48), 48);
    c.roundtrip();
    // 120 = 1.0 in wp_fractional_scale's units.
    assert_eq!(c.preferred_scale(&layer.surface), Some(240));
}

fn turn(h: &Harness, name: &str, transform: &str) -> Result<(), ede_protocol::Error> {
    h.ipc().set_output_with(name, &ede_protocol::OutputSet { transform: Some(transform.into()), ..Default::default() })
}

fn make_primary(h: &Harness, name: &str) {
    h.ipc().set_output_with(name, &ede_protocol::OutputSet { primary: Some(true), ..Default::default() }).unwrap();
}

/// The outputs whose layer maps hold a layer surface of `namespace`.
fn layer_outputs(h: &Harness, namespace: &'static str) -> Vec<String> {
    h.with(move |ede| ede.desk.space.outputs().filter(|o| smithay::desktop::layer_map_for_output(o).layers().any(|l| l.namespace() == namespace)).map(|o| o.name()).collect())
}

/// #EDE-317: a quarter-turned output lies on its side (as wide as its mode
/// is high), its neighbour closes ranks beside it, `list_outputs` says so,
/// and turning it back puts both where they were.
#[test]
fn a_quarter_turned_output_is_laid_out_on_its_side() {
    let h = harness(&[(1920, 1080), (1280, 800)]);
    turn(&h, "HEADLESS-1", "90").unwrap();
    assert_eq!(outputs(&h), [rect(0, 0, 1080, 1920), rect(1080, 0, 1280, 800)]);
    let info = h.ipc().outputs().unwrap();
    assert_eq!((info[0].width, info[0].height, info[0].transform.as_deref()), (1080, 1920, Some("90")));
    assert_eq!(info[1].transform, None, "upright says nothing");
    turn(&h, "HEADLESS-1", "180").unwrap();
    assert_eq!(outputs(&h), [rect(0, 0, 1920, 1080), rect(1920, 0, 1280, 800)]);
    turn(&h, "HEADLESS-1", "normal").unwrap();
    assert_eq!(h.ipc().outputs().unwrap()[0].transform, None);
    let wrong = turn(&h, "HEADLESS-1", "45").unwrap_err();
    assert!(matches!(&wrong, ede_protocol::Error::Failed(f) if f.code == ede_protocol::ErrorCode::Invalid), "{wrong:?}");
}

/// #EDE-317: a rotated output's capture comes out upright, at the turned
/// size: a window in its top-left corner is in the capture's top-left.
#[test]
fn a_rotated_outputs_capture_is_upright() {
    let h = harness(&[(800, 600)]);
    let mut c = Session::connect(h.connect());
    open(&h, &mut c, "w", RED);
    turn(&h, "HEADLESS-1", "90").unwrap();
    h.with(|ede| {
        let w = window(ede, "w");
        ede.relocate_window(&w, (0, 0).into());
    });
    let g = geometry(&h, "w");
    assert!(g.loc.x < 100 && g.loc.y < 100, "{g:?}");
    let frame = h.capture(0);
    assert_eq!((frame.width, frame.height), (600, 800));
    assert_eq!(frame.at(g.loc.x + 20, g.loc.y + 20), RED);
    assert_ne!(frame.at(590, 790), RED, "the bottom right is the desktop");
    assert_ne!(frame.at(590, 20), RED, "the window is not turned onto the top right");
}

/// #EDE-318: the primary output takes the layer surfaces that named no
/// output (the taskbar goes along), new ones open there, and handing it
/// back returns them to the first output.
#[test]
fn the_taskbar_follows_the_primary_output() {
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    c.roundtrip();
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 48), 48);
    c.draw_layer(&panel, BLUE);
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-1"]);
    let info = h.ipc().outputs().unwrap();
    assert_eq!(info.iter().map(|o| o.primary).collect::<Vec<_>>(), [true, false], "the first output until one is made primary");

    make_primary(&h, "HEADLESS-2");
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-2"]);
    wait_for(&mut c, |c| c.state.layers[panel.index].size == (1920, 48));
    assert_eq!(h.ipc().outputs().unwrap().iter().map(|o| o.primary).collect::<Vec<_>>(), [false, true]);
    let osd = c.layer("osd", Anchor::Top, (200, 40), 0);
    c.draw_layer(&osd, RED);
    assert_eq!(layer_outputs(&h, "osd"), ["HEADLESS-2"]);
    assert_eq!(h.with(|ede| ede.primary_output().map(|o| o.name())), Some("HEADLESS-2".into()));

    h.ipc().set_output_with("HEADLESS-2", &ede_protocol::OutputSet { primary: Some(false), ..Default::default() }).unwrap();
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-1"]);
    assert_eq!(layer_outputs(&h, "osd"), ["HEADLESS-1"]);
    wait_for(&mut c, |c| c.state.layers[panel.index].size == (1280, 48));
}

/// #EDE-318: the windows of an unplugged output reopen on the primary one.
#[test]
fn a_lost_window_reopens_on_the_primary_output() {
    let h = harness(&[(1280, 800), (1280, 800), (1280, 800)]);
    let mut c = Session::connect(h.connect());
    make_primary(&h, "HEADLESS-3");
    open(&h, &mut c, "lost", RED);
    assert!(rect(0, 0, 1280, 800).contains(geometry(&h, "lost").loc), "opened where the pointer is");
    h.with_backend(|ede, headless| headless.remove_output(ede, 0));
    let third = h.with(|ede| {
        let o = ede.output_named("HEADLESS-3").unwrap();
        ede.desk.space.output_geometry(&o).unwrap()
    });
    let g = geometry(&h, "lost");
    assert!(third.contains(g.loc + smithay::utils::Point::<i32, Logical>::from((g.size.w / 2, g.size.h / 2))), "{g:?} on {third:?}");
}

/// #EDE-317/318: `[[outputs]] transform` and `primary` apply as an output
/// comes, and again on a reload.
#[test]
fn configured_rotation_and_primary_apply_at_hotplug_and_reload() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    config.outputs = vec![ede_compositor::config::OutputSettings { name: "HEADLESS-2".into(), transform: Some("270".into()), primary: true, ..Default::default() }];
    let h = Harness::start(config, &[(1280, 800), (1920, 1080)]);
    assert_eq!(outputs(&h), [rect(0, 0, 1280, 800), rect(1280, 0, 1080, 1920)]);
    let info = h.ipc().outputs().unwrap();
    assert_eq!((info[1].transform.as_deref(), info[1].primary, info[0].primary), (Some("270"), true, false));
    // Turned and handed back by hand, a reload puts the file's back.
    turn(&h, "HEADLESS-2", "normal").unwrap();
    make_primary(&h, "HEADLESS-1");
    h.with(|ede| ede.apply_output_settings());
    let info = h.ipc().outputs().unwrap();
    assert_eq!((info[1].transform.as_deref(), info[1].primary, info[0].primary), (Some("270"), true, false));
}

/// #EDE-317: turning an output narrower keeps a window whole and inside (the
/// Settings window that asked "Keep these display settings?"), #AOS-28: at
/// the same share of the way across it.
#[test]
fn a_window_keeps_its_place_on_a_turned_output() {
    let h = harness(&[(1920, 1080)]);
    let mut c = Session::connect(h.connect());
    open(&h, &mut c, "settings", BLUE);
    h.with(|ede| {
        let w = window(ede, "settings");
        ede.move_window(&w, (700, 100).into(), false);
    });
    turn(&h, "HEADLESS-1", "90").unwrap();
    assert_eq!(outputs(&h), [rect(0, 0, 1080, 1920)]);
    assert_eq!(geometry(&h, "settings"), rect(313, 208, 400, 300));
}

/// The panel names no output: unplugging the primary screen takes it to the
/// one that is left, a screen that is switched off and on again gets it
/// back, and the shell hears of both.
#[test]
fn the_panel_survives_its_screen() {
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut events = h.ipc();
    events.subscribe().unwrap();
    events.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut c = Session::connect(h.connect());
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 48), 48);
    c.draw_layer(&panel, BLUE);
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-1"]);

    h.with_backend(|ede, headless| headless.remove_output(ede, 0));
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-2"]);
    assert_eq!(events.next_event().unwrap().kind, "output.changed");
    h.with_backend(|ede, headless| headless.remove_output(ede, 0));
    assert!(layer_outputs(&h, "panel").is_empty());
    h.with_backend(|ede, headless| {
        headless.add_output(ede, "HEADLESS-3", (1280, 800));
    });
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-3"]);
    c.roundtrip();
    c.draw_layer(&panel, BLUE);
    let shown = h.with(|ede| {
        let o = ede.desk.space.outputs().next().cloned().unwrap();
        ede.work_area(&o).unwrap()
    });
    assert_eq!(shown.size.h, 800 - 48, "its strip is reserved again");
}

/// Every screen went away and a smaller one came: the window is on it.
#[test]
fn a_window_comes_onto_the_smaller_screen_that_replaces_all() {
    let h = harness(&[(1920, 1080)]);
    let mut c = Session::connect(h.connect());
    open(&h, &mut c, "doc", RED);
    h.with(|ede| {
        let w = window(ede, "doc");
        ede.move_window(&w, (1450, 700).into(), false);
    });
    h.with_backend(|ede, headless| headless.remove_output(ede, 0));
    h.with_backend(|ede, headless| {
        headless.add_output(ede, "HEADLESS-2", (800, 600));
    });
    assert!(outputs(&h)[0].contains_rect(geometry(&h, "doc")), "{:?}", geometry(&h, "doc"));
}

/// The pointer never stays where its screen no longer is.
#[test]
fn the_pointer_stays_on_a_screen_that_shrinks() {
    let h = harness(&[(1920, 1080)]);
    h.with(|ede| ede.pointer_motion_to((1800., 950.).into(), 0));
    h.ipc().set_output("HEADLESS-1", None, Some(2.), None).unwrap();
    let at = h.with(|ede| ede.desk.seat.get_pointer().unwrap().current_location());
    assert!(at.x < 960. && at.y < 540., "{at:?}");
}

/// A game or a video asks for one screen by name: it gets that one, also
/// before it first drew, and may move to another.
#[test]
fn fullscreen_goes_to_the_screen_the_app_named() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    let t = open(&h, &mut c, "game", RED);
    let (first, second) = (c.state.outputs[0].clone(), c.state.outputs[1].clone());
    t.toplevel.set_fullscreen(Some(&second));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1920, 1080));
    t.toplevel.set_fullscreen(Some(&first));
    wait_for(&mut c, |c| c.state.toplevels[0].size == (1280, 800));

    let video = c.toplevel("video");
    video.toplevel.set_fullscreen(Some(&second));
    c.draw(&video, 400, 300, BLUE);
    wait_for(&mut c, |c| c.state.toplevels[1].size == (1920, 1080));
}

fn switch(h: &Harness, name: &str, on: bool) -> Result<(), String> {
    h.ipc().set_output_with(name, &ede_protocol::OutputSet { enabled: Some(on), ..Default::default() }).map_err(|e| e.to_string())
}

fn names(h: &Harness) -> (Vec<String>, Vec<String>) {
    let mut ipc = h.ipc();
    let of = |list: Vec<ede_protocol::OutputInfo>| list.into_iter().map(|o| o.name).collect::<Vec<_>>();
    (of(ipc.outputs().unwrap()), of(ipc.off_outputs().unwrap()))
}

/// #AOS-22: a screen that is switched off is gone for the apps, its windows
/// are on the one left, and it comes back at its own place.
#[test]
fn a_screen_goes_off_and_comes_back_at_its_place() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    h.ipc().set_output("HEADLESS-2", None, None, Some((0, 0))).unwrap();
    h.ipc().set_output("HEADLESS-1", None, None, Some((1920, 0))).unwrap();
    let mut c = Session::connect(h.connect());
    h.with(|ede| ede.pointer_motion_to((500.0, 500.0).into(), 0));
    open(&h, &mut c, "left", RED);

    switch(&h, "HEADLESS-2", false).unwrap();
    assert_eq!(names(&h), (vec!["HEADLESS-1".to_string()], vec!["HEADLESS-2".to_string()]));
    assert!(rect(1920, 0, 1280, 800).contains_rect(geometry(&h, "left")), "{:?}", geometry(&h, "left"));
    let at = h.with(|ede| ede.desk.seat.get_pointer().unwrap().current_location());
    assert!(at.x >= 1920.0, "the pointer is on no screen: {at:?}");
    let off = &h.ipc().off_outputs().unwrap()[0];
    assert_eq!((off.x, off.y, off.width, off.height, off.modes.len() > 1), (0, 0, 1920, 1080, true));

    switch(&h, "HEADLESS-2", true).unwrap();
    assert_eq!(names(&h).1, Vec::<String>::new());
    assert_eq!(h.with(|ede| ede.desk.space.output_geometry(&ede.output_named("HEADLESS-2").unwrap()).unwrap()), rect(0, 0, 1920, 1080));
    assert_eq!(h.with(|ede| ede.desk.space.output_geometry(&ede.output_named("HEADLESS-1").unwrap()).unwrap()), rect(1920, 0, 1280, 800));
    // A client that connects now sees both again.
    let c = Session::connect(h.connect());
    assert_eq!(c.state.output_positions.len(), 2);
}

/// #AOS-22: its place is taken by then: right of the others, over none.
#[test]
fn a_screen_whose_place_is_taken_comes_back_beside_the_others() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    h.ipc().set_output("HEADLESS-2", None, None, Some((0, 0))).unwrap();
    h.ipc().set_output("HEADLESS-1", None, None, Some((1920, 0))).unwrap();
    switch(&h, "HEADLESS-2", false).unwrap();
    h.ipc().set_output("HEADLESS-1", None, None, Some((0, 0))).unwrap();
    assert_eq!(h.ipc().off_outputs().unwrap()[0].x, 1280);
    switch(&h, "HEADLESS-2", true).unwrap();
    assert_eq!(h.with(|ede| ede.desk.space.output_geometry(&ede.output_named("HEADLESS-2").unwrap()).unwrap()), rect(1280, 0, 1920, 1080));
}

/// #AOS-22: the only screen that is on stays on, and one that is switched
/// off is lit again when the last one on is unplugged.
#[test]
fn the_desktop_always_keeps_a_screen() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut events = h.ipc();
    events.subscribe().unwrap();
    events.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(switch(&h, "HEADLESS-9", false).unwrap_err().contains("no output"));
    switch(&h, "HEADLESS-1", false).unwrap();
    while events.next_event().unwrap().kind != ede_protocol::events::OUTPUT_CHANGED {}
    assert!(switch(&h, "HEADLESS-2", false).unwrap_err().contains("only screen"));
    assert_eq!(names(&h).0, ["HEADLESS-2"]);
    // A change of one that is off says so.
    assert!(h.ipc().set_output("HEADLESS-1", None, Some(2.0), None).is_err());
    // Switched on with a mode it does not have: nothing changes, nobody is
    // told of a screen.
    let set = ede_protocol::OutputSet { enabled: Some(true), mode: Some("123x45@60".into()), ..Default::default() };
    let screens = h.with(|ede| ede.desk.space.outputs().count());
    assert!(h.ipc().set_output_with("HEADLESS-1", &set).unwrap_err().to_string().contains("no mode"));
    assert_eq!((h.with(|ede| ede.desk.space.outputs().count()), names(&h).1), (screens, vec!["HEADLESS-1".to_string()]));

    h.with_backend(|ede, backend| backend.remove_output(ede, 1));
    assert_eq!(names(&h), (vec!["HEADLESS-1".to_string()], vec![]));
    // It is back: the other one goes off again.
    h.with_backend(|ede, backend| {
        backend.add_output(ede, "HEADLESS-2", (1920, 1080));
    });
    assert_eq!(names(&h), (vec!["HEADLESS-2".to_string()], vec!["HEADLESS-1".to_string()]));
    // Unplugged while it is off, it is in neither list.
    h.with_backend(|ede, backend| backend.remove_output(ede, 0));
    assert_eq!(names(&h), (vec!["HEADLESS-2".to_string()], vec![]));
}

/// #AOS-22: `enabled = false` counts from the start, whichever screen comes
/// first, and a reload goes back to what the file says.
#[test]
fn the_file_switches_a_screen_off() {
    let mut config = Config::default();
    config.outputs = vec![ede_compositor::config::OutputSettings { name: "HEADLESS-1".into(), enabled: Some(false), ..Default::default() }];
    let h = Harness::start(config, &[(1280, 800), (1920, 1080)]);
    assert_eq!(names(&h), (vec!["HEADLESS-2".to_string()], vec!["HEADLESS-1".to_string()]));
    switch(&h, "HEADLESS-1", true).unwrap();
    switch(&h, "HEADLESS-2", false).unwrap();
    assert_eq!(names(&h), (vec!["HEADLESS-1".to_string()], vec!["HEADLESS-2".to_string()]));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compositor.toml");
    std::fs::write(&path, "[[outputs]]\nname = \"HEADLESS-1\"\nenabled = false\n").unwrap();
    h.with(move |ede| {
        ede.config_path = Some(path);
        ede.reload_config().unwrap();
    });
    assert_eq!(names(&h), (vec!["HEADLESS-2".to_string()], vec!["HEADLESS-1".to_string()]));
}

/// A saved position never holds a screen back: a new arrangement shows at
/// once, before it is kept (#AOS-22).
#[test]
fn a_new_place_counts_over_the_saved_one() {
    let mut config = Config::default();
    config.outputs = vec![ede_compositor::config::OutputSettings { name: "HEADLESS-2".into(), position: Some([1280, 0]), ..Default::default() }];
    let h = Harness::start(config, &[(1280, 800), (1920, 1080)]);
    h.ipc().set_output("HEADLESS-2", None, None, Some((1280, -280))).unwrap();
    assert_eq!(h.with(|ede| ede.desk.space.output_geometry(&ede.output_named("HEADLESS-2").unwrap()).unwrap()), rect(1280, -280, 1920, 1080));
}

/// #AOS-22: the primary screen goes off and on: the panel goes and comes
/// back only as that screen is made the primary one again.
#[test]
fn the_panel_follows_a_primary_screen_that_goes_off_and_on() {
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;
    let h = harness(&[(1280, 800), (1920, 1080)]);
    make_primary(&h, "HEADLESS-1");
    let mut c = Session::connect(h.connect());
    c.roundtrip();
    let panel = c.layer("panel", Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 48), 48);
    c.draw_layer(&panel, BLUE);
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-1"]);
    switch(&h, "HEADLESS-1", false).unwrap();
    assert_eq!(layer_outputs(&h, "panel"), ["HEADLESS-2"]);
    let primary = |h: &Harness| h.ipc().outputs().unwrap().into_iter().find(|o| o.primary).unwrap().name;
    switch(&h, "HEADLESS-1", true).unwrap();
    assert_eq!((layer_outputs(&h, "panel"), primary(&h)), (vec!["HEADLESS-2".to_string()], "HEADLESS-2".to_string()));
    make_primary(&h, "HEADLESS-1");
    assert_eq!((layer_outputs(&h, "panel"), primary(&h)), (vec!["HEADLESS-1".to_string()], "HEADLESS-1".to_string()));
}

/// #AOS-22: a screen that is off and on again, or unplugged and plugged in
/// again, has its windows as they were; one the person moved stays there.
#[test]
fn a_screen_that_comes_back_has_its_windows_again() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    for id in ["floats", "tiled", "moved", "parked", "other"] {
        open(&h, &mut c, id, BLUE);
    }
    h.with(|ede| {
        for (id, x) in [("floats", 1400), ("tiled", 1500), ("moved", 1600), ("parked", 1700), ("other", 100)] {
            let w = window(ede, id);
            ede.move_window(&w, (x, 200).into(), false);
        }
        let tiled = window(ede, "tiled");
        ede.tile(&tiled, Tile::Right);
        let parked = window(ede, "parked");
        ede.minimize_window(&parked);
    });
    let states = |h: &Harness| h.with(|ede| ["floats", "tiled", "other"].map(|id| {
        let w = window(ede, id);
        let st = ede_compositor::state::window_state(&w);
        (ede.desk.space.element_geometry(&w).unwrap().loc, st.tile, st.restore.map(|r| r.loc))
    }));
    let before = states(&h);
    assert_eq!(before[0].0, (1400, 200).into());

    switch(&h, "HEADLESS-2", false).unwrap();
    assert!(states(&h)[..2].iter().all(|s| s.0.x < 1280 && s.1.is_none()), "{:?}", states(&h));
    h.with(|ede| {
        let w = window(ede, "moved");
        ede.move_window(&w, (40, 300).into(), false);
    });
    switch(&h, "HEADLESS-2", true).unwrap();
    assert_eq!(states(&h), before);
    assert_eq!(geometry(&h, "moved").loc, (40, 300).into());
    h.with(|ede| {
        let w = ede.desk.minimized[0].clone();
        ede.restore_window(&w);
    });
    assert_eq!(geometry(&h, "parked").loc, (1700, 200).into());

    // Unplugged and plugged in again.
    h.with_backend(|ede, backend| backend.remove_output(ede, 1));
    h.with_backend(|ede, backend| {
        backend.add_output(ede, "HEADLESS-2", (1920, 1080));
    });
    assert_eq!(states(&h), before);
}

/// All of them go (monitors that sleep drop their link) and come back one by
/// one, in either order; or the only lit one goes while another is off.
#[test]
fn screens_that_all_come_back_have_their_windows_again() {
    let h = harness(&[]);
    h.with_backend(|ede, backend| {
        ede.config = ede_compositor::config::Config::parse("[[outputs]]\nname = \"A\"\nposition = [0, 0]\n[[outputs]]\nname = \"B\"\nposition = [1280, 0]\n").unwrap();
        backend.add_output(ede, "A", (1280, 800));
        backend.add_output(ede, "B", (1920, 1080));
    });
    let mut c = Session::connect(h.connect());
    for (id, x) in [("one", 100), ("two", 1400)] {
        open(&h, &mut c, id, BLUE);
        h.with(move |ede| ede.move_window(&window(ede, id), (x, 200).into(), false));
    }
    let places = |h: &Harness| ["one", "two"].map(|id| geometry(h, id).loc);
    let before = places(&h);
    for order in [["A", "B"], ["B", "A"]] {
        h.with_backend(move |ede, backend| {
            backend.remove_output(ede, 0);
            backend.remove_output(ede, 0);
            for name in order {
                backend.add_output(ede, name, if name == "A" { (1280, 800) } else { (1920, 1080) });
            }
        });
        assert_eq!(places(&h), before, "{order:?}");
    }

    // B is first in the backend now.
    switch(&h, "A", false).unwrap();
    let before = places(&h);
    h.with_backend(|ede, backend| backend.remove_output(ede, 0));
    assert!(places(&h).iter().all(|p| p.x < 1280), "{:?}", places(&h));
    h.with_backend(|ede, backend| {
        backend.add_output(ede, "B", (1920, 1080));
    });
    assert_eq!(places(&h), before);
}

/// One closed while its screen was away is forgotten; on a screen that comes
/// back smaller, or larger in scale, the others fit it.
#[test]
fn a_screen_that_comes_back_different_has_its_windows_in_sight() {
    let h = harness(&[(1280, 800), (1920, 1080)]);
    let mut c = Session::connect(h.connect());
    let mut gone = Session::connect(h.connect());
    for id in ["edge", "tiled", "parked"] {
        open(&h, &mut c, id, BLUE);
    }
    open(&h, &mut gone, "closed", RED);
    h.with(|ede| {
        for (id, x) in [("edge", 2780), ("tiled", 1500), ("parked", 2700), ("closed", 1400)] {
            ede.move_window(&window(ede, id), (x, 700).into(), false);
        }
        ede.tile(&window(ede, "tiled"), Tile::Right);
        ede.minimize_window(&window(ede, "parked"));
    });
    assert_eq!(geometry(&h, "edge").loc, (2780, 700).into());

    for (size, scale, logical) in [((1024, 768), 1.0, (1024, 768)), ((1920, 1080), 2.0, (960, 540)), ((1920, 1080), 1.0, (1920, 1080))] {
        h.with_backend(|ede, backend| backend.remove_output(ede, 1));
        if windows(&h).iter().any(|(n, _)| n == "closed") {
            gone = Session::connect(h.connect());
            wait_for(&mut gone, |_| !windows(&h).iter().any(|(n, _)| n == "closed"));
        }
        h.with_backend(move |ede, backend| {
            ede.config = ede_compositor::config::Config::parse(&format!("[[outputs]]\nname = \"HEADLESS-2\"\nscale = {scale:?}\n")).unwrap();
            backend.add_output(ede, "HEADLESS-2", size);
        });
        let screen = Rectangle::new((1280, 0).into(), logical.into());
        for id in ["edge", "tiled"] {
            assert!(screen.contains_rect(geometry(&h, id)), "{id} {:?} on {screen:?}", geometry(&h, id));
        }
        assert!(h.with(|ede| ede_compositor::state::window_state(&window(ede, "tiled")).tile.is_some()));
        assert_eq!(windows(&h).len(), 2);
    }
    h.with(|ede| {
        let w = ede.desk.minimized[0].clone();
        ede.restore_window(&w);
    });
    assert!(geometry(&h, "parked").loc.x >= 1280);
}

/// "60" in Settings is the screen's own 59.94, not the 60.00 beside it.
#[test]
fn a_rounded_refresh_means_the_preferred_mode() {
    use smithay::output::Mode;
    let h = harness(&[(1280, 800)]);
    h.with(|ede| {
        let output = ede.output_named("HEADLESS-1").unwrap();
        let mode = |refresh| Mode { size: (3840, 2160).into(), refresh };
        for refresh in [59_940, 60_000, 60_004, 143_990, 144_050] {
            output.add_mode(mode(refresh));
        }
        assert_eq!(Ede::find_mode(&output, (3840, 2160, 60_000)), Some(mode(60_000)));
        assert_eq!(Ede::find_mode(&output, (3840, 2160, 144_000)), Some(mode(143_990)));
        output.set_preferred(mode(59_940));
        assert_eq!(Ede::find_mode(&output, (3840, 2160, 60_000)), Some(mode(59_940)));
        assert_eq!(Ede::find_mode(&output, (3840, 2160, 120_000)), None);
    });
}
