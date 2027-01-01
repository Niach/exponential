//! The person's own launches (#EDE-76). A launch the person made (the
//! shell's menu and taskbar over `launch_token`, a hotkey of ours) carries a
//! one-shot token in `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID`. The
//! window of the process that holds it takes the keyboard as it maps, and
//! an app that hands the token to its running instance activates that
//! instance's window over xdg-activation. Anything else follows
//! [`crate::focus`].

use std::time::{Duration, Instant};

use smithay::{
    desktop::Window,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    wayland::{
        seat::WaylandFocus,
        xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
    },
};

use crate::{desk::DeskId, state::Ede};

/// How long a launch may take to show its window (a cold start of a large
/// app on a loaded machine).
pub const LAUNCH_TOKEN_TTL: Duration = Duration::from_secs(ede_protocol::LAUNCH_TOKEN_SECS);

/// On a token: minted for a launch the person made.
struct PersonLaunch;
/// On a window that has not mapped yet: activated with a valid token.
struct Activated;

impl Ede {
    /// A one-shot token for a launch the person made.
    pub fn mint_launch_token(&mut self) -> String {
        self.xdg_activation_state.retain_tokens(|_, data| data.timestamp.elapsed() < LAUNCH_TOKEN_TTL);
        let (token, data) = self.xdg_activation_state.create_external_token(None);
        data.user_data.insert_if_missing_threadsafe(|| PersonLaunch);
        token.as_str().to_string()
    }

    /// Uses up `token` when it is a launch token still in time at `now`.
    pub fn take_launch_token(&mut self, token: &str, now: Instant) -> bool {
        let token = XdgActivationToken::from(token.to_string());
        let live = self.xdg_activation_state.data_for_token(&token).is_some_and(|d| d.user_data.get::<PersonLaunch>().is_some() && now.saturating_duration_since(d.timestamp) < LAUNCH_TOKEN_TTL);
        live && self.xdg_activation_state.remove_token(&token)
    }

    /// Did the person start `window`: its process carries a launch token
    /// (X11: `_NET_STARTUP_ID` too), or it was activated with one before it
    /// mapped? Uses the token up.
    pub fn person_started(&mut self, window: &Window) -> bool {
        #[cfg_attr(not(feature = "xwayland"), allow(unused_mut))]
        let mut tokens: Vec<String> = self.window_pid(window).map(environ_tokens).unwrap_or_default();
        #[cfg(feature = "xwayland")]
        tokens.extend(window.x11_surface().and_then(|x| x.startup_id()));
        let now = Instant::now();
        // Every one is used up, not only the first.
        let launched = tokens.iter().filter(|t| self.take_launch_token(t, now)).count() > 0;
        launched || window.user_data().get::<Activated>().is_some()
    }

    /// [`Self::spawn`] for a launch the person made here (a hotkey).
    pub fn spawn_for_person(&mut self, argv: &[String]) {
        let token = self.mint_launch_token();
        self.spawn_with_env(argv, &[("XDG_ACTIVATION_TOKEN", &token), ("DESKTOP_STARTUP_ID", &token)]);
    }
}

/// The launch tokens in a process's environment as it started.
fn environ_tokens(pid: u32) -> Vec<String> {
    let environ = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    environ
        .split(|b| *b == 0)
        .filter_map(|var| std::str::from_utf8(var).ok())
        .filter_map(|var| var.strip_prefix("XDG_ACTIVATION_TOKEN=").or_else(|| var.strip_prefix("DESKTOP_STARTUP_ID=")))
        .map(String::from)
        .collect()
}

/// #EDE-255: a token its client asked for without the keyboard.
struct Refused;

impl XdgActivationHandler for Ede {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    // A client's own token counts only while that client has the keyboard:
    // the focused app may bring another window forward, nobody else.
    // #EDE-255: a refused one is still kept, marked, so its use reaches
    // `request_activation` (smithay drops unknown tokens): Muffin answers it
    // by marking the window urgent.
    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        self.xdg_activation_state.retain_tokens(|_, data| data.timestamp.elapsed() < LAUNCH_TOKEN_TTL);
        let focus = self.desk.seat.get_keyboard().and_then(|k| k.current_focus());
        if !focus.and_then(|f| f.client()).is_some_and(|c| Some(c.id()) == data.client_id) {
            data.user_data.insert_if_missing(|| Refused);
        }
        true
    }

    fn request_activation(&mut self, token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        // One-shot; a client's own token was checked when it was made.
        let valid = self.xdg_activation_state.remove_token(&token) && data.timestamp.elapsed() < LAUNCH_TOKEN_TTL && data.user_data.get::<Refused>().is_none();
        if !valid {
            // #EDE-255: Muffin's answer to an activation it refuses: the
            // window demands attention (the taskbar flashes its group).
            if let Some(window) = self.all_windows().into_iter().find(|w| w.wl_surface().is_some_and(|s| *s == surface)) {
                self.mark_urgent(&window);
            }
            return;
        }
        let of_surface = |w: &Window| w.wl_surface().is_some_and(|s| *s == surface);
        let mapped = self.desk.space.elements().find(|w| of_surface(w)).cloned();
        // #EDE-355: a minimized window, or one parked on another workspace,
        // comes back as the taskbar's focus brings it (FocusWindow): before,
        // only an on-screen window took the activation and these two did
        // nothing at all (the panel's Assistant on a minimized Assistant).
        let hidden = || self.desk.minimized.iter().chain(&self.desk.workspaces.parked).find(|w| of_surface(w)).cloned();
        if let Some(window) = mapped {
            self.focus(DeskId::PERSON, Some(window));
        } else if let Some(window) = hidden() {
            if self.is_locked() {
                return;
            }
            self.restore_window(&window);
            let workspace = crate::state::window_state(&window).workspace;
            if workspace != self.active_workspace() {
                self.switch_workspace(workspace);
            }
            self.focus(DeskId::PERSON, Some(window));
        } else if let Some(window) = self.desk.unmapped.iter().find(|w| of_surface(w)) {
            window.user_data().insert_if_missing(|| Activated);
        }
    }
}

/// #EDE-322 (PR C): where a desktop entry the compositor starts itself
/// lives: the system's application directories, root's alone.
pub const SYSTEM_ENTRY_DIRS: [&str; 4] = ["/usr/share/applications", "/usr/local/share/applications", "/var/lib/flatpak/exports/share/applications", "/var/lib/snapd/desktop/applications"];

/// #EDE-322 (PR C): `path` is a desktop entry only root can change: in
/// [`SYSTEM_ENTRY_DIRS`] (`dirs` in tests) after every link is resolved,
/// the file and each directory up to `/` owned by root and writable by no
/// group or other (a sticky world-writable directory is no exception).
/// The canonical path, else why not.
pub fn root_owned_entry(path: &str, dirs: &[&str]) -> Result<std::path::PathBuf, String> {
    owned_entry(path, dirs, 0, std::path::Path::new("/"))
}

/// [`root_owned_entry`] with the owner (`uid`) every link of the chain
/// must have, checked from the file up to `top` (`/`, but for tests,
/// which build their own tree and cannot chown).
fn owned_entry(path: &str, dirs: &[&str], uid: u32, top: &std::path::Path) -> Result<std::path::PathBuf, String> {
    if !path.ends_with(".desktop") {
        return Err("not a desktop entry".into());
    }
    let real = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let within = dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()).any(|d| real.starts_with(&d));
    if !within {
        return Err(format!("{} is in no system application directory", real.display()));
    }
    owned_chain(&real, uid, top)?;
    let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    Ok(real)
}

/// `path` and each directory up to `/` are owned by root and writable by
/// no group or other.
fn root_chain(path: &std::path::Path) -> Result<(), String> {
    owned_chain(path, 0, std::path::Path::new("/"))
}

/// `path` and each directory up to and including `top` are owned by `uid`
/// and writable by no group or other.
fn owned_chain(path: &std::path::Path, uid: u32, top: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let mut at = Some(path);
    while let Some(p) = at {
        let meta = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if meta.uid() != uid || meta.mode() & 0o022 != 0 {
            return Err(format!("{} is not root's alone", p.display()));
        }
        if p == top {
            break;
        }
        at = p.parent();
    }
    Ok(())
}

/// Review C3: where an entry's bare program name is looked up: the
/// system's directories alone, never the person's `PATH` (a
/// `~/.local/bin/firefox` of anyone's making).
pub const SYSTEM_PATH: [&str; 10] = ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/usr/bin", "/sbin", "/bin", "/usr/local/games", "/usr/games", "/var/lib/flatpak/exports/bin", "/snap/bin"];

/// Review C3: programs that run what their arguments say (a shell, `env`,
/// a script interpreter): an entry that runs one with arguments is
/// started the ordinary way.
const INTERPRETERS: [&str; 20] = ["sh", "bash", "dash", "zsh", "fish", "ksh", "mksh", "csh", "tcsh", "busybox", "env", "python", "perl", "ruby", "node", "nodejs", "lua", "php", "tclsh", "wish"];

/// Is the program named `name` an interpreter (`python3`, `python3.12`,
/// `lua5.4` too)?
pub fn interpreter(name: &str) -> bool {
    INTERPRETERS.iter().any(|i| name.strip_prefix(i).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.')))
}

/// Review C3: `program` (an entry's `Exec` or `TryExec`) as an absolute
/// path to an executable only root can change: a bare name in
/// `path_dirs`, an absolute path as it is; a relative path never. The
/// path found (not its links resolved: a snap's name is its `argv[0]`).
pub fn resolve_program(program: &str, path_dirs: &[&str]) -> Result<std::path::PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let found = if program.starts_with('/') {
        std::path::PathBuf::from(program)
    } else if program.contains('/') || program.is_empty() {
        return Err(format!("{program:?}: not an absolute path"));
    } else {
        path_dirs.iter().map(|d| std::path::Path::new(d).join(program)).find(|p| p.is_file()).ok_or_else(|| format!("{program}: in no system directory"))?
    };
    if let Some(parent) = found.parent() {
        root_chain(parent)?;
    }
    let real = std::fs::canonicalize(&found).map_err(|e| format!("{}: {e}", found.display()))?;
    root_chain(&real)?;
    let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(format!("{}: not an executable file", real.display()));
    }
    Ok(found)
}

/// A desktop entry's `[Desktop Entry]` group, as far as starting it goes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub exec: Option<String>,
    pub try_exec: Option<String>,
    pub terminal: bool,
    pub hidden: bool,
    pub dbus_activatable: bool,
}

/// Parses `text`'s `[Desktop Entry]` group.
pub fn parse_entry(text: &str) -> Entry {
    let mut in_group = false;
    let mut entry = Entry::default();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            continue;
        }
        if !in_group {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "Exec" => entry.exec = Some(value.to_string()),
            "TryExec" => entry.try_exec = Some(value.to_string()),
            "Terminal" => entry.terminal = value == "true",
            "Hidden" => entry.hidden = value == "true",
            "DBusActivatable" => entry.dbus_activatable = value == "true",
            _ => {}
        }
    }
    entry
}

/// Review C3: the command the compositor starts for a desktop entry, or
/// why it starts none (the shell then starts the entry the ordinary way):
/// [`entry_argv`]'s, its program resolved in `path_dirs`
/// ([`resolve_program`]), `TryExec` honoured, never a D-Bus activatable
/// entry (the bus starts that one, not us) or an interpreter run with
/// arguments (`sh -c …`, `env …`, `python3 app.py`: what runs is not the
/// root-owned program checked).
pub fn entry_command(text: &str, path_dirs: &[&str]) -> Result<Vec<String>, String> {
    let entry = parse_entry(text);
    if entry.dbus_activatable {
        return Err("a D-Bus activatable entry".into());
    }
    if let Some(try_exec) = &entry.try_exec {
        resolve_program(try_exec, path_dirs).map_err(|why| format!("TryExec: {why}"))?;
    }
    let mut argv = entry_argv(text).ok_or("no command the compositor starts (none, a terminal's, hidden)")?;
    let program = resolve_program(&argv[0], path_dirs)?;
    let names = [Some(program.clone()), std::fs::canonicalize(&program).ok()];
    let runs_args = names.iter().flatten().filter_map(|p| p.file_name()).any(|n| interpreter(&n.to_string_lossy()));
    if runs_args && argv.len() > 1 {
        return Err(format!("{}: an interpreter with arguments", program.display()));
    }
    argv[0] = program.to_string_lossy().into_owned();
    Ok(argv)
}

/// #EDE-322 (PR C): the command line of a desktop entry's `[Desktop
/// Entry]` group: `Exec` split as the Desktop Entry Specification quotes
/// it, its field codes dropped (no file is handed over). `None` = no
/// `Exec`, a terminal entry (the shell starts those its own way) or one
/// that is hidden.
pub fn entry_argv(text: &str) -> Option<Vec<String>> {
    let Entry { exec, terminal, hidden, .. } = parse_entry(text);
    if terminal || hidden {
        return None;
    }
    let exec = exec?;
    // The value's own escapes (`\s`, `\\`) first, then the quoting.
    let exec = exec.replace("\\s", " ").replace("\\\\", "\\");
    let mut argv = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => word.extend(chars.next()),
            ' ' | '\t' if !quoted => {
                if any || !word.is_empty() {
                    argv.push(std::mem::take(&mut word));
                }
                any = false;
            }
            _ => word.push(c),
        }
    }
    if quoted {
        return None;
    }
    if any || !word.is_empty() {
        argv.push(word);
    }
    let argv: Vec<String> = argv
        .into_iter()
        .filter(|a| !(a.len() == 2 && a.starts_with('%') && a != "%%"))
        .map(|a| a.replace("%%", "%"))
        .collect();
    (!argv.is_empty()).then_some(argv)
}

impl Ede {
    /// #EDE-322 (PR C): `launch_entry`: the person picked the root-owned
    /// desktop entry `entry` in the shell's menu. The compositor starts it
    /// on a Wayland connection it made ([`crate::helpers::Kind::Launched`],
    /// `WAYLAND_SOCKET`), so its top or overlay layer may take the keyboard
    /// Exclusive; what it starts in turn connects the person's socket like
    /// any program. `token` = the shell's launch token, else a new one.
    pub fn launch_entry(&mut self, entry: &str, token: Option<&str>) -> Result<u32, ede_protocol::Failure> {
        use ede_protocol::{ErrorCode, Failure};
        let path = root_owned_entry(entry, &SYSTEM_ENTRY_DIRS).map_err(|why| {
            tracing::warn!("launch_entry refused: {why}");
            Failure::new(ErrorCode::Forbidden, &format!("only a root-owned system desktop entry: {why}"))
        })?;
        let text = std::fs::read_to_string(&path).map_err(|e| Failure::new(ErrorCode::NotFound, &e.to_string()))?;
        let argv = entry_command(&text, &SYSTEM_PATH).map_err(|why| {
            tracing::info!(entry = %path.display(), "launch_entry: started the ordinary way: {why}");
            Failure::new(ErrorCode::Invalid, &format!("the compositor does not start this entry: {why}"))
        })?;
        let pid = self.launch_made(&argv, token)?;
        tracing::info!(pid, entry = %path.display(), "a desktop entry started on a connection the compositor made");
        Ok(pid)
    }

    /// [`Self::launch_entry`]'s start of `argv`, once the entry passed.
    pub fn launch_made(&mut self, argv: &[String], token: Option<&str>) -> Result<u32, ede_protocol::Failure> {
        use ede_protocol::{ErrorCode, Failure};
        let token = match token {
            Some(t) => t.to_string(),
            None => self.mint_launch_token(),
        };
        let mut command = self.client_command(argv).ok_or_else(|| Failure::new(ErrorCode::Invalid, "an empty command"))?;
        // Review C3: the helpers' environment (no `LD_PRELOAD`, no loader
        // or driver paths of the person's; what was dropped is saved for
        // what it starts as the person), then the displays as every client
        // of ours gets them.
        let ours: Vec<(std::ffi::OsString, std::ffi::OsString)> = command.get_envs().filter_map(|(k, v)| v.map(|v| (k.to_owned(), v.to_owned()))).collect();
        let base = self.helpers.base_env.clone().unwrap_or_else(|| std::env::vars_os().collect());
        command.env_clear().envs(crate::helpers::pinned_env(base)).envs(ours);
        command.env("XDG_ACTIVATION_TOKEN", &token).env("DESKTOP_STARTUP_ID", &token);
        let (client, wayland_fd) = self.helper_wayland_client(crate::helpers::Kind::Launched).ok_or_else(|| Failure::new(ErrorCode::Unavailable, "no Wayland connection for it"))?;
        let started = ede_protocol::process::hand_over(&mut command, None, Some(wayland_fd)).and_then(|()| command.spawn());
        match started {
            Ok(child) => {
                let pid = child.id();
                if let Some(state) = client.get_data::<crate::state::ClientState>() {
                    state.helper_pid.store(pid, std::sync::atomic::Ordering::Relaxed);
                }
                // What it left behind may still hold its connection: that
                // is no longer the process of this number.
                self.reap_later(child, move || {
                    if let Some(state) = client.get_data::<crate::state::ClientState>() {
                        state.helper_pid.store(0, std::sync::atomic::Ordering::Relaxed);
                    }
                });
                Ok(pid)
            }
            Err(e) => {
                self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
                Err(Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", argv[0])))
            }
        }
    }
}

#[cfg(test)]
mod entry_tests {
    use super::*;

    #[test]
    fn exec_splits_and_drops_field_codes() {
        let entry = "[Desktop Entry]\nName=X\nExec=\"/opt/my app/run\" --flag %U --pct=100%% \"a \\\"q\\\"\"\n[Desktop Action new]\nExec=other\n";
        assert_eq!(entry_argv(entry).unwrap(), vec!["/opt/my app/run", "--flag", "--pct=100%", "a \"q\""]);
        assert_eq!(entry_argv("[Desktop Entry]\nExec=vim %F\nTerminal=true\n"), None);
        assert_eq!(entry_argv("[Desktop Entry]\nName=x\n"), None);
        assert_eq!(entry_argv("[Desktop Entry]\nExec=\"open\n"), None);
    }

    /// Review C3: the program is found in the system's directories alone and
    /// must be root's; TryExec is honoured; D-Bus activatable entries and
    /// interpreters with arguments are started the ordinary way.
    #[test]
    fn the_command_is_a_root_owned_program_run_as_it_is() {
        let sys = ["/usr/bin", "/bin"];
        assert_eq!(entry_command("[Desktop Entry]\nExec=true --x %U\n", &sys).unwrap(), vec!["/usr/bin/true", "--x"]);
        assert_eq!(entry_command("[Desktop Entry]\nExec=/usr/bin/true\n", &sys).unwrap(), vec!["/usr/bin/true"]);
        // A bare name is never looked up in the person's directories.
        let dir = std::env::temp_dir().join(format!("ede-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mine = dir.join("ede-test-app");
        std::fs::write(&mine, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&mine, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        assert!(entry_command("[Desktop Entry]\nExec=ede-test-app\n", &sys).unwrap_err().contains("in no system directory"));
        assert!(entry_command("[Desktop Entry]\nExec=ede-test-app\n", &[dir.to_str().unwrap()]).unwrap_err().contains("not root's alone"), "found, but the person's");
        assert!(entry_command(&format!("[Desktop Entry]\nExec={}\n", mine.display()), &sys).unwrap_err().contains("not root's alone"));
        assert!(entry_command("[Desktop Entry]\nExec=bin/true\n", &sys).unwrap_err().contains("not an absolute path"));
        std::fs::remove_dir_all(&dir).unwrap();
        // TryExec.
        assert!(entry_command("[Desktop Entry]\nTryExec=ede-no-such-program\nExec=true\n", &sys).unwrap_err().starts_with("TryExec"));
        assert!(entry_command("[Desktop Entry]\nTryExec=true\nExec=true\n", &sys).is_ok());
        // D-Bus activatable.
        assert!(entry_command("[Desktop Entry]\nDBusActivatable=true\nExec=true\n", &sys).unwrap_err().contains("D-Bus"));
        // Interpreters with arguments.
        assert!(entry_command("[Desktop Entry]\nExec=sh -c \"true\"\n", &sys).unwrap_err().contains("interpreter"));
        assert!(entry_command("[Desktop Entry]\nExec=env LD_PRELOAD=/tmp/x.so true\n", &sys).unwrap_err().contains("interpreter"));
        assert!(interpreter("python3") && interpreter("python3.12") && interpreter("lua5.4") && interpreter("env"));
        assert!(!interpreter("firefox") && !interpreter("shotwell") && !interpreter("envoy"));
    }

    /// #EDE-371: hermetic: a tree of its own, never the machine's real
    /// application directories. The owner check runs with this user as
    /// "root" up to the tree's top (a test cannot chown).
    #[test]
    fn only_root_owned_system_entries() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mode = |p: &std::path::Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        let top = std::env::temp_dir().join(format!("ede-entry-{}", std::process::id()));
        let apps = top.join("applications");
        let other = top.join("other");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let top = std::fs::canonicalize(&top).unwrap();
        let (apps, other) = (top.join("applications"), top.join("other"));
        for d in [&top, &apps, &other] {
            mode(d, 0o755);
        }
        let ok = apps.join("ok.desktop");
        let writable = apps.join("writable.desktop");
        let elsewhere = other.join("x.desktop");
        for (f, m) in [(&ok, 0o644), (&writable, 0o666), (&elsewhere, 0o644)] {
            std::fs::write(f, "[Desktop Entry]\nExec=true\n").unwrap();
            mode(f, m);
        }
        std::fs::write(apps.join("x.txt"), "").unwrap();
        let me = std::fs::metadata(&top).unwrap().uid();
        let not_me = if me == 0 { 1 } else { 0 };
        let a = apps.to_str().unwrap();
        // The owner's entry is accepted.
        assert_eq!(owned_entry(ok.to_str().unwrap(), &[a], me, &top).unwrap(), ok);
        // Another owner's is not, nor one anyone may write.
        assert!(owned_entry(ok.to_str().unwrap(), &[a], not_me, &top).unwrap_err().contains("not root's"));
        assert!(owned_entry(writable.to_str().unwrap(), &[a], me, &top).unwrap_err().contains("not root's"));
        // Nor one outside the application directories, nor a non-entry.
        assert!(owned_entry(elsewhere.to_str().unwrap(), &[a], me, &top).unwrap_err().contains("no system application directory"));
        assert!(owned_entry(apps.join("x.txt").to_str().unwrap(), &[a], me, &top).is_err());
        // The real check: a file of this user's (no test runs as root) is never root's.
        if me != 0 {
            assert!(root_owned_entry(ok.to_str().unwrap(), &[a]).unwrap_err().contains("not root's"));
        }
        std::fs::remove_dir_all(&top).unwrap();
    }
}
