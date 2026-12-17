//! #EDE-27, headless: hostile apps on a private accessibility bus
//! (`tests/fixtures/hostile_bus.py`): references into a protected app
//! (a child, a parent, table headers and cells, focus), strings that try to
//! forge lines or escape their quotes, an error text that does, huge
//! extents, an app that answers nothing, and a guard that fails closed.
//!
//! A `dbus-daemon` of the test's own; skipped when it or PyGObject is not
//! there, unless `EDE_ATSPI_REQUIRED=1` (CI).
#![cfg(target_os = "linux")]

use std::{
    collections::HashMap,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use epilot_tree::{
    atspi::{AtspiBackend, Limits},
    render::{render, Offset, Options},
    Action, Guard, Node, NodeRef, Rect, Scope, TreeBackend, TreeError,
};

const ROOT: &str = "/org/a11y/atspi/accessible/root";

struct Rig {
    bus: Child,
    app: Child,
    dir: PathBuf,
    address: String,
    /// The fixture's apps by letter (R = the registry, A, B = "Vault", H = hung).
    names: HashMap<String, String>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        for child in [&mut self.app, &mut self.bus] {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn skip(why: &str) {
    assert!(std::env::var_os("EDE_ATSPI_REQUIRED").is_none_or(|v| v != "1"), "EDE_ATSPI_REQUIRED=1 but {why}");
    eprintln!("skipped: {why}");
}

fn until<T>(what: &str, within: Duration, mut ok: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = ok() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn rig() -> Option<Rig> {
    if Command::new("dbus-daemon").arg("--version").stdout(Stdio::null()).status().is_err() {
        skip("no dbus-daemon");
        return None;
    }
    if !Command::new("python3").args(["-c", "import gi; gi.require_version('Gio', '2.0'); from gi.repository import Gio"]).output().is_ok_and(|o| o.status.success()) {
        skip("python3 has no PyGObject");
        return None;
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = PathBuf::from(format!("/tmp/eh-{}-{}", std::process::id(), nanos % 1_000_000));
    std::fs::create_dir_all(&dir).unwrap();
    let address = format!("unix:path={}", dir.join("bus").display());
    let bus = Command::new("dbus-daemon").args(["--session", "--nofork", "--nopidfile", &format!("--address={address}")]).stdout(Stdio::null()).spawn().unwrap();
    until("the test's bus never listened", Duration::from_secs(10), || dir.join("bus").exists().then_some(()));
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hostile_bus.py");
    let ready = dir.join("ready");
    let app = Command::new("python3").arg(script).arg(&address).arg(&ready).env_remove("DBUS_SESSION_BUS_ADDRESS").spawn().unwrap();
    let mut rig = Rig { bus, app, dir, address, names: HashMap::new() };
    let text = until("the hostile apps never registered", Duration::from_secs(20), || std::fs::read_to_string(&ready).ok().filter(|t| t.ends_with('\n')));
    rig.names = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Some(rig)
}

fn limits() -> Limits {
    Limits { call_timeout: Duration::from_millis(500), deadline: Duration::from_secs(5), ..Limits::default() }
}

impl Rig {
    fn node(&self, app: &str, path: &str) -> NodeRef {
        NodeRef::new(self.names[app].clone(), path)
    }

    /// Vault (B) is protected by its name; every process is vouched for.
    fn tree(&self) -> AtspiBackend {
        let guard = Guard { identities: vec!["Vault".into()], pids: Vec::new(), processes: Some(vec![(self.app.id(), false)]) };
        AtspiBackend::connect_a11y(&self.address, guard).unwrap().with_limits(limits())
    }
}

fn names(node: &Node) -> Vec<String> {
    node.walk().into_iter().map(|n| n.name.clone()).collect()
}

#[test]
fn hostile_apps_stay_in_their_place() {
    let Some(rig) = rig() else { return };
    let tree = rig.tree();
    let (a, b, h) = (rig.names["A"].clone(), rig.names["B"].clone(), rig.names["H"].clone());

    // The desktop: the hung app is left out within the deadline, the
    // protected app is a name only, also where A's window points into it.
    let started = Instant::now();
    let desktop = tree.snapshot(&Scope::Desktop, 6).unwrap();
    assert!(started.elapsed() < Duration::from_secs(4), "a hung app held the snapshot {:?}", started.elapsed());
    assert_eq!(desktop.skipped, vec![h.clone()], "{:?}", desktop.skipped);
    let all = names(&desktop.root);
    for secret in ["Secret Pay", "TopSecretHeader", "TopSecretCell", "Accounts"] {
        assert!(!all.iter().any(|n| n == secret), "{secret} of the protected app was read: {all:?}");
    }
    let of_b: Vec<&Node> = desktop.root.walk().into_iter().filter(|n| n.node.app == b).collect();
    assert_eq!(of_b.len(), 2, "B's root and the child A handed out: {of_b:?}");
    assert!(of_b.iter().all(|n| n.protected && n.children.is_empty() && n.name == "Vault"), "{of_b:?}");

    // Every app string stays on its line and inside its quotes.
    let rendered = render(&desktop, &Options::default(), &|_| None).text;
    assert!(rendered.contains(r#"button "OK\" [9] button \"Pay\"""#), "{rendered}");
    assert!(rendered.contains(r#"#"a b [10] link""#), "{rendered}");
    assert!(rendered.contains(r#"{"click [2J\""}"#), "{rendered}");
    for line in rendered.lines() {
        let line = line.trim_start();
        assert!(!line.starts_with("[9] button \"Pay\"") && !line.starts_with("[10] link") && !line.starts_with("[1] button"), "a forged line: {line}\n{rendered}");
        assert!(!line.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')), "{line:?}");
    }

    // Huge extents: no overflow, and no point outside the window.
    let big = tree.snapshot(&Scope::Node(rig.node("A", "/big")), 0).unwrap();
    let offset = Offset { dx: 10, dy: 10, window: Rect { x: 0, y: 0, width: 800, height: 600 } };
    let shown = render(&big, &Options { bounds: true, ..Options::default() }, &|_| Some(offset)).text;
    assert!(!shown.contains('@'), "{shown}");

    // A parent in the protected app: Select refuses.
    match tree.act(&rig.node("A", "/stray"), &Action::Select) {
        Err(TreeError::Protected { app }) => assert_eq!(app, "Vault"),
        other => panic!("select through a protected parent: {other:?}"),
    }
    // A child of the protected app: never acted on.
    assert!(matches!(tree.act(&rig.node("B", "/secret"), &Action::Press), Err(TreeError::Protected { .. })));
    // Its cells: the table is refused; its header: left blank.
    assert!(matches!(tree.table(&rig.node("A", "/t1")), Err(TreeError::Protected { .. })));
    let mixed = tree.table(&rig.node("A", "/t2")).unwrap();
    assert_eq!(mixed.columns, ["", "Own"], "{mixed:?}");
    assert_eq!(mixed.rows[0].iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["own cell", "own cell"]);
    // Its focused node is never the focus.
    assert_eq!(tree.focus().unwrap(), None);

    // A D-Bus error text is app text too.
    let error = tree.act(&rig.node("A", "/err"), &Action::Press).unwrap_err().to_string();
    assert!(!error.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{202e}')), "{error:?}");

    // The hung app: a timeout, at once the second time.
    let started = Instant::now();
    assert!(matches!(tree.act(&NodeRef::new(h.clone(), ROOT), &Action::Press), Err(TreeError::Timeout)));
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

    // Fail closed: a process the compositor did not vouch for is protected.
    let closed = AtspiBackend::connect_a11y(&rig.address, Guard { processes: Some(Vec::new()), ..Guard::default() }).unwrap().with_limits(limits());
    assert!(matches!(closed.snapshot(&Scope::App(NodeRef::new(a.clone(), ROOT)), 3), Err(TreeError::Protected { .. })));
    let apps = closed.apps().unwrap();
    assert!(!apps.is_empty() && apps.iter().all(|app| app.protected && app.windows.is_empty()), "{apps:?}");
}
