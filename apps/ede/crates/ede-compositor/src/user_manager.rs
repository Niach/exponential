//! #EDE-327 (review T1–T3): the facts about how a service was started, from
//! the person's systemd user manager, never from the process.
//!
//! A process's own `/proc/<pid>/environ` is its memory, its mappings show
//! what it chose to leave, and a tracer may come after any check. So an
//! Exponential daemon is trusted only as its user manager started it:
//!
//! - The user manager is found through ROOT's record: the system manager
//!   (pid 1, on the system bus at its fixed path) names the main process of
//!   `user@<uid>.service`, and the connection to `$XDG_RUNTIME_DIR/systemd/private`
//!   must have that process at its other end (`SO_PEERCRED`): the
//!   sockets under `/run/user/<uid>` are the person's to replace.
//! - The unit's main process is the asking one (the manager started it; a
//!   process moved into the unit's cgroup, or started by another program,
//!   is not), with `NotifyAccess=none` and no `PIDFile` (nothing but its end
//!   makes another process the main one).
//! - `ExecStart` is one command running the very file whose content was
//!   hashed; no `ExecStartPre`, `ExecStartPost`, `ExecCondition` or
//!   `ExecReload`; `Type=simple`; nothing of another root, image, bind
//!   mount or credential.
//! - The environment the unit gets (the manager's own, then the unit's
//!   `Environment=`, `UnsetEnvironment=`; no `EnvironmentFile=`) holds
//!   only [`allowed`] names; the session's own variables hold the values
//!   the compositor knows ([`Session`]).
//!
//! What cannot be asked, or is not answered, trusts nothing: the caller
//! falls back to asking the person ([`crate::consent`]).

use std::{
    collections::BTreeMap,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    time::Duration,
};

use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::private_bus::Bus;

/// How long one question to a manager may take.
const TIMEOUT: Duration = Duration::from_secs(2);
/// How long the user manager may take to answer on its private socket: it
/// answers between its own work (a real one took over 2 s in the eDE VM
/// right after restarting a unit), and the examination runs off the loop.
const MANAGER_TIMEOUT: Duration = Duration::from_secs(10);

/// The system bus, by its fixed path (never the compositor's environment).
const SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";

/// Where to reach the person's user manager.
#[derive(Clone, Debug)]
pub enum Access {
    /// The real one: root's `user@<uid>.service` and `/run/user/<uid>/systemd/private`.
    System { uid: u32 },
    /// A test's: its socket and the process that must serve it (what root's
    /// record would say).
    StandIn { socket: PathBuf, manager: u32 },
}

/// The values of the session's own variables, as the compositor knows them:
/// a daemon pointed at another bus, display or runtime directory is not
/// this session's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub runtime_dir: Option<String>,
    pub wayland_display: Option<String>,
    pub display: Option<String>,
    pub bus: Option<String>,
    pub desktop: Option<String>,
    /// The person's home, from the password database.
    pub home: Option<String>,
}

/// One `ExecStart=`-like command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub path: String,
    pub argv: Vec<String>,
}

/// What a user manager said about a service.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub main_pid: u32,
    pub kind: String,
    pub notify_access: String,
    pub pid_file: String,
    pub exec_start: Vec<Command>,
    /// `ExecStartPre`, `ExecStartPost`, `ExecCondition`, `ExecReload`: the names of those set.
    pub extra_commands: Vec<String>,
    /// The properties of the [`confines`] family that are set (names);
    /// `WorkingDirectory` is judged on its own ([`judge`]).
    pub set_elsewhere: Vec<String>,
    /// `WorkingDirectory` (`!` = may be missing; empty = the default).
    pub working_directory: String,
    pub environment: Vec<String>,
    pub environment_files: Vec<String>,
    pub unset_environment: Vec<String>,
    /// The manager's own environment, which every unit gets.
    pub manager_environment: Vec<String>,
    /// When the main process started (`ExecMainStartTimestampMonotonic`)
    /// and when the manager last loaded its units
    /// (`UnitsLoadTimestampMonotonic`), in its monotonic clock's µs.
    pub started: u64,
    pub units_loaded: u64,
    pub fragment: String,
    pub drop_ins: Vec<String>,
}

/// Asks the person's user manager about `unit` (a `*.service`).
pub fn unit(access: &Access, unit: &str) -> Result<Unit, String> {
    let (mut conn, path) = connect(access, unit)?;
    unit_over(&mut conn, path.as_str())
}

/// #EDE-327: the raw `GetAll` reply for the Service interface of `unit`
/// (little-endian D-Bus body, `a{sv}`): a real manager's, pinned in tests.
pub fn service_properties_raw(access: &Access, unit: &str) -> Result<Vec<u8>, String> {
    let (mut conn, path) = connect(access, unit)?;
    let (body, _) = conn.call_raw(path.as_str(), "org.freedesktop.DBus.Properties", "GetAll", &("org.freedesktop.systemd1.Service",))?;
    Ok(body)
}

/// The properties [`unit`] judges by, of a `GetAll` reply.
pub fn confining(all: &std::collections::HashMap<String, OwnedValue>) -> Vec<String> {
    let mut set: Vec<String> = all.iter().filter(|(name, value)| confines(name) && !neutral(name, value)).map(|(name, _)| name.clone()).collect();
    set.sort();
    set
}

const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const ROOT: &str = "/org/freedesktop/systemd1";

/// #EDE-327: what the unit watch reads when it begins
/// ([`crate::unit_watch::Facts`]); a unit the manager has not loaded has
/// no process and no files.
pub fn facts(access: &Access, unit: &str) -> Result<crate::unit_watch::Facts, String> {
    let mut conn = connect_manager(access)?;
    let mut facts = crate::unit_watch::Facts {
        unit_path: get(&mut conn, ROOT, MANAGER, "UnitPath")?,
        units_loaded: get(&mut conn, ROOT, MANAGER, "UnitsLoadTimestampMonotonic")?,
        ..Default::default()
    };
    let Ok(path) = call::<_, OwnedObjectPath>(&mut conn, ROOT, MANAGER, "GetUnit", &(unit,)) else { return Ok(facts) };
    let path = path.as_str();
    const SERVICE: &str = "org.freedesktop.systemd1.Service";
    facts.main_pid = get(&mut conn, path, SERVICE, "MainPID")?;
    facts.started = get(&mut conn, path, SERVICE, "ExecMainStartTimestampMonotonic")?;
    facts.view = Some(unit_over(&mut conn, path)?);
    Ok(facts)
}

/// #EDE-327 (B1): a connection to the person's user manager kept open by
/// the unit watch, which counts its finished reloads ([`Bus::reloads_done`])
/// and reads the unit as each load left it ([`Feed::view`]).
pub struct Feed {
    conn: Bus,
    unit: String,
}

/// The unit as one load of the manager left it.
#[derive(Clone, Debug)]
pub struct View {
    /// That load (`UnitsLoadTimestampMonotonic`, µs).
    pub loaded: u64,
    /// None = the manager did not hold the unit.
    pub unit: Option<Unit>,
    /// The reloads the manager had finished when it answered.
    pub reloads_done: u64,
}

impl Feed {
    pub fn open(access: &Access, unit: &str) -> Result<Feed, String> {
        let mut conn = connect_manager(access)?;
        // A direct connection gets the manager's signals; asked anyway.
        let _ = conn.call_raw(ROOT, MANAGER, "Subscribe", &());
        Ok(Feed { conn, unit: unit.to_string() })
    }

    pub fn fd(&self) -> std::os::fd::RawFd {
        self.conn.fd()
    }

    /// Reads what the manager sent; an error = the connection is gone.
    pub fn pump(&mut self) -> Result<(), String> {
        self.conn.pump()
    }

    pub fn reloads_done(&self) -> u64 {
        self.conn.reloads_done
    }

    /// The unit as the manager's current load left it: read between two
    /// reads of that load's time, again if they differ (a reload between).
    pub fn view(&mut self) -> Result<View, String> {
        for _ in 0..5 {
            let before: u64 = get(&mut self.conn, ROOT, MANAGER, "UnitsLoadTimestampMonotonic")?;
            let reloads_done = self.conn.reloads_done;
            let unit = match call::<_, OwnedObjectPath>(&mut self.conn, ROOT, MANAGER, "GetUnit", &(self.unit.as_str(),)) {
                Ok(path) => Some(unit_over(&mut self.conn, path.as_str())?),
                Err(e) if e.contains("NoSuchUnit") => None,
                Err(e) => return Err(e),
            };
            let after: u64 = get(&mut self.conn, ROOT, MANAGER, "UnitsLoadTimestampMonotonic")?;
            if after == before {
                return Ok(View { loaded: before, unit, reloads_done });
            }
        }
        Err("the manager kept reloading while its unit was read".into())
    }
}

/// Whether two views of the unit judge alike: everything [`judge`] reads
/// of the unit but the process, its start, the load and the manager's own
/// environment (that changes without a load; [`not_unset`] covers it).
pub fn same_view(a: &Unit, b: &Unit) -> bool {
    let plain = |u: &Unit| Unit { main_pid: 0, started: 0, units_loaded: 0, manager_environment: Vec::new(), ..u.clone() };
    plain(a) == plain(b)
}

/// The manager's last load of its units (monotonic µs).
pub fn units_loaded(access: &Access) -> Result<u64, String> {
    let mut conn = connect_manager(access)?;
    get(&mut conn, ROOT, MANAGER, "UnitsLoadTimestampMonotonic")
}

fn connect(access: &Access, unit: &str) -> Result<(Bus, OwnedObjectPath), String> {
    let mut conn = connect_manager(access)?;
    let path: OwnedObjectPath = call(&mut conn, ROOT, MANAGER, "GetUnit", &(unit,))?;
    Ok((conn, path))
}

fn connect_manager(access: &Access) -> Result<Bus, String> {
    let (socket, manager) = match access {
        Access::System { uid } => (PathBuf::from(format!("/run/user/{uid}/systemd/private")), user_manager_pid(*uid)?),
        Access::StandIn { socket, manager } => (socket.clone(), *manager),
    };
    let stream = std::os::unix::net::UnixStream::connect(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let peer = peer_pid(&stream)?;
    if peer != manager {
        return Err(format!("{} is served by process {peer}, not the user manager ({manager})", socket.display()));
    }
    stream.set_read_timeout(Some(MANAGER_TIMEOUT)).ok();
    stream.set_write_timeout(Some(MANAGER_TIMEOUT)).ok();
    Bus::open(stream).map_err(|e| format!("the user manager: {e}"))
}

fn unit_over(conn: &mut Bus, path: &str) -> Result<Unit, String> {
    const SERVICE: &str = "org.freedesktop.systemd1.Service";
    let mut extra_commands = Vec::new();
    for name in ["ExecStartPre", "ExecStartPost", "ExecCondition", "ExecReload"] {
        if !commands(conn, path, name)?.is_empty() {
            extra_commands.push(name.to_string());
        }
    }
    // #EDE-327 (review N4): the whole family that changes what the
    // process sees of the file system, its namespaces, its credentials or
    // its directory, read in one call and refused by family, not by name.
    let all: std::collections::HashMap<String, OwnedValue> = call(conn, path, "org.freedesktop.DBus.Properties", "GetAll", &(SERVICE,))?;
    let set_elsewhere = confining(&all);
    let working_directory = all.get("WorkingDirectory").and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
    let environment_files: Vec<(String, bool)> = get(conn, path, SERVICE, "EnvironmentFiles")?;
    Ok(Unit {
        main_pid: get(conn, path, SERVICE, "MainPID")?,
        kind: get(conn, path, SERVICE, "Type")?,
        notify_access: get(conn, path, SERVICE, "NotifyAccess")?,
        pid_file: get(conn, path, SERVICE, "PIDFile")?,
        exec_start: commands(conn, path, "ExecStart")?,
        extra_commands,
        set_elsewhere,
        working_directory,
        environment: get(conn, path, SERVICE, "Environment")?,
        environment_files: environment_files.into_iter().map(|(f, _)| f).collect(),
        unset_environment: get(conn, path, SERVICE, "UnsetEnvironment")?,
        manager_environment: get(conn, "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager", "Environment")?,
        fragment: get(conn, path, "org.freedesktop.systemd1.Unit", "FragmentPath")?,
        drop_ins: get(conn, path, "org.freedesktop.systemd1.Unit", "DropInPaths")?,
        started: get(conn, path, SERVICE, "ExecMainStartTimestampMonotonic")?,
        units_loaded: get(conn, "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager", "UnitsLoadTimestampMonotonic")?,
    })
}

/// Root's record of the person's user manager: the main process of
/// `user@<uid>.service`, as the system manager (pid 1) says.
fn user_manager_pid(uid: u32) -> Result<u32, String> {
    let conn = zbus::blocking::connection::Builder::address(SYSTEM_BUS)
        .and_then(|b| b.method_timeout(TIMEOUT).build())
        .map_err(|e| format!("the system bus: {e}"))?;
    let owner: u32 = conn
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &("org.freedesktop.systemd1",))
        .and_then(|m| m.body().deserialize())
        .map_err(|e| format!("the system manager: {e}"))?;
    if owner != 1 {
        return Err(format!("org.freedesktop.systemd1 is process {owner}, not the system manager"));
    }
    let path: OwnedObjectPath = conn
        .call_method(Some("org.freedesktop.systemd1"), "/org/freedesktop/systemd1", Some("org.freedesktop.systemd1.Manager"), "GetUnit", &(format!("user@{uid}.service"),))
        .and_then(|m| m.body().deserialize())
        .map_err(|e| format!("user@{uid}.service: {e}"))?;
    let value: OwnedValue = conn
        .call_method(Some("org.freedesktop.systemd1"), path.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.systemd1.Service", "MainPID"))
        .and_then(|m| m.body().deserialize())
        .map_err(|e| format!("user@{uid}.service: {e}"))?;
    let pid = u32::try_from(value).map_err(|e| format!("user@{uid}.service's MainPID: {e}"))?;
    if pid == 0 {
        return Err(format!("user@{uid}.service runs no manager"));
    }
    Ok(pid)
}

/// The process at the other end of `stream`.
fn peer_pid(stream: &std::os::unix::net::UnixStream) -> Result<u32, String> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // Safety: a valid socket and a buffer of the size given.
    let rc = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if rc != 0 || cred.pid <= 0 {
        return Err(format!("the user manager's socket: {}", std::io::Error::last_os_error()));
    }
    Ok(cred.pid as u32)
}

fn call<B, R>(conn: &mut Bus, path: &str, iface: &str, method: &str, body: &B) -> Result<R, String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> serde::Deserialize<'d>,
{
    conn.call(path, iface, method, body)
}

fn value(conn: &mut Bus, path: &str, iface: &str, name: &str) -> Result<OwnedValue, String> {
    conn.call(path, "org.freedesktop.DBus.Properties", "Get", &(iface, name))
}

fn get<T>(conn: &mut Bus, path: &str, iface: &str, name: &str) -> Result<T, String>
where
    T: TryFrom<OwnedValue>,
    T::Error: std::fmt::Display,
{
    let v = value(conn, path, iface, name).map_err(|e| format!("{name}: {e}"))?;
    T::try_from(v).map_err(|e| format!("{name}: {e}"))
}

/// #EDE-327 (review N4): a `org.freedesktop.systemd1.Service` property of
/// the families that change the process's view (mounts, paths, namespaces,
/// root and images, credentials, users, its directories), by name's shape
/// so that one a newer systemd adds is in too. The policies of images
/// (which matter only with an image, itself refused) and directory modes
/// are not.
pub fn confines(name: &str) -> bool {
    const PREFIXES: &[&str] = &["Protect", "Private", "Bind", "Root", "Mount", "Temporary", "Inaccessible", "ReadOnly", "ReadWrite", "Extension", "NoExec", "OpenFile", "Dynamic", "ProcSubset", "WorkingDirectory", "Supplementary", "User", "Group", "Personality", "SELinux", "AppArmor", "SmackProcess"];
    const DIRECTORIES: &[&str] = &["RuntimeDirectory", "StateDirectory", "CacheDirectory", "LogsDirectory", "ConfigurationDirectory"];
    // Restrictions only narrow what it may do; images' policies matter
    // only with an image (itself refused); modes and times are no paths.
    if name.starts_with("Restrict") || name.starts_with("Delegate") || name.ends_with("Policy") || name.ends_with("Mode") || name.contains("Timestamp") {
        return false;
    }
    PREFIXES.iter().any(|p| name.starts_with(p)) || DIRECTORIES.contains(&name) || matches!(name, "ExecPaths" | "ExecSearchPath") || name.ends_with("Paths") || name.contains("Credential") || name.contains("Namespace")
}

/// The value a [`confines`] property has when nothing set it.
/// `WorkingDirectory` is always "neutral" here: [`judge`] holds it to the
/// person's home.
fn neutral(name: &str, value: &zbus::zvariant::Value<'_>) -> bool {
    use zbus::zvariant::Value;
    match value {
        Value::Str(_) if name == "WorkingDirectory" => true,
        Value::Str(s) => matches!(s.as_str(), "" | "no" | "default" | "all"),
        Value::Array(a) => a.is_empty(),
        Value::Bool(b) => !*b,
        Value::U64(n) => *n == 0,
        Value::U32(n) => *n == 0,
        Value::I32(n) => *n == 0,
        // `(bs)` (SELinuxContext, AppArmorProfile, SmackProcessLabel): unset is `(false, "")`.
        Value::Structure(fields) => fields.fields().iter().all(|f| neutral(name, f)),
        Value::Value(inner) => neutral(name, inner),
        _ => false,
    }
}

type ExecTuple = (String, Vec<String>, bool, u64, u64, u64, u64, u32, i32, i32);

fn commands(conn: &mut Bus, path: &str, name: &str) -> Result<Vec<Command>, String> {
    let v = value(conn, path, "org.freedesktop.systemd1.Service", name).map_err(|e| format!("{name}: {e}"))?;
    let list: Vec<ExecTuple> = Vec::try_from(v).map_err(|e| format!("{name}: {e}"))?;
    Ok(list.into_iter().map(|(path, argv, ..)| Command { path, argv }).collect())
}

/// The variables a trusted daemon's environment may hold, by name, and why
/// each cannot load code into it. Everything else (every `LD_*`,
/// `GCONV_PATH`, `GLIBC_TUNABLES`, `LOCPATH`, `NSS_*`, `MALLOC_*`,
/// `OPENSSL_*`, every `EXP_*`: the daemon's data dir, server and config) is
/// refused.
pub fn allowed(name: &str) -> bool {
    // The login's basics; `PATH` only chooses which programs the daemon
    // starts as children (the agents' door, #EXP-2805), never code in it.
    const BASICS: &[&str] = &["HOME", "USER", "LOGNAME", "SHELL", "PWD", "SHLVL", "_", "LANG", "LANGUAGE", "TZ", "PATH", "TERM", "COLORTERM"];
    // Session plumbing: addresses and names, no code.
    const SESSION: &[&str] = &[
        "XAUTHORITY",
        "DESKTOP_SESSION",
        "GDMSESSION",
        "GDM_LANG",
        "GNOME_DESKTOP_SESSION_ID",
        "SESSION_MANAGER",
        "SSH_AUTH_SOCK",
        "GPG_AGENT_INFO",
        "GSM_SKIP_SSH_AGENT_WORKAROUND",
        "XCURSOR_THEME",
        "XCURSOR_SIZE",
        "XMODIFIERS",
        "ZEITGEIST_DATA_PATH",
        // eDE's own (ede-session exports them): names, no code.
        "EDE_ICON_THEME",
        "EDE_HELPERS_SPAWNED",
        "EDE_SAFE_MODE",
        // ede-session's toolkit hints: which backend a toolkit picks.
        "MOZ_ENABLE_WAYLAND",
        "QT_QPA_PLATFORM",
        "ELECTRON_OZONE_PLATFORM_HINT",
        "_JAVA_AWT_WM_NONREPARENTING",
    ];
    // A toolkit's modules: they load code into GTK, Qt or Clutter alone,
    // and the daemon links none ([`TOOLKIT`], checked by [`links_only_system_libraries`]).
    if TOOLKIT.contains(&name) {
        return true;
    }
    if BASICS.contains(&name) || SESSION.contains(&name) || SESSION_VALUES.contains(&name) {
        return true;
    }
    // Locale names (`LOCPATH`, where locales are loaded from, is not one);
    // the XDG session's names and directories (the base directories are
    // held to the person's home, [`judge`]).
    name.strip_prefix("LC_").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase()))
        || name.strip_prefix("IM_CONFIG_").is_some_and(|rest| !rest.is_empty())
        || name.starts_with("XDG_")
}

/// The toolkits' variables [`allowed`] lets through for a binary that
/// links no toolkit.
pub const TOOLKIT: &[&str] = &["GTK_MODULES", "GTK3_MODULES", "GTK_IM_MODULE", "QT_IM_MODULE", "QT_IM_MODULES", "QT_ACCESSIBILITY", "QT_QPA_PLATFORMTHEME", "QTWEBENGINE_DICTIONARIES_PATH", "CLUTTER_IM_MODULE"];

/// The session's own variables, held to the compositor's values.
const SESSION_VALUES: &[&str] = &["XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP"];

/// The libraries a binary may link for the toolkit variables to load
/// nothing into it: the C and C++ runtimes.
pub const SYSTEM_LIBRARIES: &[&str] = &["libc.so.6", "libm.so.6", "libgcc_s.so.1", "libstdc++.so.6", "libpthread.so.0", "libdl.so.2", "librt.so.1", "ld-linux-x86-64.so.2", "ld-linux-aarch64.so.1"];

/// The environment the unit's process got: the manager's, then the
/// unit's, minus what it unsets.
pub fn environment(unit: &Unit) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for entry in unit.manager_environment.iter().chain(&unit.environment) {
        if let Some((k, v)) = entry.split_once('=') {
            env.insert(k.to_string(), v.to_string());
        }
    }
    for entry in &unit.unset_environment {
        match entry.split_once('=') {
            Some((k, v)) => {
                if env.get(k).is_some_and(|now| now == v) {
                    env.remove(k);
                }
            }
            None => {
                env.remove(entry.as_str());
            }
        }
    }
    env
}

/// #EDE-327: the names of [`ede_protocol::runs_on::UNSET`] the unit does
/// not unset (an older CLI's unit: all of them).
pub fn not_unset(unit: &Unit) -> Vec<&'static str> {
    ede_protocol::runs_on::UNSET.iter().copied().filter(|name| !unit.unset_environment.iter().any(|u| u == name)).collect()
}

/// What the daemon's arguments may be: `daemon --foreground`, with the
/// installer's `--label <text>` (the device's shown name).
pub fn cli_arguments(args: &[String]) -> bool {
    match args {
        [d, f] => d == "daemon" && f == "--foreground",
        [d, f, l, _] => d == "daemon" && f == "--foreground" && l == "--label",
        _ => false,
    }
}

/// Whether `unit` started process `pid` running file `exe` (device,
/// inode) the way a trusted daemon is started, in `session`; `cli` holds
/// its arguments to the CLI's ([`cli_arguments`]); `needed` = the
/// binary's `DT_NEEDED` list. Why not, otherwise.
pub fn judge(unit: &Unit, pid: u32, exe: (u64, u64), needed: &[String], session: &Session, cli: bool) -> Result<(), String> {
    if unit.main_pid != pid {
        return Err(format!("it is not its unit's main process (that is {})", unit.main_pid));
    }
    if unit.notify_access != "none" || !unit.pid_file.is_empty() {
        return Err(format!("another process may become its unit's main one (NotifyAccess={}, PIDFile={})", unit.notify_access, unit.pid_file));
    }
    if unit.kind != "simple" {
        return Err(format!("its unit is Type={}, not simple", unit.kind));
    }
    let [command] = unit.exec_start.as_slice() else { return Err(format!("its unit has {} ExecStart commands", unit.exec_start.len())) };
    let file = std::fs::metadata(&command.path).map_err(|e| format!("{}: {e}", command.path))?;
    if (file.dev(), file.ino()) != exe {
        return Err(format!("its unit runs {}, not the file it runs", command.path));
    }
    if command.argv.first() != Some(&command.path) {
        return Err("its unit names it otherwise".into());
    }
    if cli && !cli_arguments(&command.argv[1..]) {
        return Err(format!("its unit starts it with {:?}, not `daemon --foreground`", &command.argv[1..]));
    }
    if !unit.extra_commands.is_empty() {
        return Err(format!("its unit also runs {}", unit.extra_commands.join(", ")));
    }
    if !unit.set_elsewhere.is_empty() {
        return Err(format!("its unit sets {}", unit.set_elsewhere.join(", ")));
    }
    // A user manager starts its services in the person's home (`!` = it
    // may be missing): that, or nothing said, and no other directory.
    let directory = unit.working_directory.strip_prefix('!').unwrap_or(&unit.working_directory);
    if !(directory.is_empty() || directory == "~" || session.home.as_deref() == Some(directory)) {
        return Err(format!("its unit starts it in {}", unit.working_directory));
    }
    if !unit.environment_files.is_empty() {
        return Err("its unit reads an EnvironmentFile".into());
    }
    if cli {
        // #EDE-327 (N1, N3): what the manager's environment may carry in
        // and take out again unseen never reaches the daemon.
        let missing = not_unset(unit);
        if !missing.is_empty() {
            return Err(format!("its unit does not unset {}", missing.join(", ")));
        }
    }
    let env = environment(unit);
    let refused: Vec<&str> = env.keys().map(String::as_str).filter(|k| !allowed(k)).collect();
    if !refused.is_empty() {
        return Err(format!("its environment holds {}", refused.join(", ")));
    }
    if env.keys().any(|k| TOOLKIT.contains(&k.as_str())) && !needed.iter().all(|lib| SYSTEM_LIBRARIES.contains(&lib.as_str())) {
        return Err(format!("it links {} and its environment names a toolkit's modules", needed.join(", ")));
    }
    environment_values(&env, session)?;
    Ok(())
}

/// #EDE-327 (the retake; the architect): a [`judge`] refusal that is about
/// the environment the unit's process gets (the manager's, e.g. `systemctl
/// --user set-environment`, or the unit's own): a setting, told as
/// `not_defaults`, not as a start outside the service. The unit's own shape
/// (its process, commands, directory, files, what it unsets) is not.
pub fn environment_refusal(why: &str) -> bool {
    why.starts_with("its environment holds ")
        || why.ends_with(" and its environment names a toolkit's modules")
        || why == "the person's home is unknown"
        || (why.starts_with("its ") && (why.ends_with(" is not this session's") || why.ends_with(" is not the person's") || why.ends_with(" is not the person's default") || why.ends_with(", neither a system directory nor the person's own")))
}

/// #EDE-327 (the reader on #489): the VALUE rules for a daemon's
/// environment, one function for the unit's judge ([`judge`]) and the
/// daemon's own environ at its examination (`signed::daemon_environment`):
/// the session's values are this session's, HOME and the base
/// directories the person's defaults, and `XDG_DATA_DIRS` /
/// `XDG_CONFIG_DIRS` system directories (or inside the person's own
/// matching base directory, which comes first in every search anyway:
/// Flatpak's user-environment generator puts
/// `~/.local/share/flatpak/exports/share` there on every login).
pub fn environment_values(env: &BTreeMap<String, String>, session: &Session) -> Result<(), String> {
    let expect = |name: &str| -> Option<String> {
        match name {
            "XDG_RUNTIME_DIR" => session.runtime_dir.clone(),
            "WAYLAND_DISPLAY" => session.wayland_display.clone(),
            "DISPLAY" => session.display.clone(),
            "DBUS_SESSION_BUS_ADDRESS" => session.bus.clone(),
            "XDG_SESSION_TYPE" => Some("wayland".into()),
            "XDG_CURRENT_DESKTOP" => session.desktop.clone(),
            _ => None,
        }
    };
    for name in SESSION_VALUES {
        if let Some(value) = env.get(*name) {
            if expect(name).as_deref() != Some(value.as_str()) {
                return Err(format!("its {name} is not this session's"));
            }
        }
    }
    // Its home and base directories are the person's own defaults.
    if let Some(home) = &session.home {
        if env.get("HOME").is_some_and(|h| h != home) {
            return Err("its HOME is not the person's".into());
        }
        for (name, default) in [("XDG_CONFIG_HOME", ".config"), ("XDG_DATA_HOME", ".local/share"), ("XDG_STATE_HOME", ".local/state"), ("XDG_CACHE_HOME", ".cache")] {
            if env.get(name).is_some_and(|v| Path::new(v) != Path::new(home).join(default)) {
                return Err(format!("its {name} is not the person's default"));
            }
        }
    } else if ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"].iter().any(|n| env.contains_key(*n)) {
        return Err("the person's home is unknown".into());
    }
    for (name, own) in [("XDG_DATA_DIRS", ".local/share"), ("XDG_CONFIG_DIRS", ".config")] {
        let Some(value) = env.get(name) else { continue };
        for dir in value.split(':').filter(|d| !d.is_empty()) {
            let path = Path::new(dir);
            let plain = path.is_absolute() && path.components().all(|c| !matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir));
            // The reader on #489: a system directory by its prefix and by
            // its owner, root, writable by nobody else (the nearest one
            // that exists, at the examination).
            let system = ["/usr", "/etc", "/var/lib", "/opt"].iter().any(|root| path.starts_with(root)) && root_owned(path);
            let persons = session.home.as_ref().is_some_and(|home| path.starts_with(Path::new(home).join(own)));
            if !(plain && (system || persons)) {
                return Err(format!("its {name} names {dir}, neither a system directory nor the person's own"));
            }
        }
    }
    Ok(())
}

/// Whether `path`, or the nearest of its parents that exists, is root's
/// and writable by nobody else (group and others), and so is every
/// directory above it up to `/` (the reader: else a parent's owner could
/// rename it away), symlinks resolved.
fn root_owned(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let root_only = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0);
    let Some(real) = path.ancestors().find_map(|p| std::fs::canonicalize(p).ok()) else { return false };
    real.ancestors().all(root_only)
}

/// The person's home (the password database).
pub fn home_of(uid: u32) -> Option<String> {
    let mut buf = vec![0u8; 16 * 1024];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // Safety: every pointer is to a live buffer of the size given.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr().cast(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() || pwd.pw_dir.is_null() {
        return None;
    }
    // Safety: getpwuid_r filled pw_dir with a C string in buf.
    Some(unsafe { std::ffi::CStr::from_ptr(pwd.pw_dir) }.to_string_lossy().into_owned())
}

/// The `DT_NEEDED` libraries of the ELF file `bytes` (64-bit, little-endian).
pub fn needed(bytes: &[u8]) -> Result<Vec<String>, String> {
    crate::elf::parse(bytes).map(|elf| elf.needed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reader on #489: a system directory of XDG_DATA_DIRS or
    /// XDG_CONFIG_DIRS counts by its owner too (the nearest that exists).
    #[test]
    fn a_system_directory_is_roots_and_writable_by_nobody_else() {
        assert!(root_owned(Path::new("/usr/share")));
        assert!(root_owned(Path::new("/var/lib/exponential-desktop-e489-not-there/share")), "the nearest that exists: /var/lib");
        let mine = tempfile::tempdir().unwrap();
        assert!(!root_owned(&mine.path().join("share")), "the person's own directory");
    }

    fn unit_running(exe: &Path, pid: u32, args: &[&str]) -> Unit {
        let path = exe.to_string_lossy().into_owned();
        let mut argv = vec![path.clone()];
        argv.extend(args.iter().map(|a| a.to_string()));
        Unit {
            main_pid: pid,
            kind: "simple".into(),
            notify_access: "none".into(),
            exec_start: vec![Command { path, argv }],
            manager_environment: vec!["HOME=/home/p".into(), "PATH=/usr/bin".into(), "GTK_MODULES=gail".into(), "LANG=de_AT.UTF-8".into(), "LC_TIME=de_AT.UTF-8".into()],
            environment: vec!["XDG_RUNTIME_DIR=/run/user/1000".into(), "WAYLAND_DISPLAY=wayland-1".into(), "DISPLAY=:0".into(), "XDG_SESSION_TYPE=wayland".into()],
            unset_environment: ede_protocol::runs_on::UNSET.iter().map(|n| n.to_string()).collect(),
            started: 2_000_000,
            units_loaded: 1_000_000,
            ..Unit::default()
        }
    }

    fn session() -> Session {
        Session { runtime_dir: Some("/run/user/1000".into()), wayland_display: Some("wayland-1".into()), display: Some(":0".into()), bus: None, desktop: Some("Exponential".into()), home: Some("/home/p".into()) }
    }

    /// #EDE-327: against a real user manager (the eDE VM, as the person):
    /// what it says of `exponential-daemon.service` and how its main
    /// process is judged; `EDE327_PIDS` = more processes whose code is
    /// checked (the signed app).
    #[test]
    #[ignore = "a real user manager (the eDE VM)"]
    fn a_real_manager_and_its_daemon() {
        use std::os::unix::fs::MetadataExt;
        // Safety: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let asked = std::time::Instant::now();
        let unit = unit(&Access::System { uid }, crate::signed::CLI_UNIT);
        println!("@@ unit after {:?}: {unit:#?}", asked.elapsed());
        if let Ok(raw) = service_properties_raw(&Access::System { uid }, crate::signed::CLI_UNIT) {
            let _ = std::fs::write("/tmp/e327/getall.bin", raw);
        }
        let unit = unit.unwrap();
        let exe = std::fs::metadata(format!("/proc/{}/exe", unit.main_pid)).unwrap();
        let elf = crate::elf::parse(&std::fs::read(format!("/proc/{}/exe", unit.main_pid)).unwrap()).unwrap();
        let var = |n: &str| std::env::var(n).ok();
        let session = Session { runtime_dir: var("XDG_RUNTIME_DIR"), wayland_display: var("WAYLAND_DISPLAY"), display: var("DISPLAY"), bus: var("DBUS_SESSION_BUS_ADDRESS"), desktop: var("XDG_CURRENT_DESKTOP"), home: home_of(uid) };
        println!("@@ judge {:?}", judge(&unit, unit.main_pid, (exe.dev(), exe.ino()), &elf.needed, &session, true));
        println!("@@ hardened {:?}", elf.hardened());
        // What the VM's stand-in daemon read at main, as the CLI states it.
        if let Ok(read) = std::fs::read_to_string("/tmp/e327/said") {
            let lines: Vec<&str> = read.lines().collect();
            let value = |n: &str| lines.iter().find_map(|l| l.strip_prefix(&format!("{n}=")).map(str::to_string));
            let data_dir = value("EXP_DATA_DIR").or_else(|| value("XDG_DATA_HOME").map(|d| format!("{d}/exponential"))).or_else(|| value("HOME").map(|h| format!("{h}/.local/share/exponential"))).unwrap_or_default();
            let exp_env = lines.iter().filter(|l| l.starts_with("EXP_")).map(|l| l.split('=').next().unwrap().to_string()).collect();
            let dirs = lines.iter().filter(|l| ede_protocol::runs_on::DIRS.iter().any(|d| l.starts_with(&format!("{d}=")))).map(|l| l.to_string()).collect();
            let said = ede_protocol::RunsOn { data_dir, exp_env, dirs, server: None, account: None, email: None };
            println!("@@ runs_on {:?}", crate::consent::runs_on_defaults(Some(&said), home_of(uid).as_deref()));
        }
        println!("@@ injected {:?}", crate::signed::injected(unit.main_pid));
        let file = crate::peer::Exe { dev: exe.dev(), ino: exe.ino(), path: std::fs::read_link(format!("/proc/{}/exe", unit.main_pid)).unwrap(), uid: exe.uid(), mode: exe.mode() };
        println!("@@ mappings {:?}", crate::signed::untampered_system(unit.main_pid, &file, None));
        let env = std::fs::read(format!("/proc/{}/environ", unit.main_pid)).unwrap_or_default();
        println!("@@ environ {:?}", String::from_utf8_lossy(&env).split('\0').filter(|v| v.starts_with("LD_") || v.starts_with("EXP_") || v.starts_with("HIDE_") || v.starts_with("XXX")).collect::<Vec<_>>());
        let started = std::time::Instant::now();
        println!("@@ code_written {:?} ({:?})", crate::signed::code_written(unit.main_pid), started.elapsed());
        for pid in var("EDE327_PIDS").unwrap_or_default().split_whitespace().filter_map(|p| p.parse::<u32>().ok()) {
            let started = std::time::Instant::now();
            println!("@@ pid {pid} code_written {:?} ({:?})", crate::signed::code_written(pid), started.elapsed());
        }
    }

    /// #EDE-327: a real manager's `GetAll` of the Service interface (systemd
    /// 259, Ubuntu 26.04, the unit `exponential daemon install` writes, in
    /// the eDE VM): nothing of the family is set at its defaults, and the
    /// working directory is the manager's default, `!<home>`.
    #[test]
    fn a_real_managers_defaults_confine_nothing() {
        use zbus::zvariant::serialized::{Context, Data};
        let raw = include_bytes!("../tests/fixtures/systemd-259-service-getall.bin");
        let data = Data::new(&raw[..], Context::new_dbus(zbus::zvariant::LE, 0));
        let (all, _): (std::collections::HashMap<String, OwnedValue>, _) = data.deserialize_for_signature("a{sv}").unwrap();
        assert!(all.len() > 150, "{}", all.len());
        assert_eq!(confining(&all), Vec::<String>::new());
        assert_eq!(String::try_from(all["WorkingDirectory"].clone()).unwrap(), "!/home/niach");
    }

    #[test]
    fn the_view_changing_family_is_refused_whole() {
        use zbus::zvariant::{OwnedValue, Value};
        for name in ["InaccessiblePaths", "ReadOnlyPaths", "ReadWritePaths", "ProtectHome", "ProtectSystem", "PrivateTmp", "PrivateMounts", "OpenFile", "LoadCredential", "ImportCredential", "BindPaths", "TemporaryFileSystem", "RootDirectory", "RootImage", "MountImages", "ExtensionDirectories", "NetworkNamespacePath", "ExecPaths", "NoExecPaths", "ExecSearchPath", "StateDirectory", "DynamicUser", "WorkingDirectory", "SomeFutureThingPaths", "User", "SELinuxContext"] {
            assert!(confines(name), "{name}");
        }
        for name in ["ExecStart", "Environment", "MainPID", "RestrictNamespaces", "RootImagePolicy", "StateDirectoryMode", "RuntimeMaxUSec", "Nice"] {
            assert!(!confines(name), "{name}");
        }
        let v = |v: Value<'static>| OwnedValue::try_from(v).unwrap();
        assert!(neutral("ProtectHome", &v(Value::from("no"))) && !neutral("ProtectHome", &v(Value::from("read-only"))));
        assert!(neutral("ProtectProc", &v(Value::from("default"))) && neutral("ProcSubset", &v(Value::from("all"))));
        assert!(neutral("PrivateTmp", &v(Value::from(false))) && !neutral("PrivateTmp", &v(Value::from(true))));
        assert!(neutral("InaccessiblePaths", &v(Value::from(Vec::<String>::new()))) && !neutral("InaccessiblePaths", &v(Value::from(vec!["/x".to_string()]))));
        assert!(neutral("MountFlags", &v(Value::from(0u64))) && !neutral("MountFlags", &v(Value::from(1u64))));
        assert!(neutral("SELinuxContext", &v(Value::from((false, String::new())))) && !neutral("SELinuxContext", &v(Value::from((true, "x".to_string())))));
        assert!(!neutral("RootDirectory", &v(Value::from("/srv/root"))));
    }

    #[test]
    fn the_shipped_unit_is_trusted_and_each_change_is_not() {
        let exe = std::env::current_exe().unwrap();
        let m = std::fs::metadata(&exe).unwrap();
        let id = (m.dev(), m.ino());
        let libc = vec!["libc.so.6".to_string()];
        let good = unit_running(&exe, 42, &["daemon", "--foreground"]);
        assert_eq!(judge(&good, 42, id, &libc, &session(), true), Ok(()));
        let labelled = unit_running(&exe, 42, &["daemon", "--foreground", "--label", "mint"]);
        assert_eq!(judge(&labelled, 42, id, &libc, &session(), true), Ok(()));
        let refused = |change: &dyn Fn(&mut Unit), what: &str| {
            let mut u = good.clone();
            change(&mut u);
            assert!(judge(&u, 42, id, &libc, &session(), true).is_err(), "{what}");
        };
        refused(&|u| u.main_pid = 41, "moved into the cgroup, or started by another program");
        refused(&|u| u.notify_access = "all".into(), "NotifyAccess");
        refused(&|u| u.pid_file = "/tmp/pid".into(), "PIDFile");
        refused(&|u| u.kind = "forking".into(), "Type");
        refused(&|u| u.exec_start[0].argv.push("--data-dir=/tmp/x".into()), "another data dir");
        refused(&|u| u.exec_start[0].argv = vec![u.exec_start[0].path.clone(), "daemon".into()], "not --foreground");
        refused(&|u| u.exec_start[0].path = "/bin/sh".into(), "another file");
        refused(&|u| u.exec_start.push(u.exec_start[0].clone()), "two commands");
        refused(&|u| u.extra_commands = vec!["ExecStartPre".into()], "ExecStartPre");
        refused(&|u| u.set_elsewhere = vec!["BindPaths".into()], "BindPaths");
        refused(&|u| u.working_directory = "/tmp".into(), "another directory");
        for home in ["", "~", "!~"] {
            let mut u = good.clone();
            u.working_directory = home.into();
            assert_eq!(judge(&u, 42, id, &libc, &session(), true), Ok(()), "{home}");
        }
        if let Some(home) = session().home {
            let mut u = good.clone();
            u.working_directory = format!("!{home}");
            assert_eq!(judge(&u, 42, id, &libc, &session(), true), Ok(()), "the manager's own default");
        }
        refused(&|u| u.environment_files = vec!["/home/p/env".into()], "EnvironmentFile");
        for var in ["EXP_SERVER=https://elsewhere", "EXP_DATA_DIR=/tmp", "PYTHONPATH=/tmp", "NSS_X=1", "MALLOC_ARENA_MAX=1", "LD_NEW_THING=1"] {
            refused(&|u| u.environment.push(var.into()), var);
            refused(&|u| u.manager_environment.push(var.into()), var);
        }
        // #EDE-327 (N1, N3): the unit unsets what loads code, wherever it
        // was set; a unit that does not, or reloaded since it started, is
        // not the one judged.
        for var in ["LD_PRELOAD=/tmp/x.so", "LD_LIBRARY_PATH=/tmp", "LD_AUDIT=/tmp/a.so", "GCONV_PATH=/tmp", "GLIBC_TUNABLES=x", "LOCPATH=/tmp", "OPENSSL_CONF=/tmp/c"] {
            let mut u = good.clone();
            u.manager_environment.push(var.into());
            u.environment.push(var.into());
            assert_eq!(judge(&u, 42, id, &libc, &session(), true), Ok(()), "{var} is unset");
            u.unset_environment.retain(|n| !var.starts_with(&format!("{n}=")));
            assert!(judge(&u, 42, id, &libc, &session(), true).unwrap_err().contains("does not unset"), "{var}");
        }
        refused(&|u| u.unset_environment.clear(), "the old unit, no UnsetEnvironment");
        // Whether the unit judged is the one it started from is the unit
        // watch's ([`crate::unit_watch::verdict`]), not the judge's.
        refused(&|u| u.environment.push("WAYLAND_DISPLAY=wayland-9".into()), "another display");
        refused(&|u| u.environment.push("DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/bus".into()), "another bus");
        refused(&|u| u.environment.push("XDG_CONFIG_HOME=/tmp/cfg".into()), "another config dir");
        refused(&|u| u.environment.push("HOME=/tmp".into()), "another home");
        // The retake: what the environment holds is a setting
        // (`not_defaults`); the unit's own shape is not.
        let why = |change: &dyn Fn(&mut Unit)| {
            let mut u = good.clone();
            change(&mut u);
            judge(&u, 42, id, &libc, &session(), true).unwrap_err()
        };
        for change in [
            &(|u: &mut Unit| u.manager_environment.push("E489_TEST=1".into())) as &dyn Fn(&mut Unit),
            &|u: &mut Unit| u.environment.push("EXP_DATA_DIR=/tmp".into()),
            &|u: &mut Unit| u.environment.push("WAYLAND_DISPLAY=wayland-9".into()),
            &|u: &mut Unit| u.environment.push("XDG_CACHE_HOME=/tmp/c".into()),
            &|u: &mut Unit| u.environment.push("HOME=/tmp".into()),
            &|u: &mut Unit| u.environment.push("XDG_DATA_DIRS=/tmp/share".into()),
        ] {
            let e = why(change);
            assert!(environment_refusal(&e), "{e}");
        }
        for change in [
            &(|u: &mut Unit| u.main_pid = 41) as &dyn Fn(&mut Unit),
            &|u: &mut Unit| u.working_directory = "/tmp".into(),
            &|u: &mut Unit| u.environment_files = vec!["/home/p/env".into()],
            &|u: &mut Unit| u.unset_environment.clear(),
            &|u: &mut Unit| u.exec_start[0].argv.push("--data-dir=/tmp/x".into()),
        ] {
            let e = why(change);
            assert!(!environment_refusal(&e), "{e}");
        }
        let mut gone = good.clone();
        gone.unset_environment.push("GTK_MODULES".into());
        gone.environment.push("XDG_CONFIG_HOME=/home/p/.config".into());
        assert_eq!(judge(&gone, 42, id, &libc, &session(), true), Ok(()));
        // A toolkit's modules for a binary that links a toolkit.
        assert!(judge(&good, 42, id, &["libgtk-3.so.0".into()], &session(), true).is_err());
        // Not the CLI: its own arguments.
        let dev = unit_running(&exe, 42, &["serve", "--port", "1"]);
        assert_eq!(judge(&dev, 42, id, &libc, &session(), false), Ok(()));
        assert!(judge(&dev, 42, id, &libc, &session(), true).is_err());
    }

    #[test]
    fn the_test_binary_links_the_c_runtime_alone() {
        let me = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let libs = needed(&me).unwrap();
        assert!(libs.iter().any(|l| l == "libc.so.6"), "{libs:?}");
        assert!(needed(b"#!/bin/sh\n").is_err());
    }
}
