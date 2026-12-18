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

/// Set on the compositor itself, never passed on as the person's.
pub const FORCED: [(&str, &str); 2] = [("MESA_SHADER_CACHE_DISABLE", "true"), ("MESA_GLSL_CACHE_DISABLE", "true")];

/// What the compositor keeps of its environment, by exact name.
const KEPT: [&str; 44] = [
    "HOME", "PATH", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TZ",
    "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "XDG_SESSION_ID", "XDG_SESSION_TYPE", "XDG_SESSION_CLASS",
    "XDG_SESSION_DESKTOP", "XDG_CURRENT_DESKTOP", "XDG_SEAT", "XDG_VTNR", "XDG_CONFIG_HOME", "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME", "XDG_DATA_DIRS", "XDG_STATE_HOME", "XDG_CACHE_HOME", "XCURSOR_SIZE", "XCURSOR_THEME",
    "XCURSOR_PATH", "XCOMPOSEFILE", "XLOCALEDIR", "XKB_DEFAULT_RULES", "XKB_DEFAULT_MODEL", "XKB_DEFAULT_LAYOUT",
    "XKB_DEFAULT_VARIANT", "XKB_DEFAULT_OPTIONS", "RUST_LOG", "RUST_BACKTRACE", "JOURNAL_STREAM", "INVOCATION_ID",
    "NOTIFY_SOCKET", "STEAM_FORCE_DESKTOPUI_SCALING", "SYSTEMD_EXEC_PID", "MANAGERPID", "DESKTOP_SESSION",
    "GDMSESSION", "XDG_GREETER_DATA_DIR",
];

/// ... and by prefix: the locale, eDE's and Exponential's own.
const KEPT_PREFIXES: [&str; 3] = ["LC_", "EDE_", "EXP_"];

/// Whether the compositor keeps `name` in its own environment.
pub fn kept(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else { return false };
    KEPT.contains(&name) || KEPT_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// At the start of `main`, on its one thread, after
/// [`crate::person_env::take`]: a real compositor (AT_SECURE) keeps only
/// [`kept`] variables, the rest aside for its children, and sets [`FORCED`].
pub fn confine() {
    // Safety: a plain read of the auxiliary vector.
    if unsafe { libc::getauxval(libc::AT_SECURE) } == 0 {
        return;
    }
    let aside: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(name, _)| !kept(name)).collect();
    for (name, _) in &aside {
        std::env::remove_var(name);
    }
    crate::person_env::keep_aside(aside);
    for (name, value) in FORCED {
        std::env::set_var(name, value);
    }
    // The start-up assert (the reader: `/proc/<pid>/environ` keeps the
    // block from exec and never shows these): Mesa reads them with getenv.
    if !std::env::vars_os().all(|(name, _)| kept(&name) || FORCED.iter().any(|(f, _)| name == *f)) || !FORCED.iter().all(|(name, value)| std::env::var(name).as_deref() == Ok(*value)) {
        eprintln!("exponential-compositor: its own environment is not confined");
        std::process::exit(1);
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
        for name in ["HOME", "XDG_RUNTIME_DIR", "LANG", "LC_ALL", "EDE_DRM_DEVICE", "EXP_DIAGNOSTICS", "XKB_DEFAULT_LAYOUT"] {
            assert!(kept(OsStr::new(name)), "{name}");
        }
        assert!(FORCED.iter().all(|(name, _)| !kept(OsStr::new(name))), "a forced value never passes for the person's");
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
