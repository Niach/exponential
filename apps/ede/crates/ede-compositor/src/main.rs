//! `exponential-compositor [--udev | --headless WxH] [--no-xwayland] [--safe-mode] [--config PATH] [--debug-captures] [--control-fd N] [--test-token-file PATH] [--consent-answer allow|deny] [-- command args…]`
//! `--debug-captures`: ede-protocol captures show protected surfaces and the
//! lock (pictures of them in a VM); refused with --udev, a real screen is
//! never captured unredacted.
//! `--control-fd N` (#EDE-172): descriptor N, one end of a socketpair the
//! parent made, is a connection holding the root grant (no token: a test's
//! way in). `--test-token-file PATH`: the root token is written to PATH
//! too (0600), for the scripts that drive a test compositor; headless and
//! nested only, refused with --udev. `--consent-answer allow|deny`: the
//! root token's gate is on (#EDE-172) and this answers every question for
//! the person, without a prompt; headless and nested only, refused with
//! --udev.
//! `exponential-compositor doctor`: what this machine is missing for eDE.
//! `exponential-compositor recovery --reason … [--next …]`: the message a failed
//! session leaves on the displays, without a GPU ([`ede_compositor::fallback`]).
//! `exponential-compositor space-run <launch> -- program …`: what the compositor
//! starts a launch into an agent space as; it puts itself into the space's
//! systemd scope (`space-enter` is the first program there, `space-exec`
//! the last) and becomes the program ([`ede_compositor::spaces::slice`]).
//! `exponential-compositor space-enter <spaces> -- argv`: the first program
//! in every systemd scope into a space; it becomes `argv`.
//! `exponential-compositor space-end <pid>`: ends what the agent spaces of the
//! compositor with that process id left; exponential-session runs it when
//! its compositor has ended.
//!
//! A run that cannot drive the display ends with [`FATAL_EXIT`] and the
//! reason in [`failure_file`] (#EDE-40), which exponential-session shows; a crash
//! ends any other way. A run whose login is not the active one (it never got
//! the displays, or lost them during the start) ends with [`NOT_ACTIVE_EXIT`]
//! (#EDE-370): not a fault, never safe mode.
//!
//! Inside a running X11 or Wayland session it nests in a window (winit);
//! from a TTY (neither `DISPLAY` nor `WAYLAND_DISPLAY` set) it takes the
//! seat itself (udev). Either way it serves `$XDG_RUNTIME_DIR/wayland-N`, and
//! anything after `--` starts as a client with `WAYLAND_DISPLAY` pointing at
//! us.

use ede_compositor::{Config, Ede};
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};

/// The exit code of a session that stopped itself: the reason is in
/// [`failure_file`], and the same start would fail the same way.
pub const FATAL_EXIT: i32 = 3;
/// The exit code of a run whose login is not the active one: the reason is
/// in [`failure_file`]; exponential-session starts it again without
/// counting it, or ends the login.
pub const NOT_ACTIVE_EXIT: i32 = 4;

/// `$XDG_RUNTIME_DIR/exponential-desktop/failure`: why the last run could not drive the
/// display (exponential-session reads and removes it).
#[cfg(feature = "udev")]
fn failure_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("exponential-desktop").join("failure"))
}

fn main() {
    // #EDE-327 (M1): first, before any thread exists, anything read from
    // the environment or any file opened (but its own /proc file below,
    // and in the VM's trace prctl(4, 0) is its first system call, then capset).
    refuse_ptrace_from_exec();
    drop_capabilities();
    ede_compositor::person_env::take();
    ede_compositor::own_env::confine();
    // #EDE-138: a launch into a space (it becomes the program, or ends),
    // and the end of a compositor's spaces.
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("space-run") => ede_compositor::spaces::slice::run_main(args),
        Some("space-enter") => ede_compositor::spaces::slice::enter_main(args),
        Some("space-exec") => ede_compositor::spaces::slice::exec_main(args),
        Some("space-end") => ede_compositor::spaces::slice::end_main(args),
        Some("a11y-bus") => ede_compositor::spaces::a11y::bus_main(args),
        _ => {}
    }
    // #ERR-12: the crash monitor (this binary) runs and exits here.
    ede_observability::run_crash_monitor_if_requested();
    if let Err(e) = run() {
        eprintln!("exponential-compositor: {e}");
        std::process::exit(1);
    }
}

/// #EDE-327: the real compositor (AT_SECURE: the package's file
/// capability) turns non-dumpable with its first system call: an exec
/// with file capabilities alone leaves a process dumpable (the kernel
/// compares only the ids). Until then it still holds `cap_sys_nice`, which
/// no process of the person's holds, so none could attach or read it
/// before either (the capability check); from here on the entries of its
/// `/proc/<pid>` are root's (the directory always shows its euid), and
/// [`drop_capabilities`] keeps it so. The loop watchdog's own `/proc`
/// file is opened just before (it could not be after). A test or nested compositor (no AT_SECURE) is unchanged.
fn refuse_ptrace_from_exec() {
    // Safety: a plain read of the auxiliary vector.
    if unsafe { libc::getauxval(libc::AT_SECURE) } == 0 {
        return;
    }
    ede_observability::blocked::keep_syscall_file();
    // Safety: a plain prctl on this process.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        eprintln!("exponential-compositor: PR_SET_DUMPABLE 0: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }
    // No core file, no inherited blocked or ignored signal, umask 077.
    ede_compositor::own_env::harden();
}

/// #EDE-327 (M1): the package gives this binary `cap_sys_nice` as a FILE
/// capability only so the loader runs it with AT_SECURE (no `LD_*`
/// honoured); [`refuse_ptrace_from_exec`] makes it non-dumpable; the grants
/// service checks both. It needs no capability, so it holds none from here
/// on: every set emptied, before any thread is started (capabilities are
/// per thread). A drop keeps it non-dumpable (only a gain resets that).
fn drop_capabilities() {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: libc::c_int,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    const LINUX_CAPABILITY_VERSION_3: u32 = 0x2008_0522;
    let mut header = Header { version: LINUX_CAPABILITY_VERSION_3, pid: 0 };
    let data = [Data::default(); 2];
    // Safety: a v3 header and its two data words, both live for the call.
    if unsafe { libc::syscall(libc::SYS_capset, &mut header as *mut Header, data.as_ptr()) } != 0 {
        eprintln!("exponential-compositor: dropping its capabilities: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }
}

/// `--control-fd N`: descriptor N, a socket this process inherited; it is
/// closed on exec, so what the compositor starts never inherits it.
fn control_fd(named: &str) -> Result<std::os::fd::OwnedFd, Box<dyn std::error::Error>> {
    use smithay::reexports::rustix::{fs, io};
    use std::os::fd::FromRawFd;
    let raw: i32 = named.parse().ok().filter(|fd| *fd > 2).ok_or("--control-fd needs a descriptor number above 2")?;
    // Safety: only `fstat` looks at the number; one that is not open fails
    // there (EBADF) and is never used.
    let stat = fs::fstat(unsafe { std::os::fd::BorrowedFd::borrow_raw(raw) }).map_err(|e| format!("--control-fd {raw}: {e}"))?;
    if fs::FileType::from_raw_mode(stat.st_mode) != fs::FileType::Socket {
        return Err(format!("--control-fd {raw} is not a socket").into());
    }
    // Safety: an open descriptor (fstat above) this process inherited for
    // this flag, taken once here.
    let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
    io::fcntl_setfd(&fd, io::FdFlags::CLOEXEC)?;
    Ok(fd)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let doctor = args.peek().map(String::as_str) == Some("doctor");
    let recovery = args.peek().map(String::as_str) == Some("recovery");
    // The doctor's table stands alone: smithay's renderer chatter (and its
    // warning that a render node has no DRM master) stays behind RUST_LOG.
    let default_log = if doctor { "error" } else { "info" };
    // Logs go to stderr: the doctor's stdout is its table or its JSON (a
    // RUST_LOG inherited from a unit must not end up in front of it). The
    // doctor reports nothing to Sentry; every other run does when
    // diagnostics are on (#LOGS-2, ede-observability).
    let _observability = if doctor {
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| default_log.into()))
            .with_writer(std::io::stderr)
            .init();
        None
    } else {
        Some(ede_observability::init("compositor", default_log, ede_observability::Output::Stderr))
    };
    if !doctor && !recovery {
        ede_observability::watch_native_crashes("compositor");
    }

    if doctor {
        let checks = ede_compositor::doctor::run_checks();
        // `doctor --json`: what Settings shows (#EDE-35, exponential-services' about domain).
        let ok = if std::env::args().any(|a| a == "--json") {
            println!("{}", ede_compositor::doctor::to_json(&checks));
            !checks.iter().any(|c| c.level == ede_compositor::doctor::Level::Fail)
        } else {
            ede_compositor::doctor::report(&checks)
        };
        std::process::exit(if ok { 0 } else { 1 });
    }
    if recovery {
        let rest: Vec<String> = args.skip(1).collect();
        return ede_compositor::fallback::main(&rest).map_err(Into::into);
    }
    let mut headless: Option<(i32, i32)> = None;
    let mut no_xwayland = false;
    let mut safe_mode = false;
    let mut debug_captures = false;
    let mut test_token_file: Option<std::path::PathBuf> = None;
    let mut consent_answer: Option<bool> = None;
    let mut udev = std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none();
    let mut config_path = Config::default_path();
    let mut command: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--headless" => {
                let size = args.next().ok_or("--headless needs WxH")?;
                let (w, h) = size.split_once('x').ok_or("--headless needs WxH")?;
                headless = Some((w.parse()?, h.parse()?));
            }
            "--udev" => udev = true,
            "--no-xwayland" => no_xwayland = true,
            // Stock settings: the config file is not read (exponential-session's
            // crash recovery, or the "safe mode" login entry).
            "--safe-mode" => safe_mode = true,
            "--debug-captures" => debug_captures = true,
            "--config" => config_path = Some(args.next().ok_or("--config needs a path")?.into()),
            "--control-fd" => ede_compositor::ipc::hand_control_fd(control_fd(&args.next().ok_or("--control-fd needs a descriptor")?)?),
            "--test-token-file" => test_token_file = Some(args.next().ok_or("--test-token-file needs a path")?.into()),
            "--consent-answer" => {
                consent_answer = Some(match args.next().as_deref() {
                    Some("allow") => true,
                    Some("deny") => false,
                    _ => return Err("--consent-answer needs allow or deny".into()),
                })
            }
            "--" => command.extend(args.by_ref()),
            "-h" | "--help" => {
                println!("usage: exponential-compositor [--udev | --headless WxH] [--no-xwayland] [--safe-mode] [--config PATH] [--control-fd N] [--test-token-file PATH] [--consent-answer allow|deny] [-- command args…]\n       exponential-compositor doctor [--json]\n       exponential-compositor recovery --reason TEXT [--next TEXT] [--timeout SECS] [--png PATH --size WxH]");
                return Ok(());
            }
            other => return Err(format!("unknown argument {other:?} (try --help)").into()),
        }
    }

    if safe_mode {
        config_path = None;
    }
    let mut config = match &config_path {
        Some(path) => {
            let (config, err) = Config::load(path);
            if let Some(err) = err {
                tracing::warn!("config ignored: {err}");
            }
            config
        }
        None => Config::default(),
    }
    .with_system_keyboard();
    if no_xwayland {
        config.xwayland = false;
    }
    // #459 (reader): a binary built with the test hooks (`cargo test
    // --workspace` unifies `testing` onto the library) never runs a real
    // session.
    if cfg!(feature = "testing") && udev && headless.is_none() {
        return Err("this build has the test hooks (feature `testing`): never a real screen (udev)".into());
    }
    // #EDE-172 (P14, eDE's flip): a real session starts its helpers itself
    // and gates the root token; only root's policy file weakens that.
    if udev && headless.is_none() {
        let root = ede_compositor::consent::Gate::default().policy();
        let (real, said) = config.for_a_real_session(&root);
        config = real;
        for line in said {
            tracing::warn!("{line}");
        }
    }
    // #EDE-172 (P4): a compositor that starts the session's helpers holds
    // every grant they hold: no other process of the person reads its
    // memory or its descriptors, nor attaches to it. #EDE-327: a real
    // screen's compositor refuses it whoever starts the helpers: the
    // grants service trusts only a compositor whose `/proc` is root's
    // (an exec with file capabilities alone leaves it dumpable, the
    // kernel looks only at the ids), and the crash monitor lets itself
    // in at crash time.
    if refuses_ptrace(udev && headless.is_none(), config.session.helpers()) {
        // #PERF-24: the loop watchdog's /proc file, opened while it can
        // be (non-dumpable makes it root's); the loop runs on this thread.
        ede_observability::blocked::keep_syscall_file();
        if let Err(e) = ede_protocol::process::refuse_ptrace() {
            tracing::warn!("PR_SET_DUMPABLE: {e}");
        }
    }

    if debug_captures && udev && headless.is_none() {
        return Err("--debug-captures never applies to a real screen (udev)".into());
    }
    // #EDE-172: a real session's desk is never a file.
    if let Some(path) = test_token_file {
        if udev && headless.is_none() {
            return Err("--test-token-file is for a test compositor (headless or nested), never a real screen (udev)".into());
        }
        ede_compositor::ipc::write_test_token_to(path);
    }
    // #EDE-172 (P5'): a test compositor's stand-in for the person.
    if let Some(answer) = consent_answer {
        if udev && headless.is_none() {
            return Err("--consent-answer is for a test compositor (headless or nested), never a real screen (udev)".into());
        }
        ede_compositor::ipc::answer_consent_with(answer);
    }
    if udev && headless.is_none() {
        #[cfg(feature = "udev")]
        {
            // Safe mode (the flag, or exponential-session's variable) lets a
            // real GPU run in software, so a broken driver still gets a
            // desktop to fix it from (#EDE-59).
            let safe = safe_mode || std::env::var_os("EDE_SAFE_MODE").is_some_and(|v| !v.is_empty());
            if let Err(e) = ede_compositor::backend::udev::run(config, config_path, command, safe) {
                let not_active = e.is::<ede_compositor::backend::activation::NotActive>();
                if not_active {
                    tracing::info!("{e}");
                } else {
                    tracing::error!("{e}");
                }
                if let Some(path) = failure_file() {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::write(&path, e.to_string());
                }
                // `exit` skips the guard's drop: send what is queued first.
                ede_observability::flush();
                std::process::exit(if not_active { NOT_ACTIVE_EXIT } else { FATAL_EXIT });
            }
            return Ok(());
        }
        #[cfg(not(feature = "udev"))]
        return Err("no display to nest in, and built without the udev backend (cargo build --features udev)".into());
    }

    let mut event_loop: EventLoop<'static, Ede> = EventLoop::try_new()?;
    let display: Display<Ede> = Display::new()?;
    let mut state = Ede::new(display, event_loop.handle(), event_loop.get_signal(), config);
    state.config_path = config_path;
    state.debug_captures = debug_captures;
    let socket = state.listen()?;
    tracing::info!("listening on {}", socket.to_string_lossy());
    if !command.is_empty() {
        state.autostart.push(command);
    }

    // Kept alive for the whole run: the headless backend owns the outputs.
    // #EXP-2567: and its clock's render-hint pass, run at each loop turn's end.
    let mut hinted: Option<Box<dyn FnMut(&mut Ede)>> = None;
    let _headless = match headless {
        Some(size) => {
            let mut h = ede_compositor::backend::headless::Headless {
                renderer: smithay::backend::renderer::pixman::PixmanRenderer::new()?,
                outputs: Vec::new(),
                globals: Vec::new(),
            };
            h.add_output(&mut state, "HEADLESS-1", size);
            let outputs = h.outputs.clone();
            use ede_compositor::backend::headless::insert_vblank_clock;
            // #EDE-162: the measuring rig draws the person's output on a GPU.
            #[cfg(feature = "gpu")]
            let rig = std::env::var_os("EDE_HEADLESS_GLES").filter(|v| !v.is_empty());
            #[cfg(not(feature = "gpu"))]
            let rig: Option<std::ffi::OsString> = None;
            match rig {
                #[cfg(feature = "gpu")]
                Some(node) => {
                    let clock = ede_compositor::backend::headless::GlesClock::start(std::path::Path::new(&node), &mut state)?;
                    let (c, o) = (clock.clone(), outputs.clone());
                    insert_vblank_clock(&event_loop.handle(), move |state| c.borrow_mut().tick(state, &o))?;
                    hinted = Some(Box::new(move |state| clock.borrow_mut().hinted(state, &outputs)));
                }
                _ => {
                    let clock = std::rc::Rc::new(std::cell::RefCell::new(ede_compositor::backend::headless::FrameClock::new()?));
                    let (c, o) = (clock.clone(), outputs.clone());
                    insert_vblank_clock(&event_loop.handle(), move |state| c.borrow_mut().tick(state, &o))?;
                    hinted = Some(Box::new(move |state| clock.borrow_mut().hinted(state, &outputs)));
                }
            }
            Some(h)
        }
        #[cfg(feature = "winit")]
        None => {
            ede_compositor::backend::winit::init(&mut event_loop, &mut state)?;
            None
        }
        #[cfg(not(feature = "winit"))]
        None => return Err("built without the winit backend: pass --headless WxH".into()),
    };

    state.start_session();
    // #EDE-162: agent spaces on a GPU when there is one (headless and nested).
    state.start_space_gpu(safe_mode || std::env::var_os("EDE_SAFE_MODE").is_some_and(|v| !v.is_empty()));
    ede_compositor::backend::watch_main_loop(&event_loop.handle());
    ede_compositor::backend::watch_space_lateness(&event_loop.handle(), state.spaces_stats_on());
    // #EXP-2555: the loop that renders above same-weight work (rtkit).
    ede_compositor::priority::raise_main_thread();

    event_loop.run(None, &mut state, |state| {
        if let Some(hinted) = hinted.as_mut() {
            hinted(state);
        }
        // #EDE-162: after the person's frames, the spaces' captures.
        state.spaces_after_frames();
        // #EDE-315: every desk's new selection, to the clipboard manager.
        state.clipboard_announce();
        let _ = state.display_handle.flush_clients();
    })?;
    Ok(())
}

/// #EDE-327: whether this compositor turns non-dumpable: a real screen's
/// always, a test compositor when it starts the helpers.
fn refuses_ptrace(real_screen: bool, helpers: ede_compositor::config::Helpers) -> bool {
    real_screen || helpers == ede_compositor::config::Helpers::Compositor
}

#[cfg(test)]
mod refuses_ptrace_tests {
    use ede_compositor::config::Helpers;

    #[test]
    fn a_real_screen_refuses_ptrace_whoever_starts_the_helpers() {
        assert!(super::refuses_ptrace(true, Helpers::Units), "root's helpers = units still leaves the compositor root's /proc");
        assert!(super::refuses_ptrace(true, Helpers::Compositor));
        assert!(super::refuses_ptrace(false, Helpers::Compositor));
        assert!(!super::refuses_ptrace(false, Helpers::Units), "a nested test compositor under units stays debuggable");
    }
}
