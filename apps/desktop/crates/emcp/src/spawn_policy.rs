//! #EXP-2820: the host's last word on every process emcp starts for a run
//! (a stdio MCP server, a code-mode `local.sh` shell). emcp links no app
//! crate, so the host installs it at startup: the desktop app and the CLI
//! install `coding::run_env`'s, which drops the person's screen variables
//! and on macOS starts the process disclaimed (it answers for itself, never
//! with the app's Screen Recording or Accessibility grant). Not installed =
//! refused on macOS, a plain spawn elsewhere.

use std::sync::OnceLock;

/// Called on a fully built command right before it is spawned; Err = the
/// spawn is refused with that error.
pub type Hook = fn(&mut std::process::Command) -> std::io::Result<()>;

static HOOK: OnceLock<Hook> = OnceLock::new();

/// Install the host's hook (first call wins; call before any thread).
pub fn install(hook: Hook) {
    let _ = HOOK.set(hook);
}

/// Apply the installed hook to `command`. Without one: refused on macOS (a
/// host that forgot must not fall back to the app's grants), a plain spawn
/// elsewhere.
pub(crate) fn apply(command: &mut std::process::Command) -> std::io::Result<()> {
    match HOOK.get() {
        Some(hook) => hook(command),
        None if cfg!(all(target_os = "macos", not(test))) => Err(std::io::Error::other(
            "no spawn policy installed: refused rather than started with this app's privacy permissions",
        )),
        None => Ok(()),
    }
}
