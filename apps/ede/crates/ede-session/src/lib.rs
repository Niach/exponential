//! `arcos-session`: what the login manager (GDM, LightDM) runs for the
//! "Exponential" session.
//!
//! It sets the session environment, starts `arcos-compositor` on the seat,
//! and once the compositor is up hands the environment to systemd and
//! starts `arcos-session.target` (autostart apps, polkit agent, keyring).
//! When the compositor dies it restarts it; three quick crashes in a row
//! and it comes back in safe mode (the stock settings), so a broken config
//! never locks the person out. A compositor that stopped itself because it
//! cannot drive the display (exit code [`FATAL_EXIT`], the reason in
//! [`failure_file`]) gets one try in safe mode, then the login screen.
//! One whose login is not the active one ([`NOT_ACTIVE_EXIT`]: a text
//! console in front during the start, #EDE-370) is no fault: it starts
//! again as it was, uncounted, and a login that still is not active after
//! [`NOT_ACTIVE_RESTARTS`] tries ends with one line in the journal, never
//! through safe mode.
//! Before every fallback the reason shows on the displays
//! (`arcos-compositor recovery`, no GPU needed), never plain black (#EDE-40).
//! SIGTERM (the login manager ending the session) stops the compositor and
//! the session units, so the shell supervisor never outlives the display.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Variables every eDE session sets before the compositor starts.
pub const SESSION_ENV: &[(&str, &str)] = &[
    ("XDG_CURRENT_DESKTOP", "Exponential"),
    ("XDG_SESSION_DESKTOP", "exponential"),
    ("XDG_SESSION_TYPE", "wayland"),
    // Toolkits that default to X11 unless told.
    ("MOZ_ENABLE_WAYLAND", "1"),
    ("QT_QPA_PLATFORM", "wayland;xcb"),
    ("ELECTRON_OZONE_PLATFORM_HINT", "auto"),
    ("_JAVA_AWT_WM_NONREPARENTING", "1"),
    // Chromium and Electron (Signal, VS Code, Brave) pick their password
    // store from the desktop's name: an unknown XDG_CURRENT_DESKTOP gets
    // `basic_text`, no Secret Service, and Signal refuses a database whose
    // key the Cinnamon login stored in `gnome_libsecret`. Their last fallback
    // is this variable (what gnome-session still sets), so they use the
    // login keyring gnome-keyring keeps (PAM unlocks it at login,
    // arcos-keyring.service joins it), without claiming GNOME in
    // XDG_CURRENT_DESKTOP (autostart OnlyShowIn and portals.conf read that).
    // Flameshot reads it too: without it, it refuses to capture on Wayland;
    // with it, it takes the portal path.
    ("GNOME_DESKTOP_SESSION_ID", "this-is-deprecated"),
];

/// What systemd and D-Bus activation need to know once the compositor runs.
/// `XAUTHORITY` (#EDE-138): the person's Xwayland admits only clients with
/// its cookie, so every way an app starts (the shell, a user service, D-Bus
/// activation, a terminal's children) needs the file's path.
/// `EDE_HELPERS_SPAWNED` (#EDE-172 P4): the compositor started the shell,
/// the polkit agent, the portal and the services daemon (P13) itself; their
/// units are conditioned off by it (`ConditionEnvironment=!EDE_HELPERS_SPAWNED`).
pub const EXPORTED_ENV: &[&str] =
    &["WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "XDG_SESSION_TYPE", "GNOME_DESKTOP_SESSION_ID", "EDE_SAFE_MODE", "EDE_HELPERS_SPAWNED"];

/// xdg-desktop-portal reads `XDG_CURRENT_DESKTOP` (and so which
/// `<desktop>-portals.conf` routes Screenshot/ScreenCast to us) once, when it
/// starts. With lingering, the user manager outlives a logout: the frontend
/// a Cinnamon login started (`X-Cinnamon`, routed to xapp) would answer this
/// session and never ask our backend (Flameshot: "No such interface
/// org.freedesktop.impl.portal.Screenshot"). `--ready` restarts the running
/// ones after the environment update; the session's end stops them so the
/// next desktop starts its own.
pub const PORTAL_UNITS: &[&str] = &["xdg-desktop-portal.service", "xdg-desktop-portal-gtk.service"];

/// The units the compositor starts the programs of itself when
/// `[session] helpers = "compositor"` (#EDE-172 P4): installed, and
/// conditioned off by `EDE_HELPERS_SPAWNED`.
/// #EDE-227: the device unit too (the compositor starts the component).
pub const HELPER_UNITS: &[&str] = &["systemd/arcos-shell.service", "systemd/arcos-polkit-agent.service", "portal/xdg-desktop-portal-exponential.service", "systemd/arcos-services.service", "systemd/arcos-device.service"];

/// A crash this soon after start counts toward safe mode.
pub const QUICK_CRASH: Duration = Duration::from_secs(60);
/// This many quick crashes in a row → safe mode.
pub const CRASHES_FOR_SAFE_MODE: usize = 3;
/// Never restart more often than this in one login.
pub const MAX_RESTARTS: usize = 6;
/// The compositor's exit code when it stopped itself: it cannot drive the
/// display, and the same start would fail the same way (arcos-compositor's
/// `FATAL_EXIT`).
pub const FATAL_EXIT: i32 = 3;
/// The compositor's exit code when its login is not the active one
/// (arcos-compositor's `NOT_ACTIVE_EXIT`).
pub const NOT_ACTIVE_EXIT: i32 = 4;
/// How often a not-active start is started again in one login. Each start
/// waits for the displays as long as the login lives, so this ends only a
/// login whose displays keep being taken away in the middle of its start.
pub const NOT_ACTIVE_RESTARTS: usize = 5;
/// How long the reason shows before a restart, and before the login screen
/// (a key ends either wait).
pub const SHOW_BEFORE_RESTART: Duration = Duration::from_secs(8);
pub const SHOW_BEFORE_LOGOUT: Duration = Duration::from_secs(45);

/// How a compositor run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Exit status 0: the person logged out.
    Clean,
    /// Crashed or failed after running for `ran`.
    Crashed { ran: Duration },
    /// Stopped itself ([`FATAL_EXIT`]): no display could be driven.
    Fatal { ran: Duration },
    /// Stopped itself ([`NOT_ACTIVE_EXIT`]): its login is not the active one.
    NotActive,
}

/// The next step after a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// End the session (back to the login screen).
    Logout,
    Restart { safe_mode: bool },
}

/// The crash streak of this login (seeded from the state file, so it spans
/// logins) and whether safe mode is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub quick_crashes_in_a_row: usize,
    pub restarts: usize,
    pub safe_mode: bool,
    /// Not-active starts in this login (never carried, never a crash).
    pub not_active: usize,
}

impl Policy {
    /// Decides what follows `exit` and records it.
    pub fn after(&mut self, exit: Exit) -> Next {
        match exit {
            Exit::Clean => {
                self.quick_crashes_in_a_row = 0;
                Next::Logout
            }
            Exit::Crashed { ran } => {
                if ran < QUICK_CRASH {
                    self.quick_crashes_in_a_row += 1;
                } else {
                    self.quick_crashes_in_a_row = 1;
                }
                self.restarts += 1;
                if self.restarts > MAX_RESTARTS {
                    return Next::Logout;
                }
                if self.quick_crashes_in_a_row >= CRASHES_FOR_SAFE_MODE {
                    self.safe_mode = true;
                }
                Next::Restart { safe_mode: self.safe_mode }
            }
            // The same start fails the same way: the stock settings once
            // (an `[[outputs]]` mode or GPU pick may be at fault), then out.
            Exit::Fatal { .. } => {
                self.quick_crashes_in_a_row += 1;
                self.restarts += 1;
                if self.safe_mode || self.restarts > MAX_RESTARTS {
                    return Next::Logout;
                }
                self.safe_mode = true;
                Next::Restart { safe_mode: true }
            }
            // #EDE-370: no fault of the start; the next one waits for the
            // displays. Safe mode stays what it was.
            Exit::NotActive => {
                self.not_active += 1;
                if self.not_active > NOT_ACTIVE_RESTARTS {
                    return Next::Logout;
                }
                Next::Restart { safe_mode: self.safe_mode }
            }
        }
    }

    /// The running compositor has lasted `ran`: once that is past
    /// [`QUICK_CRASH`] it held, and the streak carried into this login
    /// ends, however the run ends later (shutdown, reboot, power loss).
    /// True when the count changed (store it).
    pub fn running_for(&mut self, ran: Duration) -> bool {
        if ran >= QUICK_CRASH && self.quick_crashes_in_a_row != 0 {
            self.quick_crashes_in_a_row = 0;
            return true;
        }
        false
    }
}

/// What `arcos-session --device` runs (arcos-device.service) so
/// this machine stays an online Exponential device for the whole session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceStart {
    /// `exponential daemon install` made its own user unit
    /// (`exponential-daemon.service`, WantedBy=default.target): it runs
    /// already, nothing to start twice.
    DaemonUnit,
    /// The Exponential app's launcher entry (the AppImage writes
    /// `at.exponential.desktop` for the path it runs from): its command.
    App(Vec<String>),
    /// Neither is installed.
    Nothing,
}

/// #EDE-227: eDE's component beside `exe` (`arcos-session` in
/// /usr/bin), when the package ships it.
pub fn component_next_to(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    exe.parent().map(|dir| dir.join("exponential-app")).filter(|path| path.is_file())
}

/// What tells the Exponential app it runs as the session's device: it
/// starts without a window and stays up when its last window closes
/// (#EDE-64; the app's `ui::take_session_device`).
pub const DEVICE_ENV: &str = "EXPONENTIAL_SESSION_DEVICE";

/// The launcher entries that make a machine a device, in order.
pub const DEVICE_DESKTOP_ENTRIES: &[&str] = &["at.exponential.desktop", "at.exponential.staging.desktop"];
/// The CLI daemon's unit, under `$XDG_CONFIG_HOME/systemd/user`.
pub const DAEMON_UNIT: &str = "exponential-daemon.service";

/// Picks what to start: `daemon_unit` = the CLI daemon's unit exists;
/// `entries` = the launcher entries found, in [`DEVICE_DESKTOP_ENTRIES`]
/// order, each one's text.
pub fn device_start(daemon_unit: bool, entries: &[String]) -> DeviceStart {
    if daemon_unit {
        return DeviceStart::DaemonUnit;
    }
    entries
        .iter()
        .find_map(|entry| desktop_exec(entry))
        .filter(|argv| !argv.is_empty())
        .map(DeviceStart::App)
        .unwrap_or(DeviceStart::Nothing)
}

/// The `Exec=` command of a desktop entry's `[Desktop Entry]` group as
/// argv, field codes (`%U`, `%f`, …) dropped, per the Desktop Entry spec:
/// key-file escapes first (`\s`, `\n`, `\t`, `\\`), then the quoting
/// rules (double quotes group; inside them `\"`, `` \` ``, `\$` and `\\`
/// stand for the character).
pub fn desktop_exec(entry: &str) -> Option<Vec<String>> {
    let mut in_group = false;
    let mut exec = None;
    for line in entry.lines() {
        let line = line.trim_start();
        if line.starts_with('[') {
            in_group = line.trim() == "[Desktop Entry]";
            continue;
        }
        if in_group {
            if let Some(value) = line.strip_prefix("Exec=") {
                exec = Some(value.trim().to_string());
                break;
            }
        }
    }
    let value = exec?;
    // Key-file layer.
    let mut unescaped = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            unescaped.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => unescaped.push(' '),
            Some('n') => unescaped.push('\n'),
            Some('t') => unescaped.push('\t'),
            Some('r') => unescaped.push('\r'),
            Some('\\') => unescaped.push('\\'),
            Some(other) => {
                unescaped.push('\\');
                unescaped.push(other);
            }
            None => unescaped.push('\\'),
        }
    }
    // Quoting layer.
    let mut argv: Vec<String> = Vec::new();
    let mut arg = String::new();
    let mut have_arg = false;
    let mut quoted = false;
    let mut chars = unescaped.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                have_arg = true;
            }
            '\\' if quoted => match chars.next() {
                Some(e @ ('"' | '`' | '$' | '\\')) => arg.push(e),
                Some(other) => {
                    arg.push('\\');
                    arg.push(other);
                }
                None => arg.push('\\'),
            },
            c if c.is_whitespace() && !quoted => {
                if have_arg {
                    argv.push(std::mem::take(&mut arg));
                    have_arg = false;
                }
            }
            '%' if !quoted => match chars.next() {
                Some('%') => {
                    arg.push('%');
                    have_arg = true;
                }
                // A field code stands alone as an argument: dropped.
                Some(_) => {
                    if !arg.is_empty() {
                        have_arg = true;
                    } else {
                        have_arg = false;
                    }
                }
                None => {}
            },
            c => {
                arg.push(c);
                have_arg = true;
            }
        }
    }
    if have_arg {
        argv.push(arg);
    }
    Some(argv)
}

/// Where the launcher entries live: `$XDG_DATA_HOME/applications` (default
/// `~/.local/share/applications`, where the AppImage writes its own), then
/// each `$XDG_DATA_DIRS` entry (default `/usr/local/share:/usr/share`).
pub fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(home) => dirs.push(PathBuf::from(home)),
        None => {
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(Path::new(&home).join(".local/share"));
            }
        }
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(data_dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    dirs.into_iter().map(|d| d.join("applications")).collect()
}

/// The directory under the XDG config, state, data and cache homes (#AOS-2).
pub const DIR: &str = "arcos";
/// The runtime directory's name, kept from Exponential Desktop: the space
/// guard validates paths under it, and an older exponential-app finds the
/// compositor there.
pub const RUNTIME_DIR: &str = "exponential-desktop";
/// What the homes' directory was called before: Exponential Desktop's
/// (left behind as a link to the new one for one release, so an older
/// exponential-app still finds it), then the 0.1.x `ede` package's.
pub const LEGACY_DIRS: [&str; 2] = ["exponential-desktop", "ede"];

/// The XDG config, state, data and cache homes (`$XDG_*_HOME`, else under `$HOME`).
pub fn xdg_homes() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [("XDG_CONFIG_HOME", ".config"), ("XDG_STATE_HOME", ".local/state"), ("XDG_DATA_HOME", ".local/share"), ("XDG_CACHE_HOME", ".cache")]
        .iter()
        .filter_map(|(var, rel)| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(rel))))
        .collect()
}

/// The upgrades from Exponential Desktop and from the `ede` package: each
/// home's old directory (the shell's documents with their git history,
/// compositor.toml, the crash count, the MCP audit, the secrets) becomes
/// `arcos`, once; the first old name that is a directory (or a person's
/// link to one) moves, and Exponential Desktop's name stays as a link to
/// the new one. An `arcos` that is there already stays when the old one is
/// `ede`'s; next to Exponential Desktop's it was made after the upgrade by
/// the session still running (its helpers restart as the new programs,
/// through the old names' links), so it goes aside as
/// `arcos.before-move-<seconds>` and the person's own moves in. Returns the
/// directories that moved.
pub fn migrate_legacy_dirs(homes: &[PathBuf]) -> Vec<PathBuf> {
    homes
        .iter()
        .filter_map(|home| {
            let new = home.join(DIR);
            // A directory moves; so does a person's link to one (a dotfile
            // manager's), as the link itself. The link this leaves behind
            // (to `arcos`) is not one to move.
            let old = LEGACY_DIRS.iter().map(|d| home.join(d)).find(|old| match std::fs::symlink_metadata(old) {
                Ok(m) if m.is_symlink() => std::fs::read_link(old).is_ok_and(|to| to != Path::new(DIR)) && old.is_dir(),
                Ok(m) => m.is_dir(),
                Err(_) => false,
            })?;
            let from_desktop = old.file_name().is_some_and(|n| n == LEGACY_DIRS[0]);
            if std::fs::symlink_metadata(&new).is_ok() {
                if !from_desktop {
                    return None;
                }
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
                std::fs::rename(&new, home.join(format!("{DIR}.before-move-{secs}"))).ok()?;
            }
            std::fs::rename(&old, &new).ok()?;
            if from_desktop {
                let _ = std::os::unix::fs::symlink(DIR, &old);
            }
            Some(new)
        })
        .collect()
}

/// `$XDG_STATE_HOME/arcos/crashes`: the quick-crash count carried across
/// logins, so a compositor that dies at every login also lands in safe mode.
pub fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join(DIR).join("crashes"))
}

pub fn load_crashes(path: &Path) -> usize {
    std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

pub fn store_crashes(path: &Path, count: usize) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, format!("{count}\n"));
}

/// `$XDG_RUNTIME_DIR/exponential-desktop/failure`: the compositor's reason for a
/// [`FATAL_EXIT`] (it writes the file, [`take_failure`] reads and removes it).
pub fn failure_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(RUNTIME_DIR).join("failure"))
}

pub fn take_failure(path: &Path) -> Option<String> {
    let reason = std::fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let _ = std::fs::remove_file(path);
    reason
}

/// The compositor's command line for one run.
pub fn compositor_args(safe_mode: bool, ready_hook: &str) -> Vec<String> {
    let mut args = vec!["--udev".to_string()];
    if safe_mode {
        args.push("--safe-mode".into());
    }
    args.push("--".into());
    args.push(ready_hook.into());
    args.push("--ready".into());
    args
}

/// What the displays say after `exit`, before `next` happens: the
/// `arcos-compositor recovery` command line. `detail` is the compositor's
/// reason (the failure file) or how it ended.
pub fn recovery_args(exit: Exit, next: Next, detail: &str) -> Vec<String> {
    let title = match exit {
        Exit::Crashed { ran } if ran >= QUICK_CRASH => "The Exponential session stopped",
        _ => "Exponential could not start",
    };
    let (what_next, timeout) = match next {
        Next::Restart { safe_mode: false } => ("Starting again", SHOW_BEFORE_RESTART),
        Next::Restart { safe_mode: true } => ("Starting again with the stock settings (safe mode)", SHOW_BEFORE_RESTART),
        Next::Logout => ("Back to the login screen; pick another session there to keep working", SHOW_BEFORE_LOGOUT),
    };
    vec!["recovery".into(), "--title".into(), title.into(), "--reason".into(), detail.into(), "--next".into(), what_next.into(), "--timeout".into(), timeout.as_secs().to_string()]
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_directories_move_once() {
        let root = std::env::temp_dir().join(format!("arcos-session-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (config, state, data, cache) = (root.join("config"), root.join("state"), root.join("data"), root.join("cache"));
        // config: Exponential Desktop's (and a stale ede beside it); state:
        // ede's only; data: an arcos the old session's helpers made after
        // the upgrade; cache: a dotfile manager's link to a directory elsewhere.
        std::fs::create_dir_all(config.join("exponential-desktop/ui")).unwrap();
        std::fs::write(config.join("exponential-desktop/ui/panel.json"), "{}").unwrap();
        std::fs::create_dir_all(config.join("ede")).unwrap();
        std::fs::create_dir_all(state.join("ede")).unwrap();
        std::fs::write(state.join("ede/crashes"), "1\n").unwrap();
        std::fs::create_dir_all(data.join("arcos")).unwrap();
        std::fs::write(data.join("arcos/factory"), "").unwrap();
        std::fs::create_dir_all(data.join("exponential-desktop")).unwrap();
        std::fs::write(data.join("exponential-desktop/theirs"), "").unwrap();
        std::fs::create_dir_all(cache.join("dotfiles/desktop")).unwrap();
        std::fs::write(cache.join("dotfiles/desktop/kept"), "").unwrap();
        std::os::unix::fs::symlink("dotfiles/desktop", cache.join("exponential-desktop")).unwrap();
        let homes = [config.clone(), state.clone(), data.clone(), cache.clone()];
        let moved = migrate_legacy_dirs(&homes);
        assert_eq!(moved, [config.join(DIR), state.join(DIR), data.join(DIR), cache.join(DIR)]);
        assert!(cache.join("arcos/kept").exists(), "a linked directory moves as its link");
        assert!(config.join("arcos/ui/panel.json").exists());
        assert_eq!(std::fs::read_link(config.join("exponential-desktop")).unwrap(), Path::new(DIR), "the old name links to the new one");
        assert!(config.join("exponential-desktop/ui/panel.json").exists(), "an older app still finds its files");
        assert!(config.join("ede").is_dir(), "only the newest old directory moves");
        assert!(state.join("arcos/crashes").exists() && !state.join("ede").exists() && !state.join("exponential-desktop").exists(), "ede's leaves no link");
        assert!(data.join("arcos/theirs").exists(), "the person's directory wins over one made after the upgrade");
        let aside: Vec<_> = std::fs::read_dir(&data).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("arcos.before-move-")).collect();
        assert_eq!(aside.len(), 1, "the one made after the upgrade goes aside: {aside:?}");
        assert!(data.join(&aside[0]).join("factory").exists());
        // ede's beside an arcos: the arcos stays.
        let only_ede = root.join("ede-only");
        std::fs::create_dir_all(only_ede.join("arcos")).unwrap();
        std::fs::create_dir_all(only_ede.join("ede")).unwrap();
        assert!(migrate_legacy_dirs(&[only_ede.clone()]).is_empty());
        assert!(only_ede.join("ede").is_dir());
        assert!(migrate_legacy_dirs(&homes).is_empty(), "once");
        let _ = std::fs::remove_dir_all(&root);
    }

    const QUICK: Exit = Exit::Crashed { ran: Duration::from_secs(5) };
    const LATE: Exit = Exit::Crashed { ran: Duration::from_secs(3600) };
    const FATAL: Exit = Exit::Fatal { ran: Duration::from_secs(2) };

    #[test]
    fn logging_out_ends_the_session_and_forgives_crashes() {
        let mut p = Policy { quick_crashes_in_a_row: 2, ..Default::default() };
        assert_eq!(p.after(Exit::Clean), Next::Logout);
        assert_eq!(p.quick_crashes_in_a_row, 0);
    }

    #[test]
    fn three_quick_crashes_in_a_row_restart_in_safe_mode() {
        let mut p = Policy::default();
        assert_eq!(p.after(QUICK), Next::Restart { safe_mode: false });
        assert_eq!(p.after(QUICK), Next::Restart { safe_mode: false });
        assert_eq!(p.after(QUICK), Next::Restart { safe_mode: true });
        // Safe mode sticks for the rest of the login.
        assert_eq!(p.after(LATE), Next::Restart { safe_mode: true });
    }

    #[test]
    fn a_run_that_held_resets_the_streak() {
        let mut p = Policy::default();
        p.after(QUICK);
        p.after(QUICK);
        assert_eq!(p.after(LATE), Next::Restart { safe_mode: false });
        assert_eq!(p.quick_crashes_in_a_row, 1);
        assert_eq!(p.after(QUICK), Next::Restart { safe_mode: false });
    }

    /// #EDE-109: a safe-mode login that held for hours and ended by
    /// shutdown (never `Exit::Clean`) ends the streak: the next login
    /// starts normally.
    #[test]
    fn a_run_that_held_ends_the_streak_before_the_session_ends() {
        let mut p = Policy { quick_crashes_in_a_row: CRASHES_FOR_SAFE_MODE, safe_mode: true, ..Default::default() };
        assert!(!p.running_for(Duration::from_secs(5)), "still quick");
        assert_eq!(p.quick_crashes_in_a_row, CRASHES_FOR_SAFE_MODE);
        assert!(p.running_for(QUICK_CRASH), "it held: store the end of the streak");
        assert_eq!(p.quick_crashes_in_a_row, 0);
        assert!(!p.running_for(Duration::from_secs(3600)), "stored once");
        assert!(p.safe_mode, "safe mode stays for the rest of this login");
        assert_eq!(p.after(QUICK), Next::Restart { safe_mode: true });
        assert_eq!(p.quick_crashes_in_a_row, 1, "a later crash starts a new streak");
    }

    #[test]
    fn a_crash_loop_ends_at_the_login_screen() {
        let mut p = Policy::default();
        for _ in 0..MAX_RESTARTS {
            assert!(matches!(p.after(LATE), Next::Restart { .. }));
        }
        assert_eq!(p.after(LATE), Next::Logout);
    }

    /// #EDE-40: a display that cannot be driven gets the stock settings
    /// once, then the login screen; it counts as a quick crash across logins.
    #[test]
    fn a_fatal_start_tries_safe_mode_once_then_logs_out() {
        let mut p = Policy::default();
        assert_eq!(p.after(FATAL), Next::Restart { safe_mode: true });
        assert_eq!(p.after(FATAL), Next::Logout);
        assert_eq!(p.quick_crashes_in_a_row, 2);
        let mut safe = Policy { safe_mode: true, ..Default::default() };
        assert_eq!(safe.after(FATAL), Next::Logout, "already in safe mode: nothing left to try");
    }

    /// #EDE-370: a login with a text console in front during its start is
    /// not a crash: no safe mode, no count carried to the next login, and
    /// one that never becomes active ends at the login screen, not in
    /// safe mode.
    #[test]
    fn a_start_while_not_active_is_no_fault() {
        let mut p = Policy::default();
        for _ in 0..NOT_ACTIVE_RESTARTS {
            assert_eq!(p.after(Exit::NotActive), Next::Restart { safe_mode: false });
        }
        assert_eq!((p.quick_crashes_in_a_row, p.restarts, p.safe_mode), (0, 0, false));
        assert_eq!(p.after(Exit::NotActive), Next::Logout);
        assert_eq!(p.quick_crashes_in_a_row, 0, "nothing carried to the next login");
        // Then active, and fine: the run that follows counts as before.
        let mut p = Policy::default();
        assert_eq!(p.after(Exit::NotActive), Next::Restart { safe_mode: false });
        assert_eq!(p.after(FATAL), Next::Restart { safe_mode: true }, "a failure while active still gets safe mode");
        // A safe-mode login stays in safe mode, nothing more.
        let mut safe = Policy { safe_mode: true, ..Default::default() };
        assert_eq!(safe.after(Exit::NotActive), Next::Restart { safe_mode: true });
        assert_eq!(NOT_ACTIVE_EXIT, 4);
    }

    #[test]
    fn crashes_carry_across_logins() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ede/crashes");
        assert_eq!(load_crashes(&path), 0);
        store_crashes(&path, 2);
        assert_eq!(load_crashes(&path), 2);
    }

    #[test]
    fn the_failure_file_is_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("failure");
        assert_eq!(take_failure(&path), None);
        std::fs::write(&path, "Virtual-1 never drew a frame\n").unwrap();
        assert_eq!(take_failure(&path).as_deref(), Some("Virtual-1 never drew a frame"));
        assert_eq!(take_failure(&path), None, "removed");
    }

    #[test]
    fn the_compositor_runs_on_the_seat_and_calls_back_when_ready() {
        assert_eq!(compositor_args(false, "/usr/bin/arcos-session"), ["--udev", "--", "/usr/bin/arcos-session", "--ready"]);
        assert_eq!(compositor_args(true, "x"), ["--udev", "--safe-mode", "--", "x", "--ready"]);
    }

    #[test]
    fn the_recovery_message_says_what_failed_and_what_comes_next() {
        let args = recovery_args(FATAL, Next::Restart { safe_mode: true }, "Virtual-1 never drew a frame");
        assert_eq!(args[0], "recovery");
        assert_eq!(args[1..3], ["--title", "Exponential could not start"]);
        assert_eq!(args[3..5], ["--reason", "Virtual-1 never drew a frame"]);
        assert!(args[6].contains("safe mode"));
        assert_eq!(args[7..9], ["--timeout".to_string(), SHOW_BEFORE_RESTART.as_secs().to_string()]);
        let out = recovery_args(LATE, Next::Logout, "arcos-compositor ended: signal 11");
        assert_eq!(out[2], "The Exponential session stopped");
        assert!(out[6].contains("login screen"));
        assert_eq!(out[8], SHOW_BEFORE_LOGOUT.as_secs().to_string());
    }

    #[test]
    fn the_device_is_the_daemons_unit_else_the_apps_launcher_entry_else_nothing() {
        let app = "[Desktop Entry]\nType=Application\nName=Exponential\nExec=/home/u/Downloads/Exponential-production-x86_64.AppImage %U\nIcon=at.exponential\n";
        assert_eq!(device_start(true, &[app.into()]), DeviceStart::DaemonUnit, "the daemon's own unit already starts at login");
        assert_eq!(device_start(false, &[app.into()]), DeviceStart::App(vec!["/home/u/Downloads/Exponential-production-x86_64.AppImage".into()]));
        assert_eq!(device_start(false, &[]), DeviceStart::Nothing);
        assert_eq!(device_start(false, &["[Desktop Entry]\nName=x\n".into()]), DeviceStart::Nothing, "an entry without Exec starts nothing");
        // Production before staging.
        let staging = "[Desktop Entry]\nExec=/opt/staging.AppImage %U\n";
        assert_eq!(device_start(false, &[app.into(), staging.into()]), DeviceStart::App(vec!["/home/u/Downloads/Exponential-production-x86_64.AppImage".into()]));
        assert_eq!(device_start(false, &[staging.into()]), DeviceStart::App(vec!["/opt/staging.AppImage".into()]));
    }

    #[test]
    fn exec_lines_are_read_the_way_the_app_writes_them() {
        // Plain, with a field code.
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=/usr/local/bin/exponential %U\n").unwrap(), vec!["/usr/local/bin/exponential"]);
        // A path with spaces, quoted (the app's exec_escape).
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=\"/home/u/My Apps/Exponential.AppImage\" %U\n").unwrap(), vec!["/home/u/My Apps/Exponential.AppImage"]);
        // `%%` is a percent; `$` and `"` double-escaped inside quotes.
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=/opt/100%%/app --flag\n").unwrap(), vec!["/opt/100%/app", "--flag"]);
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=\"/a/b\\\\\"c\\\\$d\"\n").unwrap(), vec!["/a/b\"c$d"]);
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=\"/a/b\\\\\\\\c d\"\n").unwrap(), vec!["/a/b\\c d"]);
        // Key-file escapes and other groups.
        // `\s` is a space at the key-file layer: a separator unquoted, part of the argument quoted.
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=/a/b\\sc %f %F %u\n[Desktop Action x]\nExec=/other\n").unwrap(), vec!["/a/b", "c"]);
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=\"/a/b\\sc\" %U\n").unwrap(), vec!["/a/b c"]);
        assert_eq!(desktop_exec("[Desktop Action x]\nExec=/other\n"), None);
        // `--icon %i` style: the code drops, the option stays (as the spec reads it).
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=app %i --name %c\n").unwrap(), vec!["app", "--name"]);
    }

    /// #EDE-227: the package's component beside arcos-session is the device.
    #[test]
    fn the_component_beside_the_session_is_the_device() {
        let dir = std::env::temp_dir().join(format!("ede-component-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = dir.join("arcos-session");
        assert_eq!(component_next_to(&me), None, "none shipped");
        std::fs::write(dir.join("exponential-app"), b"").unwrap();
        assert_eq!(component_next_to(&me), Some(dir.join("exponential-app")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn launcher_entries_are_looked_up_in_the_xdg_data_dirs() {
        let dirs = application_dirs();
        assert!(dirs.iter().any(|d| d.ends_with("applications")));
        assert!(dirs.len() >= 2, "the data home and at least one data dir: {dirs:?}");
    }

    /// The files the .deb installs say what this crate expects.
    #[test]
    fn packaging_files_agree_with_the_session() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging");
        // #AOS-2: arcOS's entries, and Exponential Desktop's kept one release
        // (hidden) so a login screen that remembers them still starts arcOS.
        for (file, hidden) in [("arcos", false), ("exponential", true)] {
            let desktop = std::fs::read_to_string(root.join(format!("wayland-sessions/{file}.desktop"))).unwrap();
            assert!(desktop.contains("Name=arcOS\n") && desktop.contains("Exec=arcos-session\n"), "{file}");
            assert!(desktop.contains("DesktopNames=Exponential\n"), "{file} matches XDG_CURRENT_DESKTOP");
            let safe = std::fs::read_to_string(root.join(format!("wayland-sessions/{file}-safe.desktop"))).unwrap();
            assert!(safe.contains("Exec=arcos-session --safe-mode\n"), "{file}-safe");
            assert_eq!(desktop.contains("NoDisplay=true\n") && safe.contains("NoDisplay=true\n"), hidden, "{file}");
        }
        let target = std::fs::read_to_string(root.join("systemd/arcos-session.target")).unwrap();
        for unit in ["graphical-session.target", "xdg-desktop-autostart.target", "arcos-services.service", "arcos-shell.service", "arcos-polkit-agent.service", "arcos-keyring.service", "arcos-device.service", "exponential-daemon-install.service"] {
            assert!(target.contains(unit), "{unit}");
            if unit.starts_with("arcos-") {
                assert!(root.join("systemd").join(unit).exists(), "{unit} ships");
                // #EDE-40: stopping the session target stops them too.
                assert!(std::fs::read_to_string(root.join("systemd").join(unit)).unwrap().contains("PartOf=graphical-session.target arcos-session.target\n"), "{unit} is part of the session");
            }
        }
        assert_eq!(SESSION_ENV.iter().find(|(k, _)| *k == "XDG_CURRENT_DESKTOP").unwrap().1, "Exponential");
        // Chromium/Electron's keyring pick: a set GNOME_DESKTOP_SESSION_ID means
        // gnome-libsecret; it reaches the device, autostart and D-Bus-activated apps.
        assert!(SESSION_ENV.iter().any(|(k, v)| *k == "GNOME_DESKTOP_SESSION_ID" && !v.is_empty()) && EXPORTED_ENV.contains(&"GNOME_DESKTOP_SESSION_ID"));
        // #EDE-2: the shell runs under the supervisor, and only once the
        // compositor's display reached systemd (`arcos-session --ready`).
        let shell = std::fs::read_to_string(root.join("systemd/arcos-shell.service")).unwrap();
        assert!(shell.contains("ExecStart=/usr/bin/arcos-ui supervise -- /usr/bin/arcos-shell\n"));
        assert!(shell.contains("ConditionEnvironment=WAYLAND_DISPLAY\n"));
        assert!(EXPORTED_ENV.contains(&"WAYLAND_DISPLAY") && EXPORTED_ENV.contains(&"EDE_SAFE_MODE") && EXPORTED_ENV.contains(&"XAUTHORITY"));
        let deb = [root.join("stage.sh"), root.join("pack-deb.sh")].iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<String>();
        for bin in ["arcos-compositor", "arcos-session", "arcos-ui", "arcos-shell", "arcos-sealed", "arcos-services", "arcos-theme", "exponential-app"] {
            assert!(deb.contains(&format!("{bin} ")) || deb.contains(&format!("{bin}\"")) || deb.contains(&format!("-p {bin}")), "{bin} is packaged");
        }
        assert!(deb.contains("/usr/share/arcos/ui/"), "the factory documents ship");
        // #EDE-40: the icon theme is whatever is installed (arcos-theme picks); a 10-minute install is not recommended.
        assert!(!deb.contains("papirus"), "no icon theme in Recommends");
        // #EDE-17: the lock authenticates through its own PAM service, never the `login` fallback.
        assert!(deb.contains("/etc/pam.d/arcos") && root.join("pam/arcos").exists(), "the lock's PAM service ships");
        let polkit = std::fs::read_to_string(root.join("systemd/arcos-polkit-agent.service")).unwrap();
        assert!(polkit.contains("ExecStart=/usr/bin/arcos-sealed polkit\n"), "#EDE-17: the sealed agent");
        // #EDE-87: the agent ends with status 0 too (gpui quitting); polkit falls to pkexec's text agent without it.
        assert!(polkit.contains("Restart=always\n"), "the polkit agent comes back whatever its exit status");
        // #EDE-19: the bridge runs before the shell, so the launcher's icon theme is set.
        let theme = std::fs::read_to_string(root.join("systemd/arcos-theme.service")).unwrap();
        // #EDE-69: logout takes it back, the person's other desktops never inherit it.
        assert!(theme.contains("RemainAfterExit=yes\n") && theme.contains("ExecStop=/usr/bin/arcos-theme remove\n"));
        assert!(theme.contains("ExecStart=/usr/bin/arcos-theme sync\n") && theme.contains("Before=arcos-shell.service\n"));
        assert!(std::fs::read_to_string(root.join("systemd/arcos-session.target")).unwrap().contains("arcos-theme.service"));
        // The device unit: the app (or the daemon) stays up for the whole session, restarted when it crashes.
        let device = std::fs::read_to_string(root.join("systemd/arcos-device.service")).unwrap();
        assert!(device.contains("ExecStart=/usr/bin/arcos-session --device\n") && device.contains("Restart=on-failure\n"));
        assert!(device.contains("After=graphical-session.target arcos-shell.service\n"), "the panel comes first");
        // #EDE-215: the app's self-update starts the new version from a child
        // and quits with status 0; the unit must outlast its main process,
        // or systemd kills the relaunch with the cgroup (the device stays
        // offline until the next login).
        assert!(device.contains("ExitType=cgroup\n"), "the update's relaunch survives the old app quitting");
        // #AOS-1: the computer's daemon is the standard `daemon install`
        // unit, installed at a login where no daemon runs (again after a
        // failed enable or start), and the oneshot fails when it is not up.
        let install = std::fs::read_to_string(root.join("systemd/exponential-daemon-install.service")).unwrap();
        assert!(install.contains("ExecStart=/usr/bin/exponential daemon install\n"));
        assert!(install.contains("After=graphical-session.target exponential-daemon.service\n"), "a starting daemon answers first");
        assert!(!install.contains("ConditionPathExists=!"), "a unit file alone never skips it: only a running daemon does");
        assert!(install.contains("ExecCondition=/bin/sh -c '! /usr/bin/exponential daemon status >/dev/null 2>&1'\n"), "a running daemon stays the one");
        assert!(install.contains("ExecStartPost=/bin/sh -c 'for i in $$(seq 30); do /usr/bin/exponential daemon status") && install.contains("exit 1'\n"), "not up afterwards = failed");
        assert!(!install.contains("EDE_HELPERS_SPAWNED"), "both helper modes");
        assert!(deb.contains("--bin exponential)") && deb.contains("/usr/bin/exponential\""), "the daemon ships");
        // #EDE-172 (P4): what the compositor starts itself when asked stays
        // installed, and off while it does (the variable reaches systemd).
        assert!(EXPORTED_ENV.contains(&"EDE_HELPERS_SPAWNED"));
        for unit in HELPER_UNITS {
            let text = std::fs::read_to_string(root.join(unit)).unwrap();
            assert!(text.contains("ConditionEnvironment=!EDE_HELPERS_SPAWNED\n"), "{unit} is off while the compositor starts its program");
        }
    }

    /// #ERR-29: every long-running binary the packages ship reports its
    /// panics, errors and native crashes (ede-observability, one init for
    /// all of eDE) under its own component tag; the one-shots do not.
    #[test]
    fn every_long_running_binary_starts_diagnostics() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let shell = crates.join("../../desktop/crates/ede-shell/src");
        // The binary, its main, the start of its `init` call, what it and
        // `watch_native_crashes` are called with, the component tags it
        // reports under. The person's content passes through the shell and
        // the sealed surfaces: `init_with(.., Trail::Places)`, no line's text.
        let long_running: [(&str, std::path::PathBuf, &str, &str, &[&str]); 7] = [
            ("arcos-compositor", crates.join("ede-compositor/src/main.rs"), "init", "\"compositor\"", &["compositor"]),
            ("arcos-session", crates.join("ede-session/src/main.rs"), "init", "\"session\"", &["session"]),
            ("arcos-services", crates.join("ede-services/src/main.rs"), "init", "\"services\"", &["services"]),
            ("xdg-desktop-portal-exponential", crates.join("ede-portal/src/main.rs"), "init", "\"portal\"", &["portal"]),
            ("arcos-ui supervise", crates.join("ede-ui/src/main.rs"), "init", "\"ui-supervise\"", &["ui-supervise"]),
            ("arcos-shell", shell.join("main.rs"), "init_with", "\"shell\"", &["shell"]),
            ("arcos-sealed", shell.join("bin/ede-sealed/main.rs"), "init_with", "component", &["sealed-lock", "sealed-polkit", "sealed-consent", "sealed-share"]),
        ];
        for (bin, path, init, tag, components) in long_running {
            let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{bin}: {}: {e}", path.display()));
            // `main` alone: the crash monitor's dispatch is in it, before
            // anything there starts diagnostics or the program (other
            // dispatches of their own argv may come first, #EDE-138's).
            let main = &source[source.find("\nfn main(").unwrap_or_else(|| panic!("{bin}: no main")) + 1..];
            let main = &main[..main.find("\n}\n").unwrap_or(main.len())];
            let dispatch = main.find("ede_observability::run_crash_monitor_if_requested();").unwrap_or_else(|| panic!("{bin}: main dispatches no crash monitor"));
            let starts = ["ede_observability::init", "watch_native_crashes(", "diagnostics::start", "run()", "run(dir", "parse_args("].iter().filter_map(|call| main.find(call)).min();
            assert!(starts.is_none_or(|at| dispatch < at), "{bin}: the crash monitor's dispatch comes before diagnostics and the program start");
            assert!(source.contains(&format!("ede_observability::{init}({tag},")), "{bin} starts diagnostics as {tag}");
            assert_eq!(init == "init_with", source.contains("ede_observability::Trail::Places)"), "{bin}: where a line was logged, never its text, exactly where the person's content passes through");
            assert!(source.contains(&format!("ede_observability::watch_native_crashes({tag})")), "{bin} reports its native crashes as {tag}");
            for component in components {
                assert!(source.contains(&format!("\"{component}\"")), "{bin}: tagged {component}");
            }
            // A second global subscriber would panic at start (the
            // compositor's `doctor` and the services' one-shots use one
            // instead of diagnostics).
            assert!(!source.contains("tracing_subscriber::fmt()") || ["arcos-compositor", "arcos-services"].contains(&bin), "{bin}: ede-observability owns the subscriber");
        }
        // stdout is a protocol there (frame lines, answers, reports).
        for path in [shell.join("main.rs"), shell.join("bin/ede-sealed/main.rs"), crates.join("ede-ui/src/main.rs"), crates.join("ede-portal/src/main.rs")] {
            let source = std::fs::read_to_string(&path).unwrap();
            assert!(source.contains("ede_observability::Output::Stderr") && !source.contains("Output::Stdout"), "{}: logs to stderr", path.display());
        }
        // The packaged supervisor has it; the IDE (through uicore-gpui) does not.
        let ui = std::fs::read_to_string(crates.join("ede-ui/Cargo.toml")).unwrap();
        assert!(ui.contains("default = [\"diagnostics\"]"), "arcos-ui reports by default");
        let stage = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/stage.sh")).unwrap();
        assert!(stage.contains("-p ede-ui") && !stage.contains("--no-default-features"), "the packaged arcos-ui is built with diagnostics");
        let uicore = std::fs::read_to_string(crates.join("../../desktop/crates/uicore-gpui/Cargo.toml")).unwrap();
        assert!(uicore.contains("ede-ui = { path = \"../../../ede/crates/ede-ui\", default-features = false }"), "the IDE never links eDE's diagnostics");
        // One-shot commands start none.
        for one_shot in ["ede-theme/src/main.rs", "ede-ctl/src/main.rs"] {
            assert!(!std::fs::read_to_string(crates.join(one_shot)).unwrap().contains("ede_observability"), "{one_shot}");
        }
    }
}
