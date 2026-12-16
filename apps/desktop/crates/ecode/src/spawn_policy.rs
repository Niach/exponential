//! #EXP-2820: the host's last word on every process eCode starts (git, a CI
//! step's shell, a repo command). eCode links no app crate, so the host
//! installs it at startup: the desktop app and the CLI install
//! `eagent::disclaim`, which on macOS starts the process with its privacy
//! responsibility disclaimed (a CI step of a branch an agent pushed never
//! runs with the app's Screen Recording or Accessibility grant). On macOS a
//! process without an installed hook REFUSES to spawn (a host that forgot
//! must not fall back to the app's grants); elsewhere it spawns plainly.

use std::sync::OnceLock;

/// Called on a fully built command right before it is spawned, with
/// whether its environment was cleared (`env_clear`, which std cannot
/// report); Err = the spawn is refused with that error.
pub type Hook = fn(&mut std::process::Command, bool) -> std::io::Result<()>;

static HOOK: OnceLock<Hook> = OnceLock::new();

/// Install the host's hook (first call wins; call before any thread).
pub fn install(hook: Hook) {
    let _ = HOOK.set(hook);
}

/// Apply the installed hook to `command`; `cleared` = its env was cleared.
pub fn apply(command: &mut std::process::Command, cleared: bool) -> std::io::Result<()> {
    match HOOK.get() {
        Some(hook) => hook(command, cleared),
        None if cfg!(all(target_os = "macos", not(test))) => Err(std::io::Error::other(
            "no spawn policy installed: refused rather than started with this app's privacy permissions",
        )),
        None => Ok(()),
    }
}
