//! The zoom (#AOS-28): the person's keys make the monitor under the pointer
//! larger, the point under the pointer stays, and captures show the desktop
//! as it is.

mod common;

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use smithay::{backend::input::KeyState, desktop::space::SpaceElement};

const BLUE: u32 = 0xff00_00ff;
const SUPER: u32 = 125;
const ALT: u32 = 56;
const KEY_8: u32 = 9;
const KEY_EQUAL: u32 = 13;
const KEY_MINUS: u32 = 12;

fn harness(config: Config, outputs: &[(i32, i32)]) -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(config, outputs)
}

fn key(h: &Harness, code: u32) {
    for (code, state) in [(SUPER, KeyState::Pressed), (ALT, KeyState::Pressed), (code, KeyState::Pressed), (code, KeyState::Released), (ALT, KeyState::Released), (SUPER, KeyState::Released)] {
        h.with(move |ede| ede.keyboard_key((code + 8).into(), state, 0));
    }
}

fn to(h: &Harness, x: i32, y: i32) {
    h.with(move |ede| ede.person_pointer_motion_to((x as f64, y as f64).into(), 0));
}

fn factor(h: &Harness, output: usize) -> f64 {
    h.with(move |ede| {
        let output = ede.desk.space.outputs().nth(output).cloned().unwrap();
        ede.zoom_on(&output).factor
    })
}

/// A blue window and its place.
fn window(h: &Harness, app: &mut Session) -> (i32, i32, i32, i32) {
    let t = app.toplevel("Picture");
    app.draw(&t, 200, 100, BLUE);
    app.roundtrip();
    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        let loc = ede.desk.space.element_location(&w).unwrap();
        (loc.x, loc.y, w.geometry().size.w, w.geometry().size.h)
    })
}

#[test]
fn the_keys_enlarge_what_is_under_the_pointer_and_nothing_else_changes() {
    let h = harness(Config::default(), &[(800, 600)]);
    let mut app = Session::connect(h.connect());
    let (x, y, w, _) = window(&h, &mut app);
    // On the window's left edge: twice as large, it reaches twice as far.
    to(&h, x, y + 50);
    let (inside, beside) = ((x + w - 2, y + 50), (x + 2 * w - 4, y + 50));
    let before = h.capture_shared(0).pixels;
    assert_eq!(h.capture(0).at(inside.0, inside.1), BLUE);
    assert_ne!(h.capture(0).at(beside.0, beside.1), BLUE);

    key(&h, KEY_8);
    assert_eq!(factor(&h, 0), 2.0);
    assert_eq!(h.capture(0).at(beside.0, beside.1), BLUE);
    assert_ne!(h.capture(0).at(x - 2, y + 50), BLUE, "the point under the pointer stays");
    assert_eq!(h.capture_shared(0).pixels, before, "a capture shows the desktop as it is");
    let pointer = h.with(|ede| ede.desk.seat.get_pointer().unwrap().current_location());
    assert_eq!((pointer.x, pointer.y), (x as f64, (y + 50) as f64));

    key(&h, KEY_EQUAL);
    assert_eq!(factor(&h, 0), 2.5);
    key(&h, KEY_MINUS);
    key(&h, KEY_MINUS);
    assert_eq!(factor(&h, 0), 1.5);
    key(&h, KEY_8);
    assert_eq!(factor(&h, 0), 1.0);
    key(&h, KEY_8);
    assert_eq!(factor(&h, 0), 1.5, "back to the last size");
    for _ in 0..3 {
        key(&h, KEY_MINUS);
    }
    assert_eq!(factor(&h, 0), 1.0);
    assert_ne!(h.capture(0).at(beside.0, beside.1), BLUE);
}

#[test]
fn only_the_monitor_under_the_pointer_is_enlarged() {
    let mut config = Config::default();
    config.zoom.enabled = true;
    config.zoom.percent = 300;
    let h = harness(config, &[(800, 600), (800, 600)]);
    to(&h, 100, 100);
    assert_eq!((factor(&h, 0), factor(&h, 1)), (3.0, 1.0));
    to(&h, 900, 100);
    assert_eq!((factor(&h, 0), factor(&h, 1)), (1.0, 3.0));
}

#[test]
fn a_reload_applies_it_only_when_it_was_changed_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compositor.toml");
    std::fs::write(&path, "[keyboard]\nlayout = \"us\"\n[zoom]\nenabled = true\npercent = 150\n").unwrap();
    let h = harness(Config::default(), &[(800, 600)]);
    let reload = |h: &Harness, path: &std::path::Path| {
        let path = path.to_path_buf();
        h.with(move |ede| {
            ede.config_path = Some(path);
            ede.reload_config().unwrap();
        })
    };
    to(&h, 10, 10);
    reload(&h, &path);
    assert_eq!(factor(&h, 0), 1.5);
    // The keys' size, which the shell writes down, stays over a reload for
    // something else.
    key(&h, KEY_EQUAL);
    std::fs::write(&path, "[keyboard]\nlayout = \"us\"\n[effects]\nanimations = false\n[zoom]\nenabled = true\npercent = 200\n").unwrap();
    reload(&h, &path);
    assert_eq!(factor(&h, 0), 2.0);
    std::fs::write(&path, "").unwrap();
    reload(&h, &path);
    assert_eq!(factor(&h, 0), 1.0);
}

/// #AOS-15: what the keys did is the setting, and the shell hears of it.
#[test]
fn the_keys_change_the_setting() {
    let h = harness(Config::default(), &[(800, 600)]);
    to(&h, 100, 100);
    let mut shell = h.ipc();
    shell.subscribe().unwrap();
    let mut heard = || loop {
        let event = shell.next_event().unwrap();
        if event.kind == ede_protocol::events::MAGNIFIER {
            return (event.data["enabled"].as_bool().unwrap(), event.data["percent"].as_u64().unwrap());
        }
    };
    key(&h, KEY_8);
    assert_eq!(heard(), (true, 200));
    key(&h, KEY_EQUAL);
    assert_eq!(heard(), (true, 250));
    key(&h, KEY_8);
    assert_eq!(heard(), (false, 250));

    // The switch on the page: on again, at the same size.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("compositor.toml");
    std::fs::write(&file, "[zoom]\nenabled = true\npercent = 250\n").unwrap();
    h.with(move |ede| {
        ede.config_path = Some(file);
        ede.reload_config()
    })
    .unwrap();
    assert_eq!(factor(&h, 0), 2.5);
}
