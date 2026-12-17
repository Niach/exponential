//! #EDE-27, headless: an app launched into an eDE agent space shows its
//! tree through the AT-SPI backend, and acts on it.
//!
//! A real `exponential-compositor` (`EDE_COMPOSITOR=<its binary>`) on a
//! runtime directory of its own: no user manager there, so the space's bus
//! is the compositor's own `dbus-daemon` for it, never the person's. The
//! apps are `tests/fixtures/tree_app.py` (GTK3, GTK4 and Qt 6 through
//! PyGObject and PyQt6). Skipped when the compositor or a toolkit is not
//! there, unless `EDE_ATSPI_REQUIRED=1` (CI): then that fails.
#![cfg(target_os = "linux")]

use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

use ede_protocol::{Capability, Client, InputEvent, SessionId, Token};
use epilot_tree::{
    atspi::{AtspiBackend, Reading},
    place, Action, Fields, Guard, Node, Role, Scope, TreeBackend, TreeError, WindowPlace,
};

const PROTECTED_ID: &str = "at.exponential.TreeProtected";
/// A program name on the test compositor's protected list (at most 15
/// bytes: a process's command name).
const PROTECTED_PROGRAM: &str = "treeprotected";

struct Compositor {
    child: Child,
    own: PathBuf,
}

impl Drop for Compositor {
    fn drop(&mut self) {
        // The compositor's end ends its spaces and what was launched there.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.own);
    }
}

fn required() -> bool {
    std::env::var_os("EDE_ATSPI_REQUIRED").is_some_and(|v| v == "1")
}

fn skip(why: &str) {
    assert!(!required(), "EDE_ATSPI_REQUIRED=1 but {why}");
    eprintln!("skipped: {why}");
}

fn until<T>(what: &str, within: Duration, mut ok: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = ok() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn python_has(module: &str) -> bool {
    let probe = match module {
        "gtk3" => "import gi; gi.require_version('Gtk', '3.0'); from gi.repository import Gtk",
        "gtk4" => "import gi; gi.require_version('Gtk', '4.0'); from gi.repository import Gtk",
        _ => "from PyQt6.QtWidgets import QApplication",
    };
    Command::new("python3").args(["-c", probe]).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").output().is_ok_and(|o| o.status.success())
}

/// A headless compositor on a directory of its own, and its root client.
fn compositor() -> Option<(Compositor, PathBuf, Token)> {
    let Some(binary) = std::env::var_os("EDE_COMPOSITOR") else {
        skip("EDE_COMPOSITOR is unset");
        return None;
    };
    if !Path::new("/usr/libexec/at-spi-bus-launcher").exists() && !Path::new("/usr/lib/at-spi2-core/at-spi-bus-launcher").exists() {
        skip("AT-SPI (at-spi2-core) is not installed");
        return None;
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    // Short: the space's bus sockets live below it (`…/<space>/bus`,
    // `…/<space>/at-spi/bus`) and a socket path has at most 107 bytes.
    let own = PathBuf::from(format!("{}{}", rigs(), nanos % 1_000_000));
    std::fs::create_dir_all(own.join("cache")).unwrap();
    std::fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    std::fs::write(own.join("compositor.toml"), format!("background = \"#102030\"\n[protected]\napp_ids = [\"{PROTECTED_ID}\", \"{PROTECTED_PROGRAM}\"]\n")).unwrap();
    let child = Command::new(binary)
        .args(["--headless", "800x600", "--no-xwayland", "--config"])
        .arg(own.join("compositor.toml"))
        .env("XDG_RUNTIME_DIR", &own)
        .env("XDG_CACHE_HOME", own.join("cache"))
        // Nothing of this machine's session: not its displays, not its bus.
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("RUST_LOG", "warn,ede_compositor::spaces::a11y=info")
        // A debug compositor: no space guard here (this machine may have
        // one installed for its own eDE; with no user manager it refuses).
        .env("EDE_SPACE_GUARD_SOCKET", "")
        .spawn()
        .unwrap();
    let compositor = Compositor { child, own: own.clone() };
    let (socket, token) = until("the compositor never opened its socket", Duration::from_secs(15), || {
        let dir = own.join("exponential-desktop");
        let socket = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "sock"))?;
        let token = std::fs::read_to_string(socket.with_extension("token")).ok()?;
        let token = Token::new(token.trim()).ok()?;
        Client::connect(&socket, token.clone()).ok()?;
        Some((socket, token))
    });
    Some((compositor, socket, token))
}

/// The first node of `role` named `name` in `node`.
fn find<'a>(node: &'a Node, role: Role, name: &str) -> Option<&'a Node> {
    node.walk().into_iter().find(|n| n.role == role && n.name == name)
}

fn launch(agent: &mut Client, toolkit: &str, app_id: &str) -> u32 {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tree_app.py");
    let env = [("GDK_BACKEND", "wayland"), ("QT_QPA_PLATFORM", "wayland"), ("GSK_RENDERER", "cairo")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    agent.launch(vec!["python3".into(), script.display().to_string(), toolkit.into(), app_id.into()], env, None).unwrap()
}

/// The space's accessibility, once its bus is up.
fn accessibility(agent: &mut Client) -> ede_protocol::SpaceAccessibility {
    until("the space's bus never came up", Duration::from_secs(15), || agent.space_accessibility().ok())
}

fn guard_of(access: &ede_protocol::SpaceAccessibility) -> Guard {
    Guard { identities: Vec::new(), pids: access.windows.iter().filter(|w| w.protected).filter_map(|w| w.pid).collect(), processes: Some(access.processes.iter().map(|p| (p.pid, p.protected)).collect()) }
}

fn places(access: &ede_protocol::SpaceAccessibility) -> Vec<WindowPlace> {
    access.windows.iter().map(|w| WindowPlace { pid: w.pid, title: w.title.clone(), x: w.x, y: w.y, width: w.width, height: w.height, surface_x: w.surface_x, surface_y: w.surface_y }).collect()
}

/// The app whose window is `title`, once it shows its tree.
fn app_with_window(tree: &AtspiBackend, title: &str) -> epilot_tree::AppInfo {
    until(&format!("no app with the window {title} on the space's accessibility bus"), Duration::from_secs(30), || tree.apps().ok()?.into_iter().find(|app| app.windows.iter().any(|w| w.name == title)))
}

/// What one toolkit shows and does: its tree, press, set_text, focus, a
/// table where it has one, events, and its window's place for the pointer.
fn one_toolkit(toolkit: &str) {
    if !python_has(toolkit) {
        skip(&format!("python3 has no {toolkit}"));
        return;
    }
    let Some((_compositor, socket, root)) = compositor() else { return };
    let mut root = Client::connect(&socket, root).unwrap();
    let grant = root.mint(SessionId::new("tree-test").unwrap(), vec![Capability::Space], None).unwrap();
    let mut agent = Client::connect(&socket, grant.token).unwrap();
    let person = root.call(ede_protocol::Request::SpaceAccessibility).unwrap_err().to_string();
    assert!(person.contains("forbidden"), "the person's grant gets no space's bus: {person}");
    agent.create_space(800, 600).unwrap();
    assert!(agent.space_accessibility().unwrap_err().to_string().contains("unavailable"), "no bus before anything was launched");

    let pid = launch(&mut agent, toolkit, &format!("at.exponential.TreeFixture.{toolkit}"));
    let access = accessibility(&mut agent);
    assert!(access.bus.starts_with("unix:path="), "{}", access.bus);
    assert!(access.processes.iter().any(|p| p.pid == pid && !p.protected), "the launch is a process of the space: {:?}", access.processes);
    let tree = AtspiBackend::connect(&access.bus, guard_of(&access)).unwrap();
    let title = format!("Tree Fixture {toolkit}");
    let app = app_with_window(&tree, &title);
    assert_eq!(app.pid, Some(pid), "the launch is the app (no wrapper process left)");
    assert!(!app.protected);

    // The tree: named controls by role, the password's text never read.
    let started = Instant::now();
    let snapshot = tree.snapshot(&Scope::App(app.node.clone()), 30).unwrap();
    eprintln!("{toolkit}: {} nodes in {:?}", snapshot.nodes, started.elapsed());
    same_by_every_reading(toolkit, &tree, &access, &app.node);
    let window = snapshot.root.walk().into_iter().find(|n| n.role.is_window() && n.name == title).cloned().unwrap_or_else(|| panic!("no window {title}: {}", epilot_tree::render::render(&snapshot, &Default::default(), &|_| None).text));
    let button = find(&window, Role::Button, "Press me").unwrap_or_else(|| panic!("no button: {}", epilot_tree::render::render(&snapshot, &Default::default(), &|_| None).text)).clone();
    let entry = find(&window, Role::TextInput, "Query").unwrap_or_else(|| panic!("no entry: {}", epilot_tree::render::render(&snapshot, &Default::default(), &|_| None).text)).clone();
    let secret = find(&window, Role::PasswordInput, "Secret").expect("the password field");
    assert_eq!(secret.text, None, "a password's text is never read");
    assert!(!serde_json::to_string(&snapshot).unwrap().contains("hunter2"));
    assert!(find(&window, Role::CheckBox, "Remember").is_some());
    let rendered = epilot_tree::render::render(&snapshot, &Default::default(), &|_| None);
    assert!(rendered.text.contains("button \"Press me\""), "{}", rendered.text);

    // Press: the toolkit takes it, and the label says so.
    let pressed = tree.act(&button.node, &Action::Press).unwrap();
    assert!(pressed.accepted, "{pressed:?}");
    until("the press never reached the app", Duration::from_secs(5), || {
        let now = tree.snapshot(&Scope::Node(window.node.clone()), 30).ok()?;
        now.root.walk().into_iter().any(|n| n.role == Role::Label && n.name == "pressed 1").then_some(())
    });

    // Events: setting the text says so.
    let events = tree.events(&app.node).unwrap();
    let set = tree.act(&entry.node, &Action::SetText { text: "bank".into() });
    match set {
        Ok(outcome) => {
            assert!(outcome.accepted, "{outcome:?}");
            let read = tree.snapshot(&Scope::Node(entry.node.clone()), 0).unwrap();
            assert_eq!(read.root.text.as_deref(), Some("bank"));
            until("no text event", Duration::from_secs(5), || events.next(Duration::from_millis(200)).filter(|e| e.kind == epilot_tree::EventKind::TextChanged).map(|_| ()));
        }
        Err(e) => panic!("{toolkit}: set_text {e}"),
    }
    drop(events);

    // Focus: where the keyboard is, for a caller's fallback to keys.
    // GTK4 implements no Component.GrabFocus: that is said, not faked.
    match tree.act(&entry.node, &Action::Focus) {
        Ok(focused) => {
            assert!(focused.accepted, "{focused:?}");
            until("the focus never moved to the entry", Duration::from_secs(5), || (tree.focus().ok().flatten().as_ref() == Some(&entry.node)).then_some(()));
        }
        Err(TreeError::Unsupported { .. }) if toolkit == "gtk4" => {}
        Err(e) => panic!("{toolkit}: focus {e}"),
    }

    // A table, where the fixture has one.
    if let Some(table) = window.walk().into_iter().find(|n| matches!(n.role, Role::Table | Role::TreeGrid | Role::Tree) && n.supports.contains(&epilot_tree::Capability::Table)) {
        let read = tree.table(&table.node).unwrap();
        assert_eq!(read.columns, ["Title", "User"], "{read:?}");
        let cells: Vec<Vec<&str>> = read.rows.iter().map(|r| r.iter().map(|c| c.text.as_str()).collect()).collect();
        assert_eq!(cells, [["Mail", "me"], ["Bank", "you"]]);
    } else {
        assert_eq!(toolkit, "gtk4", "the fixture has a table");
    }

    // The pointer: the window's place in the space plus the button's
    // window-local bounds is where a click lands.
    let access = accessibility(&mut agent);
    let places = places(&access);
    let window_bounds = tree.snapshot(&Scope::Node(window.node.clone()), 0).unwrap().root.bounds;
    let at = place(app.pid, &title, &places).expect("the window's place").content(window_bounds);
    let bounds = tree.snapshot(&Scope::Node(button.node.clone()), 0).unwrap().root.bounds.expect("the button's bounds");
    let (x, y) = at.to_space(bounds).center();
    eprintln!("{toolkit}: window at {},{} {}x{} (content at {},{}), button {bounds:?} → {x},{y}", at.x, at.y, at.width, at.height, at.surface_x, at.surface_y);
    agent.input(InputEvent::PointerMotion { x: f64::from(x), y: f64::from(y) }).unwrap();
    std::thread::sleep(Duration::from_millis(350));
    agent.input(InputEvent::PointerButton { button: 0x110, pressed: true }).unwrap();
    agent.input(InputEvent::PointerButton { button: 0x110, pressed: false }).unwrap();
    until(&format!("{toolkit}: a click at the button's place did not press it"), Duration::from_secs(5), || {
        let now = tree.snapshot(&Scope::Node(window.node.clone()), 30).ok()?;
        now.root.walk().into_iter().any(|n| n.role == Role::Label && n.name == "pressed 2").then_some(())
    });

    // Protected apps: while one is in the space it has no accessibility
    // bus at all, however it was started; a raw client of that bus, there
    // from before its start, never sees it.
    protected_apps(&mut agent, toolkit, &_compositor.own, &access.bus);

    // Once they are gone the bus comes back: an app launched since is read.
    let pid = launch(&mut agent, toolkit, &format!("at.exponential.TreeFixture.{toolkit}"));
    let access = accessibility(&mut agent);
    let tree = AtspiBackend::connect(&access.bus, guard_of(&access)).unwrap();
    let app = until("the relaunched app never showed its tree", Duration::from_secs(30), || tree.apps().ok()?.into_iter().find(|app| app.pid == Some(pid) && !app.windows.is_empty()));
    assert!(!app.protected);
}

/// #EXP-2840: the leaner reads change nothing a reader sees. The app's
/// whole tree read property by property (as before) and by GetAll where
/// its toolkit answers it are the same; read for content only, it is the
/// same tree without descriptions, extents and action names. The calls
/// each cost are printed.
fn same_by_every_reading(toolkit: &str, tree: &AtspiBackend, access: &ede_protocol::SpaceAccessibility, app: &epilot_tree::NodeRef) {
    let per_call = AtspiBackend::connect(&access.bus, guard_of(access)).unwrap().with_reading(Reading::PerCall);
    // Both met the app once (its protection is asked once per backend).
    per_call.snapshot(&Scope::Node(app.clone()), 0).unwrap();
    tree.snapshot(&Scope::Node(app.clone()), 0).unwrap();
    let measure = |backend: &AtspiBackend, fields: Fields| {
        let calls = backend.calls();
        let started = Instant::now();
        let snapshot = backend.snapshot_fields(&Scope::App(app.clone()), 30, fields).unwrap();
        (snapshot, backend.calls() - calls, started.elapsed())
    };
    fn strip(n: &mut Node) {
        n.description.clear();
        n.bounds = None;
        n.actions.clear();
        n.children.iter_mut().for_each(strip);
    }
    // A live app may change between two reads (a caret, a clock): a round
    // counts only when the per-property reads around the leaner ones agree,
    // and then they must say the same. Three rounds at most.
    let mut rounds = Vec::new();
    let (before_calls, bulk_calls, content_calls) = loop {
        let (before, before_calls, before_took) = measure(&per_call, Fields::ALL);
        let (bulk, bulk_calls, bulk_took) = measure(tree, Fields::ALL);
        let (content, content_calls, content_took) = measure(tree, Fields::CONTENT);
        let (after, _, _) = measure(&per_call, Fields::ALL);
        eprintln!("{toolkit}: {} nodes; per property {before_calls} calls {before_took:?}; GetAll {bulk_calls} calls {bulk_took:?}; content {content_calls} calls {content_took:?}", before.nodes);
        if before.to_json() != after.to_json() {
            rounds.push(format!("changed between two per-property reads: {} then {} nodes", before.nodes, after.nodes));
            assert!(rounds.len() < 3, "{toolkit}: the app never held still for a round: {rounds:#?}");
            continue;
        }
        assert_eq!(bulk.to_json(), before.to_json(), "{toolkit}: GetAll read another tree");
        let mut stripped = before.clone();
        strip(&mut stripped.root);
        assert_eq!(content.to_json(), stripped.to_json(), "{toolkit}: a content read is another tree");
        break (before_calls, bulk_calls, content_calls);
    };
    assert!(bulk_calls <= before_calls && content_calls <= bulk_calls, "{toolkit}: {before_calls} {bulk_calls} {content_calls}");
}

/// `pid` ended (or is a zombie its parent has not reaped).
fn ended(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')))
}

/// The child of `parent` whose command line names `script`, once there is
/// one (without a user manager a launch first runs its accessibility stage,
/// whose `sleep` and `busctl` are children of the same pid).
fn child_of(parent: u32, script: &Path) -> u32 {
    let script = script.display().to_string();
    until(&format!("process {parent} never started {script}"), Duration::from_secs(10), || {
        std::fs::read_dir("/proc").ok()?.flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).find(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| s.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(1)?.parse::<u32>().ok())) == Some(parent)
                && std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|cmdline| cmdline.split(|b| *b == 0).any(|arg| arg == script.as_bytes()))
        })
    })
}

fn kill(pid: u32) {
    let _ = Command::new("kill").args(["-KILL", &pid.to_string()]).status();
}

/// A raw client of a space's accessibility bus (no epilot-tree): every
/// connection's process there, from its start until it is stopped; it
/// reconnects through `org.a11y.Bus.GetAddress` whenever that bus goes.
struct Watch {
    /// Each process seen there, and when last.
    seen: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<u32, Instant>>>,
    refused: std::sync::Arc<std::sync::atomic::AtomicU32>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    fn start(space_bus: &str) -> Self {
        use std::sync::{atomic::Ordering, Arc};
        let (seen, refused, stop) = (Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())), Arc::new(std::sync::atomic::AtomicU32::new(0)), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let bus = space_bus.split(';').next().unwrap().to_string();
        let (s, r, st) = (seen.clone(), refused.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let connect = || -> zbus::Result<zbus::blocking::Connection> {
                let session = zbus::blocking::connection::Builder::address(bus.as_str())?.build()?;
                let reply = session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &())?;
                let address: String = reply.body().deserialize()?;
                zbus::blocking::connection::Builder::address(address.split(';').next().unwrap_or(""))?.build()
            };
            while !st.load(Ordering::Relaxed) {
                let Ok(a11y) = connect() else {
                    r.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                };
                while !st.load(Ordering::Relaxed) {
                    let names = a11y.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).and_then(|m| m.body().deserialize::<Vec<String>>());
                    let Ok(names) = names else { break };
                    for name in names.iter().filter(|n| n.starts_with(':')) {
                        if let Ok(pid) = a11y.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &(name.as_str(),)).and_then(|m| m.body().deserialize::<u32>()) {
                            s.lock().unwrap().insert(pid, Instant::now());
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        });
        Self { seen, refused, stop, thread: Some(thread) }
    }

    fn seen(&self, pid: u32) -> bool {
        self.seen.lock().unwrap().contains_key(&pid)
    }

    /// When `pid` was last seen on the bus.
    fn last_seen(&self, pid: u32) -> Option<Instant> {
        self.seen.lock().unwrap().get(&pid).copied()
    }

    fn refusals(&self) -> u32 {
        self.refused.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The space refuses its accessibility while a protected app is there.
fn refused(agent: &mut Client) -> bool {
    agent.space_accessibility().is_err_and(|e| e.to_string().contains("relaunch"))
}

/// `busctl` against the space's bus and its old accessibility bus: refused.
fn busctl_refused(space_bus: &str, a11y_bus: &str) {
    let busctl = |args: &[&str]| Command::new("busctl").args(args).env_remove("DBUS_SESSION_BUS_ADDRESS").output().map(|o| o.status.success());
    let space = space_bus.split(';').next().unwrap();
    match busctl(&[&format!("--address={space}"), "call", "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress"]) {
        Ok(ok) => assert!(!ok, "org.a11y.Bus answered while a protected app is there"),
        Err(e) if required() => panic!("busctl: {e}"),
        Err(e) => eprintln!("busctl not run: {e}"),
    }
    if let Ok(ok) = busctl(&[&format!("--address={}", a11y_bus.split(';').next().unwrap()), "list"]) {
        assert!(!ok, "the accessibility bus of before still answers");
    }
}

/// The accessibility bus `space_bus` names now.
fn a11y_address(space_bus: &str) -> String {
    let session = zbus::blocking::connection::Builder::address(space_bus.split(';').next().unwrap()).unwrap().build().unwrap();
    session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).unwrap().body().deserialize().unwrap()
}

/// The space's accessibility, back once no protected app is left.
fn back(agent: &mut Client, step: &str) {
    let mut last = String::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        match agent.space_accessibility() {
            Ok(_) => return,
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("step {step}: the space's accessibility never came back: {last}");
}

/// A protected app started by an unprotected parent, one launched
/// directly, one whose environment names a bus of its own.
fn protected_apps(agent: &mut Client, toolkit: &str, own: &Path, space_bus: &str) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tree_app.py");
    // The fixture as a protected program: python3 under a listed name
    // (its command name and argv[0]; its executable stays python3).
    let bin = own.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let python = String::from_utf8(Command::new("sh").args(["-c", "command -v python3"]).output().unwrap().stdout).unwrap();
    let program = bin.join(PROTECTED_PROGRAM);
    let _ = std::os::unix::fs::symlink(python.trim(), &program);
    let env = || -> std::collections::BTreeMap<String, String> { [("GDK_BACKEND", "wayland"), ("QT_QPA_PLATFORM", "wayland"), ("GSK_RENDERER", "cairo")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
    let args = |front: &str| vec!["sh".to_string(), "-c".into(), format!("{front}\"$0\" \"$@\"; :"), program.display().to_string(), script.display().to_string(), toolkit.into(), PROTECTED_ID.into()];

    // 0. No window and no Wayland connection (a tray app, a helper), started
    // by an unprotected program whose argv does not name it: the space's
    // process scan finds it, and the bus stays gone while it lives.
    let bus_app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bus_app.py");
    let watch = Watch::start(space_bus);
    until("the raw client never read the bus", Duration::from_secs(10), || (!watch.seen.lock().unwrap().is_empty()).then_some(()));
    let hidden = format!("n={}; \"$0/${{n}}{}\" \"$1\"; :", &PROTECTED_PROGRAM[..4], &PROTECTED_PROGRAM[4..]);
    // Nothing names it at its start or connect: the space's process scan
    // (once a second) finds it, so it can be on the bus for up to about a
    // second (a per-connection filter is #EDE-324), never after.
    let started = Instant::now();
    let parent = agent.launch(vec!["sh".into(), "-c".into(), hidden, bin.display().to_string(), bus_app.display().to_string()], env(), None).unwrap();
    let app = child_of(parent, &bus_app);
    until("the space kept its accessibility bus with a windowless protected app in it", Duration::from_secs(5), || refused(agent).then_some(()));
    let closed = Instant::now();
    assert!(closed - started < Duration::from_millis(2500), "the gate closed {:?} after its start", closed - started);
    for _ in 0..40 {
        assert!(refused(agent), "the bus came back while the protected app lives");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!ended(app), "the windowless protected app runs on");
    if let Some(last) = watch.last_seen(app) {
        assert!(last < closed + Duration::from_millis(300), "{toolkit}: the windowless protected app was on the accessibility bus {:?} after the gate closed", last - closed);
        eprintln!("{toolkit}: the windowless protected app was on the bus for {:?} after its start, before the scan found it", last - started);
    }
    drop(watch);
    kill(app);
    kill(parent);
    back(agent, "0");

    // 1. Started by an unprotected parent (`sh -c`) inside the space; its
    // argv names it, so the gate closes before it starts.
    let before = a11y_address(space_bus);
    let watch = Watch::start(space_bus);
    until("the raw client never read the bus", Duration::from_secs(10), || (!watch.seen.lock().unwrap().is_empty()).then_some(()));
    let parent = agent.launch(args(""), env(), None).unwrap();
    let app = child_of(parent, &script);
    until("the space kept its accessibility bus with a protected app in it", Duration::from_secs(20), || refused(agent).then_some(()));
    // It runs on, and a reconnect was tried and refused meanwhile.
    std::thread::sleep(Duration::from_secs(3));
    assert!(!ended(app), "the protected app itself runs on");
    busctl_refused(space_bus, &before);
    assert!(refused(agent));
    assert!(watch.refusals() > 0, "the raw client's reconnects are refused");
    assert!(!watch.seen(app), "{toolkit}: the protected app was on the accessibility bus");
    drop(watch);
    kill(app);
    kill(parent);
    back(agent, "1");

    // 2. Launched directly: refused at once, before it has a window.
    let watch = Watch::start(space_bus);
    let direct = agent.launch(vec![program.display().to_string(), script.display().to_string(), toolkit.into(), PROTECTED_ID.into()], env(), None).unwrap();
    assert!(refused(agent), "refused from the launch on, before any window");
    std::thread::sleep(Duration::from_secs(4));
    assert!(!ended(direct), "the direct protected launch runs");
    assert!(!watch.seen(direct), "{toolkit}: the launched protected app was on the accessibility bus");
    drop(watch);
    kill(direct);
    back(agent, "2");

    // 3. Its environment names an accessibility bus of its own: killed.
    let forced = agent.launch(args("AT_SPI_BUS_ADDRESS=unix:path=/nonexistent/elsewhere "), env(), None).unwrap();
    until("a protected app with a bus of its own was not killed", Duration::from_secs(20), || ended(forced).then_some(()));
    back(agent, "3");
}

#[test]
fn gtk3_in_a_space() {
    one_toolkit("gtk3");
}

#[test]
fn gtk4_in_a_space() {
    one_toolkit("gtk4");
}

#[test]
fn qt_in_a_space() {
    one_toolkit("qt");
}

/// Where this test process's compositors live: each one's directory is
/// this prefix and a number ([`compositor`]). The space tests run side by
/// side, so the other rigs of this prefix are siblings: their launchers
/// start and end by design while one test watches.
fn rigs() -> String {
    format!("/tmp/et-{}-", std::process::id())
}

/// An `at-spi-bus-launcher` as recorded: what tells it apart from a later
/// process that takes its pid is the start time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Launcher {
    pid: u32,
    /// `/proc/<pid>/stat` field 22 (clock ticks after boot).
    start: Option<u64>,
    cmdline: String,
    runtime: Option<String>,
}

/// `pid`'s state letter and start time (`/proc/<pid>/stat` fields 3 and 22).
fn stat_of(pid: u32) -> Option<(char, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some((fields.first()?.chars().next()?, fields.get(19)?.parse().ok()?))
}

impl Launcher {
    fn of(pid: u32, runtime: Option<String>) -> Self {
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).map(|c| String::from_utf8_lossy(&c).replace('\0', " ").trim().to_string()).unwrap_or_default();
        Launcher { pid, start: stat_of(pid).map(|(_, start)| start), cmdline, runtime }
    }

    /// The same process still runs: its pid AND its start time, not a zombie.
    fn alive(&self) -> bool {
        stat_of(self.pid).is_some_and(|(state, start)| Some(start) == self.start && state != 'Z' && state != 'X')
    }

    /// Some process has its pid now (perhaps another one that took it).
    fn pid_taken(&self) -> bool {
        stat_of(self.pid).is_some_and(|(state, _)| state != 'Z' && state != 'X')
    }
}

/// Every `at-spi-bus-launcher` of this user now.
fn launchers_now() -> Vec<Launcher> {
    processes_named("at-spi-bus-launcher").into_iter().map(|(pid, runtime)| Launcher::of(pid, runtime)).collect()
}

/// The processes of this user whose executable is named `name`, with
/// their `XDG_RUNTIME_DIR`.
fn processes_named(name: &str) -> Vec<(u32, Option<String>)> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok().is_some_and(|exe| exe.file_name().is_some_and(|n| n == name)))
        .map(|pid| {
            let runtime = std::fs::read(format!("/proc/{pid}/environ")).ok().and_then(|env| env.split(|b| *b == 0).find_map(|kv| kv.strip_prefix(b"XDG_RUNTIME_DIR=").map(|v| String::from_utf8_lossy(v).into_owned())));
            (pid, runtime)
        })
        .collect()
}

/// Set for [`decoy`]: it then sleeps a minute.
const DECOY: &str = "EPILOT_TREE_DECOY";

/// Not a test: the process `closing_a_gate_never_kills_a_bus_outside_its_space`
/// starts from a copy of this binary under another name.
#[test]
#[ignore]
fn decoy() {
    if std::env::var_os(DECOY).is_some() {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// #EDE-27: a closed gate kills the space's own accessibility bus, and
/// never one outside the space: decoys started the way the person's own
/// session runs them (not launched by the compositor, no client of a
/// space, no space directory in their environment), one with the
/// accessibility bus's configuration on its command line, one named like
/// its launcher, live through the close and its ticks; so does every
/// launcher of this machine's own sessions. A decoy with that command line
/// INSIDE the space is killed.
#[test]
fn closing_a_gate_never_kills_a_bus_outside_its_space() {
    let Some((compositor, socket, root)) = compositor() else { return };
    let own = compositor.own.clone();
    let mut root = Client::connect(&socket, root).unwrap();
    let grant = root.mint(SessionId::new("tree-decoys").unwrap(), vec![Capability::Space], None).unwrap();
    let mut agent = Client::connect(&socket, grant.token).unwrap();
    agent.create_space(800, 600).unwrap();
    let bin = own.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    // Copies of this test binary running [`decoy`], not of `sleep` (it may
    // be a multicall binary that picks by its name, uutils), and not links:
    // a process's executable is the file, not its name.
    let me = std::env::current_exe().unwrap();
    std::fs::copy(&me, bin.join("at-spi-bus-launcher")).unwrap();
    std::fs::copy(&me, bin.join(PROTECTED_PROGRAM)).unwrap();
    let decoy = ["--exact", "decoy", "--ignored", "--test-threads=1", "--quiet"];
    let config = format!("--config-file={}/at-spi2/accessibility.conf", own.display());

    // The space's bus and its accessibility bus, up.
    agent.launch(vec!["sleep".into(), "60".into()], Default::default(), None).unwrap();
    let access = accessibility(&mut agent);
    let address = a11y_address(&access.bus);
    assert!(!address.is_empty());
    let in_space = |runtime: &Option<String>| runtime.as_deref().is_some_and(|r| r.starts_with(&own.display().to_string()));
    // Another space test of this process (they run side by side): its
    // launchers come and go by design. Nothing else is left out.
    let sibling = |runtime: &Option<String>| !in_space(runtime) && runtime.as_deref().is_some_and(|r| r.starts_with(&rigs()));
    // A sibling's launcher that ends while this test watches, made
    // deterministic: a launcher-named decoy in a sibling's runtime dir,
    // stopped by the test itself inside the window.
    let mut sibling_decoy = Command::new(bin.join("at-spi-bus-launcher")).args(decoy).env(DECOY, "1").env("XDG_RUNTIME_DIR", format!("{}sibling", rigs())).stdout(std::process::Stdio::null()).spawn().unwrap();
    // And a sibling's launcher that stays: left out of `outside`, so this
    // one says whether the gate killed a sibling's launcher.
    let mut sibling_stays = Command::new(bin.join("at-spi-bus-launcher")).args(decoy).env(DECOY, "1").env("XDG_RUNTIME_DIR", format!("{}sibling2", rigs())).stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let launchers = launchers_now();
    assert!(launchers.iter().any(|l| l.pid == sibling_decoy.id()), "the sibling's decoy is not a launcher: {launchers:#?}");
    let stays = launchers.iter().find(|l| l.pid == sibling_stays.id()).cloned().unwrap_or_else(|| panic!("the staying sibling's decoy is not a launcher: {launchers:#?}"));
    assert!(sibling(&stays.runtime), "{stays:?}");
    let space_launchers: Vec<Launcher> = launchers.iter().filter(|l| in_space(&l.runtime)).cloned().collect();
    assert!(!space_launchers.is_empty(), "the space's launcher: {launchers:#?}");
    // What runs outside the space now: every other launcher of this user
    // (the person's session, other users' and other rigs'), siblings aside.
    let outside: Vec<Launcher> = launchers.iter().filter(|l| !in_space(&l.runtime) && !sibling(&l.runtime)).cloned().collect();

    // Decoys outside any space: children of this test, its environment.
    // `; :` keeps the shell (and its command line) from becoming `sleep`.
    let mut by_config = Command::new("sh").args(["-c", "sleep 60; :", &config]).spawn().unwrap();
    let mut by_name = Command::new(bin.join("at-spi-bus-launcher")).args(decoy).env(DECOY, "1").stdout(std::process::Stdio::null()).spawn().unwrap();
    // And one inside: launched into the space, the configuration on its command line.
    let inside = agent.launch(vec!["sh".into(), "-c".into(), "sleep 60; :".into(), config.clone()], Default::default(), None).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!ended(by_config.id()), "the decoy with the configuration did not start");
    assert!(!ended(by_name.id()), "the decoy named like the launcher did not start");
    assert!(!ended(inside), "the space's process with the configuration did not start");
    // What the compositor matches on, there: the decoys are exercised.
    assert!(std::fs::read_link(format!("/proc/{}/exe", by_name.id())).unwrap().ends_with("bin/at-spi-bus-launcher"));
    for pid in [by_config.id(), inside] {
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
        assert!(cmdline.split(|b| *b == 0).any(|arg| arg == config.as_bytes()), "{pid}: {}", String::from_utf8_lossy(&cmdline));
    }

    // A protected launch closes the gate; two ticks and more pass.
    let protected = std::iter::once(bin.join(PROTECTED_PROGRAM).display().to_string()).chain(decoy.iter().map(|a| a.to_string())).collect();
    agent.launch(protected, [(DECOY.to_string(), "1".to_string())].into(), None).unwrap();
    assert!(refused(&mut agent), "the gate closed at the protected launch");
    std::thread::sleep(Duration::from_millis(1000));
    // The sibling's launcher ends inside the window: never counted.
    let _ = sibling_decoy.kill();
    let _ = sibling_decoy.wait();
    std::thread::sleep(Duration::from_millis(1500));

    assert!(!ended(by_config.id()), "a decoy outside the space with the accessibility bus's configuration was killed");
    assert!(!ended(by_name.id()), "a decoy outside the space named like the launcher was killed");
    let gone: Vec<&Launcher> = outside.iter().filter(|l| !l.alive()).collect();
    if !gone.is_empty() {
        let said: Vec<String> = gone.iter().map(|l| format!("{} (its pid {} now: {})", l.pid, l.pid, if l.pid_taken() { "another process" } else { "no process" })).collect();
        panic!(
            "a launcher outside the space was killed: {}\nthis space: {}; sibling rigs: {}*\nrecorded outside the space (pid, start time, cmdline, runtime dir):\n{outside:#?}\nthe space's own: {space_launchers:#?}",
            said.join(", "),
            own.display(),
            rigs()
        );
    }
    assert!(stays.alive(), "a sibling rig's launcher was killed: {stays:?} (its pid now: {})", if stays.pid_taken() { "another process" } else { "no process" });
    for l in &space_launchers {
        assert!(!l.alive(), "the space's launcher {l:?} lives on");
    }
    assert!(ended(inside), "the space's process with the accessibility bus's configuration lives on");
    for child in [&mut by_config, &mut by_name, &mut sibling_stays] {
        let _ = child.kill();
        let _ = child.wait();
    }
}
