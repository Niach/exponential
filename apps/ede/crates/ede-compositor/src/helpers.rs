//! #EDE-172 (P4): the compositor starts the session's own programs itself
//! (`[session] helpers = "compositor"`; a real session's default since
//! eDE's flip, P14):
//!
//! - **The list** ([`session_specs`]): the shell under its supervisor
//!   (`exponential-ui supervise -- exponential-shell`), the polkit agent
//!   (`exponential-sealed polkit`), the portal and the services daemon
//!   (`exponential-services serve`, its intake at fd 3: [`crate::services`]),
//!   and the app as the session's component (`exponential-app`, #EDE-227).
//! - **Each in a scope of its own** (`systemd-run --user --scope
//!   --slice=session.slice`, part of the session's targets as the units
//!   were) where the person's user manager answers, else in the
//!   compositor's cgroup. Their systemd units stay installed, conditioned
//!   off by `EDE_HELPERS_SPAWNED`, which every process the compositor
//!   starts gets and `exponential-session --ready` exports.
//! - **Their way in is inherited, never read**: fd 3 is a channel the
//!   compositor made (`EDE_CONTROL_FD=3`, [`ede_protocol::Client::inherited`]),
//!   fd 4 a Wayland connection it made (`WAYLAND_SOCKET=4`), so it knows
//!   that client by construction ([`Kind`]), not by its executable. The
//!   supervisor asks for a Wayland connection per shell it starts
//!   ([`ede_protocol::Request::OpenWayland`]) and hands each shell a channel
//!   of its own.
//! - **A pinned environment** ([`pinned_env`]): what loads code into a
//!   process from a path the person's other programs can write (the
//!   dynamic loader's variables, Vulkan's layers, PipeWire's modules) does
//!   not reach a helper.
//! - **Started again** when one ends, as the lock client is: quick deaths
//!   count up to [`MAX_RESPAWNS`], then the next start waits (5 s,
//!   doubling to a minute); one that lived [`HEALTHY`] counts anew.
//!
//! Each helper refuses ptrace itself once its first roundtrips are done
//! ([`ede_protocol::process::refuse_ptrace`]), and the compositor does at
//! its start.

use std::{
    ffi::OsString,
    io::Write,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{atomic::AtomicU32, Arc},
    time::{Duration, Instant},
};

use ede_protocol::{Capability, Token};

use crate::{
    sealed::{HEALTHY, MAX_RESPAWNS},
    state::{ClientState, Ede},
};

/// What a helper's compositor-made Wayland client is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The shell: its pinned space view and its Agent spaces list are black
    /// in captures of the person's output.
    Shell,
    /// `exponential-sealed` (the polkit agent, the lock): its surfaces are
    /// protected.
    Sealed,
    /// #EDE-322 (PR C): a root-owned desktop entry the person started from
    /// the shell's menu (`launch_entry`): its top or overlay layer may take
    /// the keyboard Exclusive (a launcher, a screenshot tool); nothing else.
    Launched,
}

/// The control channel a helper starts with at fd 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Channel {
    /// The root grant (the shell's supervisor).
    Root,
    /// A bound child of root for `session`, holding `capabilities` (none for
    /// the polkit agent: `space_of_process` and the outputs take any grant).
    Child { session: String, capabilities: Vec<Capability> },
    /// #EDE-172 (P13): no control channel but the services daemon's intake
    /// ([`crate::services`], [`ede_protocol::intake`]).
    Intake,
}

/// How a helper gets its Wayland connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wayland {
    /// At fd 4 when it starts.
    AtStart(Kind),
    /// One per program it starts, asked for on its channel (the supervisor,
    /// for each shell).
    Asked(Kind),
}

/// One program the compositor runs for the session.
#[derive(Debug, Clone)]
pub struct Spec {
    /// The name its scope and its log go by (its unit's name).
    pub name: String,
    pub argv: Vec<String>,
    pub channel: Option<Channel>,
    pub wayland: Option<Wayland>,
    /// Set on top of the pinned environment (what its unit set).
    pub env: Vec<(String, String)>,
}

/// What every helper's environment leaves out: the dynamic loader's
/// variables, the GL and GBM driver paths, PipeWire's module paths (a
/// library from a directory of the person's, in a process that holds
/// their desk), and what the compositor sets itself.
pub const DROPPED: [&str; 20] = [
    "LD_PRELOAD",
    "LD_AUDIT",
    "LD_LIBRARY_PATH",
    "GCONV_PATH",
    "__EGL_VENDOR_LIBRARY_DIRS",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "LIBGL_DRIVERS_PATH",
    "GBM_BACKENDS_PATH",
    "SPA_PLUGIN_DIR",
    "PIPEWIRE_MODULE_DIR",
    "PIPEWIRE_CONFIG_DIR",
    "WAYLAND_SOCKET",
    "EDE_CONTROL_FD",
    "EDE_TOKEN",
    "EDE_TOKEN_FD",
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XAUTHORITY",
    "XDG_ACTIVATION_TOKEN",
    "DESKTOP_STARTUP_ID",
];

/// Every Vulkan loader override goes too (its drivers, layers, their paths).
pub const DROPPED_PREFIX: &str = "VK_";

/// What every helper's environment gets instead: no implicit Vulkan layer
/// but Mesa's own device_select (gpui draws on Vulkan, and on a machine
/// with two GPUs that layer picks one), and only from the system's layer
/// directories.
pub const PINNED: [(&str, &str); 3] = ede_protocol::process::PINNED;

/// The system's PipeWire client configuration: the portal's (its streams),
/// none of the person's drop-ins and their modules.
pub const PIPEWIRE_SYSTEM: &str = "/usr/share/pipewire";

/// What the compositor sets itself, never the person's to get back.
const OURS: [&str; 9] = ["WAYLAND_SOCKET", "EDE_CONTROL_FD", "EDE_TOKEN", "EDE_TOKEN_FD", "WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

fn dropped(name: &str) -> bool {
    // #EDE-327 (reader's nit): every loader variable, malloc's and glibc's
    // tunables too, not only the four named.
    DROPPED.contains(&name) || name.starts_with(DROPPED_PREFIX) || name.starts_with("LD_") || name.starts_with("MALLOC_") || name == "GLIBC_TUNABLES"
}

/// `base` as a helper gets it: [`DROPPED`] and every `VK_` variable out,
/// [`PINNED`] in, and what was dropped (but the compositor's own) saved in
/// [`ede_protocol::process::PERSON_ENV`] for the apps the shell launches
/// as the person ([`ede_protocol::process::as_the_person`]).
pub fn pinned_env(base: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let (mut env, out): (Vec<(OsString, OsString)>, Vec<(OsString, OsString)>) = base.into_iter().filter(|(k, _)| k != ede_protocol::process::PERSON_ENV).partition(|(k, _)| !dropped(&k.to_string_lossy()));
    let person: std::collections::BTreeMap<String, String> = out.into_iter().filter(|(k, _)| !OURS.contains(&k.to_string_lossy().as_ref())).map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    env.extend(PINNED.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    env.push((ede_protocol::process::PERSON_ENV.into(), serde_json::to_string(&person).unwrap_or_default().into()));
    env
}

/// #EDE-316 (review S8): the only variables of the compositor's own
/// environment a secret prompt gets; the rest of what it gets the
/// compositor sets itself ([`sealed_env`]). An allow list, not
/// [`DROPPED`]: a log filter (`RUST_LOG` put a typed password in the
/// journal), crash reporting's DSN, config and data directories, fonts,
/// keyboard and compose files, GTK and GIO modules, GPU driver overrides,
/// cursor paths and `PATH` all reached the prompt through the deny list.
pub const SEALED_ALLOWED: [&str; 4] = ["LANG", "LC_ALL", "LC_CTYPE", "XDG_RUNTIME_DIR"];

/// The environment of a secret prompt: [`SEALED_ALLOWED`] from `base`,
/// [`PINNED`], and the compositor's display (`WAYLAND_DISPLAY`, which
/// gpui needs to pick Wayland; it draws on the `WAYLAND_SOCKET`
/// [`ede_protocol::process::hand_over`] adds).
pub fn sealed_env(base: impl IntoIterator<Item = (OsString, OsString)>, wayland_display: Option<&std::ffi::OsStr>) -> Vec<(OsString, OsString)> {
    sealed_env_also(base, wayland_display, &[])
}

/// #EDE-322: the session bus every sealed surface's read-only
/// accessibility tree is announced on (screen readers read it; no
/// action reaches the prompt, `refuse_accessibility_actions`).
pub const SEALED_A11Y: [&str; 2] = ["DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS"];

/// #EDE-322: what the lock gets besides: its clock pinned (the goldens).
pub const SEALED_LOCK_ALSO: [&str; 3] = ["DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS", "EDE_SHELL_CLOCK"];

/// #EDE-322: what the polkit agent gets besides: the logind session it
/// registers for (else it asks logind for its own).
pub const SEALED_POLKIT_ALSO: [&str; 3] = ["DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS", "XDG_SESSION_ID"];

/// [`sealed_env`] with the variables `also` names passed on too.
pub fn sealed_env_also(base: impl IntoIterator<Item = (OsString, OsString)>, wayland_display: Option<&std::ffi::OsStr>, also: &[&str]) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = base.into_iter().filter(|(k, _)| SEALED_ALLOWED.iter().chain(also).any(|a| k == a)).collect();
    env.extend(PINNED.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    if let Some(display) = wayland_display {
        env.push(("WAYLAND_DISPLAY".into(), display.to_os_string()));
    }
    env
}

/// #EDE-316: what the secrets helper's environment holds of the
/// compositor's: the home and runtime folders (the Syncthing check,
/// KeePassXC's socket) and the session bus (the keyring). Nothing else of
/// the person's environment reaches it; its state folder and its config
/// file are the ones the compositor resolved ([`secrets_env`]).
pub const SECRETS_ENV: [&str; 4] = ["HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
/// The state folder the compositor resolved for the secrets helper.
pub const SECRETS_STATE_ENV: &str = "EDE_SECRETS_STATE_DIR";
/// The `compositor.toml` the compositor read (`[secrets] enabled`).
pub const SECRETS_CONFIG_ENV: &str = "EDE_SECRETS_CONFIG";

/// The secrets helper's whole environment: [`SECRETS_ENV`] from `base`
/// (absolute paths only), its state folder
/// (`$XDG_STATE_HOME/exponential-desktop/secrets`, else under
/// `$HOME/.local/state`) and `config`.
pub fn secrets_env(base: &[(OsString, OsString)], config: Option<&Path>) -> Vec<(OsString, OsString)> {
    let get = |k: &str| base.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
    let mut env: Vec<(OsString, OsString)> = SECRETS_ENV.iter().filter_map(|k| Some((OsString::from(k), get(k)?))).filter(|(k, v)| k == "DBUS_SESSION_BUS_ADDRESS" || Path::new(v).is_absolute()).collect();
    let state_home = get("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| get("HOME").map(PathBuf::from).filter(|p| p.is_absolute()).map(|h| h.join(".local/state")));
    if let Some(state_home) = state_home {
        env.push((SECRETS_STATE_ENV.into(), state_home.join("exponential-desktop").join("secrets").into_os_string()));
    }
    if let Some(config) = config {
        env.push((SECRETS_CONFIG_ENV.into(), config.as_os_str().to_owned()));
    }
    env
}

/// Where eDE's programs are: next to this compositor, else `/usr/bin`
/// (`/usr/libexec` for the portal), else `PATH`.
fn installed(name: &str, libexec: bool) -> String {
    let here = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    let mut dirs: Vec<PathBuf> = here.iter().cloned().collect();
    if libexec {
        dirs.extend(here.iter().filter_map(|d| Some(d.parent()?.join("libexec"))));
        dirs.push(PathBuf::from("/usr/libexec"));
    }
    dirs.push(PathBuf::from("/usr/bin"));
    dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string())
}

/// The session's helpers, as their units ran them; with `secrets` (#EDE-316,
/// `[secrets] enabled`) the secret manager too.
pub fn session_specs(secrets: bool) -> Vec<Spec> {
    let mut portal_env = Vec::new();
    if Path::new(PIPEWIRE_SYSTEM).join("client.conf").is_file() {
        portal_env.push(("PIPEWIRE_CONFIG_DIR".to_string(), PIPEWIRE_SYSTEM.to_string()));
    }
    let mut specs = vec![
        Spec {
            name: SHELL.into(),
            argv: vec![installed("exponential-ui", false), "supervise".into(), "--".into(), installed("exponential-shell", false)],
            channel: Some(Channel::Root),
            wayland: Some(Wayland::Asked(Kind::Shell)),
            env: vec![("RUST_LOG".into(), "info,wgpu_core=warn,wgpu_hal=warn".into())],
        },
        Spec {
            name: "exponential-polkit-agent".into(),
            argv: vec![installed("exponential-sealed", false), "polkit".into()],
            channel: Some(Channel::Child { session: "exponential-polkit-agent".into(), capabilities: vec![] }),
            wayland: Some(Wayland::AtStart(Kind::Sealed)),
            env: vec![],
        },
        // #EDE-172 (P7): the portal's grant on its channel, what it used to
        // mint from the token file.
        Spec {
            name: "xdg-desktop-portal-exponential".into(),
            argv: vec![installed("xdg-desktop-portal-exponential", true)],
            channel: Some(Channel::Child { session: "ede-portal".into(), capabilities: vec![Capability::Capture, Capability::InputPerson, Capability::Ui] }),
            wayland: None,
            env: portal_env,
        },
    ];
    // #EDE-316: the secret manager, before the services daemon (which then
    // gets its link intake, [`crate::services`]). Its channel is a bound
    // child grant with no capability: the one the sealed prompt answers.
    if secrets {
        specs.push(Spec {
            name: crate::services::SECRETS.into(),
            argv: vec![installed(crate::services::SECRETS, false), "serve".into()],
            channel: Some(Channel::Child { session: crate::services::SECRETS.into(), capabilities: vec![] }),
            wayland: None,
            env: vec![],
        });
    }
    specs.extend([
        // #EDE-172 (P13): no services.sock; connections come over its intake.
        Spec { name: crate::services::SERVICES.into(), argv: vec![installed("exponential-services", false), "serve".into()], channel: Some(Channel::Intake), wayland: None, env: vec![("RUST_LOG".into(), "info".into())] },
    ]);
    // #EDE-227: the app as the session's component, the login's holder
    // (its account, install, keys, device and coding sessions). Started
    // here, it is known: the root token from it is root's with no prompt
    // ([`crate::consent::Own`]), and the shell hands it launch tokens over
    // the session bus. An ordinary Wayland client of the person's desk
    // (its windows wear eDE's frame); a package without it runs none.
    specs.extend(app_spec(&installed("exponential-app", false)));
    specs
}

/// #EDE-316: `link` (a link intake) at [`crate::services::LINK_FD`] in the
/// helper, named by [`crate::services::LINK_FD_ENV`]; without one, neither.
fn hand_over_link(command: &mut Command, link: Option<OwnedFd>) -> std::io::Result<()> {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    let Some(link) = link else {
        command.env_remove(crate::services::LINK_FD_ENV);
        return Ok(());
    };
    // Above every number the helper gets, as `hand_over` does.
    // Safety: fcntl on a descriptor this function owns; the copy is ours.
    let raw = unsafe { libc::fcntl(link.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Safety: a new descriptor nothing else owns.
    let link = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(raw) };
    command.env(crate::services::LINK_FD_ENV, crate::services::LINK_FD.to_string());
    // Safety: dup2 only, between fork and exec, from a descriptor this
    // closure owns above the target; the copy stays open across exec.
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(link.as_raw_fd(), crate::services::LINK_FD) != crate::services::LINK_FD {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

/// #EDE-227: the component's spec when `path` is an installed program.
pub fn app_spec(path: &str) -> Option<Spec> {
    // #EDE-375 (i): its own channel, a bound child of root holding no
    // capability, marked while its spawn record lives: the one connection
    // that registers the holder ([`crate::ipc`]'s `holder_register`).
    let channel = Channel::Child { session: APP.into(), capabilities: vec![] };
    Path::new(path).is_file().then(|| Spec { name: APP.into(), argv: vec![path.to_string()], channel: Some(channel), wayland: None, env: vec![] })
}

/// The polkit agent's helper name.
pub const POLKIT: &str = "exponential-polkit-agent";

/// The shell's helper name (its supervisor's channel is root's).
pub const SHELL: &str = "exponential-shell";

/// #EDE-227: the component's helper name (its scope's, its log's).
pub const APP: &str = "exponential-app";

/// A running (or waiting) helper.
#[derive(Debug)]
pub struct Running {
    pub spec: Spec,
    pub child: Option<Child>,
    /// Its channel's connection while it runs.
    pub conn: Option<u64>,
    /// The bound child grant its channel holds (none for root's).
    pub grant: Option<Token>,
    /// Its scope while it runs in one.
    pub unit: Option<String>,
    pub started: Instant,
    pub respawns: u32,
    /// A helper that keeps dying is not started again before this.
    pub retry_at: Instant,
    /// How many times it was started: in its scope's name.
    pub starts: u32,
    /// #459: its process as spawned ([`Spawned`]); goes in the same step
    /// that reaps the child.
    pub spawned: Option<Spawned>,
}

/// #459, #EDE-375: a helper's process as the compositor spawned it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spawned {
    pub pid: u32,
    /// Its start time (`/proc/<pid>/stat`), read at the spawn.
    pub start: u64,
    /// `(st_dev, st_ino)` of the file the spec named (`argv[0]`), read at
    /// the spawn.
    pub exe: Option<(u64, u64)>,
}

impl Helpers {
    /// #459, #EDE-375: THE one record of the Exponential app the compositor
    /// started ([`APP`]): its spawn, while its child is not reaped (an
    /// unreaped child's pid is no one else's). The only identity of the
    /// app: never its path alone, never what the process says.
    pub fn app_process(&self) -> Option<Spawned> {
        self.spawned_of(APP)
    }

    /// The live process the compositor started as helper `name`, as
    /// [`Helpers::app_process`] for the app.
    pub fn spawned_of(&self, name: &str) -> Option<Spawned> {
        self.running.iter().find(|r| r.spec.name == name).filter(|r| r.child.is_some()).and_then(|r| r.spawned)
    }
}

/// The compositor's helpers ([`Ede::helpers`]).
#[derive(Debug, Default)]
pub struct Helpers {
    /// `[session] helpers = "compositor"` (or a test's [`Ede::start_helpers_with`]).
    pub on: bool,
    pub running: Vec<Running>,
    /// Their output goes to the journal under their names (the session);
    /// a test's go where the test's go.
    pub journal: bool,
    /// What their environment is made from; `None` = this process's.
    pub base_env: Option<Vec<(OsString, OsString)>>,
    /// #EDE-322: `[session] helpers = "units"` (root's policy file): the
    /// units start the shell, the portal and the services; the compositor
    /// still starts the polkit agent, the one helper whose prompt must be
    /// sealed, and only it ([`Ede::start_helpers`]).
    pub polkit_alone: bool,
}

impl Helpers {
    pub fn new(on: bool) -> Self {
        Self { on, running: Vec::new(), journal: false, base_env: None, polkit_alone: false }
    }

    /// The pid of the helper `name` while it runs.
    pub fn pid(&self, name: &str) -> Option<u32> {
        self.running.iter().find(|r| r.spec.name == name).and_then(|r| r.child.as_ref()).map(Child::id)
    }
}

impl Drop for Helpers {
    /// The helpers end with the compositor (their parent-death signal says
    /// so too): asked first, then killed.
    fn drop(&mut self) {
        let mut children: Vec<Child> = self.running.iter_mut().filter_map(|r| {
            r.spawned = None;
            r.child.take()
        }).collect();
        for child in &children {
            // Safety: signalling our own child by pid.
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline && children.iter_mut().any(|c| c.try_wait().ok().flatten().is_none()) {
            std::thread::sleep(Duration::from_millis(10));
        }
        for mut child in children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// #ERR-57: `status` is a stop someone asked for: a clean exit, or the end
/// by SIGTERM, SIGINT or SIGHUP (what `systemctl stop`, `kill` and a
/// logout send). A crash signal, SIGKILL (the OOM killer's) and a failing
/// exit code are not.
fn stopped(status: &std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    match status.signal() {
        Some(signal) => matches!(signal, libc::SIGTERM | libc::SIGINT | libc::SIGHUP),
        None => status.success(),
    }
}

/// A stream of the journal's for `identifier`'s output (what systemd gives
/// a unit's stdout); `None` = no journal here.
fn journal_stream(identifier: &str) -> Option<OwnedFd> {
    journal_stream_at(Path::new("/run/systemd/journal/stdout"), identifier)
}

/// [`journal_stream`] over `socket`. #PERF-24: on the compositor's loop, so
/// the connect never waits: a journal that stopped accepting (its backlog
/// full while it flushes to a slow disk) blocks a plain `connect` until it
/// accepts again. Then the helper's output goes nowhere this start.
fn journal_stream_at(socket: &Path, identifier: &str) -> Option<OwnedFd> {
    let stream = connect_now(socket).ok()?;
    // identifier, unit, priority (info), level prefix, syslog, kmsg, console.
    (&stream).write_all(format!("{identifier}\n\n6\n1\n0\n0\n0\n").as_bytes()).ok()?;
    let _ = stream.shutdown(std::net::Shutdown::Read);
    Some(stream.into())
}

/// A connected stream to `socket`, or `WouldBlock` at once when its
/// listener's backlog is full (a Unix socket's connect completes in the
/// call or not at all). The stream it returns blocks again: the helper
/// writes its output with it.
fn connect_now(socket: &Path) -> std::io::Result<UnixStream> {
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let path = socket.as_os_str().as_bytes();
    // Safety: a zeroed sockaddr_un is valid; the path fits (checked).
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if path.len() >= addr.sun_path.len() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "socket path too long"));
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (to, from) in addr.sun_path.iter_mut().zip(path) {
        *to = *from as libc::c_char;
    }
    // Safety: plain socket calls on a descriptor this function owns.
    unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let stream = UnixStream::from_raw_fd(fd);
        let len = (std::mem::size_of::<libc::sa_family_t>() + path.len() + 1) as libc::socklen_t;
        if libc::connect(fd, std::ptr::addr_of!(addr).cast(), len) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        stream.set_nonblocking(false)?;
        Ok(stream)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    /// #EDE-327 (reader's nit): a helper (the shell, the services daemon)
    /// gets no loader, malloc or glibc tunable variable; they go to the
    /// person's apps through the saved person environment.
    #[test]
    fn helpers_get_no_loader_or_malloc_variables() {
        let base = ["LD_BIND_NOW", "LD_LIBRARY_PATH", "MALLOC_PERTURB_", "GLIBC_TUNABLES", "TMPDIR"].map(|n| (std::ffi::OsString::from(n), std::ffi::OsString::from("1")));
        let env = super::pinned_env(base);
        let names: Vec<String> = env.iter().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
        for gone in ["LD_BIND_NOW", "LD_LIBRARY_PATH", "MALLOC_PERTURB_", "GLIBC_TUNABLES"] {
            assert!(!names.iter().any(|n| n == gone), "{gone}");
        }
        assert!(names.iter().any(|n| n == "TMPDIR"));
        let person = env.iter().find(|(k, _)| k == ede_protocol::process::PERSON_ENV).map(|(_, v)| v.to_string_lossy().into_owned()).unwrap();
        assert!(person.contains("LD_BIND_NOW") && person.contains("GLIBC_TUNABLES"), "{person}");
    }

    /// #ERR-57: EDE-16 was the app ended by SIGTERM, reported as an error.
    #[test]
    fn a_stop_someone_asked_for_is_no_error() {
        use std::os::unix::process::ExitStatusExt;
        let status = std::process::ExitStatus::from_raw;
        // wait(2) encodings: a signal in the low 7 bits, an exit code above.
        assert!(super::stopped(&status(libc::SIGTERM)));
        assert!(super::stopped(&status(libc::SIGINT)));
        assert!(super::stopped(&status(libc::SIGHUP)));
        assert!(super::stopped(&status(0)));
        assert!(!super::stopped(&status(libc::SIGKILL)));
        assert!(!super::stopped(&status(libc::SIGSEGV)));
        assert!(!super::stopped(&status(libc::SIGABRT)));
        assert!(!super::stopped(&status(1 << 8)));
    }

    /// #PERF-24: a journal whose backlog is full (it does not accept) costs
    /// a helper's start no wait: no stream, at once. One that accepts gets
    /// the stream header, and the stream blocks (the helper's writes wait,
    /// never fail with EAGAIN).
    #[test]
    fn a_journal_that_does_not_accept_never_holds_the_loop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stdout");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        // Fill its backlog without accepting.
        let mut held = Vec::new();
        loop {
            match super::connect_now(&path) {
                Ok(stream) => held.push(stream),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("{e}"),
            }
            assert!(held.len() < 100_000, "the backlog never filled");
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.clone();
        std::thread::spawn(move || {
            let at = Instant::now();
            let got = super::journal_stream_at(&p, "helper").is_some();
            let _ = tx.send((got, at.elapsed()));
        });
        let (got, took) = rx.recv_timeout(Duration::from_secs(5)).expect("journal_stream waited for the full backlog");
        assert!(!got, "no stream from a journal that does not accept");
        assert!(took < Duration::from_millis(100), "{took:?}");
        // Accepting again: a stream, header first, blocking.
        drop(held);
        drop(listener);
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let fd = super::journal_stream_at(&path, "helper").expect("a stream");
        let stream = std::os::unix::net::UnixStream::from(fd);
        let (mut journal, _) = listener.accept().unwrap();
        let mut header = [0u8; 18];
        std::io::Read::read_exact(&mut journal, &mut header).unwrap();
        assert_eq!(&header, b"helper\n\n6\n1\n0\n0\n0\n");
        // Safety: reading the flags of a descriptor this test owns.
        let flags = unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&stream), libc::F_GETFL) };
        assert_eq!(flags & libc::O_NONBLOCK, 0, "the helper's output blocks");
    }
}

impl Ede {
    /// Starts the session's helpers when `[session] helpers = "compositor"`;
    /// once, before the autostart commands.
    pub fn start_helpers(&mut self) {
        if !self.helpers.running.is_empty() {
            return;
        }
        if !self.helpers.on && self.helpers.polkit_alone {
            // #EDE-322: units mode: the polkit agent alone, as in
            // compositor mode (its unit's copy finds no channel and ends).
            self.helpers.journal = true;
            let Some(spec) = session_specs(false).into_iter().find(|s| s.name == POLKIT) else { return };
            tracing::info!(helper = spec.name, "units mode: the compositor starts the polkit agent itself");
            let now = Instant::now();
            self.helpers.running.push(Running { spec, child: None, conn: None, grant: None, unit: None, started: now, respawns: 0, retry_at: now, starts: 0, spawned: None });
            self.start_helper(self.helpers.running.len() - 1);
            return;
        }
        if !self.helpers.on {
            return;
        }
        self.helpers.journal = true;
        self.start_helpers_with(session_specs(self.config.secrets.enabled));
    }

    /// Starts `specs` as the compositor's helpers (a test's own list).
    pub fn start_helpers_with(&mut self, specs: Vec<Spec>) {
        self.helpers.on = true;
        for spec in specs {
            tracing::info!(helper = spec.name, "the compositor starts {}", spec.argv.join(" "));
            let now = Instant::now();
            self.helpers.running.push(Running { spec, child: None, conn: None, grant: None, unit: None, started: now, respawns: 0, retry_at: now, starts: 0, spawned: None });
            let i = self.helpers.running.len() - 1;
            self.start_helper(i);
        }
    }

    /// A Wayland client of the person's desk that the compositor made for
    /// a helper of `kind` (#EDE-172 P4): the client's end, and the end for
    /// the helper's `WAYLAND_SOCKET`.
    pub fn helper_wayland_client(&mut self, kind: Kind) -> Option<(smithay::reexports::wayland_server::Client, OwnedFd)> {
        let (ours, theirs) = UnixStream::pair().map_err(|e| tracing::warn!("a helper's Wayland connection: {e}")).ok()?;
        let state = ClientState { helper: Some(kind), helper_pid: AtomicU32::new(0), ..ClientState::default() };
        let client = self.display_handle.insert_client(ours, Arc::new(state)).map_err(|e| tracing::warn!("a helper's Wayland connection: {e}")).ok()?;
        Some((client, theirs.into()))
    }

    /// #EDE-322: a sealed surface's environment ([`sealed_env_also`]) from
    /// the compositor's own.
    pub fn sealed_env_for(&self, also: &[&str]) -> Vec<(OsString, OsString)> {
        let base = self.helpers.base_env.clone().unwrap_or_else(crate::person_env::base);
        sealed_env_also(base, self.socket_name.as_deref(), also)
    }

    /// The command for helper `argv`, `name`'s: in a scope of its own when
    /// the person's user manager answers (`scoped`), with the pinned
    /// environment, its output in the journal, and the compositor's death
    /// its end.
    pub fn helper_command(&self, name: &str, argv: &[String], env: &[(String, String)], unit: Option<&str>) -> Option<Command> {
        let (program, args) = argv.split_first()?;
        let mut cmd = match (unit, self.spaces.units.as_ref()) {
            (Some(unit), Some(units)) => {
                let mut cmd = Command::new(&units.systemd_run);
                cmd.args(["--user", "--scope", "--collect", "--quiet", "--slice=session.slice", &format!("--unit={unit}")]);
                // Part of the session as the units were: it ends with it.
                cmd.args(["-p", "PartOf=graphical-session.target", "-p", "PartOf=exponential-session.target"]);
                // #EXP-2555: the panel and the polkit prompt outweigh their siblings.
                if let Some(weight) = crate::priority::helper_cpu_weight(name) {
                    cmd.args(["-p", &format!("CPUWeight={weight}")]);
                }
                if units.version >= 254 {
                    cmd.arg("--expand-environment=no");
                }
                cmd.arg("--").arg(program).args(args);
                cmd
            }
            _ => {
                let mut cmd = Command::new(program);
                cmd.args(args);
                cmd
            }
        };
        crate::own_env::person_umask_on(&mut cmd);
        let base = self.helpers.base_env.clone().unwrap_or_else(crate::person_env::base);
        // #EDE-316: the secret manager gets an allow list, not the person's
        // environment, and the folders the compositor resolved.
        let secrets = name == crate::services::SECRETS;
        if secrets {
            cmd.env_clear().envs(secrets_env(&base, self.config_path.as_deref()));
        } else {
            cmd.env_clear().envs(pinned_env(base));
        }
        // The displays, as every client of ours gets them.
        if let Some(socket) = self.socket_name.as_ref().filter(|_| !secrets) {
            cmd.env("WAYLAND_DISPLAY", socket);
        }
        #[cfg(feature = "xwayland")]
        if let Some(n) = self.xdisplay.filter(|_| !secrets) {
            cmd.env("DISPLAY", format!(":{n}"));
            if let Some(xauthority) = self.xauthority(crate::desk::DeskId::PERSON) {
                cmd.env("XAUTHORITY", xauthority);
            }
        }
        cmd.env(ede_protocol::process::HELPERS_ENV, "1");
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::null());
        match self.helpers.journal.then(|| journal_stream(name)).flatten() {
            Some(out) => match out.try_clone() {
                Ok(err) => {
                    cmd.stdout(out).stderr(err);
                }
                Err(_) => {
                    cmd.stdout(out);
                }
            },
            None => {}
        }
        use std::os::unix::process::CommandExt;
        // Safety: prctl only, between fork and exec. It holds across exec.
        unsafe {
            cmd.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Some(cmd)
    }

    /// Starts helper `i`: its channel, its Wayland connection, its process.
    /// One that cannot start is tried again on the next tick.
    fn start_helper(&mut self, i: usize) {
        let spec = self.helpers.running[i].spec.clone();
        self.helpers.running[i].starts += 1;
        let starts = self.helpers.running[i].starts;
        // A scope the user manager refuses must not keep the panel away:
        // after a few quick deaths in a row it starts in the compositor's cgroup.
        let unit = (self.helpers.running[i].respawns < 3).then(|| format!("{}-p{}-{starts}.scope", spec.name, std::process::id()));
        let channel = match &spec.channel {
            // #EDE-172 (P13): the services daemon's intake, at fd 3 too.
            Some(Channel::Intake) => match self.services_intake() {
                Some(fd) => Some((None, fd, None)),
                None => {
                    tracing::error!(helper = spec.name, "its intake could not be made; trying again");
                    return;
                }
            },
            Some(channel) => match self.ipc_helper_channel(channel) {
                Some((conn, fd, grant)) => Some((Some(conn), fd, grant)),
                None => {
                    tracing::error!(helper = spec.name, "its channel could not be made; trying again");
                    return;
                }
            },
            None => None,
        };
        // #EDE-316: the secrets helper and, while it is one of ours, the
        // services daemon get a link intake ([`crate::services`]).
        let linked = spec.name == crate::services::SECRETS || (spec.name == crate::services::SERVICES && self.helpers.running.iter().any(|r| r.spec.name == crate::services::SECRETS));
        let link = if linked { self.secrets_link_intake(&spec.name) } else { None };
        let wayland = match spec.wayland {
            Some(Wayland::AtStart(kind)) => self.helper_wayland_client(kind),
            _ => None,
        };
        let Some(mut cmd) = self.helper_command(&spec.name, &spec.argv, &spec.env, unit.as_deref().filter(|_| self.spaces.units.is_some())) else { return };
        // #EDE-322: the polkit agent is a sealed prompt: the allow list, not
        // the helpers' deny list (no log filter, no crash reporting's DSN).
        if spec.name == POLKIT {
            cmd.env_clear().envs(self.sealed_env_for(&SEALED_POLKIT_ALSO)).envs(spec.env.iter().map(|(k, v)| (k, v)));
        }
        let (conn, fd, grant) = match channel {
            Some((conn, fd, grant)) => (conn, Some(fd), grant),
            None => (None, None, None),
        };
        let (client, wayland_fd) = match wayland {
            Some((client, fd)) => (Some(client), Some(fd)),
            None => (None, None),
        };
        let started = ede_protocol::process::hand_over(&mut cmd, fd, wayland_fd).and_then(|()| hand_over_link(&mut cmd, link)).and_then(|()| cmd.spawn());
        drop(cmd);
        let r = &mut self.helpers.running[i];
        match started {
            Ok(child) => {
                tracing::info!(helper = spec.name, pid = child.id(), unit = unit.as_deref().filter(|_| self.spaces.units.is_some()).unwrap_or("none"), "helper started");
                if let Some(state) = client.as_ref().and_then(|c| c.get_data::<ClientState>()) {
                    state.helper_pid.store(child.id(), std::sync::atomic::Ordering::Relaxed);
                }
                let exe = std::fs::metadata(&spec.argv[0]).ok().map(|m| (std::os::unix::fs::MetadataExt::dev(&m), std::os::unix::fs::MetadataExt::ino(&m)));
                r.spawned = crate::peer::stat_of(child.id()).map(|(start, _)| Spawned { pid: child.id(), start, exe });
                r.child = Some(child);
                r.conn = conn;
                r.grant = grant;
                r.unit = unit.filter(|_| self.spaces.units.is_some());
                r.started = Instant::now();
            }
            Err(e) => {
                tracing::error!(helper = spec.name, "{}: {e}", spec.argv[0]);
                if let Some(client) = client {
                    self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
                }
                if let Some(conn) = conn {
                    self.ipc_end_channel(conn, grant.as_ref());
                }
                let r = &mut self.helpers.running[i];
                r.respawns += 1;
                r.started = Instant::now();
            }
        }
    }

    /// Once a second: a helper that ended is started again (its channel
    /// and what it held go first), at once unless it keeps dying.
    pub fn helpers_tick(&mut self) {
        if !self.helpers.on && !self.helpers.polkit_alone {
            return;
        }
        for i in 0..self.helpers.running.len() {
            let r = &mut self.helpers.running[i];
            if let Some(child) = r.child.as_mut() {
                let (status, stopped) = match child.try_wait() {
                    Ok(None) => continue,
                    Ok(Some(status)) => (status.to_string(), stopped(&status)),
                    Err(e) => (e.to_string(), false),
                };
                // #ERR-57: a helper someone stopped (its scope stopped, a
                // `kill`, an update) is no fault of its own: a breadcrumb,
                // not an event. A crash, an OOM kill or a failed exit stays
                // an error. Either way it starts again: it is the session's.
                if stopped {
                    tracing::warn!(helper = r.spec.name, %status, "a helper of the session was stopped; starting it again");
                } else {
                    tracing::error!(helper = r.spec.name, %status, "a helper of the session ended; starting it again");
                }
                r.child = None;
                r.spawned = None;
                if r.started.elapsed() >= HEALTHY {
                    r.respawns = 0;
                }
                r.respawns += 1;
                if r.respawns > MAX_RESPAWNS {
                    let pause = Duration::from_secs(60.min(5 << (r.respawns - MAX_RESPAWNS - 1).min(4)));
                    tracing::error!(helper = r.spec.name, ?pause, "a helper keeps dying");
                    r.retry_at = Instant::now() + pause;
                }
                let (conn, grant) = (r.conn.take(), r.grant.take());
                r.unit = None;
                if let Some(conn) = conn {
                    self.ipc_end_channel(conn, grant.as_ref());
                }
            }
            let r = &self.helpers.running[i];
            if r.child.is_some() || (r.respawns > MAX_RESPAWNS && Instant::now() < r.retry_at) {
                continue;
            }
            self.start_helper(i);
        }
    }

    /// `open_wayland` on connection `conn` (#EDE-172 P4): a Wayland
    /// connection for the program the helper on that channel starts next;
    /// `None` = it is no helper's channel that asks for one.
    pub fn helper_wayland_for(&mut self, conn: u64) -> Option<OwnedFd> {
        let kind = self.helpers.running.iter().find(|r| r.conn == Some(conn) && r.child.is_some()).and_then(|r| match r.spec.wayland {
            Some(Wayland::Asked(kind)) => Some(kind),
            _ => None,
        })?;
        self.helper_wayland_client(kind).map(|(_, fd)| fd)
    }
}
