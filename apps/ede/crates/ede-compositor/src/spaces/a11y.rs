//! #EDE-27: a space's accessibility bus, and the protected apps it must
//! never carry (the coarse rule).
//!
//! An agent reads the apps of its space through the space's accessibility
//! bus (AT-SPI). A protected app (a password manager, a polkit or keyring
//! prompt, `[protected] app_ids`: [`crate::protected::BUILTIN`]) must not
//! be readable there, however it was started. While a protected app is
//! present in a space, that space has NO accessibility bus:
//!
//! - the space's bus activates `org.a11y.Bus` through a service file of
//!   ours (`<space dir>/dbus-1/services`, ahead of the distribution's):
//!   `exponential-compositor a11y-bus <space dir>` ([`bus_main`]) starts
//!   the distribution's `at-spi-bus-launcher` only while the space's gate
//!   is open (no `a11y-closed` file);
//! - the gate closes when a protected app is launched (before it is
//!   spawned), connects to the space's socket (its process, or one it
//!   descends from, is listed: executable, command name, `argv[0]`,
//!   Flatpak app id), or names itself by a listed app id or X11 class;
//! - a closed gate stops the bus: every `at-spi-bus-launcher` of the space
//!   and what descends from it (the accessibility `dbus-daemon`, the
//!   registry) is killed, at once and again every second while it stays
//!   closed. `org.a11y.Status.IsEnabled` cannot be switched on then (its
//!   owner cannot start), and `space_accessibility` refuses;
//! - it opens again when no protected process, client or window is left.
//!   What started while it was closed has no tree: relaunch to read it.
//!
//! Second layers: a protected launch starts without the accessibility
//! switches and with [`GUARDED`] (a dead `AT_SPI_BUS_ADDRESS`, the
//! toolkits' off switches; `flatpak run --no-a11y-bus`); a caller cannot
//! set any of those names; a protected client whose environment names an
//! accessibility bus of its own is killed; the reader (epilot) refuses any
//! process the compositor did not vouch for.
//!
//! An app id alone (no listed process) is known only once its window says
//! it: until then the app had the bus. Such a match is logged once per
//! process. Like the rest of `protected.rs` in spaces this is
//! accident-grade: a hostile process of the same user can start its own
//! bus; containment is #EDE-145's.

use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use ede_protocol::{process, SpaceId, SpaceProcess};
use smithay::reexports::rustix::process::{kill_process, Pid, Signal};

use crate::{desk::DeskId, state::Ede};

/// A bus address nothing listens on.
pub const NO_BUS: &str = "unix:path=/nonexistent/exponential-no-accessibility";
/// What a protected launch starts with: no bus to find, every toolkit's
/// bridge off. (Qt's `QT_LINUX_ACCESSIBILITY_ALWAYS_ON` switches it on
/// whatever its value, so it is left out, never set to 0.)
pub const GUARDED: [(&str, &str); 4] = [("AT_SPI_BUS_ADDRESS", NO_BUS), ("NO_AT_BRIDGE", "1"), ("GTK_A11Y", "none"), ("QT_ACCESSIBILITY", "0")];
/// The file whose presence closes a space's gate.
pub const CLOSED: &str = "a11y-closed";
/// The executable that serves `org.a11y.Bus`.
const LAUNCHER: &str = "at-spi-bus-launcher";

/// Whether `id` is on the protected list (case-insensitive).
pub fn listed(extra: &[String], id: &str) -> bool {
    !id.is_empty() && crate::protected::BUILTIN.iter().copied().chain(extra.iter().map(String::as_str)).any(|p| p.eq_ignore_ascii_case(id))
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `flatpak run [options] <app id> …`: the app id.
fn flatpak_app(argv: &[String]) -> Option<&str> {
    if base(argv.first()?) != "flatpak" {
        return None;
    }
    let run = argv.iter().position(|arg| arg == "run")?;
    argv[run + 1..].iter().map(String::as_str).find(|arg| !arg.starts_with('-'))
}

/// A launch of a protected app: any word of its argv names one (its
/// program, `env keepassxc`, a shell's `-c "… keepassxc …"`, an argument
/// a wrapper runs), or the Flatpak it runs. Words are split at white
/// space and shell punctuation, each read by its basename. A wrapper
/// script that names the app inside itself is the connect's and the
/// process scan's to find.
pub fn argv_protected(argv: &[String], extra: &[String]) -> bool {
    let word = |w: &str| listed(extra, base(w));
    argv.iter().any(|token| token.split(|c: char| c.is_whitespace() || ";&|()<>'\"`=".contains(c)).any(word)) || flatpak_app(argv).is_some_and(|app| listed(extra, app))
}

/// A protected launch's argv: `flatpak run` gets no accessibility bus.
pub fn guarded_argv(mut argv: Vec<String>) -> Vec<String> {
    if flatpak_app(&argv).is_some() {
        if let Some(run) = argv.iter().position(|arg| arg == "run") {
            if !argv.iter().any(|arg| arg == "--no-a11y-bus") {
                argv.insert(run + 1, "--no-a11y-bus".into());
            }
        }
    }
    argv
}

/// A process's own names: its executable, its command name, its
/// `argv[0]`, its Flatpak app id. `Err` = it is there but could not be
/// read (fails closed); `Ok(None)` = it is gone.
fn names_of(pid: u32) -> Result<Option<Vec<String>>, ()> {
    let proc = PathBuf::from(format!("/proc/{pid}"));
    if !alive(pid) {
        return Ok(None);
    }
    let mut names = Vec::new();
    match std::fs::read_link(proc.join("exe")) {
        Ok(exe) => names.extend(exe.file_name().map(|n| n.to_string_lossy().trim_end_matches(" (deleted)").to_string())),
        Err(_) if !alive(pid) => return Ok(None),
        // Ours and not readable (a password manager makes itself
        // undumpable): protected. Another user's is not ours to name.
        Err(_) if ours(&proc) => return Err(()),
        Err(_) => {}
    }
    if let Ok(comm) = std::fs::read_to_string(proc.join("comm")) {
        names.push(comm.trim_end().to_string());
    }
    if let Ok(cmdline) = std::fs::read(proc.join("cmdline")) {
        if let Some(first) = cmdline.split(|b| *b == 0).next().and_then(|a| std::str::from_utf8(a).ok()) {
            names.push(base(first).to_string());
        }
    }
    if let Ok(info) = std::fs::read_to_string(proc.join("root/.flatpak-info")) {
        names.extend(flatpak_info_app(&info).map(str::to_string));
    }
    Ok(Some(names))
}

fn ours(proc: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(proc).is_ok_and(|meta| meta.uid() == smithay::reexports::rustix::process::getuid().as_raw())
}

/// `[Application] name=<app id>` of a `.flatpak-info`.
pub fn flatpak_info_app(info: &str) -> Option<&str> {
    let mut section = "";
    for line in info.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section == "[Application]" {
            if let Some(name) = line.strip_prefix("name=") {
                return Some(name.trim());
            }
        }
    }
    None
}

/// Whether `pid` or a process it descends from is a protected app;
/// a process that cannot be read counts as one. `None` = it is gone.
pub fn process_protected(pid: u32, extra: &[String]) -> Option<bool> {
    let lineage: Vec<u32> = process::lineage(pid).iter().map(|stat| stat.pid).collect();
    if lineage.is_empty() || !alive(pid) {
        return None;
    }
    Some(protected_line(&lineage, std::process::id(), |pid| names_of(pid).map(|names| names.is_some_and(|names| names.iter().any(|name| listed(extra, name))))))
}

/// Whether a process of `lineage` (it first, then what it descends from)
/// is protected (`own`: listed; `Err` = ours and unreadable), up to the
/// compositor `me`: what that descends from is the person's session. An
/// unreadable process counts as protected when it is the process itself
/// or below the compositor; above an orphan (its parent died, a subreaper
/// such as the person's user manager took it) only listed names count:
/// a user manager is unreadable and protects nothing.
pub fn protected_line(lineage: &[u32], me: u32, own: impl Fn(u32) -> Result<bool, ()>) -> bool {
    let ours = lineage.contains(&me);
    lineage.iter().enumerate().take_while(|(_, pid)| **pid != me).any(|(i, pid)| match own(*pid) {
        Ok(listed) => listed,
        Err(()) => i == 0 || ours,
    })
}

/// Whether a space client (its process `pid`) holds the gate closed.
/// A client without credentials (pid 0) fails closed.
pub fn client_protected(pid: u32, extra: &[String]) -> bool {
    pid == 0 || process_protected(pid, extra) == Some(true)
}

/// Whether `pid`'s environment names an accessibility bus of its own: a
/// protected client with one is killed. Only the name is read for the log.
pub fn forces_on(pid: u32) -> bool {
    process::environment(pid, &["AT_SPI_BUS_ADDRESS"]).iter().any(|(_, value)| value != NO_BUS)
}

/// A space's gate ([`CLOSED`]): the processes, clients and windows that
/// hold it closed are looked for again every second.
#[derive(Default)]
pub(crate) struct Gate {
    pub(crate) closed: bool,
    /// The processes that closed it (a protected launch, a client).
    holders: Vec<u32>,
    /// The processes an app-id-only match was logged for.
    logged: HashSet<u32>,
}

/// The service file that makes the space's bus ask us for `org.a11y.Bus`.
pub fn service_file(exe: &Path, dir: &Path) -> String {
    format!("[D-BUS Service]\nName=org.a11y.Bus\nExec={} a11y-bus {}\n", exe.display(), dir.display())
}

/// Writes space `dir`'s `org.a11y.Bus` service file (its bus reads it at
/// its start).
pub(crate) fn write_service(dir: &Path) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let services = dir.join("dbus-1/services");
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(&services)?;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(services.join("org.a11y.Bus.service"))?;
    std::io::Write::write_all(&mut file, service_file(&exe, dir).as_bytes())
}

/// The distribution's `org.a11y.Bus` command, from the first
/// `dbus-1/services/org.a11y.Bus.service` of `XDG_DATA_DIRS`.
pub fn system_launcher(data_dirs: &str) -> Option<Vec<String>> {
    let dirs = if data_dirs.is_empty() { "/usr/local/share:/usr/share" } else { data_dirs };
    dirs.split(':').filter(|d| !d.is_empty()).find_map(|d| {
        let text = std::fs::read_to_string(Path::new(d).join("dbus-1/services/org.a11y.Bus.service")).ok()?;
        let exec = text.lines().find_map(|line| line.trim().strip_prefix("Exec="))?;
        let argv: Vec<String> = exec.split_whitespace().map(str::to_string).collect();
        (!argv.is_empty()).then_some(argv)
    })
}

/// `exponential-compositor a11y-bus <space dir>`: what the space's bus
/// activates for `org.a11y.Bus`. Exits 1 while the space's gate is closed;
/// else becomes the distribution's launcher.
pub fn bus_main(mut args: impl Iterator<Item = String>) -> ! {
    use std::os::unix::process::CommandExt;
    let Some(dir) = args.next().map(PathBuf::from) else { std::process::exit(2) };
    if !dir.is_dir() || dir.join(CLOSED).exists() {
        super::slice::say("a11y-bus", "a protected app is present in this space: no accessibility bus");
        std::process::exit(1);
    }
    let Some(argv) = system_launcher(&std::env::var("XDG_DATA_DIRS").unwrap_or_default()) else {
        super::slice::say("a11y-bus", "no org.a11y.Bus here (AT-SPI not installed?)");
        std::process::exit(1)
    };
    let e = std::process::Command::new(&argv[0]).args(&argv[1..]).exec();
    super::slice::say("a11y-bus", &format!("{}: {e}", argv[0]));
    std::process::exit(1)
}

/// `pid` runs: there, and no zombie (one a subreaper never reaps
/// would hold a gate closed for good).
fn alive(pid: u32) -> bool {
    pid != 0 && std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit_once(')').is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X'])))
}

/// The processes of `stats` that are or descend from one of `roots`.
pub(crate) fn below(stats: &HashMap<u32, process::Stat>, roots: &HashSet<u32>) -> Vec<u32> {
    let mut found: Vec<u32> = Vec::new();
    for &pid in stats.keys() {
        let mut next = pid;
        for _ in 0..process::MAX_LINEAGE {
            if roots.contains(&next) {
                found.push(pid);
                break;
            }
            match stats.get(&next) {
                Some(stat) if stat.ppid > 1 && stat.ppid != next => next = stat.ppid,
                _ => break,
            }
        }
    }
    found
}

fn space_id(desk: DeskId) -> Option<SpaceId> {
    SpaceId::new(&format!("space-{}", desk.number())).ok()
}

impl Ede {
    /// Closes space `desk`'s gate for `holder` (a process; `None` = the
    /// launch about to start) and stops its accessibility bus.
    pub(crate) fn space_a11y_close(&mut self, desk: DeskId, holder: Option<u32>, why: &str) {
        let Some(space) = self.spaces.get_mut(desk) else { return };
        if let Some(pid) = holder {
            if !space.a11y.holders.contains(&pid) {
                space.a11y.holders.push(pid);
            }
        }
        if !space.a11y.closed {
            space.a11y.closed = true;
            tracing::info!("{}: {why}: it has no accessibility bus while that app is there", space.id.as_str());
        }
        let file = space.dir.join(CLOSED);
        if let Err(e) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file) {
            tracing::warn!("{}: {e}", file.display());
        }
        self.space_a11y_stop(desk);
    }

    /// Kills space `desk`'s accessibility bus: its launchers (and what the
    /// bus activates on our behalf before it becomes one) and all below.
    fn space_a11y_stop(&self, desk: DeskId) {
        let (Some(space), Some(id)) = (self.spaces.get(desk), space_id(desk)) else { return };
        let dir = space.dir.to_string_lossy().into_owned();
        let stats: HashMap<u32, process::Stat> = super::members::this_users_processes().into_iter().filter_map(|pid| Some((pid, process::stat(pid)?))).collect();
        let roots: HashSet<u32> = stats
            .keys()
            .copied()
            .filter(|&pid| {
                let ours = std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|cmdline| {
                    let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
                    args.get(1) == Some(&&b"a11y-bus"[..]) && args.get(2) == Some(&dir.as_bytes())
                });
                let launcher = || std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| exe.file_name().is_some_and(|n| n == LAUNCHER)) && self.space_of_process(pid).is_some_and(|p| p.space == id);
                // The accessibility bus itself, by its configuration: also
                // one its launcher started after the last scan.
                let bus = || std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|cmdline| cmdline.split(|b| *b == 0).any(|arg| arg.starts_with(b"--config-file=") && arg.ends_with(b"at-spi2/accessibility.conf"))) && self.space_of_process(pid).is_some_and(|p| p.space == id);
                ours || launcher() || bus()
            })
            .collect();
        if roots.is_empty() {
            return;
        }
        for pid in below(&stats, &roots) {
            if let Some(pid) = Pid::from_raw(pid as i32) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
    }

    /// A launch into space `desk`: a protected one closes the gate before
    /// it is spawned, and starts guarded ([`GUARDED`], [`guarded_argv`]).
    pub(crate) fn space_a11y_launch(&mut self, desk: DeskId, argv: &[String]) -> bool {
        let protected = argv_protected(argv, &self.config.protected.app_ids);
        if protected {
            self.space_a11y_close(desk, None, "a protected app is launched");
        }
        protected
    }

    /// A client connected to space `desk`'s socket.
    pub(crate) fn space_a11y_client(&mut self, desk: DeskId, pid: u32) {
        // Gone already: nothing to read, nothing to hold.
        if !client_protected(pid, &self.config.protected.app_ids) {
            return;
        }
        if pid != 0 && forces_on(pid) {
            // The reason, never the environment's contents.
            tracing::warn!("space client {pid}: a protected app whose environment names an accessibility bus of its own: killed");
            if let Some(p) = Pid::from_raw(pid as i32) {
                let _ = kill_process(p, Signal::KILL);
            }
        }
        self.space_a11y_close(desk, Some(pid).filter(|pid| *pid != 0), "a protected app connected");
    }

    /// A window of a space named itself (`app_id`, an X11 class): a listed
    /// one closes the gate while it is there.
    pub(crate) fn space_a11y_named(&mut self, desk: DeskId, pid: Option<u32>, names: &[String]) {
        if !names.iter().any(|name| listed(&self.config.protected.app_ids, name)) {
            return;
        }
        let by_process = pid.and_then(|pid| process_protected(pid, &self.config.protected.app_ids)) == Some(true);
        let first = self.spaces.get_mut(desk).is_some_and(|space| pid.is_none_or(|pid| space.a11y.logged.insert(pid)));
        if !by_process && first {
            tracing::info!("space window of process {pid:?}: protected by its app id alone; it had the accessibility bus until it named itself");
        }
        self.space_a11y_close(desk, pid, "a protected window opened");
    }

    /// `app_id_changed` of a toplevel: if it is a space client's.
    pub(crate) fn space_a11y_toplevel(&mut self, surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface) {
        use smithay::reexports::wayland_server::Resource;
        let Ok(client) = self.display_handle.get_client(surface.id()) else { return };
        let Some(desk) = self.spaces.iter().find(|s| s.clients.contains(&client)).map(|s| s.desk.id) else { return };
        let app_id = smithay::wayland::compositor::with_states(surface, |s| s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone()));
        let pid = Some(crate::state::client_pid(&self.display_handle, &client)).filter(|pid| *pid != 0);
        self.space_a11y_named(desk, pid, &app_id.into_iter().collect::<Vec<_>>());
    }

    /// An X11 window of space `desk` maps: its class and instance.
    #[cfg(feature = "xwayland")]
    pub(crate) fn space_a11y_x11(&mut self, desk: DeskId, surface: &smithay::xwayland::X11Surface) {
        self.space_a11y_named(desk, surface.pid(), &[surface.class(), surface.instance()]);
    }

    /// Once a second: a gate closes for a protected process, client or
    /// window of its space found since (a tray app with no window, an X11
    /// app before its map, what a launch left behind); a closed one kills
    /// its bus again, or opens when none of them is left. One
    /// classification with the reader's ([`Ede::space_processes`]).
    pub(crate) fn space_a11y_tick(&mut self) {
        let desks: Vec<DeskId> = self.spaces.iter().map(|space| space.desk.id).collect();
        for desk in desks {
            let Some(space) = self.spaces.get(desk) else { continue };
            // No bus yet and none closed: nothing to guard.
            if !space.session.started() && !space.a11y.closed {
                continue;
            }
            let protected_window = space.desk.space.elements().find(|w| self.is_protected_window(w)).map(|w| crate::protected::window_pid(self, w));
            if let Some(pid) = protected_window {
                self.space_a11y_close(desk, pid, "a protected window is open");
                continue;
            }
            if let Some(process) = self.space_processes_with(desk, false).into_iter().find(|p| p.protected) {
                self.space_a11y_close(desk, Some(process.pid), "a protected process is in it");
                continue;
            }
            let Some(space) = self.spaces.get(desk) else { continue };
            if !space.a11y.closed {
                continue;
            }
            let extra = self.config.protected.app_ids.clone();
            let backend = self.display_handle.backend_handle();
            let clients: Vec<u32> = space.clients.iter().filter(|c| backend.get_client_data(c.id()).is_ok()).map(|c| c.get_credentials(&self.display_handle).map_or(0, |c| c.pid as u32)).collect();
            let protected_clients: Vec<u32> = clients.into_iter().filter(|pid| client_protected(*pid, &extra)).collect();
            let space = self.spaces.get_mut(desk).expect("there a moment ago");
            space.a11y.holders.retain(|pid| alive(*pid));
            if space.a11y.holders.is_empty() && protected_clients.is_empty() {
                space.a11y.closed = false;
                space.a11y.logged.clear();
                let _ = std::fs::remove_file(space.dir.join(CLOSED));
                tracing::info!("{}: no protected app is left: its accessibility bus starts again with the next app that asks", space.id.as_str());
            } else {
                tracing::debug!("{}: still closed: holders {:?}, protected clients {protected_clients:?}", space.id.as_str(), space.a11y.holders);
                self.space_a11y_stop(desk);
            }
        }
    }

    /// Every process of space `desk` now, classified for the reader: a
    /// protected app, one descending from one, one with a protected window,
    /// or one that cannot be read is protected.
    pub(crate) fn space_processes(&self, desk: DeskId) -> Vec<SpaceProcess> {
        self.space_processes_with(desk, true)
    }

    /// [`Ede::space_processes`]; without `environment` (the tick's, once a
    /// second on the compositor's thread) no process's environment is
    /// read: one `/proc` listing and one `stat` per process of this user
    /// (a few hundred: about a millisecond), a `cgroup` per process only
    /// where spaces have slices, and the names of the space's own
    /// processes. What its launches, its bus (and what that activates)
    /// and its clients started is found by lineage; the reader's call also
    /// reads environments (an orphan a subreaper took).
    pub(crate) fn space_processes_with(&self, desk: DeskId, environment: bool) -> Vec<SpaceProcess> {
        let Some(id) = space_id(desk) else { return Vec::new() };
        let Some(space) = self.spaces.get(desk) else { return Vec::new() };
        let extra = &self.config.protected.app_ids;
        let stats: HashMap<u32, process::Stat> = super::members::this_users_processes().into_iter().filter_map(|pid| Some((pid, process::stat(pid)?))).collect();
        let launches: HashMap<u32, SpaceId> = self.spaces.launches.iter().filter(|l| l.desk() == desk).map(|l| l.pid()).chain(space.session.pid()).map(|pid| (pid, id.clone())).collect();
        let root = self.spaces.dir.clone();
        let tied = super::members::tied_to(&stats, &launches, |pid| if environment { root.as_deref().and_then(|root| process::space_in_environment(pid, root)) } else { None });
        let compositor = self.spaces.units.as_ref().map(|units| units.compositor);
        let clients: HashSet<u32> = space.clients.iter().filter_map(|c| c.get_credentials(&self.display_handle).ok()).map(|c| c.pid as u32).collect();
        let windows: HashSet<u32> = space.desk.space.elements().filter(|w| self.is_protected_window(w)).filter_map(|w| crate::protected::window_pid(self, w)).collect();
        let me = std::process::id();
        let protected = |pid: u32| -> bool {
            let mut lineage = vec![pid];
            while let Some(stat) = stats.get(lineage.last().expect("one at least")) {
                if stat.ppid <= 1 || lineage.contains(&stat.ppid) || lineage.len() >= process::MAX_LINEAGE {
                    break;
                }
                lineage.push(stat.ppid);
            }
            protected_line(&lineage, me, |pid| if windows.contains(&pid) { Ok(true) } else { names_of(pid).map(|names| names.is_some_and(|names| names.iter().any(|name| listed(extra, name)))) })
        };
        let mut members: Vec<u32> = stats
            .keys()
            .copied()
            .filter(|pid| {
                tied.get(pid).is_some_and(|t| t.as_ref() == Some(&id))
                    || clients.contains(pid)
                    || compositor.is_some() && process::space_by_cgroup(*pid).is_some_and(|(c, space, _)| Some(c) == compositor && space == id)
            })
            .collect();
        members.sort_unstable();
        members.into_iter().map(|pid| SpaceProcess { pid, protected: protected(pid) }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn a_protected_launch_is_known_by_its_program_or_its_flatpak() {
        let extra = vec!["com.example.Bank".to_string()];
        assert!(argv_protected(&argv(&["/usr/bin/keepassxc"]), &[]));
        assert!(argv_protected(&argv(&["KeePassXC", "--version"]), &[]));
        assert!(argv_protected(&argv(&["flatpak", "run", "--branch=stable", "org.keepassxc.KeePassXC"]), &[]));
        assert!(argv_protected(&argv(&["/usr/bin/flatpak", "run", "com.example.Bank"]), &extra));
        assert!(!argv_protected(&argv(&["flatpak", "run", "org.gnome.Calculator"]), &[]));
        // Every token, and the words of a shell's `-c` string: the gate
        // closes before such a start, not at its connect.
        assert!(argv_protected(&argv(&["sh", "-c", "keepassxc"]), &[]));
        assert!(argv_protected(&argv(&["env", "LANG=C", "/usr/bin/keepassxc"]), &[]));
        assert!(argv_protected(&argv(&["bash", "-lc", "cd /tmp && exec '/opt/kp/keepassxc' --minimized; true"]), &[]));
        assert!(argv_protected(&argv(&["sh", "-c", "\"$0\" \"$@\"", "/usr/bin/KeePassXC"]), &[]));
        assert!(!argv_protected(&argv(&["sh", "-c", "echo keepass; xc"]), &[]));
        assert_eq!(guarded_argv(argv(&["flatpak", "run", "org.keepassxc.KeePassXC"])), argv(&["flatpak", "run", "--no-a11y-bus", "org.keepassxc.KeePassXC"]));
        assert_eq!(guarded_argv(argv(&["keepassxc"])), argv(&["keepassxc"]));
        assert!(!listed(&[], ""));
    }

    #[test]
    fn an_unreadable_process_protects_below_the_compositor_only() {
        let unreadable = |pid: u32| if pid == 7 { Err(()) } else { Ok(pid == 5) };
        assert!(protected_line(&[7, 3, 1000], 1000, unreadable), "itself");
        assert!(protected_line(&[3, 7, 1000], 1000, unreadable), "an ancestor below the compositor");
        assert!(!protected_line(&[3, 7], 1000, unreadable), "an orphan's user manager protects nothing");
        assert!(protected_line(&[3, 5, 7], 1000, unreadable), "a listed ancestor does");
        assert!(!protected_line(&[3, 1000, 7, 5], 1000, unreadable), "nothing above the compositor counts");
    }

    #[test]
    fn a_client_without_credentials_is_protected() {
        assert!(client_protected(0, &[]), "pid 0: fails closed");
        assert!(!client_protected(std::process::id(), &[]) || process_protected(std::process::id(), &[]) == Some(true));
        assert!(!client_protected(u32::MAX - 1, &[]), "gone: nothing to hold");
    }

    #[test]
    fn a_flatpak_names_its_app_in_its_info() {
        let info = "[Instance]\nname=nope\n[Application]\nname=org.keepassxc.KeePassXC\nruntime=runtime/org.kde.Platform\n";
        assert_eq!(flatpak_info_app(info), Some("org.keepassxc.KeePassXC"));
        assert_eq!(flatpak_info_app("[Runtime]\nname=org.kde.Platform\n"), None);
    }

    #[test]
    fn the_bus_asks_us_and_we_ask_the_distribution() {
        let text = service_file(Path::new("/usr/bin/exponential-compositor"), Path::new("/run/user/1/exponential-desktop/spaces/space-2"));
        assert!(text.contains("Name=org.a11y.Bus\n"));
        assert!(text.contains("Exec=/usr/bin/exponential-compositor a11y-bus /run/user/1/exponential-desktop/spaces/space-2\n"));
        let dir = tempfile::tempdir().unwrap();
        let services = dir.path().join("dbus-1/services");
        std::fs::create_dir_all(&services).unwrap();
        std::fs::write(services.join("org.a11y.Bus.service"), "[D-BUS Service]\nName=org.a11y.Bus\nExec=/usr/libexec/at-spi-bus-launcher --launch-immediately\nSystemdService=at-spi-dbus-bus.service\n").unwrap();
        let dirs = format!("/nonexistent:{}", dir.path().display());
        assert_eq!(system_launcher(&dirs), Some(argv(&["/usr/libexec/at-spi-bus-launcher", "--launch-immediately"])));
        assert_eq!(system_launcher("/nonexistent"), None);
    }

    #[test]
    fn what_descends_from_a_launcher_is_found() {
        let stat = |pid, ppid| (pid, process::Stat { pid, ppid, pgid: pid });
        let stats: HashMap<u32, process::Stat> = [stat(10, 1), stat(11, 10), stat(12, 11), stat(13, 12), stat(20, 10), stat(30, 1)].into_iter().collect();
        let mut found = below(&stats, &[11].into_iter().collect());
        found.sort_unstable();
        assert_eq!(found, vec![11, 12, 13]);
    }

    #[test]
    fn a_process_and_its_lineage_up_to_us_are_read() {
        // A child of ours: its lineage stops here (what this process
        // descends from is the person's session).
        let mut child = std::process::Command::new("sleep").arg("30").env("AT_SPI_BUS_ADDRESS", "unix:path=/elsewhere").spawn().unwrap();
        let pid = child.id();
        // #AOS-58: `spawn` can return while the exec still sets the process
        // up: its environment reads as empty until that is done (nothing the
        // compositor reads: a client has connected by then).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|comm| comm.trim() == "sleep") || std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|env| env.is_empty()) {
            assert!(std::time::Instant::now() < deadline, "the sleep never exec'd");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let names = names_of(pid).unwrap().unwrap();
        assert!(names.iter().any(|n| n == "sleep"), "{names:?}");
        assert_eq!(process_protected(pid, &[]), Some(false));
        assert_eq!(process_protected(pid, &["SLEEP".into()]), Some(true), "a listed executable");
        assert!(forces_on(pid), "a bus of its own");
        child.kill().unwrap();
        for _ in 0..200 {
            if !alive(pid) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // A zombie is gone, not an unreadable (protected) process.
        assert_eq!(process_protected(pid, &[]), None);
        child.wait().unwrap();
        assert_eq!(process_protected(pid, &[]), None);
    }
}
