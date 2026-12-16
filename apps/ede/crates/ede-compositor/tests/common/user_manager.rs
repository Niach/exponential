//! #EDE-327 (review T1-T3): a stand-in for the person's systemd user
//! manager, serving the systemd1 properties the compositor asks
//! (`ede_compositor::user_manager`) peer-to-peer on a socket of its own,
//! as `$XDG_RUNTIME_DIR/systemd/private` does. Never the real one.
//!
//! By default it says what the CLI's installer's unit says of the newest
//! process running the test's binary ([`Manager::serve`]): its main
//! process, started as `<that file> daemon --foreground`, a plain
//! environment. A test changes [`Unit`] to say what an attacker's drop-in
//! would.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use zbus::zvariant::OwnedObjectPath;

type Exec = (String, Vec<String>, bool, u64, u64, u64, u64, u32, i32, i32);

/// What the stand-in says about its one unit.
#[derive(Clone, Debug)]
pub struct Unit {
    /// `None` = the newest process running `exec_path`.
    pub main_pid: Option<u32>,
    pub kind: String,
    pub notify_access: String,
    pub pid_file: String,
    /// The files its unit may run ([`Manager::serve`]): the newest child of
    /// this test process running one is the main process.
    pub serving: Vec<String>,
    /// `ExecStart`'s file, else the main process's; its arguments.
    pub exec_path: Option<String>,
    pub args: Vec<String>,
    pub exec_start_pre: Vec<String>,
    pub environment: Vec<String>,
    pub environment_files: Vec<String>,
    pub manager_environment: Vec<String>,
    pub bind_paths: Vec<(String, String)>,
    /// #EDE-327 (review N4): as a real user manager says them by default.
    pub working_directory: String,
    pub inaccessible_paths: Vec<String>,
    pub protect_home: String,
    pub selinux_context: (bool, String),
    /// #EDE-327: `UnsetEnvironment` (the shipped unit's list by default),
    /// `ExecMainStartTimestampMonotonic` and the manager's
    /// `UnitsLoadTimestampMonotonic`.
    pub unset_environment: Vec<String>,
    pub started: u64,
    pub units_loaded: u64,
}

impl Default for Unit {
    fn default() -> Unit {
        Unit {
            main_pid: None,
            kind: "simple".into(),
            notify_access: "none".into(),
            pid_file: String::new(),
            serving: Vec::new(),
            exec_path: None,
            args: vec!["daemon".into(), "--foreground".into()],
            exec_start_pre: Vec::new(),
            environment: Vec::new(),
            environment_files: Vec::new(),
            manager_environment: vec!["PATH=/usr/local/bin:/usr/bin:/bin".into(), "LANG=C.UTF-8".into()],
            bind_paths: Vec::new(),
            working_directory: format!("!{}", std::env::var("HOME").unwrap_or_default()),
            inaccessible_paths: Vec::new(),
            protect_home: "no".into(),
            selinux_context: (false, String::new()),
            unset_environment: ede_protocol::runs_on::UNSET.iter().map(|n| n.to_string()).collect(),
            started: 2_000_000,
            units_loaded: 1_000_000,
        }
    }
}

/// A running stand-in: its socket, and what it says (change it at will).
pub struct Manager {
    pub socket: PathBuf,
    pub unit: Arc<Mutex<Unit>>,
    _dir: tempfile::TempDir,
}

struct Systemd {
    unit: String,
    state: Arc<Mutex<Unit>>,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl Systemd {
    fn get_unit(&self, name: &str) -> zbus::fdo::Result<OwnedObjectPath> {
        if name != self.unit {
            return Err(zbus::fdo::Error::Failed(format!("Unit {name} not loaded.")));
        }
        Ok(OwnedObjectPath::try_from("/org/freedesktop/systemd1/unit/it").unwrap())
    }

    #[zbus(property)]
    fn environment(&self) -> Vec<String> {
        self.state.lock().unwrap().manager_environment.clone()
    }

    #[zbus(property, name = "UnitsLoadTimestampMonotonic")]
    fn units_loaded(&self) -> u64 {
        self.state.lock().unwrap().units_loaded
    }
}

struct UnitIface;

#[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
impl UnitIface {
    #[zbus(property)]
    fn fragment_path(&self) -> String {
        "/home/person/.config/systemd/user/exponential-daemon.service".into()
    }

    #[zbus(property)]
    fn drop_in_paths(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Service {
    unit: Arc<Mutex<Unit>>,
}

impl Service {
    /// The main process and the file it runs.
    fn main(&self) -> (u32, String) {
        let unit = self.unit.lock().unwrap().clone();
        let (pid, exe) = newest_running(&unit.serving);
        (unit.main_pid.unwrap_or(pid), unit.exec_path.unwrap_or(exe))
    }
}

/// The newest of this test process's own children whose executable is
/// `path` (only ours are looked at: the machine's other processes are
/// none of a test's business).
fn newest_running(paths: &[String]) -> (u32, String) {
    let mut found: Option<(u64, u32, String)> = None;
    let mut children = Vec::new();
    for task in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let list = std::fs::read_to_string(task.path().join("children")).unwrap_or_default();
        children.extend(list.split_whitespace().filter_map(|p| p.parse::<u32>().ok()));
    }
    for pid in children {
        let Some(exe) = std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|e| e.to_string_lossy().into_owned()).filter(|e| paths.contains(e)) else { continue };
        let start = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| s.rsplit(')').next()?.split_whitespace().nth(19)?.parse().ok()).unwrap_or(0);
        if found.as_ref().is_none_or(|(s, _, _)| start >= *s) {
            found = Some((start, pid, exe));
        }
    }
    found.map_or((0, String::new()), |(_, pid, exe)| (pid, exe))
}

#[zbus::interface(name = "org.freedesktop.systemd1.Service")]
impl Service {
    #[zbus(property, name = "MainPID")]
    fn main_pid(&self) -> u32 {
        self.main().0
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        self.unit.lock().unwrap().kind.clone()
    }

    #[zbus(property, name = "NotifyAccess")]
    fn notify_access(&self) -> String {
        self.unit.lock().unwrap().notify_access.clone()
    }

    #[zbus(property, name = "PIDFile")]
    fn pid_file(&self) -> String {
        self.unit.lock().unwrap().pid_file.clone()
    }

    #[zbus(property, name = "ExecStart")]
    fn exec_start(&self) -> Vec<Exec> {
        let path = self.main().1;
        let mut argv = vec![path.clone()];
        argv.extend(self.unit.lock().unwrap().args.iter().cloned());
        vec![(path, argv, false, 0, 0, 0, 0, 0, 0, 0)]
    }

    #[zbus(property, name = "ExecStartPre")]
    fn exec_start_pre(&self) -> Vec<Exec> {
        self.unit.lock().unwrap().exec_start_pre.iter().map(|p| (p.clone(), vec![p.clone()], false, 0, 0, 0, 0, 0, 0, 0)).collect()
    }

    #[zbus(property, name = "ExecStartPost")]
    fn exec_start_post(&self) -> Vec<Exec> {
        Vec::new()
    }

    #[zbus(property, name = "ExecCondition")]
    fn exec_condition(&self) -> Vec<Exec> {
        Vec::new()
    }

    #[zbus(property, name = "ExecReload")]
    fn exec_reload(&self) -> Vec<Exec> {
        Vec::new()
    }

    #[zbus(property, name = "Environment")]
    fn environment(&self) -> Vec<String> {
        self.unit.lock().unwrap().environment.clone()
    }

    #[zbus(property, name = "EnvironmentFiles")]
    fn environment_files(&self) -> Vec<(String, bool)> {
        self.unit.lock().unwrap().environment_files.iter().map(|f| (f.clone(), false)).collect()
    }

    #[zbus(property, name = "UnsetEnvironment")]
    fn unset_environment(&self) -> Vec<String> {
        self.unit.lock().unwrap().unset_environment.clone()
    }

    #[zbus(property, name = "ExecMainStartTimestampMonotonic")]
    fn started(&self) -> u64 {
        self.unit.lock().unwrap().started
    }

    #[zbus(property, name = "RootDirectory")]
    fn root_directory(&self) -> String {
        String::new()
    }

    #[zbus(property, name = "BindPaths")]
    fn bind_paths(&self) -> Vec<(String, String, bool, u64)> {
        self.unit.lock().unwrap().bind_paths.iter().map(|(a, b)| (a.clone(), b.clone(), false, 0)).collect()
    }

    #[zbus(property, name = "WorkingDirectory")]
    fn working_directory(&self) -> String {
        self.unit.lock().unwrap().working_directory.clone()
    }

    #[zbus(property, name = "InaccessiblePaths")]
    fn inaccessible_paths(&self) -> Vec<String> {
        self.unit.lock().unwrap().inaccessible_paths.clone()
    }

    #[zbus(property, name = "ProtectHome")]
    fn protect_home(&self) -> String {
        self.unit.lock().unwrap().protect_home.clone()
    }

    #[zbus(property, name = "ProtectProc")]
    fn protect_proc(&self) -> String {
        "default".into()
    }

    #[zbus(property, name = "MountFlags")]
    fn mount_flags(&self) -> u64 {
        0
    }

    #[zbus(property, name = "RestrictNamespaces")]
    fn restrict_namespaces(&self) -> u64 {
        u64::MAX
    }

    #[zbus(property, name = "SELinuxContext")]
    fn selinux_context(&self) -> (bool, String) {
        self.unit.lock().unwrap().selinux_context.clone()
    }
}

impl Manager {
    /// A stand-in serving `unit` (a `*.service`) on a socket of its own.
    pub fn start(unit: &str) -> Manager {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("private");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let state = Arc::new(Mutex::new(Unit::default()));
        let (served, name) = (state.clone(), unit.to_string());
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                #[allow(deprecated)]
                let built = zbus::blocking::connection::Builder::unix_stream(stream)
                    .server(zbus::Guid::generate())
                    .map(|b| b.p2p())
                    .and_then(|b| b.serve_at("/org/freedesktop/systemd1", Systemd { unit: name.clone(), state: served.clone() }))
                    .and_then(|b| b.serve_at("/org/freedesktop/systemd1/unit/it", UnitIface))
                    .and_then(|b| b.serve_at("/org/freedesktop/systemd1/unit/it", Service { unit: served.clone() }))
                    .and_then(|b| b.build());
                if let Ok(conn) = built {
                    kept.push(conn);
                }
            }
        });
        Manager { socket, unit: state, _dir: dir }
    }

    /// The access the gate takes: this socket, served by this process.
    pub fn access(&self) -> ede_compositor::user_manager::Access {
        ede_compositor::user_manager::Access::StandIn { socket: self.socket.clone(), manager: std::process::id() }
    }

    /// Its unit runs `exe` (a test's copy, unique to the test).
    pub fn serve(&self, exe: &Path) {
        self.set(|u| u.serving.push(text(exe)));
    }

    /// Changes what it says.
    pub fn set(&self, change: impl FnOnce(&mut Unit)) {
        change(&mut self.unit.lock().unwrap());
    }
}

/// A path as a string.
pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
