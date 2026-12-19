//! App-wrappers.md 17.2.4-5 with a REAL systemd user manager (#494 review
//! 3): a wrapper's key is free only once its app's pid has ended AND its
//! launch's scope is empty; a forced stop is SIGKILL and `cgroup.kill` of
//! that scope. Run where `space_slice_real.rs` runs (the `ede-scope` job,
//! `EDE_EXPECT_USER_MANAGER=1`: a skip is a failure there), and in the eDE
//! VM (`EDE_REAL_COMPOSITOR` = where the compositor binary was copied).
//!
//! **For CI and the eDE VM only.** It uses the user manager of whoever
//! runs it: on a person's machine that is THEIR session's. So it runs only
//! with `EDE_EXPECT_USER_MANAGER=1` AND none of a desktop session's
//! variables set ([`SESSION`]); otherwise it skips before it touches
//! anything (a set variable with `EDE_EXPECT_USER_MANAGER=1` fails).

mod common;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use common::space::start_with_spaces;
use ede_compositor::backend::headless::Harness;
use ede_protocol::{process::spaces_slice, Client, Error, ServiceGrant, ServiceOwner, ServicePin, SessionId, StopOutcome, WRAPPER_BUSY};

const COMPOSITOR: &str = env!("CARGO_BIN_EXE_exponential-compositor");
const KEY: &str = "wrapper:real-scope@0/0";

fn until(what: &str, within: Duration, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.rsplit(')').next().unwrap_or_default().trim_start().starts_with('Z'))
}

fn pid_in(file: &Path) -> u32 {
    until(&format!("{} was never written", file.display()), Duration::from_secs(20), || std::fs::read_to_string(file).is_ok_and(|t| t.trim().parse::<u32>().is_ok()));
    std::fs::read_to_string(file).unwrap().trim().parse().unwrap()
}

fn failure<T: std::fmt::Debug>(reply: Result<T, Error>) -> ede_protocol::Failure {
    match reply {
        Err(Error::Failed(f)) => f,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn held(h: &Harness) -> bool {
    h.with(|state| state.spaces.services.apps.iter().any(|app| app.key == KEY))
}

/// A launcher that forks the real app and exits at once (as `flatpak run`
/// or a wrapper script would): the app writes its pid to `file`, and
/// ignores SIGTERM when `deaf`.
fn forking(file: &Path, deaf: bool) -> Vec<String> {
    let trap = if deaf { "trap '' TERM; " } else { "" };
    vec!["/bin/sh".into(), "-c".into(), format!("( {trap}echo $$ > /dev/null; sh -c 'echo $$ > {0}.tmp && mv {0}.tmp {0}; exec sleep 300' ) & exit 0", file.display())]
}

fn bound(h: &Harness, session: &str, argv: Vec<String>) -> Client {
    let service = ServiceGrant { key: KEY.into(), label: "Real scope".into(), pin: ServicePin { argv, ..Default::default() }, stop_grace_ms: 1_500 };
    let token = h.ipc().mint_service(SessionId::new(session).unwrap(), service, None).unwrap().token;
    h.ipc_with(token).unwrap()
}

fn owner() -> ServiceOwner {
    ServiceOwner { key: KEY.into(), label: "Real scope".into() }
}

/// A desktop session's variables: any of them set = a person's session.
const SESSION: [&str; 4] = ["WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "EXPONENTIAL_DESKTOP_SOCKET"];

#[test]
fn the_key_waits_for_the_launchs_scope_and_a_forced_stop_kills_the_scope() {
    // #494 re-review: CI and the VM alone, decided before anything runs.
    if std::env::var("EDE_EXPECT_USER_MANAGER").as_deref() != Ok("1") {
        eprintln!("skipped: for CI and the eDE VM only (EDE_EXPECT_USER_MANAGER=1)");
        return;
    }
    let set: Vec<&str> = SESSION.into_iter().filter(|name| std::env::var_os(name).is_some()).collect();
    assert!(set.is_empty(), "refused: a desktop session's variables are set ({set:?}); this test would use that session's user manager");
    common::space::without_installed_guard();
    let me = std::process::id();
    let _stopped = scopeguard(spaces_slice(me));
    if let Err(reason) = ede_compositor::spaces::slice::Units::probe() {
        assert!(std::env::var_os("EDE_EXPECT_USER_MANAGER").is_none(), "this check needs a systemd user manager: {reason}");
        eprintln!("skipped: {reason}");
        return;
    }
    let shim: PathBuf = std::env::var_os("EDE_REAL_COMPOSITOR").map_or_else(|| COMPOSITOR.into(), PathBuf::from);
    let (h, dir) = start_with_spaces(&[(800, 600)]);
    let homes = dir.path().join("data/wrapper-homes");
    let units = h.with(move |state| {
        state.config.spaces.wrappers = 1;
        state.spaces.services.homes = Some(homes);
        state.start_space_units();
        if let Some(units) = &mut state.spaces.units {
            units.shim = shim;
        }
        state.spaces.units.clone()
    });
    let units = units.expect("the session's start found the user manager");

    // A deaf app behind a launcher that exits at once.
    let file = dir.path().join("deaf.pid");
    let argv = forking(&file, true);
    let mut wrapper = bound(&h, "wrap-1", argv.clone());
    let space = wrapper.create_service_space(640, 480, owner()).unwrap();
    let launched = wrapper.launch_app(argv, Default::default(), None).unwrap();
    let app = pid_in(&file);
    until("the launcher did not exit", Duration::from_secs(10), || !alive(launched.pid));
    let scope = h.with(|state| state.spaces.services.apps.iter().find(|app| app.key == KEY).and_then(|app| app.scope.clone())).expect("a scoped launch");
    eprintln!("the launch's scope: {}", scope.display());
    assert!(scope.starts_with(&units.app_slice), "{}", scope.display());
    let procs = std::fs::read_to_string(scope.join("cgroup.procs")).unwrap();
    assert!(procs.lines().any(|line| line.trim() == app.to_string()), "the app is not in the launch's scope: {procs}");
    // Its launcher is gone, the app runs in the scope: the key is held.
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(alive(app) && held(&h), "the key went with the launcher");
    let busy = failure(h.ipc().delete_service_profile(KEY));
    assert!(busy.message.starts_with(WRAPPER_BUSY), "{busy:?}");
    // The stop: SIGTERM to the scope (ignored), the grace, then cgroup.kill.
    let at = Instant::now();
    assert_eq!(wrapper.stop_app(1_500).unwrap(), StopOutcome::Forced);
    assert!(at.elapsed() >= Duration::from_millis(1_400), "{:?}", at.elapsed());
    assert!(!alive(app), "cgroup.kill did not end the app");
    assert!(!held(&h));
    assert!(std::fs::read_to_string(scope.join("cgroup.events")).map_or(true, |e| e.contains("populated 0")));

    // An app that ends on SIGTERM behind the same launcher: graceful.
    let file = dir.path().join("polite.pid");
    let argv = forking(&file, false);
    wrapper.destroy_space(space.id).unwrap();
    let mut wrapper = bound(&h, "wrap-2", argv.clone());
    let space = wrapper.create_service_space(640, 480, owner()).unwrap();
    wrapper.launch_app(argv, Default::default(), None).unwrap();
    let app = pid_in(&file);
    std::thread::sleep(Duration::from_millis(500));
    assert!(held(&h));
    assert_eq!(wrapper.stop_app(5_000).unwrap(), StopOutcome::Graceful);
    assert!(!alive(app) && !held(&h));
    // Its space goes too: one live space per key.
    wrapper.destroy_space(space.id).unwrap();
    until("the second space stayed", Duration::from_secs(10), || h.with(|state| state.spaces.iter().count()) == 0);

    // The reader on 4c86b52c0c: a deaf app that makes a child cgroup in its
    // own (delegated) scope and moves itself and a child process there is
    // ended by the forced stop all the same.
    let file = dir.path().join("escape.pid");
    let script = format!(
        "trap '' TERM; cg=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup); mkdir \"$cg/escape\" && echo $$ > \"$cg/escape/cgroup.procs\" && echo moved > {0}.moved; sleep 300 & echo $! > {0}.child; echo $$ > {0}.tmp && mv {0}.tmp {0}; wait",
        file.display()
    );
    let argv: Vec<String> = vec!["/bin/sh".into(), "-c".into(), script];
    let mut wrapper = bound(&h, "wrap-3", argv.clone());
    wrapper.create_service_space(640, 480, owner()).unwrap();
    wrapper.launch_app(argv, Default::default(), None).unwrap();
    let app = pid_in(&file);
    let child = pid_in(&dir.path().join("escape.pid.child"));
    assert!(dir.path().join("escape.pid.moved").exists(), "the app could not move into a child cgroup of its scope (the escape this checks did not happen)");
    let scope = h.with(|state| state.spaces.services.apps.iter().find(|app| app.key == KEY).and_then(|app| app.scope.clone())).expect("a scoped launch");
    let inner = std::fs::read_to_string(format!("/proc/{child}/cgroup")).unwrap_or_default();
    assert!(inner.contains("/escape"), "the child is not in the child cgroup: {inner}");
    eprintln!("an app moved into {}/escape", scope.display());
    assert_eq!(wrapper.stop_app(1_500).unwrap(), StopOutcome::Forced);
    until("an app in a child cgroup of its scope outlived the forced stop", Duration::from_secs(5), || !alive(app) && !alive(child));
    assert!(!held(&h));
    eprintln!("ok: the key waited for the scope; forced = cgroup.kill; graceful through the scope; a child cgroup does not escape");
}

/// Stops the test's slices whatever happens.
fn scopeguard(slice: String) -> impl Drop {
    struct Stop(String);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = std::process::Command::new("systemctl").args(["--user", "stop", &self.0]).status();
        }
    }
    Stop(slice)
}
