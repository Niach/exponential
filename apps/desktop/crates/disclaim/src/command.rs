//! The one `Command` constructor for background spawns.

use std::ffi::OsStr;

/// A `std::process::Command` that never flashes a console window on Windows.
/// Use for every spawn whose output is captured or ignored.
///
/// On unix the child starts with the termination signals at their DEFAULT
/// action ([`DEFAULT_SIGNALS`]): an ignored disposition survives `exec`, and
/// the desktop app has run with SIGTERM ignored. A git that dies (`fetch` of
/// a ref origin lacks) SIGTERMs its `git-remote-https` from its exit handler
/// and waits for it; an ignoring helper never exits, so every such fetch
/// hung until the 180 s idle kill, which held every fresh session's launch
/// for three minutes (`restore_wip` fetches a WIP ref a new branch never has).
///
/// EXP-2060: and the spawn must stay a `posix_spawn`. Any `pre_exec` turns
/// std's `posix_spawn` path off, so every git the app ran was a full
/// `fork()` of the 4 GB, 450-thread process: ~30 a second with 25 sessions,
/// each copying ~12 MB of page tables under the mmap write lock that every
/// page fault of the UI thread waits on. So the reset runs only when it is
/// needed, and it is not needed once [`catch_ignored_signals`] ran:
///
/// - none of [`DEFAULT_SIGNALS`] is `SIG_IGN` here (the normal case): a plain
///   `Command`, which std spawns with `posix_spawn` (`CLONE_VM|CLONE_VFORK`
///   on glibc, no page-table copy). The child gets each of them at its
///   default all the same: a `SIG_DFL` is inherited as `SIG_DFL`, and a
///   CAUGHT signal resets to `SIG_DFL` on `execve` (POSIX; glibc's spawn
///   child resets it before the exec already). Everything else is what the
///   fork path gives: std resets SIGPIPE on both paths, and both inherit
///   the signal mask and every other disposition;
/// - one is `SIG_IGN` (a host that never called [`catch_ignored_signals`]):
///   the old `pre_exec` reset, a fork.
///
/// [`forks_on_this_thread`] is how tests prove a spawn path never forks.
///
/// #EXP-2820: on macOS it is also the app's ONE spawn wrapper, and it
/// disclaims by default: unless `program` keeps the app's identity
/// ([`crate::keeps_app_identity`]: this binary, a short list of
/// absolute system paths), the command is the disclaiming trampoline
/// ([`crate::trampolined`]), so whatever a bare name resolves to
/// (a run can write directories on the PATH) never runs with the app's
/// privacy grants. A binary that is no trampoline host (a test) spawns
/// plainly.
pub fn background_command(program: impl AsRef<OsStr>) -> std::process::Command {
    let program = program.as_ref();
    #[cfg(target_os = "macos")]
    if !crate::keeps_app_identity(program) {
        if let Some(cmd) = crate::trampolined(program) {
            return cmd;
        }
    }
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        if DEFAULT_SIGNALS.into_iter().any(ignored) {
            reset_in_child(&mut cmd);
        }
    }
    cmd
}

/// The fallback reset: `SIG_DFL` for [`DEFAULT_SIGNALS`] between fork and
/// exec (a `pre_exec`, so a fork).
#[cfg(unix)]
fn reset_in_child(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: only `signal(2)` runs between fork and exec; it is
    // async-signal-safe and touches no memory of the parent.
    unsafe {
        cmd.pre_exec(|| {
            for signal in DEFAULT_SIGNALS {
                libc::signal(signal, libc::SIG_DFL);
            }
            Ok(())
        });
    }
}

/// The signals [`background_command`] resets to their default action.
#[cfg(unix)]
pub const DEFAULT_SIGNALS: [libc::c_int; 4] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT];

/// Is `signal`'s disposition `SIG_IGN` right now? A failed query counts as
/// ignored (the reset then runs: slower, never wrong).
#[cfg(unix)]
pub fn ignored(signal: libc::c_int) -> bool {
    // SAFETY: a query (no new action) into an owned, zeroed struct.
    unsafe {
        let mut current: libc::sigaction = std::mem::zeroed();
        libc::sigaction(signal, std::ptr::null(), &mut current) != 0 || current.sa_sigaction == libc::SIG_IGN
    }
}
