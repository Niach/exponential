//! #EXP-1875: what every command a session runs must NOT inherit from the
//! machine's real desktop state.
//!
//! On 2026-11-15 a branch IDE started inside a session (its own
//! `EXP_DATA_DIR`) still rewrote the user's `exponential://` handler
//! (`$XDG_DATA_HOME/applications`, `$XDG_CONFIG_HOME/mimeapps.list`), and the
//! `APPIMAGE` it inherited from the AppImage IDE that ran the session made it
//! self-update the user's AppImage. So a session's spawn:
//!
//! - drops the AppImage runtime's variables ([`APPIMAGE_VARS`]);
//! - on Linux/BSD gets its OWN `XDG_DATA_HOME` / `XDG_CONFIG_HOME`
//!   ([`prepare_xdg`]): per-session dirs that MIRROR the real ones entry by
//!   entry (symlinks: `gh`, git, the lane config keep working) EXCEPT the
//!   user-wide desktop integration points ([`CONFIG_KEPT_OUT`],
//!   [`DATA_KEPT_OUT`]) and the real Exponential data dir. Recorded in the
//!   session's manifest ([`crate::session_manifest`]), so they go when the
//!   session ends (a symlink's target is never followed).
//!
//! #EXP-2843: a session's run also gets none of the person's screen
//! addresses ([`SCREEN_VARS`]): its shell opened a browser on the person's
//! X11 screen with a plain `DISPLAY=:0 brave`, beside the screen tools (no
//! banner, no hold). Only the INHERITED values go; a program the run starts
//! may set its own (`xvfb-run`, a nested compositor, `DISPLAY=:99` for a
//! hidden Xvfb) and keeps it.
//!
//! A run in an agent space is scrubbed the same way (its shell inherited the
//! app's — the person's — display before this too): it reaches its space
//! only through the screen tools, and the compositor starts the space's
//! programs with the space's OWN display. So a GUI program a space run
//! starts from its shell no longer opens on the person's screen; it must go
//! through `launch_app`. Giving a space run's shell the space's own display
//! (so GUI commands open in the space) is a later step, tracked on #EXP-2843.
//!
//! An agent SHELL (`session` = `None`, [`apply`]) is NOT scrubbed: it is the
//! person's own interactive terminal tab, where pasting an image needs the
//! clipboard, so that agent's commands still inherit the person's display.
//!
//! What this is NOT: a wall. It stops a run from using the person's screen
//! by accident or by habit. A program can still find the display by itself
//! (`DISPLAY=:0` typed out, `/tmp/.X11-unix`, `$XDG_RUNTIME_DIR/wayland-0`
//! which libwayland tries when `WAYLAND_DISPLAY` is unset, `~/.Xauthority`,
//! `systemctl --user show-environment`). The larger way around is the
//! session bus, which STAYS ([`DBUS_SESSION_BUS_ADDRESS`], for keyrings and
//! `systemd-run --user`): the Screenshot/ScreenCast portals, the
//! accessibility bus, and `systemd-run --user` putting a unit in the
//! person's graphical session all reach the screen over it. Enforcement is
//! the compositor's (eDE refusing a run's processes on the person's
//! sockets, a later piece); on plain X11, macOS and Windows there is none.

use std::path::{Path, PathBuf};

use eagent::spawn::SpawnSpec;

/// What the AppImage runtime exports into the process it starts.
pub const APPIMAGE_VARS: &[&str] = &["APPIMAGE", "APPDIR", "ARGV0", "OWD"];

/// #EXP-2843: what tells a session's processes where the PERSON's screen is,
/// or hands them remote control of it or of the person's terminal, removed
/// from what a session's run inherits. Four groups:
///
/// - **Screen addresses and the way in:** the X11 and Wayland display
///   addresses and the X11 cookie file; the Wayland socket fd a launcher may
///   pass; eDE's control-socket token.
/// - **Compositor remote control** (these OPEN windows on the screen, they
///   are not hints): the IPC sockets of tiling compositors — `swaymsg exec`,
///   `i3-msg exec`, `niri msg action spawn`, `hyprctl dispatch exec`,
///   `wayfire`'s socket.
/// - **Terminal-multiplexer remote control:** the person's tmux, screen,
///   zellij, kitty and wezterm control sockets/names, over which `tmux
///   send-keys`, `screen -X`, `zellij action`, `kitten @` and `wezterm cli`
///   drive the person's own terminal. These also serve harmless in-mux
///   detection; losing that is acceptable.
/// - **Focus and startup activation:** `XDG_ACTIVATION_TOKEN` and
///   `DESKTOP_STARTUP_ID`, a one-shot token to raise/focus a window on the
///   person's screen.
///
/// Hints that only NAME the desktop (`XDG_SESSION_TYPE`, `XDG_CURRENT_DESKTOP`)
/// and the session bus (`DBUS_SESSION_BUS_ADDRESS`: keyrings, `systemd-run
/// --user`, notifications) stay. macOS and Windows set none of these for a
/// GUI login (XQuartz's launchd `DISPLAY` aside, which goes too).
pub const SCREEN_VARS: &[&str] = &[
    // Screen addresses and the way in.
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "XAUTHORITY",
    "EDE_TOKEN",
    // Compositor remote control.
    "SWAYSOCK",
    "I3SOCK",
    "NIRI_SOCKET",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "WAYFIRE_SOCKET",
    // Terminal-multiplexer remote control.
    "TMUX",
    "TMUX_PANE",
    "STY",
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "KITTY_LISTEN_ON",
    "WEZTERM_UNIX_SOCKET",
    // Focus and startup activation.
    "XDG_ACTIVATION_TOKEN",
    "DESKTOP_STARTUP_ID",
];

/// `$XDG_CONFIG_HOME` entries a session never sees: the default-handler
/// list, login autostart, user systemd units.
pub const CONFIG_KEPT_OUT: &[&str] = &["mimeapps.list", "autostart", "systemd"];

/// `$XDG_DATA_HOME` entries a session never sees: `.desktop` handlers, the
/// mime database, icons, and the user's real Exponential data dir (accounts,
/// sessions, talk/).
pub const DATA_KEPT_OUT: &[&str] = &["applications", "mime", "icons", "exponential"];

/// The session's own XDG root: `<tmp>/exp-session-xdg/<session>`.
pub fn xdg_root(temp: &Path, session: &str) -> PathBuf {
    temp.join("exp-session-xdg").join(session)
}

/// A session id that is safe as one path component.
fn valid_session(session: &str) -> bool {
    !session.is_empty() && session.len() <= 64 && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The user's real XDG dirs as THIS process sees them.
pub fn real_xdg_dirs() -> Option<(PathBuf, PathBuf)> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)?;
    let pick = |key: &str, fallback: &str| {
        std::env::var_os(key).filter(|dir| !dir.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(fallback))
    };
    Some((pick("XDG_CONFIG_HOME", ".config"), pick("XDG_DATA_HOME", ".local/share")))
}

/// Mirror `real`'s entries into `into` as symlinks, minus `kept_out`.
/// Idempotent: existing entries stay; a kept-out name is never linked.
#[cfg(unix)]
fn mirror(real: &Path, into: &Path, kept_out: &[&str]) -> std::io::Result<()> {
    std::fs::create_dir_all(into)?;
    let Ok(entries) = std::fs::read_dir(real) else { return Ok(()) };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| kept_out.contains(&name)) {
            continue;
        }
        let link = into.join(&name);
        if link.symlink_metadata().is_ok() {
            continue;
        }
        std::os::unix::fs::symlink(entry.path(), &link)?;
    }
    Ok(())
}

/// Create (or refresh) `root/config` + `root/data` mirroring `real_config` /
/// `real_data`. Returns `(config, data)`.
#[cfg(unix)]
pub fn prepare_xdg(root: &Path, real_config: &Path, real_data: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    use std::os::unix::fs::DirBuilderExt as _;
    // 0700, and never through a symlink someone planted in a shared /tmp.
    if let Some(parent) = root.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    }
    match root.symlink_metadata() {
        Ok(meta) if !meta.is_dir() => {
            return Err(std::io::Error::other(format!("{} is not a directory", root.display())))
        }
        Ok(_) => {}
        Err(_) => std::fs::DirBuilder::new().mode(0o700).create(root)?,
    }
    let (config, data) = (root.join("config"), root.join("data"));
    mirror(real_config, &config, CONFIG_KEPT_OUT)?;
    mirror(real_data, &data, DATA_KEPT_OUT)?;
    Ok((config, data))
}

/// Where [`apply_in`] makes a session's XDG dirs and records them.
pub struct XdgContext {
    pub temp: PathBuf,
    pub real_config: PathBuf,
    pub real_data: PathBuf,
    pub manifests: Option<PathBuf>,
    /// The app's own data dir ([`api::default_data_dir`] as the launching
    /// process sees it): the session's `git-remote-exp` signs in from it
    /// ([`GIT_DATA_DIR_VAR`]), though the session's XDG dirs keep it out.
    pub app_data: Option<PathBuf>,
}

/// #EXP-2187: where a session's `git-remote-exp` finds the app's account.
/// Only the helper reads it ([`crate::ecode_helper::helper_auth`]); every
/// other Exponential process in the session keeps the session's own dirs.
pub const GIT_DATA_DIR_VAR: &str = "EXP_GIT_DATA_DIR";

impl XdgContext {
    /// This machine's (Linux/BSD only; `None` on macOS/Windows, where the
    /// app's dirs are not XDG's, and in unit tests, which must never write
    /// the real manifest dir).
    pub fn current() -> Option<Self> {
        if cfg!(test) || !cfg!(all(unix, not(target_os = "macos"))) {
            return None;
        }
        let (real_config, real_data) = real_xdg_dirs()?;
        Some(Self {
            temp: std::env::temp_dir(),
            real_config,
            real_data,
            manifests: crate::session_manifest::manifest_dir(),
            app_data: Some(api::default_data_dir()),
        })
    }
}

/// Strip the AppImage variables and, for a session's run, the person's
/// screen addresses ([`SCREEN_VARS`], every platform); with a session on
/// Linux/BSD, point the XDG dirs at the session's own mirror
/// ([`apply_in`]). An agent shell (`session` = `None`) is the person's own
/// terminal tab: it keeps the screen (a pasted image reads the clipboard).
pub fn apply(spawn: SpawnSpec, session: Option<&str>) -> SpawnSpec {
    apply_in(spawn, session, XdgContext::current().as_ref())
}

/// [`apply`] against an explicit context. Best-effort: a mirror that cannot
/// be made leaves the XDG vars alone (logged), never fails the launch.
pub fn apply_in(spawn: SpawnSpec, session: Option<&str>, xdg: Option<&XdgContext>) -> SpawnSpec {
    let mut spawn = APPIMAGE_VARS.iter().fold(spawn, |spawn, key| spawn.env_remove(*key));
    if session.is_some() {
        spawn = without_screen(spawn);
    }
    let (Some(session), Some(xdg)) = (session.filter(|s| valid_session(s)), xdg) else { return spawn };
    let root = xdg_root(&xdg.temp, session);
    #[cfg(unix)]
    match prepare_xdg(&root, &xdg.real_config, &xdg.real_data) {
        Ok((config, data)) => {
            if let Some(manifests) = &xdg.manifests {
                crate::session_manifest::record_dir(manifests, session, &root);
            }
            spawn = spawn
                .env("XDG_CONFIG_HOME", config.to_string_lossy().into_owned())
                .env("XDG_DATA_HOME", data.to_string_lossy().into_owned());
            if let Some(app_data) = &xdg.app_data {
                spawn = spawn.env(GIT_DATA_DIR_VAR, app_data.to_string_lossy().into_owned());
            }
        }
        Err(err) => log::warn!("session {session}: own XDG dirs not made ({err:#}); the real ones stay"),
    }
    #[cfg(not(unix))]
    let _ = root;
    spawn
}

/// #EXP-2843: `spawn` without the person's screen addresses inherited.
/// Removal only: a value the spawn sets itself ([`SpawnSpec::env`] is
/// applied after [`SpawnSpec::env_remove`]) still reaches the child.
pub fn without_screen(spawn: SpawnSpec) -> SpawnSpec {
    SCREEN_VARS.iter().fold(spawn, |spawn, key| {
        if spawn.env_remove.iter().any(|removed| removed == key) {
            spawn
        } else {
            spawn.env_remove(*key)
        }
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-1875-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn appimage_vars_are_removed_from_every_session_spawn() {
        let spawn = apply(SpawnSpec::new("agent").env("KEEP", "1"), None);
        for key in ["APPIMAGE", "APPDIR"] {
            assert!(spawn.env_remove.iter().any(|removed| removed == key), "{key}: {:?}", spawn.env_remove);
        }
        assert!(!spawn.env.iter().any(|(key, _)| key.starts_with("XDG_")), "no session, no XDG");
    }

    /// #EXP-2843: the launcher's list and the copy `emcp` uses to scrub a
    /// stdio MCP server's spawn must stay identical until they are one
    /// constant (checklist line on #EXP-2843). `coding` can read emcp's.
    #[test]
    fn the_scrub_list_matches_emcps_stdio_copy() {
        use std::collections::BTreeSet;
        let here: BTreeSet<&str> = SCREEN_VARS.iter().copied().collect();
        let emcp: BTreeSet<&str> = emcp::STDIO_SCREEN_VARS.iter().copied().collect();
        assert_eq!(here, emcp, "coding::session_env::SCREEN_VARS and emcp's stdio copy drifted");
    }

    #[test]
    fn a_session_run_inherits_none_of_the_persons_screen() {
        let run = apply_in(SpawnSpec::new("agent").env("KEEP", "1"), Some("sess-1"), None);
        for key in SCREEN_VARS {
            assert!(run.env_remove.iter().any(|removed| removed == key), "{key}: {:?}", run.env_remove);
        }
        assert!(!run.env.iter().any(|(key, _)| SCREEN_VARS.contains(&key.as_str())), "removal only, nothing set");
        // The desktop's name and the session bus stay (keyrings, `systemd-run --user`).
        for kept in ["XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"] {
            assert!(!run.env_remove.iter().any(|removed| removed == kept), "{kept}");
        }
        // Once each, however often it is applied (a resume, an aside).
        let twice = without_screen(run.clone());
        assert_eq!(twice.env_remove.len(), run.env_remove.len());
        // An agent shell is the person's own terminal tab: it keeps the screen.
        let shell = apply_in(SpawnSpec::new("agent"), None, None);
        assert!(!shell.env_remove.iter().any(|removed| removed == "DISPLAY"));
        // A display the spawn names itself is applied after the removal.
        let own = without_screen(SpawnSpec::new("agent").env("DISPLAY", ":99"));
        assert!(own.env_remove.iter().any(|removed| removed == "DISPLAY"));
        assert_eq!(own.env.iter().find(|(key, _)| key == "DISPLAY").map(|(_, value)| value.as_str()), Some(":99"));
    }

    /// Runs `script` the way every spawn applies a spec (eagent's
    /// `transport::spawn_lines`, `spawn::build_command`, code mode's shell):
    /// the parent's environment (`parent`, standing in for the app's), then
    /// `env_remove`, then `env`.
    fn run_like_a_spawn(spec: &SpawnSpec, parent: &[(&str, &str)], script: &str) -> std::process::Output {
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.arg("-c").arg(script);
        for key in SCREEN_VARS {
            cmd.env_remove(key);
        }
        for (key, value) in parent {
            cmd.env(key, value);
        }
        for key in &spec.env_remove {
            cmd.env_remove(key);
        }
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        cmd.stdin(std::process::Stdio::null()).output().unwrap()
    }

    fn found(program: &str) -> bool {
        std::process::Command::new("/bin/sh")
            .args(["-c", &format!("command -v {program}")])
            .output()
            .is_ok_and(|out| out.status.success())
    }

    /// A private Xvfb standing in for the person's screen (never `:0`).
    struct Screen {
        child: std::process::Child,
        display: String,
    }

    impl Screen {
        fn start() -> Option<Self> {
            use std::io::BufRead as _;
            let mut child = std::process::Command::new("Xvfb")
                .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "320x200x24"])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()?;
            let mut line = String::new();
            std::io::BufReader::new(child.stdout.take()?).read_line(&mut line).ok()?;
            let number = line.trim();
            if number.is_empty() || number == "0" {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Some(Self { display: format!(":{number}"), child })
        }
    }

    impl Drop for Screen {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn a_runs_shell_cannot_reach_the_inherited_display_but_its_own_hidden_one_works() {
        if !["Xvfb", "xvfb-run", "xdpyinfo", "xauth"].iter().all(|program| found(program)) {
            eprintln!("skipped: Xvfb, xvfb-run, xdpyinfo or xauth missing");
            return;
        }
        let Some(screen) = Screen::start() else {
            eprintln!("skipped: no private Xvfb");
            return;
        };
        let parent = [("DISPLAY", screen.display.as_str())];
        let reached = |out: &std::process::Output| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|line| line.strip_prefix("name of display:").map(|name| name.trim().to_string()))
        };
        // Without the scrub the inherited display is the person's.
        let before = run_like_a_spawn(&SpawnSpec::new("sh"), &parent, "xdpyinfo");
        assert_eq!(reached(&before).as_deref(), Some(screen.display.as_str()), "the stand-in screen is up");

        let run = apply_in(SpawnSpec::new("sh"), Some("sess-1"), None);
        let plain = run_like_a_spawn(&run, &parent, "echo \"[${DISPLAY-unset}]\"; xdpyinfo");
        assert!(String::from_utf8_lossy(&plain.stdout).starts_with("[unset]"), "{plain:?}");
        assert!(!plain.status.success() && reached(&plain).is_none(), "plain xdpyinfo reached a display: {plain:?}");

        // A hidden display the run brings itself works.
        let hidden = run_like_a_spawn(&run, &parent, "xvfb-run -a xdpyinfo");
        let name = reached(&hidden);
        assert!(hidden.status.success() && name.is_some(), "xvfb-run: {hidden:?}");
        assert_ne!(name.as_deref(), Some(screen.display.as_str()));

        // The login-shell step: `resolve_login_path` reads the user's PATH
        // with `$SHELL -lic`, so an rc that re-exports the display must not
        // bring it back into the run. A run's commands are spawned
        // NON-interactively (eagent's `sh -c`, code mode's `/bin/sh`), which
        // sources neither `.bashrc` nor `.profile`, so even an rc that sets
        // `DISPLAY=:0` unconditionally never runs for them.
        let home = scratch("login-shell");
        std::fs::write(home.join(".bashrc"), format!("export DISPLAY={0}\nexport WAYLAND_DISPLAY=wayland-0\nexport XAUTHORITY={0}.auth\n", screen.display)).unwrap();
        std::fs::write(home.join(".profile"), format!("export DISPLAY={}\n", screen.display)).unwrap();
        let in_home = run.clone().env("HOME", home.to_string_lossy().into_owned());
        let shows = |out: &std::process::Output| String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or_default().to_string();
        // The run's own shell shape: the rc never runs, the scrub holds.
        let noninteractive = run_like_a_spawn(&in_home, &parent, "echo \"[${DISPLAY-unset}][${WAYLAND_DISPLAY-unset}][${XAUTHORITY-unset}]\"");
        assert_eq!(shows(&noninteractive), "[unset][unset][unset]", "the scrub holds for the run's non-interactive shell: {noninteractive:?}");
        // The honest limit, pinned: an interactive login shell the run opens
        // itself DOES source such an rc and so gets the display back. Only
        // the compositor can stop that; no copy claims otherwise.
        let interactive = run_like_a_spawn(&in_home, &parent, "bash -lic 'echo \"[${DISPLAY-unset}]\"' 2>/dev/null");
        assert_eq!(shows(&interactive), format!("[{}]", screen.display), "an rc that exports DISPLAY is the documented limit: {interactive:?}");
        let _ = std::fs::remove_dir_all(&home);

        // The honest limit: a program that names the display itself still
        // reaches it (only the compositor can refuse that).
        let typed = run_like_a_spawn(&run, &parent, &format!("DISPLAY={} xdpyinfo", screen.display));
        assert_eq!(reached(&typed).as_deref(), Some(screen.display.as_str()));
    }

    #[test]
    fn a_session_spawn_gets_its_own_xdg_dirs_recorded_in_its_manifest() {
        let dir = scratch("apply");
        std::fs::create_dir_all(dir.join("real/config/gh")).unwrap();
        std::fs::create_dir_all(dir.join("real/data/applications")).unwrap();
        let xdg = XdgContext {
            temp: dir.join("tmp"),
            real_config: dir.join("real/config"),
            real_data: dir.join("real/data"),
            manifests: Some(dir.join("manifests")),
            app_data: Some(dir.join("real/data/exponential")),
        };
        let spawn = apply_in(SpawnSpec::new("agent"), Some("sess-1"), Some(&xdg));
        let root = xdg_root(&xdg.temp, "sess-1");
        let get = |key: &str| spawn.env.iter().find(|(k, _)| k == key).map(|(_, v)| PathBuf::from(v));
        assert_eq!(get("XDG_CONFIG_HOME"), Some(root.join("config")));
        assert_eq!(get("XDG_DATA_HOME"), Some(root.join("data")));
        // #EXP-2187: the git helper still finds the app's account.
        assert_eq!(get(GIT_DATA_DIR_VAR), Some(dir.join("real/data/exponential")));
        assert!(root.join("config/gh").exists() && !root.join("data/applications").exists());
        assert!(spawn.env_remove.iter().any(|key| key == "APPIMAGE"));
        let manifest = std::fs::read_to_string(dir.join("manifests/sess-1")).unwrap();
        assert_eq!(manifest.trim(), format!("dir\t{}", root.display()));
        // A session id that is no path component gets no dirs at all.
        let odd = apply_in(SpawnSpec::new("agent"), Some("../x"), Some(&xdg));
        assert!(!odd.env.iter().any(|(key, _)| key.starts_with("XDG_")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_mirror_keeps_tools_config_but_not_the_desktop_integration() {
        let dir = scratch("mirror");
        let (real_config, real_data) = (dir.join("real/config"), dir.join("real/data"));
        for sub in ["gh", "git", "exponential", "autostart", "systemd"] {
            std::fs::create_dir_all(real_config.join(sub)).unwrap();
        }
        std::fs::write(real_config.join("mimeapps.list"), "x-scheme-handler/exponential=at.exponential.desktop\n").unwrap();
        for sub in ["applications", "exponential", "icons", "mime", "fish"] {
            std::fs::create_dir_all(real_data.join(sub)).unwrap();
        }
        let root = xdg_root(&dir, "abcd-1234");
        let (config, data) = prepare_xdg(&root, &real_config, &real_data).unwrap();
        for kept in ["gh", "git", "exponential"] {
            assert!(config.join(kept).symlink_metadata().unwrap().file_type().is_symlink(), "{kept}");
        }
        for out in CONFIG_KEPT_OUT {
            assert!(config.join(out).symlink_metadata().is_err(), "{out} leaked into the session");
        }
        assert!(data.join("fish").exists());
        for out in DATA_KEPT_OUT {
            assert!(data.join(out).symlink_metadata().is_err(), "{out} leaked into the session");
        }
        // What a test build writes lands in the session, never the user's dirs.
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::write(data.join("applications/at.exponential.desktop"), "Exec=/tmp/branch-build %U").unwrap();
        assert!(std::fs::read_dir(real_data.join("applications")).unwrap().next().is_none());
        // Idempotent (a resume prepares again), and removing the root never follows a link.
        prepare_xdg(&root, &real_config, &real_data).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(real_config.join("gh").is_dir() && real_config.join("mimeapps.list").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_planted_file_at_the_root_is_refused() {
        let dir = scratch("planted");
        let root = xdg_root(&dir, "s1");
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::fs::write(&root, "").unwrap();
        assert!(prepare_xdg(&root, &dir.join("c"), &dir.join("d")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
