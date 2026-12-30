//! The host process's own files: the daemon's pidfile and the running
//! binary (#EXP-2750: moved here from `runner::daemon` and
//! `runner::self_update`, so a backend's host-side parts (its member spaces)
//! read them without the host loop).

use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long this computer has been on, sleep included: a clock nobody can
/// set, the same in every process. Starts again with a reboot.
pub fn since_boot() -> Duration {
    #[cfg(unix)]
    {
        // Linux' CLOCK_MONOTONIC stands still during sleep, macOS' doesn't.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
        #[cfg(target_os = "macos")]
        const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
        let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: a valid clock and our own struct.
        unsafe { libc::clock_gettime(CLOCK, &mut now) };
        Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetTickCount64() -> u64;
        }
        // SAFETY: no arguments, never fails.
        Duration::from_millis(unsafe { GetTickCount64() })
    }
}

/// The daemon's pidfile.
pub fn pidfile(data_dir: &Path) -> PathBuf {
    data_dir.join("cli-daemon.pid")
}

/// The running daemon's pid, liveness- AND identity-checked. The pidfile
/// survives an unclean shutdown (power loss, OOM SIGKILL, hard reboot), and
/// after a reboot the recorded pid can belong to ANY live same-user process
/// — `kill(pid, 0)` alone then blocks startup forever (and lets `uninstall`
/// signal an innocent process), so a live pid only counts when it still
/// looks like our binary.
pub fn daemon_pid(data_dir: &Path) -> Option<u32> {
    live_pid(&pidfile(data_dir))
}

/// #EXP-2751: the live pid `path` records, checked like [`daemon_pid`]'s
/// (a backend worker's `worker.pid`).
pub fn live_pid(path: &Path) -> Option<u32> {
    let raw = std::fs::read_to_string(path).ok()?;
    let pid: u32 = raw.trim().parse().ok()?;
    is_live(pid).then_some(pid)
}

/// Whether `pid` is a live process of this binary.
pub fn is_live(pid: u32) -> bool {
    pid_alive(pid) && pid_is_runner(pid)
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    runner_service::win::alive(pid)
}

/// The names the runner's binary is started under: `arcd` is a link to
/// `exponential` (#EXP-2807), and Linux names a process after the link;
/// `exp-desktop` is the desktop app's, which brings the service with it
/// (#EXP-2939).
const RUNNER_NAMES: [&str; 3] = ["exponential", "arcd", APP_NAME];
const APP_NAME: &str = "exp-desktop";

fn is_runner_name(name: &str) -> bool {
    RUNNER_NAMES.contains(&name)
}

/// Best-effort process-identity probe: does `pid` run the runner's binary
/// ([`RUNNER_NAMES`])? Fails OPEN (true) when the identity cannot be read — a
/// pid racing its own exit or a /proc-less mount must keep the conservative
/// "a daemon is already running" behavior, never yield two daemons.
fn pid_is_runner(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        // /proc/<pid>/comm is the executable name truncated to 15 bytes:
        // both names fit whole.
        match std::fs::read_to_string(format!("/proc/{pid}/comm")) {
            // The app's window is no runner.
            Ok(comm) if comm.trim() == APP_NAME => {
                std::fs::read(format!("/proc/{pid}/cmdline")).map_or(true, |line| line.split(|byte| *byte == 0).nth(1) == Some(b"daemon"))
            }
            Ok(comm) => is_runner_name(comm.trim()),
            Err(_) => true,
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let len = unsafe {
            libc::proc_pidpath(
                pid as libc::c_int,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len() as u32,
            )
        };
        if len <= 0 {
            return true;
        }
        let path = String::from_utf8_lossy(&buf[..len as usize]).into_owned();
        Path::new(&path)
            .file_name()
            .is_none_or(|name| name.to_str().is_some_and(is_runner_name))
    }
    // Every sign-out on Windows leaves a pidfile behind, so the identity
    // counts. An update renames the running exe to `.exponential.….exe`,
    // ARC's setup and `install.ps1` to `exponential.exe.old-…`.
    #[cfg(windows)]
    {
        runner_service::win::image(pid).is_none_or(|path| {
            path.file_name().and_then(|name| name.to_str()).is_none_or(is_windows_runner)
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = pid;
        true
    }
}

#[cfg(any(windows, test))]
fn is_windows_runner(file_name: &str) -> bool {
    let name = file_name.to_ascii_lowercase();
    let name = name.trim_start_matches('.').split('.').next().unwrap_or_default();
    // The desktop app keeps its download's name.
    is_runner_name(name) || name.starts_with("exponential-production")
}

/// #EXP-2939: this process is the desktop app's program (`runner::inside_app`).
static IN_APP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn enter_app() {
    IN_APP.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub fn in_app() -> bool {
    IN_APP.load(std::sync::atomic::Ordering::SeqCst)
}

/// What to start instead of this process's own binary ([`set_program`]).
static PROGRAM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// This process runs from `program`, an AppImage: its own binary is in a
/// mount that ends with it.
pub fn set_program(program: PathBuf) {
    let _ = PROGRAM.set(program);
}

/// The path this binary lives at, healed of Linux's post-replace artifact
/// (EXP-414): once the installer renames the new binary over the running
/// one, `/proc/self/exe` — and so `std::env::current_exe()` — reads
/// `<path> (deleted)`. Left as-is, the re-exec after an install fails with
/// ENOENT (the daemon keeps running the OLD version, so the update loops),
/// and a NEXT install writes a literal `exponential (deleted)` file next to
/// the real binary. Strip the suffix whenever the raw path is gone and the
/// stripped sibling exists.
pub fn running_exe() -> std::io::Result<std::path::PathBuf> {
    if let Some(program) = PROGRAM.get() {
        return Ok(program.clone());
    }
    Ok(heal_deleted_suffix(std::env::current_exe()?))
}

pub fn heal_deleted_suffix(path: std::path::PathBuf) -> std::path::PathBuf {
    const SUFFIX: &str = " (deleted)";
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return path;
    };
    let Some(stripped) = name.strip_suffix(SUFFIX) else {
        return path;
    };
    // Prefer the stripped sibling even when a literal `… (deleted)` file
    // exists — a previous unfixed build may have installed one.
    let healed = path.with_file_name(stripped);
    if healed.exists() {
        healed
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_runner_is_known_by_its_file_also_after_an_update() {
        for name in ["exponential.exe", "Exponential.EXE", ".exponential.__relocated__x1.exe", "exponential.exe.old-nsl814E.tmp", "arcd.exe"] {
            assert!(is_windows_runner(name), "{name}");
        }
        for name in ["exponential-service.exe", "exponential-tray.exe", "svchost.exe"] {
            assert!(!is_windows_runner(name), "{name}");
        }
    }

    /// Its old workers run on under the name the setup gives their file: under
    /// another one the new service starts a second worker beside each, and a
    /// removal leaves the old ones running.
    #[test]
    fn arcs_setup_keeps_the_running_programs_name() {
        let setup = include_str!("../../arc-tray/packaging/arc.nsi");
        let renames: Vec<_> = setup.lines().map(str::trim).filter(|line| line.starts_with("Rename ")).collect();
        assert_eq!(renames, [r#"Rename "$INSTDIR\${name}" "$INSTDIR\${name}.old-$4""#]);
    }

    #[test]
    fn the_runner_answers_to_both_its_names() {
        assert!(is_runner_name("exponential"));
        assert!(is_runner_name("arcd"));
        assert!(!is_runner_name("exponential-app"));
        assert!(!is_runner_name("bash"));
    }
}
