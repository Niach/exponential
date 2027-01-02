//! #AOS-32: what moves on the monitors, and that nothing waits for it:
//! places, focus and the window list are final at once, and a desktop at
//! rest draws no frame for it.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use smithay::backend::input::{ButtonState, KeyState};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

const BLUE: u32 = 0xff00_00ff;

fn harness(animations: bool) -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.effects.animations = animations;
    let h = Harness::start(config, &[(1280, 800)]);
    h.with(|ede| ede.motion.live = true);
    rested(&h);
    h
}

fn moving(h: &Harness) -> bool {
    h.with(|ede| {
        let output = ede.desk.space.outputs().next().cloned().unwrap();
        ede.motion.running(&output)
    })
}

/// Whether anything moves within a few frames.
fn moves(h: &Harness) -> bool {
    let deadline = Instant::now() + Duration::from_millis(60);
    while Instant::now() < deadline {
        if moving(h) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Waits until it is over.
fn rested(h: &Harness) {
    std::thread::sleep(Duration::from_millis(40));
    let deadline = Instant::now() + Duration::from_secs(5);
    while moving(h) {
        assert!(Instant::now() < deadline, "it never ends");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_window_opens_minimizes_changes_workspace_and_closes_with_motion() {
    let h = harness(true);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Files");
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    assert!(moves(&h), "it opens");
    rested(&h);

    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        ede.minimize_window(&w);
        assert_eq!((ede.desk.space.elements().count(), ede.desk.minimized.len()), (0, 1), "gone at once");
    });
    assert!(moves(&h), "into the panel");
    rested(&h);
    h.with(|ede| {
        let w = ede.desk.minimized[0].clone();
        assert!(ede.restore_window(&w));
        assert_eq!(ede.desk.space.elements().count(), 1);
    });
    assert!(moves(&h), "and back");
    rested(&h);

    h.with(|ede| assert!(ede.switch_workspace(1)));
    assert!(moves(&h), "it slides out");
    // Turned round half way.
    h.with(|ede| assert!(ede.switch_workspace(0)));
    assert!(moves(&h));
    rested(&h);
    assert_eq!(h.with(|ede| ede.desk.space.elements().count()), 1);

    drop(app);
    assert!(moves(&h), "a closed app's window fades with nobody left to draw it");
    rested(&h);
}

#[test]
fn a_window_grows_into_a_tile_and_back() {
    use ede_compositor::{layout::Tile, state::window_state};
    let h = harness(true);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Files");
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    rested(&h);
    let first = |ede: &ede_compositor::Ede| ede.desk.space.elements().next().cloned().unwrap();

    h.with(move |ede| {
        let w = first(ede);
        ede.toggle_maximized(&w);
        assert_eq!(window_state(&w).tile, Some(Tile::Maximized), "it is at once");
    });
    assert!(moves(&h), "it grows");
    app.draw(&t, 1280, 764, BLUE);
    app.roundtrip();
    rested(&h);
    h.with(move |ede| assert!(ede.tile(&first(ede), Tile::Left)));
    // Same corner: it moves once the app draws its new size.
    app.draw(&t, 640, 764, BLUE);
    app.roundtrip();
    assert!(moves(&h), "to another tile");
    rested(&h);
    h.with(move |ede| ede.toggle_maximized(&first(ede)));
    h.with(move |ede| ede.toggle_maximized(&first(ede)));
    assert!(moves(&h), "and back");
    rested(&h);

    // Long after, a new size is the app's own.
    std::thread::sleep(Duration::from_millis(520));
    app.draw(&t, 500, 300, BLUE);
    app.roundtrip();
    assert!(!moves(&h));
}

/// Pulled off its tile it is under the pointer, not on its way there.
#[test]
fn a_window_pulled_off_its_tile_follows_the_pointer() {
    use ede_compositor::{layout::Tile, state::window_state};
    let h = harness(true);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Files");
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        ede.toggle_maximized(&w);
    });
    rested(&h);
    app.roundtrip();
    app.draw(&t, 1280, 764, BLUE);
    rested(&h);
    // Alt and the left button, held.
    h.with(|ede| {
        ede.keyboard_key((56u32 + 8).into(), KeyState::Pressed, 0);
        ede.pointer_motion_to((320.0, 200.0).into(), 0);
        ede.pointer_button(0x110, ButtonState::Pressed, 1);
        for i in 1..=4 {
            ede.pointer_motion_to((320.0 + 40.0 * i as f64, 200.0 + 30.0 * i as f64).into(), 1 + i);
        }
        let w = ede.desk.space.elements().next().cloned().unwrap();
        assert_eq!(window_state(&w).tile, None::<Tile>, "off its tile");
    });
    assert!(!moves(&h), "under the pointer at once");
    // Its own size again: still no way to go.
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    assert!(!moves(&h));
    h.with(|ede| ede.pointer_button(0x110, ButtonState::Released, 10));
}

/// Alt and the right button resize what is under the pointer: a tile
/// floats from the size it has, a maximized or fullscreen window stays.
#[test]
fn resizing_a_tile_floats_it_and_a_maximized_window_stays() {
    use ede_compositor::{layout::Tile, state::window_state};
    let h = harness(true);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Files");
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    let first = |ede: &ede_compositor::Ede| ede.desk.space.elements().next().cloned().unwrap();
    let pull = move |ede: &mut ede_compositor::Ede| {
        ede.keyboard_key((56u32 + 8).into(), KeyState::Pressed, 0);
        ede.pointer_motion_to((600.0, 700.0).into(), 0);
        ede.pointer_button(0x111, ButtonState::Pressed, 1);
        let grabbed = ede.desk.seat.get_pointer().unwrap().is_grabbed();
        ede.pointer_motion_to((500.0, 600.0).into(), 2);
        ede.pointer_button(0x111, ButtonState::Released, 3);
        ede.keyboard_key((56u32 + 8).into(), KeyState::Released, 4);
        let w = first(ede);
        (grabbed, window_state(&w).tile, w.toplevel().unwrap().with_pending_state(|s| s.size))
    };

    h.with(move |ede| ede.toggle_maximized(&first(ede)));
    app.roundtrip();
    app.draw(&t, 1280, 764, BLUE);
    app.roundtrip();
    rested(&h);
    let full = h.with(move |ede| first(ede).toplevel().unwrap().with_pending_state(|s| s.size));
    assert_eq!(h.with(pull).1, Some(Tile::Maximized));
    assert_eq!(h.with(move |ede| first(ede).toplevel().unwrap().with_pending_state(|s| s.size)), full);

    h.with(move |ede| assert!(ede.tile(&first(ede), Tile::Left)));
    app.roundtrip();
    app.draw(&t, 640, 764, BLUE);
    app.roundtrip();
    rested(&h);
    let (grabbed, tile, size) = h.with(pull);
    assert!(grabbed);
    assert_eq!(tile, None::<Tile>, "it floats");
    assert_eq!(size, Some((540, 664).into()), "by what it was pulled");
    assert!(h.with(move |ede| window_state(&first(ede)).restore.is_none()));
}

#[test]
fn a_desktop_at_rest_stays_at_rest() {
    let h = harness(true);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Files");
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    rested(&h);
    // New content and a move are no coming or going.
    app.draw(&t, 500, 300, BLUE);
    app.roundtrip();
    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        ede.move_window(&w, (50, 60).into(), true);
    });
    assert!(!moves(&h));
}

#[test]
fn turned_off_nothing_moves() {
    let h = harness(false);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Files");
    app.draw(&t, 600, 400, BLUE);
    app.roundtrip();
    assert!(!moves(&h));
}

/// Only the shell's own overlays fade; another client's layer is as it is
/// (the panel too, whoever draws it).
#[test]
fn another_clients_layer_is_simply_there() {
    let h = harness(true);
    let mut app = Session::connect(h.connect());
    let l = app.layer("somebody", Anchor::Top, (200, 100), 0);
    app.draw_layer(&l, BLUE);
    app.roundtrip();
    assert!(!moves(&h));
}
