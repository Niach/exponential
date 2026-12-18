//! #EDE-366, the run by hand: a real fullscreen SDL2 app (`fixtures/sdl_game.py`,
//! SDL through ctypes) on a headless compositor with two outputs, through
//! Wayland and through Xwayland. The person's mouse cannot take the cursor
//! onto the second output; Alt+Tab lets go. In relative mode (a pointer
//! lock) the app reads the motion and the cursor stays still.
//!
//! Needs python3 and libSDL2 (and Xwayland for the X11 half), so it is
//! ignored by default: `cargo test -p ede-compositor --test pointer_keep_sdl -- --ignored --nocapture`.

use std::{
    io::{BufRead, BufReader},
    os::unix::net::UnixListener,
    process::{Command, Stdio},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

use ede_compositor::{backend::headless::Harness, desk::DeskId, state::ClientState, Config};
use smithay::backend::input::{InputTime, KeyState};

const OUTPUT: (i32, i32) = (1280, 800);
const KEY_TAB: u32 = 15;
const KEY_LEFTALT: u32 = 56;

enum Via {
    Wayland,
    X11,
}

fn until(what: &str, ok: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn nudge(h: &Harness, dx: f64, dy: f64) -> (f64, f64) {
    h.with(move |ede| {
        ede.person_pointer_relative((dx, dy).into(), (dx, dy).into(), InputTime::from_millis(1));
        let p = ede.desk.seat.get_pointer().unwrap().current_location();
        (p.x, p.y)
    })
}

fn run(via: Via, mode: &str) {
    let have = |cmd: &str, arg: &str| Command::new(cmd).arg(arg).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
    if !have("python3", "--version") || (matches!(via, Via::X11) && !have("Xwayland", "-version")) {
        eprintln!("skipped: no python3 or Xwayland");
        return;
    }
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    let h = Harness::start(config, &[OUTPUT, OUTPUT]);
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::new("python3");
    cmd.arg("-I").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sdl_game.py")).arg(mode);
    for var in ["WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "EXPONENTIAL_DESKTOP_SOCKET", "WAYLAND_SOCKET"] {
        cmd.env_remove(var);
    }
    for (k, _) in std::env::vars().filter(|(k, _)| k.starts_with("EDE_")) {
        cmd.env_remove(k);
    }
    cmd.env("XDG_RUNTIME_DIR", dir.path()).env("LIBGL_ALWAYS_SOFTWARE", "1");
    match via {
        Via::Wayland => {
            let path = dir.path().join("wayland");
            let listener = UnixListener::bind(&path).unwrap();
            let mut handle = h.with(|ede| ede.display_handle.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = handle.insert_client(stream, Arc::new(ClientState::default()));
                }
            });
            cmd.env("WAYLAND_DISPLAY", &path).env("SDL_VIDEODRIVER", "wayland");
        }
        Via::X11 => {
            h.with(|ede| ede.start_xwayland());
            until("Xwayland never became ready", || h.with(|ede| ede.xdisplay).is_some());
            let n = h.with(|ede| ede.xdisplay).unwrap();
            cmd.env("DISPLAY", format!(":{n}")).env("SDL_VIDEODRIVER", "x11");
            if let Some(auth) = h.with(|ede| ede.xauthority(DeskId::PERSON)) {
                cmd.env("XAUTHORITY", auth);
            }
        }
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3");
    let (tx, rx) = mpsc::channel();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            eprintln!("sdl: {line}");
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let lines = std::cell::RefCell::new(Vec::<String>::new());
    let read = || lines.borrow_mut().extend(rx.try_iter());
    until("the SDL app never drew", || {
        read();
        assert!(!lines.borrow().iter().any(|l| l.starts_with("error")), "{:?}", lines.borrow());
        lines.borrow().iter().any(|l| l == "ready")
    });
    // The person starts it and works in it: it has the keyboard.
    until("the SDL window never went fullscreen", || h.with(|ede| ede.desk.space.elements().any(|w| ede_compositor::state::window_state(w).fullscreen.is_some())));
    h.with(|ede| {
        let w = ede.desk.space.elements().find(|w| ede_compositor::state::window_state(w).fullscreen.is_some()).cloned();
        ede.focus(DeskId::PERSON, w);
    });
    until("the fullscreen rule never held", || h.with(|ede| ede.pointer_keep_output().is_some()));
    h.with(|ede| {
        ede.person_pointer_motion_to((640.0, 400.0).into(), 1);
    });
    std::thread::sleep(Duration::from_millis(300));

    let mut xs = Vec::new();
    for _ in 0..20 {
        xs.push(nudge(&h, 150.0, 0.0).0);
        std::thread::sleep(Duration::from_millis(10));
    }
    let held = h.with(|ede| ede.pointer_held());
    eprintln!("held: {held:?}; x after each 150 px push right: {xs:?}");
    assert!(xs.iter().all(|x| *x <= 1279.0), "the cursor reached the second output: {xs:?}");
    if mode == "relative" {
        until("the SDL app never read relative motion", || {
            read();
            lines.borrow().iter().any(|l| l.starts_with("rel ") && l != "rel 0 0")
        });
        assert!(xs.windows(2).all(|w| w[0] == w[1]), "a locked cursor moved: {xs:?}");
    }

    let keys = |codes: &'static [u32]| {
        h.with(move |ede| {
            for c in codes {
                ede.keyboard_key((c + 8).into(), KeyState::Pressed, 0);
            }
            for c in codes.iter().rev() {
                ede.keyboard_key((c + 8).into(), KeyState::Released, 0);
            }
        })
    };
    keys(&[KEY_LEFTALT, KEY_TAB]);
    let mut after = Vec::new();
    for _ in 0..20 {
        after.push(nudge(&h, 150.0, 0.0).0);
        std::thread::sleep(Duration::from_millis(10));
    }
    eprintln!("after Alt+Tab: {after:?}");
    assert!(after.iter().any(|x| *x > 1280.0), "Alt+Tab did not let go: {after:?}");

    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.wait();
}

#[test]
#[ignore]
fn sdl_wayland_fullscreen() {
    run(Via::Wayland, "plain");
}

#[test]
#[ignore]
fn sdl_wayland_relative() {
    run(Via::Wayland, "relative");
}

#[cfg(feature = "xwayland")]
#[test]
#[ignore]
fn sdl_x11_fullscreen() {
    run(Via::X11, "plain");
}

#[cfg(feature = "xwayland")]
#[test]
#[ignore]
fn sdl_x11_relative() {
    run(Via::X11, "relative");
}
