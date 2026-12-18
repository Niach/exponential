//! #ERR-38: the person's Xwayland, SIGKILLed (an OOM kill), starts again on
//! the same display, and the X11 clients that come after reach it.
#![cfg(feature = "xwayland")]

mod common;

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use ede_compositor::{backend::headless::Harness, desk::DeskId, Config};

fn wait<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One test at a time: a restart takes the first free display, so a test
/// whose server restarts could take the display the other's killed server
/// just left (#EDE-344).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The running server: its display and pid, once its window manager runs.
fn ready(h: &Harness, not: Option<u32>) -> (u32, u32) {
    wait("Xwayland never became ready", 30, || {
        h.with(move |ede| match (ede.xwm.is_some(), ede.xdisplay, ede.person_xwayland_pid()) {
            (true, Some(display), Some(pid)) if Some(pid) != not => Some((display, pid)),
            _ => None,
        })
    })
}

#[test]
fn a_killed_xwayland_starts_again_on_its_display_and_clients_reach_it() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        eprintln!("skipped: no Xwayland binary");
        return;
    }
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("info").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    h.with(|ede| ede.start_xwayland());
    let (display, first) = ready(&h, None);
    let xauthority = h.with(|ede| ede.xauthority(DeskId::PERSON));
    common::x11_connect(display, xauthority.as_deref()).expect("connect to the first Xwayland");

    for round in 0..3 {
        let (_, pid) = ready(&h, None);
        // Only the server this test's compositor started.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        let (again, next) = ready(&h, Some(pid));
        assert_ne!(next, first);
        assert_eq!(again, display, "round {round}: it starts again on its display");
        assert!(std::path::Path::new(&format!("/tmp/.X11-unix/X{display}")).exists(), "round {round}: the display's socket");
        common::x11_connect(display, xauthority.as_deref()).unwrap_or_else(|e| panic!("round {round}: connect to the restarted Xwayland: {e}"));
    }
    // It keeps running.
    std::thread::sleep(Duration::from_secs(2));
    assert!(h.with(|ede| ede.xwm.is_some() && ede.person_xwayland_pid().is_some()), "it died again");
}

/// A server that dies before it is ready (it exited at its start) is an
/// end too: it starts again, where smithay saw only the end of its pipe.
#[test]
fn an_xwayland_that_dies_before_it_is_ready_starts_again() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        eprintln!("skipped: no Xwayland binary");
        return;
    }
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("info").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let pid = h.with(|ede| {
        ede.start_xwayland();
        ede.person_xwayland_pid()
    });
    let pid = pid.expect("spawned");
    // Before it wrote its display number: it has not even read its arguments.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    let (display, next) = ready(&h, Some(pid));
    assert_ne!(next, pid);
    common::x11_connect(display, h.with(|ede| ede.xauthority(DeskId::PERSON)).as_deref()).expect("connect to the restarted Xwayland");
}
