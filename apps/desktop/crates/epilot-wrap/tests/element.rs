//! Live, headless: the Element wrapper (samples/providers/element) reads a
//! real Element Desktop in an eDE agent space through the AT-SPI backend,
//! against a THROWAWAY Matrix homeserver on 127.0.0.1 with test accounts and
//! made-up messages (the rig: `tests/rig/element`, README there).
//!
//! Opt-in: `ELEMENT_RIG=<rig dir>` (fetched and seeded by the rig's
//! scripts) and `EDE_COMPOSITOR=<exponential-compositor>`; skipped
//! otherwise, unless `ELEMENT_RIG_REQUIRED=1`. Never the person's display,
//! session bus, Element or profile: the compositor runs headless on a
//! runtime directory of its own, Element on the rig's profile, and every
//! host but 127.0.0.1 resolves to nothing in it.
//!
//! - `element_answers_every_read_op`: every op, timed, with its D-Bus calls,
//!   and Element's memory (PSS over its process tree) idle and after
//!   reading; written to `<rig>/measurements.json`.
//! - `log_in_once` (`ELEMENT_RIG_LOGIN=1`): the rig logs the test user in
//!   ONCE through the space's driven keyboard (the password seed.py made
//!   for that local account); the session stays in the rig's profile.
//! - `record_element_trees` (`ELEMENT_RIG_RECORD=<dir>`): Element's real
//!   trees, what the package's recorded tests are cut from.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ede_protocol::{Capability, CaptureTarget, Client, InputEvent, SessionId, Token};
use eengine_provider::body::UiApp;
use eengine_provider::host::Ports;
use eengine_provider::{load_dir, Grants, Instance, LoadOptions, Provider, Runner};
use epilot_tree::{atspi::AtspiBackend, Guard, Node, Role, Scope, State, TreeBackend};
use epilot_wrap::{Health, Launched, SpaceHost, SpaceWindow, SpaceWindows, UiPort};
use serde_json::{json, Value};

/// One Element at a time: the tests share the rig's profile.
static RIG: Mutex<()> = Mutex::new(());

/// The homeserver's port: `ELEMENT_RIG_PORT`, as the rig's scripts read it.
fn port() -> u16 {
    std::env::var("ELEMENT_RIG_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(38461)
}

fn skip(why: &str) {
    assert!(std::env::var_os("ELEMENT_RIG_REQUIRED").is_none_or(|v| v != "1"), "ELEMENT_RIG_REQUIRED=1 but {why}");
    eprintln!("skipped: {why}");
}

fn until<T>(what: &str, within: Duration, mut ok: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = ok() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn rig_scripts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/rig/element")
}

/// The rig: its directory, the homeserver (started here, stopped on drop).
struct Rig {
    dir: PathBuf,
}

impl Rig {
    fn open() -> Option<Rig> {
        let Some(dir) = std::env::var_os("ELEMENT_RIG").map(PathBuf::from) else {
            skip("ELEMENT_RIG is unset");
            return None;
        };
        if !dir.join("element/opt/Element/element-desktop").exists() || !dir.join("hs/users.json").exists() {
            skip("the rig is not fetched and seeded (tests/rig/element)");
            return None;
        }
        if std::env::var_os("EDE_COMPOSITOR").is_none() {
            skip("EDE_COMPOSITOR is unset");
            return None;
        }
        let rig = Rig { dir };
        let out = Command::new("sh").arg(rig_scripts().join("server.sh")).arg(&rig.dir).arg("start").output().unwrap();
        assert!(out.status.success(), "the homeserver did not start: {}", String::from_utf8_lossy(&out.stderr));
        eprintln!("{}", String::from_utf8_lossy(&out.stdout).trim());
        // Element's config: the local homeserver only, nothing else.
        let profile = rig.dir.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let config = std::fs::read_to_string(rig_scripts().join("config.json")).unwrap().replace("{port}", &port().to_string());
        std::fs::write(profile.join("config.json"), config).unwrap();
        // Element's own settings, pre-seeded: no keyring in a space, so the
        // weaker `basic_text` store (the answer its "System unsupported"
        // dialog would take, once, by a person); no spell checker (it
        // downloads dictionaries). `ELEMENT_RIG_FIRST_START=1` leaves them
        // out to see that dialog.
        if std::env::var_os("ELEMENT_RIG_FIRST_START").is_none() {
            let file = profile.join("electron-config.json");
            let mut settings: Value = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
            settings["safeStorageBackend"] = json!("basic_text");
            settings["spellCheckerEnabled"] = json!(false);
            std::fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
        }
        Some(rig)
    }

    fn element(&self) -> PathBuf {
        self.dir.join("element/opt/Element/element-desktop")
    }

    /// A seeded room's id by its name (`hs/rooms.json`).
    fn room(&self, name: &str) -> String {
        let rooms: Value = serde_json::from_slice(&std::fs::read(self.dir.join("hs/rooms.json")).unwrap()).unwrap();
        rooms[name].as_str().unwrap_or_else(|| panic!("no room {name} in hs/rooms.json")).to_string()
    }

    /// The homeserver's pid (`hs/pid`, server.sh).
    fn server_pid(&self) -> u32 {
        std::fs::read_to_string(self.dir.join("hs/pid")).unwrap().trim().parse().unwrap()
    }

    fn reader(&self) -> (String, String) {
        let users: Value = serde_json::from_slice(&std::fs::read(self.dir.join("hs/users.json")).unwrap()).unwrap();
        (users["reader"]["user_id"].as_str().unwrap().to_string(), users["reader"]["password"].as_str().unwrap().to_string())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = Command::new("sh").arg(rig_scripts().join("server.sh")).arg(&self.dir).arg("stop").status();
    }
}

struct Compositor {
    child: Child,
    own: PathBuf,
}

impl Drop for Compositor {
    fn drop(&mut self) {
        // Asked first: a compositor that ends by itself ends its spaces'
        // services too.
        let _ = Command::new("kill").arg(self.child.id().to_string()).status();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && self.child.try_wait().ok().flatten().is_none() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.own);
    }
}

fn compositor(rig: &Rig) -> (Compositor, PathBuf, Token) {
    let binary = std::env::var_os("EDE_COMPOSITOR").unwrap();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    // Short: the space's bus sockets live below it (107 bytes at most).
    let own = rig.dir.join(format!("c{}", nanos % 1_000_000));
    for dir in ["cache", "config", "data", "state"] {
        std::fs::create_dir_all(own.join(dir)).unwrap();
    }
    let home = rig.dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    std::fs::write(own.join("compositor.toml"), "background = \"#102030\"\n").unwrap();
    let child = Command::new(binary)
        .args(["--headless", "1280x800", "--no-xwayland", "--config"])
        .arg(own.join("compositor.toml"))
        // Nothing of the person's: no home, config, data, display, session
        // bus or accessibility bus reaches the compositor or its spaces.
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", &own)
        .env("XDG_CACHE_HOME", own.join("cache"))
        .env("XDG_CONFIG_HOME", own.join("config"))
        .env("XDG_DATA_HOME", own.join("data"))
        .env("XDG_STATE_HOME", own.join("state"))
        .env_remove("XDG_CONFIG_DIRS")
        .env_remove("XDG_DATA_DIRS")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("AT_SPI_BUS_ADDRESS")
        .env_remove("EXPONENTIAL_DESKTOP_SOCKET")
        .env("RUST_LOG", "warn")
        .env("EDE_SPACE_GUARD_SOCKET", "")
        .spawn()
        .unwrap();
    eprintln!("compositor pid {} in {}", child.id(), own.display());
    let compositor = Compositor { child, own: own.clone() };
    let (socket, token) = until("the compositor never opened its socket", Duration::from_secs(15), || {
        let dir = own.join("exponential-desktop");
        let socket = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "sock"))?;
        let token = Token::new(std::fs::read_to_string(socket.with_extension("token")).ok()?.trim()).ok()?;
        Client::connect(&socket, token.clone()).ok()?;
        Some((socket, token))
    });
    (compositor, socket, token)
}

/// An agent's space with its own client.
fn agent_space(socket: &Path, root: Token, name: &str, width: i32, height: i32) -> Client {
    let mut root = Client::connect(socket, root).unwrap();
    let grant = root.mint(SessionId::new(name).unwrap(), vec![Capability::Space], None).unwrap();
    let mut agent = Client::connect(socket, grant.token).unwrap();
    agent.create_space(width, height).unwrap();
    agent
}

/// What the live host knows of the launched Element, for the measurements.
#[derive(Default)]
struct Seen {
    pid: Option<u32>,
    backend: Option<Arc<AtspiBackend>>,
}

/// eDE as the wrapper's space host, for the rig: the package's argv with
/// argv[0] as the rig's unpacked Element, plus the rig's profile and the
/// rule that resolves every host but 127.0.0.1 to nothing (rig-only
/// arguments: a real host gives the profile through the Service space of
/// app-wrappers.md 17 and the network as the person allows).
struct ElementSpace {
    agent: Arc<Mutex<Client>>,
    element: PathBuf,
    profile: PathBuf,
    seen: Arc<Mutex<Seen>>,
    /// A room to show at launch: Element's own deep link
    /// (`element://vector/webapp/#/room/<id>`) as a launch argument. The
    /// wrapper never opens a room (no action in this round).
    open: Option<String>,
    /// Over the pinned environment (the language test only).
    env: BTreeMap<String, String>,
}

impl ElementSpace {
    fn argv(&self, app: &UiApp) -> Vec<String> {
        let mut argv = vec![self.element.display().to_string()];
        argv.extend(app.argv.iter().skip(1).cloned());
        argv.push(format!("--profile-dir={}", self.profile.display()));
        // The rig's choice, not the package's: a space has no keyring, and
        // the rig's throwaway profile keeps its secrets in plain text (on a
        // person's profile that would weaken how Element stores them).
        argv.push("--password-store=basic".into());
        argv.push("--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into());
        if let Some(room) = &self.open {
            argv.push(format!("element://vector/webapp/#/room/{room}"));
        }
        argv
    }
}

impl SpaceHost for ElementSpace {
    fn launch(&self, app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String> {
        let mut agent = self.agent.lock().unwrap();
        let mut env = env.clone();
        env.extend(self.env.clone());
        let pid = agent.launch(self.argv(app), env, Some(self.profile.display().to_string())).map_err(|e| e.to_string())?;
        // The compositor started it; its start time, read at once (the
        // compositor hands none over).
        let started = epilot_wrap::process_start(pid);
        eprintln!("element launched: pid {pid}");
        let access = until("the space's bus never came up", Duration::from_secs(20), || agent.space_accessibility().ok());
        let guard = Guard { identities: Vec::new(), pids: Vec::new(), processes: Some(access.processes.iter().map(|p| (p.pid, p.protected)).collect()) };
        let backend = Arc::new(AtspiBackend::connect(&access.bus, guard).map_err(|e| e.to_string())?);
        let mut seen = self.seen.lock().unwrap();
        seen.pid = Some(pid);
        seen.backend = Some(backend.clone());
        // The dialog guard's second view: the space's windows as the
        // compositor sees them (Electron's message boxes are not in the tree).
        let client = self.agent.clone();
        let windows: SpaceWindows = Arc::new(move || {
            let access = client.lock().map_err(|_| "poisoned".to_string())?.space_accessibility().map_err(|e| e.to_string())?;
            Ok(access.windows.into_iter().map(|w| SpaceWindow { title: w.title, pid: w.pid }).collect())
        });
        // The port asks Element to end first (SIGTERM, then the package's
        // stop_grace: Chromium writes localStorage, the session, lazily, and
        // a killed Element was logged out at its next start, measured). The
        // host ends what is left.
        let stop = Box::new(move || {
            // Gone, or a zombie its parent (the compositor) has not reaped yet.
            let runs = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.rsplit_once(')').is_some_and(|(_, r)| !r.trim_start().starts_with('Z')));
            if runs() {
                let _ = Command::new("kill").args(["-KILL", &pid.to_string()]).status();
            }
            eprintln!("element's host stop: pid {pid} {}", if runs() { "still runs" } else { "ended" });
        });
        Ok(Launched { backend, pid: Some(pid), by_window_name: false, stop, signal: true, started, windows: Some(windows), managed: None })
    }
}

fn element_package() -> Provider {
    load_dir(&repo().join("samples/providers/element"), LoadOptions { allow_unsigned: true }).unwrap()
}

/// The process tree below `pid` (itself included).
fn process_tree(pid: u32) -> Vec<u32> {
    let mut parent: BTreeMap<u32, u32> = BTreeMap::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(p) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{p}/stat")) else { continue };
        // pid (comm) state ppid …: the comm may hold spaces and parentheses.
        let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) else { continue };
        if let Some(ppid) = rest.split_whitespace().nth(1).and_then(|s| s.parse().ok()) {
            parent.insert(p, ppid);
        }
    }
    let mut out = vec![pid];
    let mut i = 0;
    while i < out.len() {
        let at = out[i];
        out.extend(parent.iter().filter(|(_, pp)| **pp == at).map(|(p, _)| *p));
        i += 1;
    }
    out
}

/// PSS in kB over the process tree below `pid`.
fn pss_kb(pid: u32) -> u64 {
    process_tree(pid)
        .iter()
        .filter_map(|p| std::fs::read_to_string(format!("/proc/{p}/smaps_rollup")).ok())
        .filter_map(|s| s.lines().find(|l| l.starts_with("Pss:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()))
        .sum()
}

/// The remote ends of the TCP connections of Element's process tree that
/// are not on this machine's loopback: the rig's proof that nothing left.
fn remote_peers(pid: u32) -> Vec<String> {
    let mut inodes = std::collections::BTreeSet::new();
    for p in process_tree(pid) {
        for fd in std::fs::read_dir(format!("/proc/{p}/fd")).into_iter().flatten().flatten() {
            if let Some(inode) = std::fs::read_link(fd.path()).ok().and_then(|l| l.to_str().and_then(|l| l.strip_prefix("socket:[")).and_then(|l| l.strip_suffix(']')).map(String::from)) {
                inodes.insert(inode);
            }
        }
    }
    let mut out = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6", "/proc/net/udp", "/proc/net/udp6"] {
        for line in std::fs::read_to_string(table).unwrap_or_default().lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 || !inodes.contains(f[9]) {
                continue;
            }
            let remote = f[2];
            let host = remote.split(':').next().unwrap_or("");
            // 127.0.0.1 (v4, little-endian), ::1 and v4-mapped 127.0.0.1 (v6), and unconnected.
            let local = host == "0100007F" || host == "00000000" || host == "00000000000000000000000001000000" || host == "0000000000000000FFFF00000100007F" || host.chars().all(|c| c == '0');
            if !local {
                out.push(format!("{table} {remote}"));
            }
        }
    }
    out
}

/// Nodes and the deepest level of a tree.
fn shape(n: &Node) -> (usize, usize) {
    let (mut nodes, mut depth) = (1, 0);
    for c in &n.children {
        let (cn, cd) = shape(c);
        nodes += cn;
        depth = depth.max(cd + 1);
    }
    (nodes, depth)
}

/// The space's picture as a PPM (debugging the rig; never the person's screen).
fn screenshot(agent: &mut Client, to: &Path) {
    let space = agent.spaces().ok().and_then(|s| s.into_iter().next());
    let Some(space) = space else { return };
    let Ok(cap) = agent.capture(CaptureTarget::Space { space: space.id }) else { return };
    let (w, h) = (cap.info.width, cap.info.height);
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let px = cap.at(x, y);
            out.extend([(px >> 16) as u8, (px >> 8) as u8, px as u8]);
        }
    }
    let _ = std::fs::write(to, out);
}

/// Element's whole tree as the backend reads it, from its app node down.
fn whole_tree(backend: &AtspiBackend, pid: u32) -> Option<(epilot_tree::Snapshot, Duration, u64)> {
    let app = backend.apps().ok()?.into_iter().find(|a| a.pid == Some(pid))?;
    let calls = backend.calls();
    let started = Instant::now();
    let snapshot = backend.snapshot(&Scope::App(app.node.clone()), 200).ok()?;
    Some((snapshot, started.elapsed(), backend.calls() - calls))
}

/// Launches Element in a fresh space; the host, its client and the port.
fn launch(rig: &Rig, socket: &Path, root: Token, p: &Provider, open: Option<&str>) -> (Arc<UiPort>, Arc<Mutex<Client>>, Arc<Mutex<Seen>>) {
    launch_with(rig, socket, root, p, open, rig.dir.join("profile"), BTreeMap::new())
}

fn launch_with(rig: &Rig, socket: &Path, root: Token, p: &Provider, open: Option<&str>, profile: PathBuf, env: BTreeMap<String, String>) -> (Arc<UiPort>, Arc<Mutex<Client>>, Arc<Mutex<Seen>>) {
    let ui = p.spec.ui.as_ref().unwrap();
    let agent = Arc::new(Mutex::new(agent_space(socket, root, "element-rig", ui.app.width as i32, ui.app.height as i32)));
    let seen = Arc::new(Mutex::new(Seen::default()));
    let host = Arc::new(ElementSpace { agent: agent.clone(), element: rig.element(), profile, seen: seen.clone(), open: open.map(|name| rig.room(name)), env });
    let port = UiPort::new(p, host).unwrap();
    (port, agent, seen)
}

fn explore_dump(rig: &Rig, agent: &Arc<Mutex<Client>>, seen: &Arc<Mutex<Seen>>, tag: &str) {
    let (pid, backend) = {
        let s = seen.lock().unwrap();
        (s.pid.unwrap(), s.backend.clone().unwrap())
    };
    if let Ok(access) = agent.lock().unwrap().space_accessibility() {
        for w in &access.windows {
            eprintln!("space window {:?} pid {:?} app_id {:?} {}x{}", w.title, w.pid, w.app_id, w.width, w.height);
        }
    }
    let apps = backend.apps().unwrap();
    for a in &apps {
        eprintln!("app {:?} pid {:?} toolkit {:?} windows {:?}", a.name, a.pid, a.toolkit, a.windows.iter().map(|w| (w.role, w.name.clone(), w.states.clone())).collect::<Vec<_>>());
    }
    if let Some((snapshot, took, calls)) = whole_tree(&backend, pid) {
        let (nodes, depth) = shape(&snapshot.root);
        eprintln!("{tag}: {nodes} nodes, depth {depth}, {took:?}, {calls} D-Bus calls, truncated {}", snapshot.truncated);
        std::fs::write(rig.dir.join(format!("tree-{tag}.json")), snapshot.to_json()).unwrap();
    }
    eprintln!("{tag}: non-loopback peers of Element: {:?}", remote_peers(pid));
    screenshot(&mut agent.lock().unwrap(), &rig.dir.join(format!("screen-{tag}.ppm")));
}

/// `ELEMENT_RIG_EXPLORE=1`: Element's windows and whole tree, and a picture
/// of the space, into the rig directory (finding the locators).
#[test]
fn explore() {
    if std::env::var_os("ELEMENT_RIG_EXPLORE").is_none() {
        return;
    }
    let _one = RIG.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rig) = Rig::open() else { return };
    let (_compositor, socket, root) = compositor(&rig);
    let p = element_package();
    let open = std::env::var("ELEMENT_RIG_OPEN").ok();
    let (port, agent, seen) = launch(&rig, &socket, root, &p, open.as_deref());
    let health = port.start(Duration::from_secs(60));
    eprintln!("start: {health:?}");
    let wait: u64 = std::env::var("ELEMENT_RIG_EXPLORE_WAIT").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
    std::thread::sleep(Duration::from_secs(wait));
    explore_dump(&rig, &agent, &seen, "explore");
    port.stop();
}

fn key(agent: &mut Client, keysym: u32) {
    agent.input(InputEvent::Keysym { keysym, pressed: true }).unwrap();
    agent.input(InputEvent::Keysym { keysym, pressed: false }).unwrap();
    std::thread::sleep(Duration::from_millis(15));
}

fn type_text(agent: &mut Client, text: &str) {
    for c in text.chars() {
        // Latin-1 keysyms are their code points.
        assert!((c as u32) < 0x100, "only Latin-1 is typed here");
        key(agent, c as u32);
    }
}

const TAB: u32 = 0xff09;
const RETURN: u32 = 0xff0d;

/// `ELEMENT_RIG_LOGIN=1`: logs the rig's test user in ONCE through the
/// space's driven keyboard, then leaves the session in the rig's profile.
#[test]
fn log_in_once() {
    if std::env::var_os("ELEMENT_RIG_LOGIN").is_none() {
        return;
    }
    let _one = RIG.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rig) = Rig::open() else { return };
    let (_compositor, socket, root) = compositor(&rig);
    let p = element_package();
    let (port, agent, seen) = launch(&rig, &socket, root, &p, None);
    let health = port.start(Duration::from_secs(60)).unwrap();
    eprintln!("start: {health:?}");
    std::thread::sleep(Duration::from_secs(8));
    explore_dump(&rig, &agent, &seen, "before-login");
    let (user, password) = rig.reader();
    let localpart = user.trim_start_matches('@').split(':').next().unwrap().to_string();
    let (pid, backend) = {
        let s = seen.lock().unwrap();
        (s.pid.unwrap(), s.backend.clone().unwrap())
    };
    // Nothing is typed unless the sign-in screen shows, and each text goes
    // only into the field that has the focus: on a logged-in profile a
    // blind password would land in the composer and be sent.
    let sign_in = || whole_tree(&backend, pid).is_some_and(|(t, _, _)| find(&t.root, &|n| n.role == Role::Heading && n.name == "Sign in").is_some());
    let focused = |role: Role, name: &str| whole_tree(&backend, pid).is_some_and(|(t, _, _)| find(&t.root, &|n| n.role == role && n.name == name && n.states.contains(&State::Focused)).is_some());
    if !sign_in() || !focused(Role::TextInput, "Username") {
        let how = port.stop();
        panic!("not Element's sign-in screen with its Username field focused: nothing typed (stopped: {how:?})");
    }
    {
        let mut agent = agent.lock().unwrap();
        type_text(&mut agent, &localpart);
        key(&mut agent, TAB);
    }
    std::thread::sleep(Duration::from_millis(500));
    if !sign_in() || !focused(Role::PasswordInput, "Password") {
        let how = port.stop();
        panic!("the Password field did not take the focus: the password was not typed (stopped: {how:?})");
    }
    {
        let mut agent = agent.lock().unwrap();
        type_text(&mut agent, &password);
        key(&mut agent, RETURN);
    }
    std::thread::sleep(Duration::from_secs(15));
    explore_dump(&rig, &agent, &seen, "after-login");
    eprintln!("stopped: {:?}", port.stop());
}

/// The first node below `n` (itself included) that `ok` takes.
fn find<'a>(n: &'a Node, ok: &dyn Fn(&Node) -> bool) -> Option<&'a Node> {
    if ok(n) {
        return Some(n);
    }
    n.children.iter().find_map(|c| find(c, ok))
}

/// The sockets of the homeserver's process: every listener on 127.0.0.1
/// only, and no peer that is not on this machine.
fn server_sockets(pid: u32) -> (Vec<String>, Vec<String>) {
    let mut inodes = std::collections::BTreeSet::new();
    for p in process_tree(pid) {
        for fd in std::fs::read_dir(format!("/proc/{p}/fd")).into_iter().flatten().flatten() {
            if let Some(inode) = std::fs::read_link(fd.path()).ok().and_then(|l| l.to_str().and_then(|l| l.strip_prefix("socket:[")).and_then(|l| l.strip_suffix(']')).map(String::from)) {
                inodes.insert(inode);
            }
        }
    }
    let (mut listeners, mut bad) = (Vec::new(), Vec::new());
    for table in ["/proc/net/tcp", "/proc/net/tcp6", "/proc/net/udp", "/proc/net/udp6"] {
        for line in std::fs::read_to_string(table).unwrap_or_default().lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 || !inodes.contains(f[9]) {
                continue;
            }
            let (local, remote, state) = (f[1], f[2], f[3]);
            let loopback = |a: &str| {
                let host = a.split(':').next().unwrap_or("");
                host == "0100007F" || host == "00000000000000000000000001000000" || host == "0000000000000000FFFF00000100007F"
            };
            let unconnected = remote.split(':').next().unwrap_or("").chars().all(|c| c == '0');
            // A TCP listener (0A) or an unconnected UDP socket: bound where?
            if state == "0A" || (table.contains("udp") && unconnected) {
                listeners.push(format!("{table} {local}"));
                if !loopback(local) {
                    bad.push(format!("{table} listens on {local}"));
                }
            } else if !unconnected && !loopback(remote) {
                bad.push(format!("{table} talks to {remote}"));
            }
        }
    }
    (listeners, bad)
}

/// `ELEMENT_RIG_RECORD=<dir>`: the trees the recorded tests are cut from.
#[test]
fn record_element_trees() {
    let Some(out) = std::env::var_os("ELEMENT_RIG_RECORD").map(PathBuf::from) else { return };
    let _one = RIG.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rig) = Rig::open() else { return };
    let (_compositor, socket, root) = compositor(&rig);
    let p = element_package();
    let open = std::env::var("ELEMENT_RIG_OPEN").ok();
    let (port, _agent, seen) = launch(&rig, &socket, root, &p, open.as_deref());
    assert_eq!(port.start(Duration::from_secs(60)).unwrap(), Health::Ready);
    std::thread::sleep(Duration::from_secs(5));
    let (pid, backend) = {
        let s = seen.lock().unwrap();
        (s.pid.unwrap(), s.backend.clone().unwrap())
    };
    let (snapshot, _, _) = whole_tree(&backend, pid).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("element.json"), snapshot.to_json()).unwrap();
    port.stop();
}

/// Every op against the real Element; the measurements of the PR.
#[test]
fn element_answers_every_read_op() {
    let _one = RIG.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rig) = Rig::open() else { return };
    let (compositor, socket, root) = compositor(&rig);
    let p = element_package();
    let (port, _agent, seen) = launch(&rig, &socket, root, &p, Some("Garden Club"));
    let started = Instant::now();
    assert_eq!(port.start(Duration::from_secs(90)).unwrap(), Health::Ready, "logged out? run log_in_once (ELEMENT_RIG_LOGIN=1)");
    let ready_in = started.elapsed();
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    let (pid, backend) = {
        let s = seen.lock().unwrap();
        (s.pid.unwrap(), s.backend.clone().unwrap())
    };
    // Settled: the room list and the first room are drawn.
    std::thread::sleep(Duration::from_secs(10));
    let idle_kb = pss_kb(pid);
    let (whole, whole_took, whole_calls) = whole_tree(&backend, pid).unwrap();
    let (nodes, depth) = shape(&whole.root);

    let mut ops = serde_json::Map::new();
    let mut run = |name: &str, args: Value| -> Result<Value, eengine_provider::Failure> {
        let calls = backend.calls();
        let started = Instant::now();
        let out = instance.call(name, &args);
        let took = started.elapsed();
        let calls = backend.calls() - calls;
        eprintln!("{name} {args} in {took:?}, {calls} D-Bus calls: {:?}", out.outcome);
        if out.outcome.is_err() {
            eprintln!("{:#?}", out.trace);
        }
        assert_eq!(out.labels, ["untrusted:element"]);
        ops.insert(format!("{name} {args}"), json!({ "ms": took.as_millis() as u64, "dbus_calls": calls }));
        out.outcome
    };
    let status = run("status", json!({})).unwrap();
    let rooms = run("rooms", json!({})).unwrap();
    let garden = run("messages", json!({ "room": "Garden Club", "limit": 10 })).unwrap();
    let last = run("messages", json!({ "room": "Garden Club", "limit": 1 })).unwrap();
    // Not the room shown: opening one is an action, and there is none.
    let books = run("messages", json!({ "room": "Book Swap", "limit": 1 })).unwrap_err();
    let status_again = run("status", json!({})).unwrap();
    let after_kb = pss_kb(pid);
    // The tree once Element's web content is exposed (Chromium builds it
    // for a reader on demand: the first read after start can be the bare
    // window, measured 16 nodes, while every op then sees the room).
    let (settled, settled_took, settled_calls) = whole_tree(&backend, pid).unwrap();
    let (settled_nodes, settled_depth) = shape(&settled.root);
    // #EXP-2840: the same tree read property by property (as before the
    // leaner reads) and for content only (as the port reads it).
    let app = backend.apps().unwrap().into_iter().find(|a| a.pid == Some(pid)).unwrap();
    let bus = _agent.lock().unwrap().space_accessibility().unwrap();
    let guard = Guard { identities: Vec::new(), pids: Vec::new(), processes: Some(bus.processes.iter().map(|p| (p.pid, p.protected)).collect()) };
    let per_call = AtspiBackend::connect(&bus.bus, guard).unwrap().with_reading(epilot_tree::atspi::Reading::PerCall);
    per_call.snapshot(&Scope::Node(app.node.clone()), 0).unwrap();
    let read = |b: &AtspiBackend, fields: epilot_tree::Fields| {
        let calls = b.calls();
        let started = Instant::now();
        let s = b.snapshot_fields(&Scope::App(app.node.clone()), 200, fields).unwrap();
        (s, started.elapsed(), b.calls() - calls)
    };
    let (each, each_took, each_calls) = read(&per_call, epilot_tree::Fields::ALL);
    let (bulk, bulk_took, bulk_calls) = read(&backend, epilot_tree::Fields::ALL);
    let (content, content_took, content_calls) = read(&backend, epilot_tree::Fields::CONTENT);
    let differ = |a: &Node, b: &Node| a.walk().iter().zip(b.walk().iter()).filter(|(x, y)| x.node != y.node || x.name != y.name || x.role != y.role || x.text != y.text || x.attributes != y.attributes || x.states != y.states || x.child_count() != y.child_count()).count() + a.walk().len().abs_diff(b.walk().len());
    let per_property = json!({ "nodes": each.nodes, "ms": each_took.as_millis() as u64, "dbus_calls": each_calls, "nodes_differing_from_getall": differ(&each.root, &bulk.root) });
    let getall = json!({ "nodes": bulk.nodes, "ms": bulk_took.as_millis() as u64, "dbus_calls": bulk_calls });
    let content_read = json!({ "nodes": content.nodes, "ms": content_took.as_millis() as u64, "dbus_calls": content_calls, "nodes_differing_from_getall": differ(&content.root, &bulk.root) });
    let peers = remote_peers(pid);
    assert!(peers.is_empty(), "Element talked to another machine: {peers:?}");
    let (listeners, bad) = server_sockets(rig.server_pid());
    assert!(bad.is_empty(), "the homeserver listens or talks beyond 127.0.0.1: {bad:?}");
    assert!(!listeners.is_empty(), "the homeserver's listener was not found");

    assert_eq!(status["state"], "ready", "{status}");
    let by_name: BTreeMap<String, Value> = rooms["rooms"].as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap().to_string(), r.clone())).collect();
    for room in ["Garden Club", "Book Swap", "Rig Notes"] {
        assert!(by_name.contains_key(room), "{room} missing from {rooms}");
    }
    assert_eq!(by_name["Rig Notes"]["unread"], 0, "{rooms}");
    let texts: Vec<&str> = garden["messages"].as_array().unwrap().iter().filter_map(|m| m["text"].as_str()).collect();
    assert!(texts.contains(&"Seed swap is at ten, next to the shed."), "{garden}");
    // Element shows the sender on the first tile of a run and the time on
    // the last: the wrapper carries the sender on, the time it cannot.
    let shown = garden["messages"].as_array().unwrap();
    assert!(shown.iter().all(|m| m["sender"].as_str().is_some_and(|s| !s.is_empty())), "{garden}");
    assert!(shown.last().is_some_and(|m| m["time"].as_str().is_some_and(|t| !t.is_empty())), "{garden}");
    assert_eq!(last["messages"].as_array().unwrap().len(), 1, "{last}");
    assert_eq!(books.kind, eengine_provider::FailureKind::Script, "{books:?}");
    assert_eq!(books.error, Some(eengine_provider::ErrorKind::NotFound), "{books:?}");
    assert_eq!(by_name["Book Swap"]["unread"], 2, "{rooms}");
    assert_eq!(status_again["state"], "ready");

    let measured = json!({
        "element": p.spec.ui.as_ref().unwrap().app.versions,
        "ready_ms": ready_in.as_millis() as u64,
        "first_read": { "nodes": nodes, "depth": depth, "ms": whole_took.as_millis() as u64, "dbus_calls": whole_calls, "truncated": whole.truncated },
        "tree_per_property": per_property,
        "tree_getall": getall,
        "tree_content": content_read,
        "tree": { "nodes": settled_nodes, "depth": settled_depth, "ms": settled_took.as_millis() as u64, "dbus_calls": settled_calls, "truncated": settled.truncated },
        "ops": ops,
        "pss_kb": { "idle": idle_kb, "after_reading": after_kb, "processes": process_tree(pid).len() },
        "homeserver_listeners": listeners,
        "results": { "status": status, "rooms": rooms, "garden": garden, "last": last, "other_room": books.message },
    });
    assert_eq!(port.health(), Health::Ready);
    // The port's graceful stop: SIGTERM, then up to the package's stop_grace.
    let stopped = port.stop();
    eprintln!("stopped: {stopped:?}");
    assert!(matches!(stopped, epilot_wrap::Stopped::Graceful { .. }), "{stopped:?}");
    let mut measured = measured;
    measured["stop"] = json!(format!("{stopped:?}"));
    eprintln!("{}", serde_json::to_string_pretty(&measured).unwrap());
    std::fs::write(rig.dir.join("measurements.json"), serde_json::to_string_pretty(&measured).unwrap()).unwrap();
    drop(compositor);
}

/// `ELEMENT_RIG_LANGUAGE=<ll>`: Element in another language than the
/// package pins, on a copy of the rig's profile: which ops still answer.
/// Element keeps its language in its own settings (`locale` in
/// electron-config.json, written at its first start from the system's), so
/// the environment alone changes nothing once it has started once: the copy
/// gets both.
#[test]
fn in_another_language() {
    let Some(lang) = std::env::var("ELEMENT_RIG_LANGUAGE").ok() else { return };
    let _one = RIG.lock().unwrap_or_else(|p| p.into_inner());
    let Some(rig) = Rig::open() else { return };
    let copy = rig.dir.join(format!("profile-{lang}"));
    let _ = std::fs::remove_dir_all(&copy);
    assert!(Command::new("cp").arg("-a").arg(rig.dir.join("profile")).arg(&copy).status().unwrap().success());
    let file = copy.join("electron-config.json");
    let mut settings: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    if std::env::var_os("ELEMENT_RIG_LANGUAGE_ENV_ONLY").is_none() {
        settings["locale"] = json!([lang]);
    }
    std::fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
    let (_compositor, socket, root) = compositor(&rig);
    let p = element_package();
    let env = BTreeMap::from([("LANGUAGE".to_string(), lang.clone()), ("LANG".to_string(), format!("{lang}_{}.UTF-8", lang.to_uppercase())), ("LC_ALL".to_string(), format!("{lang}_{}.UTF-8", lang.to_uppercase()))]);
    let (port, agent, seen) = launch_with(&rig, &socket, root, &p, Some("Garden Club"), copy.clone(), env);
    eprintln!("start: {:?}", port.start(Duration::from_secs(60)));
    std::thread::sleep(Duration::from_secs(10));
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    for (op, args) in [("status", json!({})), ("rooms", json!({})), ("messages", json!({ "room": "Garden Club", "limit": 10 }))] {
        let out = instance.call(op, &args);
        eprintln!("{lang} {op}: {:?}", out.outcome);
    }
    explore_dump(&rig, &agent, &seen, &format!("lang-{lang}"));
    port.stop();
    let _ = std::fs::remove_dir_all(&copy);
}
