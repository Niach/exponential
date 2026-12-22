//! #EXP-1918: the installed unit (`exponential daemon install`) starts at
//! boot under lingering, before anyone signs in at the screen. The desktop
//! hands its display to the user manager at sign-in (`systemctl --user
//! import-environment`, `dbus-update-activation-environment --systemd`;
//! eDE: `exponential-session --ready`), which never reaches a process that
//! already runs: computer use read "No display session" on a machine whose
//! person sat at the desktop. The daemon asks the manager for the session
//! and takes over what its own environment lacks; the agents it starts
//! inherit it.
//!
//! #EXP-2919: the session can also CHANGE under a unit that runs on (sign
//! out of Exponential Desktop, into Cinnamon), and a unit file can pin the
//! variables of a session that is gone. The service's own processes follow
//! the manager then: the screen it names now replaces the one they had.

/// What a session's processes read to find the screen and its bus.
const SESSION_ENV: &[&str] = &[
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_TYPE",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// The part of [`SESSION_ENV`] that names ONE desktop session: replaced (or
/// dropped) together when the person's session is another one. The runtime
/// dir and the bus are the user's, the same in every session.
const SCREEN_ENV: &[&str] =
    &["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "XDG_SESSION_TYPE"];

/// Whose environment this is, for the question who may give it a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Process {
    /// The installed service's own: its main process or a worker that one
    /// started. It has no session of its own and follows the person's.
    Service,
    /// Anything else, also what an agent of the service starts (it inherits
    /// the service's variables): a screen it has is its own and stays, a
    /// test daemon on a private display never lands on the real one.
    Other,
}

impl Process {
    /// `SYSTEMD_EXEC_PID` names the unit's main process; every process
    /// below inherits it, so the pid (or the parent's) has to match.
    fn of(exec_pid: Option<&str>, pid: u32, parent: u32) -> Self {
        match exec_pid.and_then(|value| value.trim().parse::<u32>().ok()) {
            Some(main) if main == pid || main == parent => Self::Service,
            _ => Self::Other,
        }
    }

    #[cfg(target_os = "linux")]
    fn current() -> Self {
        Self::of(std::env::var("SYSTEMD_EXEC_PID").ok().as_deref(), std::process::id(), std::os::unix::process::parent_id())
    }

    #[cfg(not(target_os = "linux"))]
    fn current() -> Self {
        Self::Other
    }
}

fn has_screen(own: &impl Fn(&str) -> Option<String>) -> bool {
    own("DISPLAY").is_some() || own("WAYLAND_DISPLAY").is_some()
}

/// Whether the manager is asked at all: the service always, another process
/// under a unit only while it has no screen. A daemon started by hand keeps
/// the environment of the shell that started it.
fn asks(process: Process, own: &impl Fn(&str) -> Option<String>) -> bool {
    own("INVOCATION_ID").is_some() && (process == Process::Service || !has_screen(own))
}

/// The changes (`None` = drop it) that take the user manager's session
/// (`systemctl --user show-environment`: one `NAME=value` a line) into a
/// process whose own reads `own`: nothing until the manager names a display.
/// Without a screen it takes what it lacks; [`Process::Service`] with
/// another screen than the manager's gets the manager's instead.
pub(crate) fn changes(
    manager: &str,
    process: Process,
    own: impl Fn(&str) -> Option<String>,
) -> Vec<(String, Option<String>)> {
    if !asks(process, &own) {
        return Vec::new();
    }
    // A value systemd quoted (`$'…'`: a space, a control character) is
    // left alone rather than unescaped by hand.
    let raw = |name: &str| {
        manager
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
            .filter(|value| !value.is_empty() && !value.starts_with("$'"))
    };
    // The manager keeps a Wayland session's display after its sign-out; an
    // X11 session that signed in since says what it is.
    let x11 = raw("XDG_SESSION_TYPE") == Some("x11");
    let shown = |name: &str| raw(name).filter(|_| !(x11 && name == "WAYLAND_DISPLAY"));
    if shown("DISPLAY").is_none() && shown("WAYLAND_DISPLAY").is_none() {
        return Vec::new();
    }
    let replace = has_screen(&own);
    SESSION_ENV
        .iter()
        .filter_map(|name| {
            let (now, next) = (own(name), shown(name));
            let next = match (&now, next) {
                (None, Some(next)) => Some(next.to_string()),
                (Some(now), next) if replace && SCREEN_ENV.contains(name) && next != Some(now.as_str()) => {
                    next.map(str::to_string)
                }
                _ => return None,
            };
            Some((name.to_string(), next))
        })
        .collect()
}

/// The manager's environment without a `WAYLAND_DISPLAY` whose socket is
/// gone: a session that ended may leave the name behind, and an X11 session
/// started since need not say what it is.
fn without_dead_wayland(manager: &str, alive: impl Fn(&str) -> bool) -> String {
    let kept = |line: &&str| line.strip_prefix("WAYLAND_DISPLAY=").map_or(true, &alive);
    manager.lines().filter(kept).collect::<Vec<_>>().join("\n")
}

/// Take the session's environment over once it exists, and again when it is
/// another one; `true` = this process's screen changed.
pub(crate) fn adopt() -> bool {
    let own = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let process = Process::current();
    if !cfg!(target_os = "linux") || !asks(process, &own) {
        return false;
    }
    let shown = std::process::Command::new("systemctl")
        .args(["--user", "show-environment"])
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(shown) = shown.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()) else {
        return false;
    };
    let shown = without_dead_wayland(&shown, |socket| {
        own("XDG_RUNTIME_DIR").map_or(true, |dir| std::path::Path::new(&dir).join(socket).exists())
    });
    let changes = changes(&shown, process, own);
    for (name, value) in &changes {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
    if !changes.is_empty() {
        let names: Vec<&str> = changes.iter().map(|(name, _)| name.as_str()).collect();
        log::info!("session environment: took over {} from the user manager", names.join(", "));
    }
    !changes.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
    }

    const UNIT: &[(&str, &str)] = &[("INVOCATION_ID", "0f3a"), ("XDG_RUNTIME_DIR", "/run/user/1000"), ("HOME", "/home/a")];

    fn names(changes: &[(String, Option<String>)]) -> Vec<(&str, &str)> {
        changes.iter().map(|(name, value)| (name.as_str(), value.as_deref().unwrap_or("-"))).collect()
    }

    fn to_adopt(manager: &str, own: impl Fn(&str) -> Option<String>) -> Vec<(String, Option<String>)> {
        changes(manager, Process::Other, own)
    }

    /// #EXP-2919: Danny's PC on 2026-12-22: the unit file pinned the eDE
    /// session of a week before, the person sat at Cinnamon on X11.
    #[test]
    fn the_service_follows_the_person_into_another_session() {
        let pinned = [
            ("INVOCATION_ID", "0f3a"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("DISPLAY", ":0"),
            ("WAYLAND_DISPLAY", "wayland-1"),
            ("XDG_CURRENT_DESKTOP", "Exponential"),
            ("XDG_SESSION_TYPE", "wayland"),
        ];
        // The manager still names the Wayland display of the old session.
        let cinnamon = "DISPLAY=:0\nWAYLAND_DISPLAY=wayland-1\nXAUTHORITY=/home/a/.Xauthority\nXDG_CURRENT_DESKTOP=X-Cinnamon\nXDG_SESSION_TYPE=x11\nXDG_RUNTIME_DIR=/run/user/1000\n";
        assert_eq!(
            names(&changes(cinnamon, Process::Service, env(&pinned))),
            [
                ("WAYLAND_DISPLAY", "-"),
                ("XAUTHORITY", "/home/a/.Xauthority"),
                ("XDG_CURRENT_DESKTOP", "X-Cinnamon"),
                ("XDG_SESSION_TYPE", "x11"),
            ]
        );
        // And back into Exponential Desktop: its display, no X11 cookie.
        let on_x11 = [
            ("INVOCATION_ID", "0f3a"),
            ("DISPLAY", ":0"),
            ("XAUTHORITY", "/home/a/.Xauthority"),
            ("XDG_CURRENT_DESKTOP", "X-Cinnamon"),
            ("XDG_SESSION_TYPE", "x11"),
        ];
        let ede = "WAYLAND_DISPLAY=wayland-1\nDISPLAY=:1\nXDG_CURRENT_DESKTOP=Exponential\nXDG_SESSION_TYPE=wayland\n";
        assert_eq!(
            names(&changes(ede, Process::Service, env(&on_x11))),
            [
                ("DISPLAY", ":1"),
                ("WAYLAND_DISPLAY", "wayland-1"),
                ("XAUTHORITY", "-"),
                ("XDG_CURRENT_DESKTOP", "Exponential"),
                ("XDG_SESSION_TYPE", "wayland"),
            ]
        );
        // The same session: nothing to do. Nobody signed in: what it has stays.
        assert!(changes("DISPLAY=:0\nXAUTHORITY=/home/a/.Xauthority\nXDG_CURRENT_DESKTOP=X-Cinnamon\nXDG_SESSION_TYPE=x11\n", Process::Service, env(&on_x11)).is_empty());
        assert!(changes("HOME=/home/a\n", Process::Service, env(&on_x11)).is_empty());
        // What an agent of the service started keeps its private display.
        assert!(changes(ede, Process::Other, env(&on_x11)).is_empty());
    }

    #[test]
    fn only_the_units_main_process_and_its_workers_are_the_service() {
        assert_eq!(Process::of(Some("100"), 100, 1), Process::Service);
        assert_eq!(Process::of(Some("100"), 101, 100), Process::Service);
        // Started from a shell an agent of the service opened.
        assert_eq!(Process::of(Some("100"), 300, 200), Process::Other);
        assert_eq!(Process::of(None, 100, 1), Process::Other);
        assert_eq!(Process::of(Some("x"), 100, 1), Process::Other);
    }

    /// The unit started at boot; the person signed in since (X11, GDM).
    #[test]
    fn the_unit_takes_over_the_session_that_started_after_it() {
        let manager = "HOME=/home/a\nLANG=de_DE.UTF-8\nDISPLAY=:0\nXAUTHORITY=/run/user/1000/gdm/Xauthority\nXDG_CURRENT_DESKTOP=X-Cinnamon\nXDG_SESSION_TYPE=x11\nXDG_RUNTIME_DIR=/run/user/1000\nDBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus\n";
        assert_eq!(
            names(&to_adopt(manager, env(UNIT))),
            [
                ("DISPLAY", ":0"),
                ("XAUTHORITY", "/run/user/1000/gdm/Xauthority"),
                ("XDG_CURRENT_DESKTOP", "X-Cinnamon"),
                ("XDG_SESSION_TYPE", "x11"),
                ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ]
        );
    }

    /// eDE's `--ready` exports these (`ede_session::EXPORTED_ENV`); the
    /// computer backend reads the three it needs from them.
    #[test]
    fn the_unit_takes_over_an_exponential_desktop_session() {
        let manager = "WAYLAND_DISPLAY=wayland-1\nDISPLAY=:1\nXDG_CURRENT_DESKTOP=Exponential\nXDG_SESSION_DESKTOP=exponential\nXDG_SESSION_TYPE=wayland\n";
        let adopted = to_adopt(manager, env(UNIT));
        for wanted in [("WAYLAND_DISPLAY", "wayland-1"), ("XDG_CURRENT_DESKTOP", "Exponential"), ("XDG_SESSION_TYPE", "wayland")] {
            assert!(names(&adopted).contains(&wanted), "{wanted:?} in {adopted:?}");
        }
    }

    #[test]
    fn nothing_is_taken_before_a_session_exists_or_by_a_process_that_has_one() {
        // Boot, nobody signed in: the manager names no display yet.
        assert!(to_adopt("HOME=/home/a\nXDG_SESSION_TYPE=tty\nDBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus\n", env(UNIT)).is_empty());
        let manager = "DISPLAY=:0\nXDG_CURRENT_DESKTOP=X-Cinnamon\n";
        // Started inside the session: its own display stays.
        let inside = [("INVOCATION_ID", "0f3a"), ("DISPLAY", ":7")];
        assert!(to_adopt(manager, env(&inside)).is_empty());
        // Started by hand (a shell over SSH): not the unit.
        assert!(to_adopt(manager, env(&[("HOME", "/home/a")])).is_empty());
        // A value systemd had to quote is left alone, the rest still comes.
        let quoted = "DISPLAY=:0\nXAUTHORITY=$'/home/a b/.Xauthority'\n";
        assert_eq!(names(&to_adopt(quoted, env(UNIT))), [("DISPLAY", ":0")]);
    }

    /// #EXP-2919: a Wayland session left its display and type behind, then
    /// `startx` named only its own display.
    #[test]
    fn a_display_whose_socket_is_gone_is_not_taken() {
        let manager = "DISPLAY=:1\nWAYLAND_DISPLAY=wayland-1\nXDG_SESSION_TYPE=wayland";
        assert_eq!(without_dead_wayland(manager, |_| true), manager);
        let left = without_dead_wayland(manager, |socket| socket != "wayland-1");
        let own = |name: &str| match name {
            "INVOCATION_ID" => Some("0f3a".to_string()),
            "DISPLAY" => Some(":0".to_string()),
            "WAYLAND_DISPLAY" => Some("wayland-1".to_string()),
            _ => None,
        };
        let changes = changes(&left, Process::Service, own);
        assert!(changes.contains(&("DISPLAY".to_string(), Some(":1".to_string()))));
        assert!(changes.contains(&("WAYLAND_DISPLAY".to_string(), None)));
    }
}
