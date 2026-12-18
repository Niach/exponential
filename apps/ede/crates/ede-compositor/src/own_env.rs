//! #EDE-327 (the reader's condition on anonymous code): the real
//! compositor's own environment is cut down to an allow list at start, on
//! its one thread, so nothing of the person's steers the code it loads or
//! runs: no Mesa loader or driver path (`LIBGL_DRIVERS_PATH`,
//! `GBM_BACKENDS_PATH`, `MESA_LOADER_DRIVER_OVERRIDE`, `__EGL_VENDOR_*`),
//! no llvmpipe or gallium switch (`LP_*`, `GALLIUM_*`,
//! `LIBGL_ALWAYS_SOFTWARE`), and Mesa's disk shader cache is OFF
//! ([`FORCED`]): it holds compiled machine code in a folder the person can
//! write, which Mesa maps executable again (it turns the cache off only
//! when uid != euid, and a file capability keeps them equal). The grants
//! service lets the compositor's anonymous code (llvmpipe's JIT) through
//! on that ground. What is removed is the person's: it goes back only into
//! what the compositor starts ([`crate::person_env`]). A test or nested
//! compositor (no AT_SECURE) keeps its environment.

use std::ffi::{OsStr, OsString};
use std::sync::atomic::{AtomicU32, Ordering};

/// The compositor's own PATH: root's directories only (the reader: a
/// `~/.local/bin` ahead in the person's PATH would put a fake
/// `systemd-run` under every agent space or a `gdbus` that never reports
/// Lock). The person's PATH goes aside for the programs it starts.
pub const ROOT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin";

/// The umask the compositor was started with (the person's), for the
/// programs it starts; [`NO_UMASK`] = never changed.
static PERSON_UMASK: AtomicU32 = AtomicU32::new(NO_UMASK);
const NO_UMASK: u32 = u32::MAX;

/// At the start of a real compositor, on its one thread: no core file
/// (RLIMIT_CORE 0), no signal blocked or ignored that it was started with
/// (SIGPIPE stays ignored, as Rust's runtime set it), and umask 077 for
/// what it creates itself; the person's umask is kept for its children
/// ([`person_umask_on`]).
pub fn harden() {
    // Safety: plain calls on this process, on its one thread.
    unsafe {
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &none);
        let mut empty: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut empty);
        libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
        for signal in 1..libc::SIGRTMIN() {
            if signal == libc::SIGPIPE || signal == libc::SIGKILL || signal == libc::SIGSTOP {
                continue;
            }
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN {
                let mut default: libc::sigaction = std::mem::zeroed();
                default.sa_sigaction = libc::SIG_DFL;
                libc::sigaction(signal, &default, std::ptr::null_mut());
            }
        }
        PERSON_UMASK.store(libc::umask(0o077) as u32, Ordering::Relaxed);
    }
}

/// A program the compositor starts for the person gets the person's umask
/// back (no-op where [`harden`] did not run).
pub fn person_umask_on(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    let mask = PERSON_UMASK.load(Ordering::Relaxed);
    if mask == NO_UMASK {
        return;
    }
    // Safety: umask is async-signal-safe and touches only the child.
    unsafe {
        cmd.pre_exec(move || {
            libc::umask(mask as libc::mode_t);
            Ok(())
        });
    }
}

/// Set on the compositor itself, never passed on as the person's.
pub const FORCED: [(&str, &str); 2] = [("MESA_SHADER_CACHE_DISABLE", "true"), ("MESA_GLSL_CACHE_DISABLE", "true")];

/// What the compositor keeps of its environment, by exact name (PATH is
/// set to [`ROOT_PATH`]; XDG_RUNTIME_DIR and XDG_SESSION_ID are derived,
/// not taken; RUST_LOG is not kept: the real compositor logs at its
/// default level).
const KEPT: [&str; 49] = [
    "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TZ",
    "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "XDG_SESSION_CLASS",
    "XDG_SESSION_DESKTOP", "XDG_CURRENT_DESKTOP", "XDG_SEAT", "XDG_VTNR", "XDG_CONFIG_HOME", "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME", "XDG_DATA_DIRS", "XDG_STATE_HOME", "XDG_CACHE_HOME", "XCURSOR_SIZE", "XCURSOR_THEME",
    "XCURSOR_PATH", "XCOMPOSEFILE", "XLOCALEDIR", "XKB_DEFAULT_RULES", "XKB_DEFAULT_MODEL", "XKB_DEFAULT_LAYOUT",
    "XKB_DEFAULT_VARIANT", "XKB_DEFAULT_OPTIONS", "RUST_BACKTRACE", "JOURNAL_STREAM", "INVOCATION_ID",
    "NOTIFY_SOCKET", "STEAM_FORCE_DESKTOPUI_SCALING", "SYSTEMD_EXEC_PID", "MANAGERPID", "DESKTOP_SESSION",
    "GDMSESSION", "XDG_GREETER_DATA_DIR",
    // eDE's: the person's own five (`exponential-session`'s PERSONS_EDE)
    // and the session's safe mode.
    "EDE_DRM_DEVICE", "EDE_RESTORE_COMMAND", "EDE_ICON_THEME", "EDE_SHELL_CLOCK", "EDE_HEADLESS_GLES", "EDE_SAFE_MODE",
    // Exponential's three it reads (the reader: never a prefix, which kept
    // EXP_SENTRY_DSN, a server for its reports, and EXP_FORCE_CRASH).
    "EXP_DIAGNOSTICS", "EXP_FRAME_STATS", "EXP_UI_PRIORITY",
];

/// ... and by prefix: the locale.
const KEPT_PREFIXES: [&str; 1] = ["LC_"];

/// Kept only with one of these values.
const KEPT_IF: [(&str, &[&str]); 1] = [("LIBSEAT_BACKEND", &["logind", "seatd", "builtin"])];

/// Whether the compositor keeps `name` (= `value`) in its own environment.
pub fn kept_value(name: &OsStr, value: &OsStr) -> bool {
    let Some(name) = name.to_str() else { return false };
    if let Some((_, values)) = KEPT_IF.iter().find(|(n, _)| *n == name) {
        return value.to_str().is_some_and(|v| values.contains(&v));
    }
    kept(OsStr::new(name))
}

/// Whether the compositor keeps a variable named `name` at all.
pub fn kept(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else { return false };
    KEPT.contains(&name) || KEPT_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// A tool the compositor runs itself: a root file, executable, writable
/// by nobody else, in directories root owns and nobody else may write,
/// up to `/` (the reader's belt on top of [`ROOT_PATH`]).
pub fn root_tool(path: &std::path::Path) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // Safety: a plain read of the auxiliary vector.
    if unsafe { libc::getauxval(libc::AT_SECURE) } == 0 {
        // A test or nested compositor: its PATH as it is (stand-ins).
        return path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    }
    root_file_tool(path)
}

/// [`root_tool`]'s rule for the real compositor.
pub fn root_file_tool(path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let root_only = |p: &std::path::Path, dir: bool| std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0 && (if dir { m.is_dir() } else { m.is_file() && m.mode() & 0o111 != 0 }));
    let Ok(real) = std::fs::canonicalize(path) else { return false };
    root_only(&real, false) && real.ancestors().skip(1).all(|dir| root_only(dir, true))
}

/// The person's runtime directory, as the kernel says it is: `/run/user/<uid>`,
/// the person's own and 0700; `None` = not so (then the compositor has none).
pub fn runtime_dir(uid: u32) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let dir = std::path::PathBuf::from(format!("/run/user/{uid}"));
    let meta = std::fs::symlink_metadata(&dir).ok()?;
    (meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700).then_some(dir)
}

/// The logind session this process runs in, from its cgroup
/// (`…/session-<id>.scope`).
pub fn session_id(cgroup: &str) -> Option<String> {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    let id = path.rsplit('/').find_map(|part| part.strip_prefix("session-")?.strip_suffix(".scope"))?;
    (!id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_string())
}

/// At the start of `main`, on its one thread, after
/// [`crate::person_env::take`]: a real compositor (AT_SECURE) keeps only
/// [`kept`] variables, the rest aside for its children, and sets [`FORCED`].
pub fn confine() {
    // Safety: a plain read of the auxiliary vector.
    if unsafe { libc::getauxval(libc::AT_SECURE) } == 0 {
        return;
    }
    let aside: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(name, value)| !kept_value(name, value)).collect();
    for (name, _) in &aside {
        std::env::remove_var(name);
    }
    // The session's facts come from the kernel, not from what it was
    // given (the given values are aside above, for its children).
    // Safety: a plain call.
    let uid = unsafe { libc::getuid() };
    match runtime_dir(uid) {
        Some(dir) => std::env::set_var("XDG_RUNTIME_DIR", dir),
        None => std::env::remove_var("XDG_RUNTIME_DIR"),
    }
    match std::fs::read_to_string("/proc/self/cgroup").ok().as_deref().and_then(session_id) {
        Some(id) => std::env::set_var("XDG_SESSION_ID", id),
        None => std::env::remove_var("XDG_SESSION_ID"),
    }
    crate::person_env::keep_aside(aside);
    std::env::set_var("PATH", ROOT_PATH);
    for (name, value) in FORCED {
        std::env::set_var(name, value);
    }
    // The start-up assert (the reader: `/proc/<pid>/environ` keeps the
    // block from exec and never shows these): Mesa reads them with getenv.
    let derived = |name: &OsStr| ["PATH", "XDG_RUNTIME_DIR", "XDG_SESSION_ID"].iter().any(|d| name == *d);
    if !std::env::vars_os().all(|(name, value)| kept_value(&name, &value) || derived(&name) || FORCED.iter().any(|(f, _)| name == *f))
        || !FORCED.iter().all(|(name, value)| std::env::var(name).as_deref() == Ok(*value))
        || std::env::var("PATH").as_deref() != Ok(ROOT_PATH)
    {
        // Before the event loop: a panic ends the start (no print on the
        // compositor's thread).
        panic!("exponential-compositor: its own environment is not confined");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesa_and_the_loader_are_steered_by_nothing_of_the_persons() {
        for name in [
            "MESA_SHADER_CACHE_DIR", "MESA_SHADER_CACHE_DISABLE", "MESA_LOADER_DRIVER_OVERRIDE", "LIBGL_DRIVERS_PATH",
            "LIBGL_ALWAYS_SOFTWARE", "GBM_BACKENDS_PATH", "__EGL_VENDOR_LIBRARY_DIRS", "__EGL_VENDOR_LIBRARY_FILENAMES",
            "__GLX_VENDOR_LIBRARY_NAME", "LP_NUM_THREADS", "GALLIUM_DRIVER", "EGL_PLATFORM", "VK_ICD_FILENAMES",
            "VK_DRIVER_FILES", "LD_LIBRARY_PATH", "LD_PRELOAD", "GCONV_PATH", "MALLOC_CHECK_", "GLIBC_TUNABLES",
            "WAYLAND_DISPLAY", "DISPLAY", "WAYLAND_SOCKET", "LIBSEAT_BACKEND", "TMPDIR",
        ] {
            assert!(!kept(OsStr::new(name)), "{name}");
        }
        for name in ["PATH", "RUST_LOG", "XDG_RUNTIME_DIR", "XDG_SESSION_ID", "EDE_TOKEN", "EDE_SOMETHING_NEW", "EDE_SPACE_GUARD_SOCKET", "EXP_SENTRY_DSN", "EXP_FORCE_CRASH", "EXP_DATA_DIR", "EXP_DEV_SERVER", "EXP_SERVER"] {
            assert!(!kept(OsStr::new(name)), "{name}: set, derived or never taken");
        }
        for name in ["HOME", "LANG", "LC_ALL", "EDE_DRM_DEVICE", "EDE_SAFE_MODE", "EXP_DIAGNOSTICS", "EXP_FRAME_STATS", "EXP_UI_PRIORITY", "XKB_DEFAULT_LAYOUT"] {
            assert!(kept(OsStr::new(name)), "{name}");
        }
        assert!(kept_value(OsStr::new("LIBSEAT_BACKEND"), OsStr::new("logind")));
        assert!(!kept_value(OsStr::new("LIBSEAT_BACKEND"), OsStr::new("/home/n/evil")));
        assert!(ROOT_PATH.split(':').all(|d| d.starts_with("/usr/")), "root's directories only");
        assert!(FORCED.iter().all(|(name, _)| !kept(OsStr::new(name))), "a forced value never passes for the person's");
    }

    #[test]
    fn only_root_files_are_its_tools() {
        assert!(root_file_tool(std::path::Path::new("/bin/sh")), "a root file in root's directories (through /bin's link)");
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("systemd-run");
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!root_file_tool(&fake), "the person's file");
        assert!(root_tool(&fake), "a test compositor takes its stand-ins");
        assert!(!root_file_tool(std::path::Path::new("/nonexistent/x")));
    }

    #[test]
    fn the_session_comes_from_the_cgroup() {
        assert_eq!(session_id("0::/user.slice/user-1000.slice/session-3.scope\n").as_deref(), Some("3"));
        assert_eq!(session_id("0::/user.slice/user-1000.slice/session-c2.scope\n").as_deref(), Some("c2"));
        assert_eq!(session_id("0::/user.slice/user-1000.slice/user@1000.service/app.slice/x.scope\n"), None);
        assert_eq!(session_id("0::/user.slice/session-../x\n"), None);
    }

    #[test]
    fn main_confines_its_environment_before_anything_else_runs() {
        let main = include_str!("main.rs");
        let body = &main[main.find("fn main() {").unwrap()..];
        let take = body.find("person_env::take();").unwrap();
        let confine = body.find("own_env::confine();").expect("main confines its environment");
        let next = body.find("std::env::args()").unwrap();
        assert!(take < confine && confine < next);
    }
}
