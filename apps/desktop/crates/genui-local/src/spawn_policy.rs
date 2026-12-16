//! #EXP-2820: the host's last word on the local model server this crate
//! starts (a downloaded third-party binary under the data dir, which a run
//! can write between its re-hash and its start). The desktop app and the
//! CLI install `eagent::disclaim`, which on macOS starts it with its privacy
//! responsibility disclaimed. On macOS a process without an installed hook
//! REFUSES to start it; elsewhere it starts plainly.

use std::sync::OnceLock;

/// Called on the fully built command right before it is spawned; Err = the
/// spawn is refused with that error.
pub type Hook = fn(&mut std::process::Command) -> std::io::Result<()>;

static HOOK: OnceLock<Hook> = OnceLock::new();

/// Install the host's hook (first call wins; call before any thread).
pub fn install(hook: Hook) {
    let _ = HOOK.set(hook);
}

/// Apply the installed hook to `command`.
pub(crate) fn apply(command: &mut std::process::Command) -> std::io::Result<()> {
    match HOOK.get() {
        Some(hook) => hook(command),
        None if cfg!(all(target_os = "macos", not(test))) => Err(std::io::Error::other(
            "no spawn policy installed: refused rather than started with this app's privacy permissions",
        )),
        None => Ok(()),
    }
}
