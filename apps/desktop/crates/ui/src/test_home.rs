//! #EXP-2882: the desktop UI tests' throwaway homes.
//!
//! Every `desktop-touched` run on mint left ~345 MB per app-opening test in
//! `/tmp`: the fixtures `mem::forget` their data dir (the headless app
//! outlives the test), and the app's codex auto-fetch downloaded the pinned
//! build into it, because the runner's REAL `~/.codex/auth.json` made
//! `managed_codex::wanted` true.
//!
//! So, once per test process ([`isolate`]):
//! - the ambient Codex home is pinned to an empty dir of this process, so no
//!   test reads or writes the machine's `~/.codex` (or its login);
//! - every codex download is off (`managed_codex::never_fetch`);
//! - test dirs live under ONE per-process parent,
//!   `$TMPDIR/exp-ui-tests/<pid>`, removed when the process exits; a
//!   parent whose process is gone (a crash, a kill) is swept by the next run.
//!
//! Test code makes its dirs with [`tempdir`], never `tempfile::tempdir()`
//! (a source scan below holds every file to it).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const PARENT: &str = "exp-ui-tests";

/// This process's parent of every test dir.
fn process_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = std::env::temp_dir().join(PARENT);
        let _ = std::fs::create_dir_all(&root);
        sweep_dead(&root);
        let dir = root.join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test process's dir");
        remove_at_exit();
        dir
    })
}

/// Pin the Codex home and turn downloads off, once per process.
pub(crate) fn isolate() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        let codex = process_dir().join("codex-home");
        let _ = std::fs::create_dir_all(&codex);
        coding::codex_trust::pin_ambient_home(codex);
        coding::managed_codex::never_fetch();
    });
}

/// A test's throwaway dir, inside this process's parent (isolated first).
pub(crate) fn tempdir() -> std::io::Result<tempfile::TempDir> {
    isolate();
    tempfile::Builder::new().prefix("t").tempdir_in(process_dir())
}

/// Remove the parents of test processes that are gone.
fn sweep_dead(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        if pid != std::process::id() && !alive(pid) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return true };
    // SAFETY: signal 0 only checks that the process exists.
    let res = unsafe { libc::kill(pid, 0) };
    res == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn alive(_pid: u32) -> bool {
    true
}

#[cfg(unix)]
fn remove_at_exit() {
    extern "C" fn remove() {
        let dir = std::env::temp_dir().join(PARENT).join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(dir);
    }
    // SAFETY: registers a plain function without captured state.
    unsafe {
        libc::atexit(remove);
    }
}

#[cfg(not(unix))]
fn remove_at_exit() {}

#[cfg(test)]
mod tests {
    use super::*;

    /// No test reaches the machine's `~/.codex`: once isolated, the ambient
    /// home is this process's empty dir, a login there is no reason to
    /// fetch, and every download path refuses without the network.
    #[test]
    fn no_test_touches_the_real_codex_home_or_fetches_codex() {
        isolate();
        let home = coding::codex_trust::codex_home(None).unwrap();
        assert!(home.starts_with(process_dir()), "{}", home.display());
        if let Some(real) = dirs::home_dir() {
            assert!(!home.starts_with(real.join(".codex")));
        }
        let data = tempdir().unwrap();
        assert!(!coding::managed_codex::wanted(data.path()));
        // Even with a login in the pinned home, nothing downloads.
        std::fs::write(home.join(coding::agent_login::CODEX_AUTH_FILE), "{}").unwrap();
        let managed = coding::Settings::default();
        assert!(!coding::managed_codex::should_fetch(&managed, data.path()));
        assert!(coding::managed_codex::ensure_once(data.path()).is_some_and(|r| r.is_err()));
        assert!(coding::managed_codex::ensure(data.path(), &mut |_, _| {}).is_err());
        let _ = std::fs::remove_file(home.join(coding::agent_login::CODEX_AUTH_FILE));
        assert!(!coding::managed_codex::installed(data.path()));
    }

    /// Every ui test makes its dirs here: a `tempfile::tempdir()` elsewhere
    /// would sit outside the swept parent, un-isolated.
    #[test]
    fn test_dirs_come_from_test_home_only() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        let mut stack = vec![src.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("test_home.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    if text.contains(concat!("tempfile::", "tempdir()")) || text.contains(concat!("tempfile::TempDir::", "new(")) {
                        offenders.push(path.strip_prefix(&src).unwrap().display().to_string());
                    }
                }
            }
        }
        assert!(offenders.is_empty(), "use crate::test_home::tempdir() in: {offenders:?}");
    }

    /// A dead process's parent goes; a live one's stays.
    #[cfg(unix)]
    #[test]
    fn a_dead_runs_dirs_are_swept() {
        let root = tempfile::Builder::new().prefix("sweep").tempdir_in(process_dir()).unwrap();
        let dead = root.path().join("999999999");
        let live = root.path().join(std::process::id().to_string());
        let other = root.path().join("not-a-pid");
        for dir in [&dead, &live, &other] {
            std::fs::create_dir_all(dir).unwrap();
        }
        sweep_dead(root.path());
        assert!(!dead.exists() && live.exists() && other.exists());
    }
}
