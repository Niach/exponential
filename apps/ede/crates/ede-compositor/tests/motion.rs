//! #AOS-32: what moves on the monitors, and that nothing waits for it:
//! places, focus and the window list are final at once, and a desktop at
//! rest draws no frame for it.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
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
