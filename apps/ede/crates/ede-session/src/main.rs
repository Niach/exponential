//! `exponential-session [--safe-mode]`: the session the login manager starts.
//! `exponential-session --ready`: run by the compositor once it is up.
//! `exponential-session --device`: exponential-device.service's command; it
//! becomes eDE's component (`exponential-app`, #EDE-227) where the package
//! ships it, else the Exponential app (its launcher entry) so this machine is
//! an online device for the whole session, unless the CLI daemon's own unit
//! runs.

use std::{
    process::{Child, Command, ExitCode, ExitStatus},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use ede_session::{
    application_dirs, compositor_args, device_start, failure_file, load_crashes, migrate_legacy_dirs, recovery_args, state_file, store_crashes, take_failure, xdg_homes, DeviceStart, Exit, Next, Policy, DAEMON_UNIT, DEVICE_ENV, DEVICE_DESKTOP_ENTRIES,
    EXPORTED_ENV, FATAL_EXIT, NOT_ACTIVE_EXIT, PORTAL_UNITS, SESSION_ENV,
};

/// SIGTERM/SIGHUP/SIGINT arrived: the login manager ends the session.
static TERMINATED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_terminate(_: libc::c_int) {
    TERMINATED.store(true, Ordering::SeqCst);
}

/// Every descriptor above stderr, closed (`close_range(3, ~0)`).
fn close_inherited() {
    // Safety: close_range only closes descriptors; none is in use yet.
    unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) };
}

/// The person's own `EDE_*` settings the compositor reads (a GPU, a
/// restore command, the icon theme, the panel's clock, a measuring rig);
/// every other `EDE_*` is a channel or a hand-over (`EDE_CONTROL_FD`,
/// `EDE_TOKEN*`, `EDE_SESSION_STRIPPED_ENV`, `EDE_SPACE_GUARD_SOCKET`,
/// `EDE_SECRETS_LINK_FD`, ...), new ones included.
const PERSONS_EDE: [&str; 5] = ["EDE_DRM_DEVICE", "EDE_RESTORE_COMMAND", "EDE_ICON_THEME", "EDE_SHELL_CLOCK", "EDE_HEADLESS_GLES"];

/// A variable the compositor reads as a channel or a hand-over: the
/// session sets its own after removing every one it was started with.
fn channel_variable(name: &str) -> bool {
    name == "WAYLAND_SOCKET" || (name.starts_with("EDE_") && !PERSONS_EDE.contains(&name))
}

fn main() -> ExitCode {
    // #EDE-327 (the reader, the grants service's EACCES): the session is
    // never dumpable, so its /proc files are root's and the grants service
    // (CAP_SYS_PTRACE alone, no DAC capability) reads its environment and
    // maps; a same-uid program can no longer read or attach to it. The
    // first thing, as the compositor; the window before it is the
    // starter's, which the grants service checks.
    // Safety: a plain prctl on this process.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        eprintln!("exponential-session: PR_SET_DUMPABLE 0: {}", std::io::Error::last_os_error());
        return ExitCode::FAILURE;
    }
    // #ERR-12: the crash monitor (this binary) runs and exits here.
    ede_observability::run_crash_monitor_if_requested();
    // #EDE-327 (the reader's condition on the Leader rule): the session
    // keeps none of what its starter left open; it opens its own.
    if matches!(std::env::args().nth(1).as_deref(), None | Some("--safe-mode")) {
        close_inherited();
    }
    // #LOGS-2: the log as before (stdout), plus Sentry when diagnostics are on.
    let _observability = ede_observability::init("session", "info", ede_observability::Output::Stdout);
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--ready") => ready(),
        Some("--device") => device(),
        None | Some("--safe-mode") => {
            // No core and no monitor (it would make it dumpable at a crash): the
            // compositor's in-process report, code-only frames.
            ede_observability::watch_native_crashes_inside("session");
            run(!args.is_empty())
        }
        Some(other) => {
            eprintln!("unknown argument {other:?}; usage: exponential-session [--safe-mode|--ready|--device]");
            ExitCode::FAILURE
        }
    }
}

/// The compositor is up: hand its displays to systemd and D-Bus activation,
/// then start the session target (autostart apps, polkit agent, keyring).
fn ready() -> ExitCode {
    let vars: Vec<&str> = EXPORTED_ENV.iter().copied().filter(|v| std::env::var_os(v).is_some()).collect();
    let dbus = Command::new("dbus-update-activation-environment").arg("--systemd").args(&vars).status();
    if !dbus.is_ok_and(|s| s.success()) {
        // Without the D-Bus tool, systemd alone still gets them.
        let _ = Command::new("systemctl").args(["--user", "import-environment"]).args(&vars).status();
    }
    // A frontend still running from another desktop's login routes by that
    // desktop's portals.conf: only running ones restart (`try-restart`).
    let _ = Command::new("systemctl").args(["--user", "try-restart"]).args(PORTAL_UNITS).status();
    match Command::new("systemctl").args(["--user", "start", "--no-block", "exponential-session.target"]).status() {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        other => {
            tracing::error!("exponential-session.target did not start: {other:?}");
            ExitCode::FAILURE
        }
    }
}

/// exponential-device.service: become the Exponential app so the machine
/// stays online as a device (the unit restarts it when it crashes). The CLI
/// daemon's own unit (`exponential daemon install`) already starts at login:
/// nothing to do then, and nothing when neither is installed.
fn device() -> ExitCode {
    // #EDE-227: the package's own component is the device. The compositor
    // starts it itself (`[session] helpers = "compositor"`, this unit is off
    // then); with the units starting the helpers this unit runs it.
    if let Some(app) = std::env::current_exe().ok().and_then(|me| ede_session::component_next_to(&me)) {
        use std::os::unix::process::CommandExt as _;
        tracing::info!("starting eDE's component: {}", app.display());
        ede_observability::flush();
        let err = Command::new(&app).exec();
        tracing::error!("{}: {err}", app.display());
        return ExitCode::FAILURE;
    }
    let daemon_unit = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))
        .is_some_and(|config| config.join("systemd/user").join(DAEMON_UNIT).exists());
    let dirs = application_dirs();
    let entries: Vec<String> = DEVICE_DESKTOP_ENTRIES
        .iter()
        .filter_map(|name| dirs.iter().find_map(|dir| std::fs::read_to_string(dir.join(name)).ok()))
        .collect();
    match device_start(daemon_unit, &entries) {
        DeviceStart::DaemonUnit => {
            tracing::info!("the exponential daemon runs as its own unit ({DAEMON_UNIT}); nothing to start");
            ExitCode::SUCCESS
        }
        DeviceStart::Nothing => {
            tracing::info!("no Exponential app or daemon is installed for this user; this machine is not a device");
            ExitCode::SUCCESS
        }
        DeviceStart::App(argv) => {
            use std::os::unix::process::CommandExt as _;
            tracing::info!("starting the Exponential app: {}", argv.join(" "));
            // #EDE-185: the exec ends the log's thread; its lines first.
            ede_observability::flush();
            // #EDE-64: the app runs as the session's device: no window at
            // login, and closing its last window keeps it online.
            let err = Command::new(&argv[0]).args(&argv[1..]).env(DEVICE_ENV, "1").exec();
            tracing::error!("{}: {err}", argv[0]);
            ExitCode::FAILURE
        }
    }
}

fn run(mut safe_mode: bool) -> ExitCode {
    // SAFETY: installing a handler that only stores a flag.
    unsafe {
        for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            libc::signal(signal, on_terminate as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    // The upgrade from 0.1.x (`ede`): its directories move before anything reads them.
    for dir in migrate_legacy_dirs(&xdg_homes()) {
        tracing::info!("moved the ede directory to {}", dir.display());
    }
    for (k, v) in SESSION_ENV {
        std::env::set_var(k, v);
    }
    // The theme bridge's variables (#EDE-19): the compositor's cursor theme
    // and size are read once at start, before any unit runs.
    for (k, v) in ede_theme::session_environment(&ede_theme::Paths::from_env()) {
        std::env::set_var(k, v);
    }
    let me = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "exponential-session".into());
    // exponential-compositor next to us (the .deb puts both in /usr/bin), else PATH.
    let compositor = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("exponential-compositor")))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "exponential-compositor".into());

    let crashes_path = state_file();
    let carried = crashes_path.as_deref().map(load_crashes).unwrap_or(0);
    let mut policy = Policy { quick_crashes_in_a_row: carried, ..Default::default() };
    if carried >= ede_session::CRASHES_FOR_SAFE_MODE {
        tracing::warn!("{carried} quick crashes at the last logins: starting in safe mode");
        safe_mode = true;
    }
    policy.safe_mode = safe_mode;
    let failure = failure_file();
    if let Some(path) = &failure {
        let _ = std::fs::remove_file(path);
    }

    loop {
        let mut cmd = Command::new(&compositor);
        cmd.args(compositor_args(policy.safe_mode, &me));
        // #EDE-327 (M1): the compositor runs with AT_SECURE, which strips
        // the person's TMPDIR, LD_LIBRARY_PATH and the rest; they leave its
        // own start and go over in one variable, which it gives back only
        // to what it starts.
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(ede_protocol::process::at_secure_strips) {
                cmd.env_remove(name);
            }
        }
        // #EDE-327 (the reader's condition): nothing the compositor would
        // take as a channel comes from the session's own start.
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(channel_variable) {
                cmd.env_remove(name);
            }
        }
        match ede_protocol::process::stripped_handoff(std::env::vars_os()) {
            Some(handed) => cmd.env(ede_protocol::process::SESSION_STRIPPED_ENV, handed),
            None => cmd.env_remove(ede_protocol::process::SESSION_STRIPPED_ENV),
        };
        if policy.safe_mode {
            cmd.env("EDE_SAFE_MODE", "1");
        } else {
            cmd.env_remove("EDE_SAFE_MODE");
        }
        let started = Instant::now();
        // #EDE-109: a run that held ends the streak while it runs, so a
        // shutdown, a reboot or a power loss later cannot keep it.
        let held = |policy: &mut Policy| {
            if policy.running_for(started.elapsed()) {
                if let Some(path) = &crashes_path {
                    store_crashes(path, policy.quick_crashes_in_a_row);
                }
            }
        };
        let mut pid = None;
        let status = cmd.spawn().and_then(|child| {
            pid = Some(child.id());
            wait_or_terminate(child, || held(&mut policy))
        });
        let ran = started.elapsed();
        // #EDE-138: however it ended (the session's SIGTERM, a crash), what
        // its agent spaces left in their systemd slice ends with it.
        if let Some(pid) = pid {
            end_spaces(&compositor, pid);
        }
        if TERMINATED.load(Ordering::SeqCst) {
            tracing::info!("the session was ended; stopping");
            stop_session_units();
            return ExitCode::SUCCESS;
        }
        let (exit, detail) = match status {
            Ok(s) if s.success() => (Exit::Clean, String::new()),
            Ok(s) if s.code() == Some(FATAL_EXIT) => {
                let reason = failure.as_deref().and_then(take_failure).unwrap_or_else(|| "exponential-compositor could not drive the display".into());
                tracing::error!("exponential-compositor stopped: {reason}");
                (Exit::Fatal { ran }, reason)
            }
            Ok(s) if s.code() == Some(NOT_ACTIVE_EXIT) => {
                let reason = failure.as_deref().and_then(take_failure).unwrap_or_else(|| "this login is not the active one".into());
                (Exit::NotActive, reason)
            }
            Ok(s) => {
                tracing::error!("exponential-compositor ended: {s}");
                (Exit::Crashed { ran }, format!("exponential-compositor ended: {s}"))
            }
            Err(e) => {
                tracing::error!("{compositor}: {e}");
                (Exit::Crashed { ran }, format!("{compositor}: {e}"))
            }
        };
        stop_session_units();
        let next = policy.after(exit);
        // #EDE-370: one line, no recovery screen (there are no displays to
        // show it on), the crash count untouched.
        if exit == Exit::NotActive {
            if next == Next::Logout {
                tracing::info!("this login never became the active one ({detail}); ending it");
                return ExitCode::SUCCESS;
            }
            tracing::info!("this login is not the active one ({detail}); exponential-compositor starts again and waits for the displays");
            continue;
        }
        if let Some(path) = &crashes_path {
            store_crashes(path, policy.quick_crashes_in_a_row);
        }
        if exit != Exit::Clean {
            // What happened, on the displays (#EDE-40): no GPU needed, so it
            // shows even when rendering is what failed.
            let shown = Command::new(&compositor).args(recovery_args(exit, next, &detail)).spawn().and_then(|child| wait_or_terminate(child, || {}));
            if let Err(e) = shown {
                tracing::warn!("the recovery message could not show: {e}");
            }
            if TERMINATED.load(Ordering::SeqCst) {
                return ExitCode::FAILURE;
            }
        }
        match next {
            Next::Logout => {
                return if exit == Exit::Clean { ExitCode::SUCCESS } else { ExitCode::FAILURE };
            }
            Next::Restart { safe_mode } => {
                tracing::warn!("restarting exponential-compositor{}", if safe_mode { " in safe mode" } else { "" });
            }
        }
    }
}

/// #EDE-138: `exponential-compositor space-end <pid>` for the compositor
/// that just ended. It was told to end with SIGTERM (or it crashed), so it
/// stopped nothing itself; the systemd user manager may linger after the
/// person's logout, and what a space's launch left in the slice of that
/// compositor's spaces would run on. A few seconds at most; nothing to do
/// without a user manager.
fn end_spaces(compositor: &str, pid: u32) {
    match Command::new(compositor).args(["space-end", &pid.to_string()]).stdin(std::process::Stdio::null()).status() {
        Ok(status) if status.success() => {}
        Ok(status) => tracing::warn!("the agent spaces of compositor {pid} were not ended: {status}"),
        Err(e) => tracing::warn!("{compositor} space-end: {e}"),
    }
}

/// Waits for `child`; when the session is being ended meanwhile, the child
/// gets SIGTERM (then SIGKILL after five seconds) and its status is returned.
/// `tick` runs at every poll while the child runs.
fn wait_or_terminate(mut child: Child, mut tick: impl FnMut()) -> std::io::Result<ExitStatus> {
    let mut asked: Option<Instant> = None;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        tick();
        if TERMINATED.load(Ordering::SeqCst) {
            match asked {
                None => {
                    // SAFETY: signalling our own child by pid.
                    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
                    asked = Some(Instant::now());
                }
                Some(at) if at.elapsed() > Duration::from_secs(5) => {
                    let _ = child.kill();
                    return child.wait();
                }
                Some(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The compositor is gone: its apps and services go with it. Both targets
/// stop: the units are `PartOf` them, and `exponential-session --ready` starts them
/// again on a restart.
fn stop_session_units() {
    let _ = Command::new("systemctl").args(["--user", "stop", "exponential-session.target", "graphical-session.target"]).status();
    let _ = Command::new("systemctl").args(["--user", "stop"]).args(PORTAL_UNITS).status();
    let _ = Command::new("systemctl").args(["--user", "unset-environment"]).args(["WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "EDE_SAFE_MODE", "EDE_HELPERS_SPAWNED"]).status();
}

#[cfg(test)]
mod channel_tests {
    /// #EDE-327 (the reader's condition): what the compositor takes as a
    /// channel never comes from the session's own start.
    #[test]
    fn channels_never_reach_the_compositors_start() {
        for name in ["WAYLAND_SOCKET", "EDE_CONTROL_FD", "EDE_TOKEN", "EDE_TOKEN_FD", "EDE_SESSION_STRIPPED_ENV", "EDE_SPACE_GUARD_SOCKET", "EDE_SECRETS_LINK_FD", "EDE_SAFE_MODE", "EDE_SOMETHING_NEW"] {
            assert!(super::channel_variable(name), "{name}");
        }
        for name in ["EDE_DRM_DEVICE", "EDE_RESTORE_COMMAND", "WAYLAND_DISPLAY", "HOME"] {
            assert!(!super::channel_variable(name), "{name}");
        }
        let main = include_str!("main.rs");
        let body = &main[main.find("fn main() -> ExitCode {").unwrap()..];
        assert!(body.find("close_inherited();").unwrap() < body.find("ede_observability::init(").unwrap(), "before the session opens anything of its own");
    }
}
