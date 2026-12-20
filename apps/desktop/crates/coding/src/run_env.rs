//! #EXP-2898: a run starts without access to the person's screen. One
//! module for both halves:
//!
//! - **macOS** ([`install`], #EXP-2820): every process started for a run
//!   (the agent, its shell, a stdio MCP server, code mode's shell, git and
//!   CI steps) is DISCLAIMED (the `disclaim` crate): it answers to the
//!   system for its own privacy permissions instead of borrowing the app's
//!   Screen Recording and Accessibility.
//! - **Every platform** ([`without_screen`], #EXP-2843): a run inherits none
//!   of the person's screen addresses ([`SCREEN_VARS`]). Only inherited
//!   values go; a program the run starts may set its own (`xvfb-run`,
//!   `DISPLAY=:99`) and keeps it.
//!
//! An agent SHELL (the person's own terminal tab) keeps the screen. This is
//! no wall: a program can still find the display by itself; it keeps a run
//! off the person's screen by default, beside the screen tools.

use eagent::disclaim::BaseEnv;
use eagent::spawn::SpawnSpec;

/// The person's screen addresses and remote-control handles a run's
/// processes never inherit: the X11/Wayland display, its cookie and socket,
/// eDE's token; tiling compositors' IPC sockets (they open windows); the
/// person's terminal multiplexers (they type into the person's terminal);
/// the one-shot focus tokens. The session bus and the desktop's name stay.
pub const SCREEN_VARS: &[&str] = &[
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "XAUTHORITY",
    "EDE_TOKEN",
    "SWAYSOCK",
    "I3SOCK",
    "NIRI_SOCKET",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "WAYFIRE_SOCKET",
    "TMUX",
    "TMUX_PANE",
    "STY",
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "KITTY_LISTEN_ON",
    "WEZTERM_UNIX_SOCKET",
    "XDG_ACTIVATION_TOKEN",
    "DESKTOP_STARTUP_ID",
];

/// A host's `main`, FIRST (before any thread):
/// - started as the PTY trampoline ([`eagent::disclaim::TRAMPOLINE_ARG`]):
///   become the program disclaimed and never return;
/// - started in a hidden mode by anything but this same binary
///   ([`eagent::disclaim::SELF_ONLY_MODES`]): exit before reading anything;
/// - otherwise install the spawn hooks of emcp (stdio MCP servers, code
///   mode's `local.sh`: disclaimed and without the person's screen), eCode
///   (git, CI steps, repo commands), genUI and the provider runtime.
///
/// Without the hooks those crates refuse to spawn on macOS.
pub fn install() {
    eagent::disclaim::run_trampoline_if_asked();
    eagent::disclaim::refuse_stranger_modes();
    emcp::spawn_policy::install(emcp_spawn);
    ecode::spawn_policy::install(ecode_spawn);
    genui_local::spawn_policy::install(eagent::disclaim::prepare_inherited);
    // #EXP-2791: the provider runtime's worker.
    eengine_provider::spawn_policy::install(|command, cleared| eagent::disclaim::prepare(command, base_env(cleared)));
}

/// `spawn` without the person's screen addresses inherited. Removal only: a
/// value the spawn sets itself ([`SpawnSpec::env`] is applied after
/// [`SpawnSpec::env_remove`]) still reaches the child.
pub fn without_screen(spawn: SpawnSpec) -> SpawnSpec {
    SCREEN_VARS.iter().fold(spawn, |spawn, key| {
        if spawn.env_remove.iter().any(|removed| removed == key) {
            spawn
        } else {
            spawn.env_remove(*key)
        }
    })
}

/// [`without_screen`] for a built `Command`: a variable the command sets
/// itself is kept.
fn command_without_screen(command: &mut std::process::Command) {
    for key in SCREEN_VARS {
        let set = command.get_envs().any(|(name, value)| name == *key && value.is_some());
        if !set {
            command.env_remove(key);
        }
    }
}

/// emcp's hook: a stdio MCP server and code mode's shell are the run's code.
fn emcp_spawn(command: &mut std::process::Command) -> std::io::Result<()> {
    command_without_screen(command);
    eagent::disclaim::prepare_inherited(command)
}

fn base_env(cleared: bool) -> BaseEnv {
    if cleared { BaseEnv::Cleared } else { BaseEnv::Inherited }
}

/// eCode's hook: disclaimed, and a git without its own `PATH` gets the one
/// with the `git-remote-exp` link (never on the app's own PATH on macOS).
fn ecode_spawn(command: &mut std::process::Command, cleared: bool) -> std::io::Result<()> {
    let has_path = command.get_envs().any(|(key, value)| key == "PATH" && value.is_some());
    if !cleared && !has_path {
        if let Some(path) = eagent::git_command::helper_path() {
            command.env("PATH", path);
        }
    }
    eagent::disclaim::prepare(command, base_env(cleared))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn a_run_inherits_none_of_the_persons_screen_but_keeps_its_own() {
        let run = without_screen(SpawnSpec::new("agent").env("DISPLAY", ":99"));
        for key in SCREEN_VARS {
            assert!(run.env_remove.iter().any(|removed| removed == key), "{key}");
        }
        for kept in ["XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"] {
            assert!(!run.env_remove.iter().any(|removed| removed == kept), "{kept}");
        }
        // Once each however often applied; a display it sets itself survives.
        assert_eq!(without_screen(run.clone()).env_remove.len(), run.env_remove.len());
        assert_eq!(run.env.iter().find(|(key, _)| key == "DISPLAY").map(|(_, value)| value.as_str()), Some(":99"));

        let env = |command: &std::process::Command, key: &str| {
            command.get_envs().find(|(k, _)| *k == OsStr::new(key)).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        let mut server = std::process::Command::new("srv");
        server.env("DISPLAY", ":99");
        command_without_screen(&mut server);
        assert_eq!(env(&server, "DISPLAY"), Some(Some(":99".into())), "a configured display survives");
        assert_eq!(env(&server, "WAYLAND_DISPLAY"), Some(None));
        assert_eq!(env(&server, "PATH"), None, "an unrelated variable is left to inherit");
    }
}
