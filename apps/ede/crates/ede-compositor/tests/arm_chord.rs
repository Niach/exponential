//! #EDE-322 (PR C) headless: Ctrl+Alt+Delete is the compositor's. Its press
//! and release reach no client on any path; from the person's own keyboard
//! with no sealed prompt holding the keyboard the compositor draws "No eDE
//! prompt is open" itself (and tells the shell); from the bindings path or
//! an agent's keys it does nothing else. Only a client the compositor made
//! takes the keyboard with an Exclusive top or overlay layer: anyone
//! else's is OnDemand (a click gives it the keyboard).

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use ede_protocol::{Capability, ErrorCode, InputEvent, SessionId};
use smithay::backend::input::KeyState;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity};

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
// evdev codes; xkb = evdev + 8
const KEY_A: u32 = 30;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTALT: u32 = 56;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_RIGHTALT: u32 = 100;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_DELETE: u32 = 111;
const KEY_KPDOT: u32 = 83;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    Harness::start(config, &[(1280, 800)])
}

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

/// An app with one focused full-screen-sized window and a keyboard.
fn focused_app(h: &Harness) -> (Session, common::Toplevel) {
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("terminal");
    app.draw(&t, 1280, 800, RED);
    wait_for(&mut app, |c| c.state.keyboard_focus.as_ref() == Some(&t.surface));
    (app, t)
}

/// The person's chord on their own keyboard: `ctrl`, `alt`, then `delete`,
/// released in the order the person lets go.
fn chord_with(h: &Harness, ctrl: u32, alt: u32, delete: u32) {
    h.with(move |ede| {
        for (key, state) in [(ctrl, KeyState::Pressed), (alt, KeyState::Pressed), (delete, KeyState::Pressed), (alt, KeyState::Released), (ctrl, KeyState::Released), (delete, KeyState::Released)] {
            ede.keyboard_key((key + 8).into(), state, 0);
        }
    });
}

fn chord(h: &Harness) {
    chord_with(h, KEY_LEFTCTRL, KEY_LEFTALT, KEY_DELETE);
}

/// With `EDE_PICTURES=<dir>`: `frame` as `<dir>/<name>.png`.
fn picture(frame: &ede_compositor::backend::headless::Frame, name: &str) {
    let Some(dir) = std::env::var_os("EDE_PICTURES") else { return };
    let rgba: Vec<u8> = frame.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 0xff]).collect();
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    let file = std::fs::File::create(&path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
}

fn notice(h: &Harness) -> bool {
    h.with(|ede| ede.arm.notice.is_some())
}

/// The person's chord reaches no client, Delete's release included; the
/// compositor draws its notice above the window and the shell hears it;
/// both Delete keys and either Ctrl and Alt count, and the modifiers
/// still reach the app. Delete alone and Ctrl+Alt+Shift+Delete are the
/// app's.
#[test]
fn the_persons_chord_reaches_no_client_and_says_no_prompt_is_open() {
    let h = harness();
    let (mut app, _t) = focused_app(&h);
    let mut shell = h.ipc();
    shell.subscribe().unwrap();
    shell.set_read_timeout(Some(Duration::from_millis(300))).unwrap();

    chord(&h);
    app.roundtrip();
    assert!(!app.state.keys.contains(&KEY_DELETE) && !app.state.key_releases.contains(&KEY_DELETE), "the chord's Delete reached the app: {:?} {:?}", app.state.keys, app.state.key_releases);
    assert!(app.state.keys.contains(&KEY_LEFTCTRL) && app.state.keys.contains(&KEY_LEFTALT), "the modifiers are the app's");
    assert!(notice(&h), "no notice");
    let frame = h.capture(0);
    picture(&frame, "arm-notice");
    assert_ne!(frame.at(640, 400), RED, "the notice is drawn above the window");
    assert_eq!(frame.at(20, 20), RED, "the notice is a card in the middle only");
    let mut heard = None;
    while let Ok(e) = shell.next_event() {
        if e.kind == ede_protocol::events::ARM_NOTICE {
            heard = Some(e.data["text"].as_str().unwrap().to_string());
        }
    }
    assert_eq!(heard.as_deref(), Some(ede_protocol::prompt::arm_chord::NO_PROMPT), "the shell is told, for a screen reader");
    // It goes after a while.
    std::thread::sleep(ede_compositor::arm::NOTICE_FOR + Duration::from_millis(100));
    assert_eq!(h.capture(0).at(640, 400), RED, "the notice stayed");

    for (ctrl, alt, delete) in [(KEY_RIGHTCTRL, KEY_RIGHTALT, KEY_DELETE), (KEY_LEFTCTRL, KEY_RIGHTALT, KEY_KPDOT)] {
        h.with(|ede| ede.arm.notice = None);
        chord_with(&h, ctrl, alt, delete);
        app.roundtrip();
        assert!(!app.state.keys.contains(&delete), "{delete} with Ctrl and Alt reached the app");
        assert!(notice(&h), "{ctrl}+{alt}+{delete} drew no notice");
    }

    h.with(|ede| ede.arm.notice = None);
    h.with(|ede| {
        ede.keyboard_key((KEY_DELETE + 8).into(), KeyState::Pressed, 0);
        ede.keyboard_key((KEY_DELETE + 8).into(), KeyState::Released, 0);
    });
    wait_for(&mut app, |c| c.state.keys.contains(&KEY_DELETE));
    let before = app.state.keys.iter().filter(|k| **k == KEY_DELETE).count();
    h.with(|ede| {
        for (key, state) in [(KEY_LEFTCTRL, KeyState::Pressed), (KEY_LEFTALT, KeyState::Pressed), (KEY_LEFTSHIFT, KeyState::Pressed), (KEY_DELETE, KeyState::Pressed), (KEY_DELETE, KeyState::Released), (KEY_LEFTSHIFT, KeyState::Released), (KEY_LEFTALT, KeyState::Released), (KEY_LEFTCTRL, KeyState::Released)] {
            ede.keyboard_key((key + 8).into(), state, 0);
        }
    });
    wait_for(&mut app, |c| c.state.keys.iter().filter(|k| **k == KEY_DELETE).count() == before + 1);
    assert!(!notice(&h), "Delete alone or with Shift drew the notice");
}

/// The bindings path's chord and an agent's driven one reach no client and
/// arm or draw nothing.
#[test]
fn a_driven_chord_reaches_no_client_and_does_nothing() {
    let h = harness();
    let (mut app, _t) = focused_app(&h);
    let mut root = h.ipc();
    for (key, pressed) in [(KEY_LEFTCTRL, true), (KEY_LEFTALT, true), (KEY_DELETE, true), (KEY_DELETE, false), (KEY_LEFTALT, false), (KEY_LEFTCTRL, false)] {
        root.input_as_person(InputEvent::Key { key, pressed }).unwrap();
    }
    let grant = root.mint(SessionId::new("agent").unwrap(), vec![Capability::InputPerson], None).unwrap();
    let mut agent = h.ipc_with(grant.token).unwrap();
    for (key, pressed) in [(KEY_LEFTCTRL, true), (KEY_LEFTALT, true), (KEY_DELETE, true), (KEY_DELETE, false), (KEY_LEFTALT, false), (KEY_LEFTCTRL, false)] {
        let _ = agent.input(InputEvent::Key { key, pressed });
    }
    root.input_as_person(InputEvent::Key { key: KEY_A, pressed: true }).unwrap();
    root.input_as_person(InputEvent::Key { key: KEY_A, pressed: false }).unwrap();
    wait_for(&mut app, |c| c.state.keys.contains(&KEY_A));
    assert!(!app.state.keys.contains(&KEY_DELETE), "a driven chord's Delete reached the app: {:?}", app.state.keys);
    assert!(!notice(&h), "a driven chord drew the notice");
}

/// No connection but a sealed prompt's own asks whether it is armed.
#[test]
fn only_a_sealed_prompt_asks_whether_it_is_armed() {
    let h = harness();
    let mut root = h.ipc();
    let refused = root.sealed_armed().unwrap_err();
    assert!(matches!(refused, ede_protocol::Error::Failed(ref f) if f.code == ErrorCode::Forbidden), "{refused}");
}

/// The lock is exempt: the chord over it draws nothing and reaches no
/// client.
#[test]
fn the_chord_over_the_lock_draws_nothing() {
    let h = harness();
    let (mut app, _t) = focused_app(&h);
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    wait_for(&mut locker, |c| c.state.locked);
    chord(&h);
    app.roundtrip();
    assert!(!notice(&h), "the notice over the lock");
    assert!(!app.state.keys.contains(&KEY_DELETE));
}

/// An Exclusive overlay of a client the compositor did not make takes the
/// keyboard on a click only; one the compositor made (here a test's stand
/// in) takes it as it maps.
#[test]
fn only_a_client_the_compositor_made_holds_the_keyboard_exclusive() {
    let h = harness();
    let (mut app, t) = focused_app(&h);
    let mut other = Session::connect(h.connect());
    other.keyboard();
    let l = other.keyboard_layer("launcher", Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    other.draw_layer(&l, BLUE);
    other.roundtrip();
    std::thread::sleep(Duration::from_millis(100));
    app.roundtrip();
    assert_eq!(app.state.keyboard_focus.as_ref(), Some(&t.surface), "another client's Exclusive overlay took the keyboard");
    // A click on it gives it the keyboard (OnDemand).
    h.with(|ede| {
        ede.pointer_motion_to((640.0, 400.0).into(), 0);
        ede.pointer_button(0x110, smithay::backend::input::ButtonState::Pressed, 1);
        ede.pointer_button(0x110, smithay::backend::input::ButtonState::Released, 2);
    });
    wait_for(&mut other, |c| c.state.keyboard_focus.as_ref() == Some(&l.surface));
    l.layer.destroy();
    l.surface.destroy();
    other.roundtrip();
    wait_for(&mut app, |c| c.state.keyboard_focus.as_ref() == Some(&t.surface));

    let mut made = Session::connect(h.connect());
    made.keyboard();
    let pid = std::process::id();
    h.with(move |ede| ede.made_stand_in = Some(pid));
    let m = made.keyboard_layer("launcher", Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    h.with(|ede| ede.made_stand_in = None);
    made.draw_layer(&m, BLUE);
    wait_for(&mut made, |c| c.state.keyboard_focus.as_ref() == Some(&m.surface));
}

/// `launch_entry`: only the shell's grant; only a root-owned system entry
/// (an entry of the person's, or outside the system's directories, is
/// refused). A command started on a connection the compositor made gets
/// it as `WAYLAND_SOCKET`.
#[test]
fn a_launch_entry_is_the_shells_and_root_owned_only() {
    let h = harness();
    let mut root = h.ipc();
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("mine.desktop");
    std::fs::write(&mine, "[Desktop Entry]\nType=Application\nName=Mine\nExec=true\n").unwrap();
    let refused = root.launch_entry(mine.to_str().unwrap(), None).unwrap_err();
    assert!(matches!(refused, ede_protocol::Error::Failed(ref f) if f.code == ErrorCode::Forbidden), "{refused}");
    let grant = root.mint(SessionId::new("agent").unwrap(), vec![Capability::System], None).unwrap();
    let mut agent = h.ipc_with(grant.token).unwrap();
    let refused = agent.launch_entry("/usr/share/applications/x.desktop", None).unwrap_err();
    assert!(matches!(refused, ede_protocol::Error::Failed(ref f) if f.code == ErrorCode::Forbidden), "{refused}");

    let out = dir.path().join("env");
    let argv = vec!["sh".to_string(), "-c".to_string(), format!("printf '%s %s' \"$WAYLAND_SOCKET\" \"$XDG_ACTIVATION_TOKEN\" > {}", out.display())];
    let pid = h.with(move |ede| ede.launch_made(&argv, None)).unwrap();
    assert!(pid > 0);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(&out).map_or(true, |s| s.is_empty()) {
        assert!(Instant::now() < deadline, "the launched command never ran");
        std::thread::sleep(Duration::from_millis(20));
    }
    let seen = std::fs::read_to_string(&out).unwrap();
    let (socket, token) = seen.split_once(' ').unwrap();
    assert_eq!(socket, ede_protocol::process::WAYLAND_FD.to_string(), "the command got the compositor's connection");
    assert!(!token.is_empty(), "the launch carries a launch token");
}
