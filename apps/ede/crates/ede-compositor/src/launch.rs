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
        if let Some(child) = self.spawn_with_env(argv, &[("XDG_ACTIVATION_TOKEN", &token), ("DESKTOP_STARTUP_ID", &token)]) {
            drop(child);
        }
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
        let mapped = self.desk.space.elements().find(|w| w.wl_surface().is_some_and(|s| *s == surface)).cloned();
        if let Some(window) = mapped {
            self.focus(DeskId::PERSON, Some(window));
        } else if let Some(window) = self.desk.unmapped.iter().find(|w| w.wl_surface().is_some_and(|s| *s == surface)) {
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
    use std::os::unix::fs::MetadataExt;
    if !path.ends_with(".desktop") {
        return Err("not a desktop entry".into());
    }
    let real = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let within = dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()).any(|d| real.starts_with(&d));
    if !within {
        return Err(format!("{} is in no system application directory", real.display()));
    }
    let mut at = Some(real.as_path());
    while let Some(p) = at {
        let meta = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(format!("{} is not root's alone", p.display()));
        }
        at = p.parent();
    }
    let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    Ok(real)
}

/// #EDE-322 (PR C): the command line of a desktop entry's `[Desktop
/// Entry]` group: `Exec` split as the Desktop Entry Specification quotes
/// it, its field codes dropped (no file is handed over). `None` = no
/// `Exec`, a terminal entry (the shell starts those its own way) or one
/// that is hidden.
pub fn entry_argv(text: &str) -> Option<Vec<String>> {
    let mut in_group = false;
    let (mut exec, mut terminal, mut hidden) = (None, false, false);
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
        match key.trim() {
            "Exec" => exec = Some(value.trim().to_string()),
            "Terminal" => terminal = value.trim() == "true",
            "Hidden" => hidden = value.trim() == "true",
            _ => {}
        }
    }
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
        let argv = entry_argv(&text).ok_or_else(|| Failure::new(ErrorCode::Invalid, "the entry has no command the compositor starts (none, a terminal's, hidden)"))?;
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
        command.env("XDG_ACTIVATION_TOKEN", &token).env("DESKTOP_STARTUP_ID", &token);
        let (client, wayland_fd) = self.helper_wayland_client(crate::helpers::Kind::Launched).ok_or_else(|| Failure::new(ErrorCode::Unavailable, "no Wayland connection for it"))?;
        let started = ede_protocol::process::hand_over(&mut command, None, Some(wayland_fd)).and_then(|()| command.spawn());
        match started {
            Ok(child) => {
                let pid = child.id();
                if let Some(state) = client.get_data::<crate::state::ClientState>() {
                    state.helper_pid.store(pid, std::sync::atomic::Ordering::Relaxed);
                }
                drop(child);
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

    #[test]
    fn only_root_owned_system_entries() {
        // A file of this user's (no test runs as root) in a temporary dir.
        let dir = std::env::temp_dir().join(format!("ede-entry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.desktop");
        std::fs::write(&file, "[Desktop Entry]\nExec=true\n").unwrap();
        let d = dir.to_str().unwrap();
        assert!(root_owned_entry(file.to_str().unwrap(), &[d]).unwrap_err().contains("not root's"));
        assert!(root_owned_entry(file.to_str().unwrap(), &["/usr/share/applications"]).unwrap_err().contains("no system application directory"));
        assert!(root_owned_entry(dir.join("x.txt").to_str().unwrap(), &[d]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        // A system entry this machine has (root's), when it has one.
        if let Some(found) = std::fs::read_dir("/usr/share/applications").ok().and_then(|mut r| r.find_map(|e| e.ok().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "desktop") && !p.is_symlink()))) {
            assert!(root_owned_entry(found.to_str().unwrap(), &SYSTEM_ENTRY_DIRS).is_ok(), "{}", found.display());
        }
    }
}
