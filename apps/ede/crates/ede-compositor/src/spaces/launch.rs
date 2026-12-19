//! #EDE-126: launch into a space. The compositor starts the program, so
//! what was launched ends with its space also after its launcher crashed,
//! and the compositor alone decides the environment
//! ([`Ede::space_command`]): the space's socket and runtime directory,
//! a profile of the space's own, never the person's displays, session bus
//! or token.
//!
//! #EDE-138: with a systemd user manager a launch runs in a scope of its
//! space's own slice ([`super::slice`]): under the person's limits, out
//! of their login session scope, and ended with the space also when it
//! started a session of its own.
//!
//! What a launch is NOT: contained. It runs as the person's user with
//! their `HOME`; without a user manager a process that starts a session
//! of its own outlives the group kill. Grants, filters and slices guard
//! against accidents, not against a hostile holder of a space token.

use std::{
    collections::BTreeMap,
    io::{Seek, Write},
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use ede_protocol::{ErrorCode, Failure, Launched};
use smithay::reexports::rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    fd::OwnedFd,
    process::{kill_process_group, pidfd_open, pidfd_send_signal, set_parent_process_death_signal, Pid, PidfdFlags, Signal},
};

use super::Spaces;
use crate::{desk::DeskId, state::Ede};

/// What all spaces together may have running where launches do not run in
/// systemd scopes; where they do, one space may have `[spaces] launches`
/// (#EDE-138).
pub const MAX_LAUNCHED: usize = 32;
/// After a space closed its processes get this long to end by themselves.
const TERM_GRACE: Duration = Duration::from_secs(2);
/// The person's session: never in a launch's environment, and refused in a
/// caller's `env`.
const DROPPED: [&str; 6] = ["DISPLAY", "WAYLAND_SOCKET", "XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID", "DBUS_SESSION_BUS_ADDRESS", "EDE_TOKEN"];
/// The compositor's to set: with [`DROPPED`], refused in a caller's `env`.
/// #EDE-27: also accessibility's switches, on and off ([`super::a11y::GUARDED`]).
const SET: [&str; 12] = [
    "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "TMUX_TMPDIR", "SCREENDIR", "GNUPGHOME", "XAUTHORITY", ACCESSIBILITY[0].0, ACCESSIBILITY[1].0,
    super::a11y::GUARDED[0].0, super::a11y::GUARDED[1].0, super::a11y::GUARDED[2].0, super::a11y::GUARDED[3].0,
];
/// #EDE-27: accessibility is on in a space before anything starts there
/// (measured on Mint: Qt 6.4, Chromium and Electron build no tree unless
/// it is on at their launch; GTK always does). With
/// `org.a11y.Status.IsEnabled` on the space's bus, set by every launch's
/// first stage ([`accessibility_on`]).
pub const ACCESSIBILITY: [(&str, &str); 2] = [("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1"), ("ACCESSIBILITY_ENABLED", "1")];
/// How long a launch's first stage waits for its space's bus to listen
/// (where there is no user manager, [`super::session::plain_dbus_config`]).
pub const ACCESSIBILITY_WAIT_TICKS: u32 = 250;

/// App-wrappers.md 17.2.2 (#494 re-review 5): the search paths a service
/// space's app gets, the system's whatever the person's are.
pub const SERVICE_SEARCH_PATHS: [(&str, &str); 2] = [("XDG_DATA_DIRS", "/usr/local/share:/usr/share"), ("XDG_CONFIG_DIRS", "/etc/xdg")];
/// What a service space's app never gets of the compositor's environment.
pub const SERVICE_DROPPED: [&str; 3] = ["XDG_DATA_DIRS", "XDG_CONFIG_DIRS", "XCURSOR_PATH"];
/// Refused in a caller's `env`, never the compositor's either ([`KEPT`]):
/// what would take a space's program into the person's profile or
/// installation. Firefox (and its forks) read their restart variables
/// `XRE_PROFILE_PATH` and `XRE_PROFILE_LOCAL_PATH` AHEAD of `--profile`
/// (#EDE-187); `FLATPAK_USER_DIR` would be the person's own Flatpak
/// installation, which the space would write into (#EDE-158).
const PERSONS: [(&str, &str); 3] = [
    ("XRE_PROFILE_PATH", "Firefox's restart variable: it picks the profile ahead of --profile, so a launch never sets it"),
    ("XRE_PROFILE_LOCAL_PATH", "Firefox's restart variable: it picks the profile ahead of --profile, so a launch never sets it"),
    ("FLATPAK_USER_DIR", "the person's own Flatpak installation: a space has the system-wide Flatpaks only"),
];
/// What a launch takes of the compositor's environment (#EDE-138): who
/// the person is, their language, where programs and their files are, the
/// desktop's name and the toolkits' hints. NOTHING else: no agent's socket
/// (`SSH_AUTH_SOCK`, `GPG_AGENT_INFO`, a keyring's), no terminal
/// multiplexer of the person's (`TMUX`, `STY`), no service manager's
/// (`NOTIFY_SOCKET`), no container engine's (`DOCKER_HOST`), whatever the
/// login put there.
const KEPT: [&str; 26] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TZ",
    "XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "XDG_SESSION_TYPE", "XDG_DATA_DIRS", "XDG_CONFIG_DIRS", "XDG_MENU_PREFIX",
    "MOZ_ENABLE_WAYLAND", "QT_QPA_PLATFORM", "QT_QPA_PLATFORMTHEME", "QT_WAYLAND_DISABLE_WINDOWDECORATION", "ELECTRON_OZONE_PLATFORM_HINT", "_JAVA_AWT_WM_NONREPARENTING", "GDK_BACKEND", "SDL_VIDEODRIVER",
    "XCURSOR_THEME", "XCURSOR_SIZE", "XCURSOR_PATH", "GTK_THEME",
];

/// Whether the compositor's variable `name` goes into a launch: [`KEPT`],
/// and the locale's `LC_*`.
fn kept(name: &str) -> bool {
    KEPT.contains(&name) || name.starts_with("LC_")
}
/// A profile: where an app keeps its settings, caches, data and state.
const PROFILE: [(&str, &str); 4] = [("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state")];

/// Whose profile a launched app runs with. The compositor's own policy
/// decides ([`Ede::launch_profile`]); a launch request cannot name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The space's own, fresh and signed out, removed when the space
    /// closes. An app that is already running on the person's desk starts
    /// a second instance here instead of joining that one (its window
    /// would open on the person's desk and take their keyboard).
    Space,
    /// The person's: signed in as them. Nothing chooses it yet.
    Person,
}

/// One launched process (the head of its own process group).
pub(crate) struct Launch {
    desk: DeskId,
    child: Child,
    /// Its space closed then: the group was told to end.
    closed: Option<Instant>,
    killed: bool,
}

impl Launch {
    /// Its process id, which is also its group's ([`Ede::space_of_process`]).
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The space it was launched into.
    pub(crate) fn desk(&self) -> DeskId {
        self.desk
    }

    fn signal(&self, signal: Signal) {
        if let Some(group) = Pid::from_raw(self.child.id() as i32) {
            let _ = kill_process_group(group, signal);
        }
    }
}

/// #EDE-183: a process the compositor traced to a space at its close
/// ([`Ede::traced_to_space`]) that the close does not reach otherwise: out
/// of the space's slice and of its launches' groups. Held by a pidfd (its
/// process id may be another's by the time it is killed), told to end at
/// the close, killed after [`TERM_GRACE`].
pub(crate) struct Stray {
    pidfd: OwnedFd,
    closed: Instant,
    killed: bool,
}

impl Stray {
    /// Process `pid`, told to end now; `None` = it is gone already.
    fn ended(pid: u32) -> Option<Self> {
        let pidfd = pidfd_open(Pid::from_raw(pid as i32)?, PidfdFlags::empty()).ok()?;
        pidfd_send_signal(&pidfd, Signal::TERM).ok()?;
        Some(Self { pidfd, closed: Instant::now(), killed: false })
    }

    /// It has ended (its pidfd reads as soon as it exits).
    fn gone(&self) -> bool {
        let mut fds = [PollFd::new(&self.pidfd, PollFlags::IN)];
        poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })).map_or(true, |ready| ready > 0)
    }

    fn kill(&mut self) {
        self.killed = true;
        let _ = pidfd_send_signal(&self.pidfd, Signal::KILL);
    }
}


/// The caller's variables for a launch in a scope, as its standard input:
/// a JSON object in a file of the space's directory that has no name any
/// more. `space-exec` reads it inside the scope, so no program before the
/// scope (the launch's first two stages, `busctl`) runs with a variable
/// the caller chose, and none is on an argument.
fn callers_environment(dir: &Path, launch: u32, env: &BTreeMap<String, String>) -> std::io::Result<std::fs::File> {
    let path = dir.join(format!(".launch-{launch}"));
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    let written = file.write_all(serde_json::to_string(env).expect("an environment is JSON").as_bytes()).and_then(|()| file.rewind());
    std::fs::remove_file(&path)?;
    written.map(|()| file)
}

/// Its own process group, ended with the compositor: a launch, and a
/// space's user manager.
pub(crate) fn own_group_dying_with_us(cmd: &mut Command) {
    cmd.process_group(0);
    // SAFETY: between fork and exec only prctl runs, which is
    // async-signal-safe: a compositor that dies takes its launches along.
    unsafe {
        cmd.pre_exec(|| Ok(set_parent_process_death_signal(Some(Signal::TERM))?));
    }
}

/// `name` on the compositor's `PATH` (root's directories,
/// [`crate::own_env::ROOT_PATH`]), and a root file there
/// ([`crate::own_env::root_tool`]).
pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|path| crate::own_env::root_tool(path))
}

/// #EDE-27: `busctl`'s arguments that switch accessibility on at the bus
/// `address` (activating `org.a11y.Bus`, at-spi-bus-launcher, from the
/// standard service directories). It answers at once with an error where
/// AT-SPI is not installed.
pub fn accessibility_on(address: &str) -> Vec<String> {
    ["--address", address, "--timeout=5", "set-property", "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status", "IsEnabled", "b", "true"].iter().map(|arg| arg.to_string()).collect()
}

/// #EDE-27: where there is no user manager, a launch's first stage: wait
/// for the space's bus socket (`$1`, its `dbus-daemon` was just started),
/// switch accessibility on there with `busctl` (`$2`), then become the
/// program (the rest). The program's arguments are arguments, never shell.
pub fn accessibility_stage(bus: &Path, busctl: &Path, argv: &[String]) -> Vec<String> {
    let set = accessibility_on("unix:path=$1").into_iter().map(|arg| if arg.contains('$') { format!("\"{arg}\"") } else { arg }).collect::<Vec<_>>().join(" ");
    let script = format!("i=0; while [ ! -S \"$1\" ] && [ $i -lt {ACCESSIBILITY_WAIT_TICKS} ]; do i=$((i+1)); sleep 0.02; done; \"$2\" {set} >/dev/null 2>&1; shift 2; exec \"$@\"");
    let mut stage = vec!["/bin/sh".to_string(), "-c".to_string(), script, "exponential-accessibility".to_string(), bus.display().to_string(), busctl.display().to_string()];
    stage.extend(argv.iter().cloned());
    stage
}

/// `program` as the launch will find it: a path as it is, a name on `PATH`.
fn found(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let runs = |path: &Path| path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if program.contains('/') {
        return runs(Path::new(program));
    }
    crate::person_env::path().is_some_and(|path| std::env::split_paths(&path).any(|dir| runs(&dir.join(program))))
}

impl Spaces {
    /// The processes launched into spaces that still run (or wait to be reaped).
    pub fn launched(&self) -> usize {
        self.launches.len()
    }

    /// The compositor ends: nothing launched outlives it.
    pub(crate) fn kill_launches(&mut self) {
        // App-wrappers.md 17.2: the wrappers' apps first, gracefully, all of
        // them together within [`super::service::EXIT_GRACE`] (their scopes
        // are in the slices the user manager stops next).
        self.services.exit(super::service::EXIT_GRACE);
        // #EDE-138: first what is in the slices, whatever group or session
        // it is in by now (a launch that left its group would be waited
        // for without end below): everything at once, then the user
        // manager takes the units away, which is waited for, for a moment.
        // The user manager may linger after the person's logout: nothing
        // else would end what a space left.
        if let Some(units) = self.units.as_ref().filter(|_| self.sliced) {
            if !units.end() {
                tracing::warn!("the slice of all spaces was not stopped within {:?}", super::slice::EXIT_STOP);
            }
        }
        for mut launch in self.launches.drain(..) {
            launch.signal(Signal::KILL);
            let _ = launch.child.wait();
        }
        for mut stray in self.strays.drain(..) {
            stray.kill();
        }
    }
}

impl Ede {
    /// The profile a launch into a space gets: the space's own. The one
    /// place where a later policy (the person's switch per run) chooses
    /// [`Profile::Person`]; never the launch request.
    fn launch_profile(&self, _desk: DeskId) -> Profile {
        Profile::Space
    }

    /// What a program in space `desk` starts with (a launch, the space's
    /// own user manager): an allowlist of the compositor's environment,
    /// not the compositor's minus a list (what the login put there, a tmux
    /// server or an ssh agent, stays out); the space's socket, runtime
    /// directory and bus; a tmux server and screen sessions of its own
    /// (else an agent's `tmux` opens a window in the PERSON's server,
    /// outside the space); and its `profile`.
    pub(crate) fn space_environment(&self, desk: DeskId, profile: Profile) -> Result<Vec<(std::ffi::OsString, std::ffi::OsString)>, Failure> {
        let fail = |code, message: &str| Failure::new(code, message);
        let space = self.spaces.get(desk).ok_or_else(|| fail(ErrorCode::NotFound, "no such space"))?;
        // #494 re-review 5 (the lead's (b)): a service's app gets the
        // system's search paths, never the person's (theirs may name folders
        // in their home any same-user process writes to), and no cursor
        // path; the cursor theme and size stay what the compositor sets.
        let service = space.service.is_some();
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = crate::person_env::base().into_iter().filter(|(name, _)| name.to_str().is_some_and(kept) && !(service && SERVICE_DROPPED.iter().any(|d| name.as_os_str() == std::ffi::OsStr::new(d)))).collect();
        let mut set = |name: &str, value: &dyn AsRef<std::ffi::OsStr>| env.push((name.into(), value.as_ref().to_os_string()));
        let screens = space.dir.join("screen");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&screens).map_err(|e| fail(ErrorCode::Unavailable, &format!("the space's directory: {e}")))?;
        set("WAYLAND_DISPLAY", &space.socket());
        set("XDG_RUNTIME_DIR", &space.dir);
        set("TMUX_TMPDIR", &space.dir);
        set("SCREENDIR", &screens);
        // Its own X display, never the person's, and its cookie for it alone.
        #[cfg(feature = "xwayland")]
        if let Some(x11) = &space.x11 {
            set("DISPLAY", &format!(":{}", x11.display));
            set("XAUTHORITY", &x11.xauthority);
        }
        // #EDE-27: also the bus of a space without a user manager, once it runs.
        if self.spaces.units.is_some() || space.session.started() {
            set("DBUS_SESSION_BUS_ADDRESS", &space.session.address(&space.dir));
        }
        for (name, value) in ACCESSIBILITY {
            set(name, &value);
        }
        if service {
            for (name, value) in SERVICE_SEARCH_PATHS {
                set(name, &value);
            }
        }
        // #EDE-162: lavapipe alone in software; on the GPU its own driver and lavapipe.
        for (name, value) in self.space_vulkan_environment(space.software_rendering) {
            set(name, &value);
        }
        if profile == Profile::Space {
            let home = self.spaces.home_of(space);
            // App-wrappers.md 17.2: a service space's profile is its key's,
            // kept (checked at its launch, [`super::service::open_profile`]).
            let kept = space.profile.as_ref().filter(|_| space.service.is_some());
            if let Some(kept) = kept {
                for (var, sub) in super::service::PROFILE {
                    set(var, &kept.join(sub));
                }
                // Its `HOME` too: dotfiles, `~/.pki`, `~/.ssh` are its own
                // (set after the person's: the later value is the one used).
                set("HOME", &kept.join(super::service::HOME));
            }
            // gpg finds the PERSON's agent and keys by `HOME` otherwise: a
            // signed commit in a space would sign with their key.
            for (var, sub) in PROFILE.into_iter().filter(|_| kept.is_none()).chain([("GNUPGHOME", "gnupg")]) {
                let dir = home.join(sub);
                std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| fail(ErrorCode::Unavailable, &format!("the space's home: {e}")))?;
                set(var, &dir);
            }
        }
        Ok(env)
    }

    /// `argv` as a command for a client of space `desk`, the one place
    /// that decides what a launch into a space gets: the compositor's
    /// environment without the person's session ([`DROPPED`]), the space's
    /// socket as `WAYLAND_DISPLAY`, the space's own directory as
    /// `XDG_RUNTIME_DIR` (so nothing found through the runtime directory
    /// is the person's: the bus, PipeWire, per-user sockets), a session
    /// bus of its own when `dbus-run-session` is installed and none
    /// otherwise, and its `profile`. The caller's `env` goes on top. With
    /// a user manager ([`Spaces::units`]) all of that starts in a scope of
    /// the space's slice.
    /// What a launch into space `desk` is refused for: no such space, an
    /// empty argv, a variable that is the compositor's to set or that would
    /// reach the person's profile or installation ([`PERSONS`]), a program
    /// or a directory that is not there. Its working directory otherwise.
    pub(crate) fn space_launch_valid(&self, desk: DeskId, argv: &[String], env: &BTreeMap<String, String>, cwd: Option<&str>) -> Result<PathBuf, Failure> {
        let fail = |code, message: &str| Failure::new(code, message);
        let space = self.spaces.get(desk).ok_or_else(|| fail(ErrorCode::NotFound, "no such space"))?;
        // App-wrappers.md 17.2: a service's app starts in its own home.
        let kept_home = space.profile.as_ref().filter(|_| space.service.is_some()).map(|profile| profile.join(super::service::HOME));
        let Some(program) = argv.first() else { return Err(fail(ErrorCode::Invalid, "argv is empty")) };
        if let Some(name) = env.keys().find(|name| DROPPED.contains(&name.as_str()) || SET.contains(&name.as_str()) || super::render::SET.contains(&name.as_str()) || PROFILE.iter().any(|(var, _)| var == name)) {
            return Err(fail(ErrorCode::Invalid, &format!("{name} is the compositor's to set")));
        }
        if let Some((name, why)) = PERSONS.iter().find(|(name, _)| env.contains_key(*name)) {
            return Err(fail(ErrorCode::Invalid, &format!("{name} is {why}")));
        }
        if !found(program) {
            return Err(fail(ErrorCode::NotFound, &format!("no such program: {program}")));
        }
        let cwd = cwd.map(PathBuf::from).or(kept_home).or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| "/".into());
        if !cwd.is_dir() {
            return Err(fail(ErrorCode::NotFound, &format!("no such directory: {}", cwd.display())));
        }
        Ok(cwd)
    }

    /// #EDE-27: a `protected` launch has no accessibility: not switched on,
    /// switched off ([`super::a11y::GUARDED`]).
    pub fn space_command(&self, desk: DeskId, argv: &[String], env: &BTreeMap<String, String>, cwd: Option<&str>, profile: Profile, protected: bool) -> Result<Command, Failure> {
        let fail = |code, message: &str| Failure::new(code, message);
        let cwd = self.space_launch_valid(desk, argv, env, cwd)?;
        let space = self.spaces.get(desk).ok_or_else(|| fail(ErrorCode::NotFound, "no such space"))?;
        // A space with its own session has its bus (`space-run` switches
        // accessibility on there before the scope, #EDE-27). Without a user
        // manager, the space's `dbus-daemon` ([`Ede::space_plain_bus`],
        // started before this launch) where `busctl` is there to switch
        // accessibility on; else a bus per launch when `dbus-run-session`
        // is there, as before.
        let mut inner: Vec<String> = Vec::with_capacity(argv.len() + 6);
        let busctl = on_path("busctl");
        match (&self.spaces.units, busctl) {
            (Some(_), _) => inner.extend(argv.iter().cloned()),
            (None, Some(busctl)) if space.session.started() && !protected => inner = accessibility_stage(&space.dir.join("bus"), &busctl, argv),
            (None, _) if space.session.started() && protected => inner.extend(argv.iter().cloned()),
            // App-wrappers.md 17.2: never for a service's app, whose pid
            // must be the app's (`dbus-run-session` forks): no bus then.
            (None, _) if space.service.is_some() => inner.extend(argv.iter().cloned()),
            (None, _) => {
                if found("dbus-run-session") {
                    inner.extend(["dbus-run-session".to_string(), "--".to_string()]);
                }
                inner.extend(argv.iter().cloned());
            }
        }
        // #EDE-146..148: with the space guard installed nothing starts in a
        // space that the guard cannot guard: not without a user manager (no
        // slice to guard), not while its socket is gone (it is stopped or
        // removed). A guard that is there but says no stops the launch in
        // its scope (`space-enter`).
        if let Some(socket) = &self.spaces.guard.required {
            if self.spaces.units.is_none() {
                return Err(fail(ErrorCode::Unavailable, "the space guard needs the systemd user manager: nothing starts in a space without both"));
            }
            if !socket.exists() {
                return Err(fail(ErrorCode::Unavailable, &format!("the space guard is not running ({}): nothing starts in a space without it", socket.display())));
            }
        }
        // In a scope the caller's variables go in through the launch's
        // standard input, for the last of its stages alone.
        let (mut cmd, callers) = match &self.spaces.units {
            // Never outside a scope once launches run in scopes: the
            // person's login session is no place for a space's process.
            Some(units) if !units.reachable() => return Err(fail(ErrorCode::Unavailable, "the systemd user manager is gone: nothing starts in a space without it")),
            Some(units) => {
                let launch = self.spaces.launch_serial.get() + 1;
                self.spaces.launch_serial.set(launch);
                let callers = callers_environment(&space.dir, launch, env).map_err(|e| fail(ErrorCode::Unavailable, &format!("the launch's environment: {e}")))?;
                (units.command(&self.config.spaces, desk.number(), launch, &space.dir, &inner), Some(callers))
            }
            None => {
                let mut cmd = Command::new(&inner[0]);
                cmd.args(&inner[1..]);
                (cmd, None)
            }
        };
        let mut environment = self.space_environment(desk, profile)?;
        if protected {
            environment.retain(|(name, _)| !ACCESSIBILITY.iter().any(|(on, _)| name == on));
            environment.extend(super::a11y::GUARDED.iter().map(|(name, value)| (name.into(), value.into())));
        }
        cmd.env_clear().envs(environment);
        match callers {
            Some(callers) => cmd.stdin(callers),
            None => cmd.envs(env).stdin(Stdio::null()),
        };
        cmd.current_dir(cwd);
        crate::own_env::person_umask_on(&mut cmd);
        own_group_dying_with_us(&mut cmd);
        Ok(cmd)
    }

    /// `launch` of a space connection: starts `argv` in its space `desk`.
    /// `service` = the launch as it was asked, into a service space
    /// (app-wrappers.md 17.2, checked by [`Ede::service_launch_check`]): the
    /// app is held by a pidfd from its spawn on.
    pub(crate) fn space_launch(&mut self, desk: DeskId, argv: Vec<String>, env: BTreeMap<String, String>, cwd: Option<String>, service: bool) -> Result<Launched, Failure> {
        // What is refused is refused before anything starts.
        let dir = self.space_launch_valid(desk, &argv, &env, cwd.as_deref())?;
        // A known browser: its switches, and the space's profile or its own.
        let argv = self.space_browser(desk, argv, &dir)?;
        // #EDE-27: a protected app closes the space's accessibility bus
        // before it starts, and starts without accessibility.
        let protected = self.space_a11y_launch(desk, &argv);
        let argv = if protected { super::a11y::guarded_argv(argv) } else { argv };
        // The space's Xwayland, at its first launch: the launch gets its display.
        #[cfg(feature = "xwayland")]
        self.space_x11(desk);
        // #EDE-27: without a user manager, the space's one bus (with one,
        // its manager brings it below).
        self.space_plain_bus(desk);
        let mut cmd = self.space_command(desk, &argv, &env, cwd.as_deref(), self.launch_profile(desk), protected)?;
        self.space_launches_tick();
        match &self.spaces.units {
            None if self.spaces.launches.len() >= MAX_LAUNCHED => return Err(Failure::new(ErrorCode::Limit, &format!("{MAX_LAUNCHED} launched processes at most"))),
            Some(_) if self.spaces.launches.iter().filter(|launch| launch.desk == desk).count() >= self.config.spaces.launches as usize => {
                return Err(Failure::new(ErrorCode::Limit, &format!("{} launched processes in this space at most", self.config.spaces.launches)));
            }
            _ => {}
        }
        // The space's session: started at its first launch, the launch waits
        // for its bus in its own process.
        self.space_session(desk)?;
        let mut child = cmd.spawn().map_err(|e| Failure::new(if e.kind() == std::io::ErrorKind::NotFound { ErrorCode::NotFound } else { ErrorCode::Unavailable }, &format!("{}: {e}", argv[0])))?;
        let pid = child.id();
        if protected {
            self.space_a11y_close(desk, Some(pid), "a protected app was launched");
        }
        let scoped = self.spaces.units.is_some();
        if let Some(space) = self.spaces.get_mut(desk).filter(|_| scoped) {
            space.sliced = true;
            self.spaces.sliced = true;
        }
        // App-wrappers.md 17.2: its start time read now (and a service's app
        // held by a pidfd), before any tick can reap it.
        // Its scope's cgroup (launch number `launch_serial`, just given out).
        // #494 re-review 4: with the slice of all spaces it must lie under.
        let scope = self.spaces.units.as_ref().map(|units| (units.space_cgroup(desk.number()).join(ede_protocol::process::launch_scope(units.compositor, desk.number(), self.spaces.launch_serial.get())), units.all_cgroup()));
        let started = match service {
            true => match self.service_spawned(desk, pid, scope) {
                Ok(started) => started,
                Err(why) => {
                    // Fail closed: not reaped yet, so this is still our child.
                    tracing::warn!("{why}");
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Failure::new(ErrorCode::Unavailable, &why));
                }
            },
            false => crate::peer::stat_of(pid).map(|(start, _)| start),
        };
        self.spaces.launches.push(Launch { desk, child, closed: None, killed: false });
        Ok(Launched { pid, started })
    }

    /// Space `desk` closes: what was launched into it is told to end. Its
    /// home goes with the space's directory.
    pub(crate) fn space_launches_closed(&mut self, desk: DeskId) {
        for launch in self.spaces.launches.iter_mut().filter(|launch| launch.desk == desk) {
            launch.signal(Signal::TERM);
            launch.closed = Some(Instant::now());
        }
    }

    /// #EDE-183: the processes traced to a closing space outside its slice
    /// and its launches' groups (`pids`, found before anything of it was
    /// told to end) are told to end too; the tick kills what outlives
    /// [`TERM_GRACE`].
    pub(crate) fn space_strays_closed(&mut self, pids: Vec<u32>) {
        for pid in pids {
            if let Some(stray) = Stray::ended(pid) {
                tracing::info!("process {pid} of a closed agent space outside its slice and its launch's group: told to end");
                self.spaces.strays.push(stray);
            }
        }
    }

    /// Once a second (and before a launch counts): reaps what ended, and
    /// kills what outlived its space by [`TERM_GRACE`].
    pub(crate) fn space_launches_tick(&mut self) {
        self.space_slices_tick();
        self.service_apps_tick();
        self.write_space_guard_state();
        let mut ended = Vec::new();
        self.spaces.launches.retain_mut(|launch| {
            if launch.closed.is_some_and(|at| at.elapsed() > TERM_GRACE) && !std::mem::replace(&mut launch.killed, true) {
                launch.signal(Signal::KILL);
            }
            match launch.child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    ended.push((launch.pid(), status));
                    false
                }
                Err(_) => false,
            }
        });
        // #EDE-162: how a GPU space's launches ended (`frames::net`).
        for (pid, status) in ended {
            self.space_net_ended(pid, status);
        }
        // #EDE-183: and what of a closed space ran outside its slice and
        // its launches' groups.
        self.spaces.strays.retain_mut(|stray| {
            if stray.gone() {
                return false;
            }
            if stray.closed.elapsed() > TERM_GRACE && !stray.killed {
                stray.kill();
            }
            true
        });
    }
}
