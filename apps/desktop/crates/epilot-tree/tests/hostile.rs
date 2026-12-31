//! #EDE-27, headless: hostile apps on a private accessibility bus
//! (`tests/fixtures/hostile_bus.py`): references into a protected app
//! (a child, a parent, table headers and cells, focus), strings that try to
//! forge lines or escape their quotes, an error text that does, huge
//! extents, an app that answers nothing, and a guard that fails closed.
//! The same through the leaner reads of #EXP-2840 (A's properties by
//! Properties.GetAll), and an app whose GetAll answers lie.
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
    atspi::{AtspiBackend, Limits, Reading},
    render::{render, Offset, Options},
    Action, Fields, Guard, Node, NodeRef, Rect, Scope, TreeBackend, TreeError,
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

fn rig(bulk: bool) -> Option<Rig> {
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
    let mut bus = Command::new("dbus-daemon").args(["--session", "--nofork", "--nopidfile", &format!("--address={address}")]).stdout(Stdio::null()).spawn().unwrap();
    // The file is there from bind on, a moment before the daemon listens:
    // only a connection says it is up (#AOS-69).
    until("the test's bus never listened", Duration::from_secs(30), || {
        if let Some(status) = bus.try_wait().unwrap() {
            panic!("the test's dbus-daemon ended before it listened: {status}");
        }
        std::os::unix::net::UnixStream::connect(dir.join("bus")).ok()
    });
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hostile_bus.py");
    let ready = dir.join("ready");
    let app = Command::new("python3").arg(script).arg(&address).arg(&ready).env_remove("DBUS_SESSION_BUS_ADDRESS").env("HOSTILE_BULK", if bulk { "1" } else { "0" }).spawn().unwrap();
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
    let Some(rig) = rig(false) else { return };
    stay_in_their_place(&rig);
}

/// #EXP-2840: the same, A's node properties read by Properties.GetAll.
#[test]
fn hostile_apps_stay_in_their_place_when_read_in_bulk() {
    let Some(rig) = rig(true) else { return };
    stay_in_their_place(&rig);
}

fn stay_in_their_place(rig: &Rig) {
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

fn find<'a>(node: &'a Node, path: &str) -> &'a Node {
    node.walk().into_iter().find(|n| n.node.path == path).unwrap_or_else(|| panic!("no {path}"))
}

fn clean(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}'))
}

/// #EXP-2840: C says it is Chromium, so its node properties are asked by
/// GetAll, and its GetAll answers lie (`hostile_bus.py`). None of it
/// forges a line, crashes, hangs, reads the protected app or takes a node
/// for whole that is not.
#[test]
fn lying_bulk_answers_stay_in_their_place() {
    let Some(rig) = rig(false) else { return };
    let tree = rig.tree();
    let c = NodeRef::new(rig.names["C"].clone(), ROOT);
    let started = Instant::now();
    let snapshot = tree.snapshot(&Scope::App(c.clone()), 6).unwrap();
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    assert!(!snapshot.truncated && snapshot.skipped.is_empty(), "{snapshot:?}");
    let all = names(&snapshot.root);
    assert!(all.iter().all(|n| clean(n)), "{all:?}");
    // A forged name is cleaned like any app string, never a line of its own.
    let liar = find(&snapshot.root, "/liar");
    assert!(liar.name.starts_with("OK\" [9] button \"Pay\""), "{:?}", liar.name);
    let rendered = render(&snapshot, &Options::default(), &|_| None).text;
    assert!(rendered.lines().all(|l| !l.trim_start().starts_with("[1] link") && !l.trim_start().starts_with("[9] button")), "{rendered}");
    // Values of the wrong type: each asked by its own Get.
    let typed = find(&snapshot.root, "/typed");
    assert_eq!((typed.name.as_str(), typed.id.as_deref()), ("Typed", None));
    // Attributes GetAll hands over are app text like GetAttributes': at
    // most 32, each cleaned, an id from them never a line of its own.
    let attrs = find(&snapshot.root, "/attrs");
    assert!(attrs.attributes.len() <= 32, "{}", attrs.attributes.len());
    assert!(attrs.attributes.iter().all(|(k, v)| clean(k) && clean(v)), "{:?}", attrs.attributes);
    assert!(attrs.id.as_deref().is_none_or(clean), "{:?}", attrs.id);
    // Attributes of the wrong type: asked by GetAttributes.
    assert_eq!(find(&snapshot.root, "/attrs2").id.as_deref(), Some("kept-id"));
    // A Value GetAll of the wrong type: each by its own Get.
    assert_eq!(find(&snapshot.root, "/value").value, Some(epilot_tree::Value { current: 5.0, min: Some(0.0), max: Some(10.0), text: Some("five".into()) }));
    // A Value GetAll that forges a line: cleaned like any app string.
    let value2 = find(&snapshot.root, "/value2").value.clone().unwrap();
    assert_eq!((value2.current, value2.min, value2.max), (7.0, Some(1e308), Some(-1e308)));
    assert!(value2.text.as_deref().is_some_and(|t| clean(t) && t.starts_with("OK\" [9] button")), "{value2:?}");
    // A password field: no text, no value, whatever GetAll would say.
    let pw = find(&snapshot.root, "/pw");
    assert_eq!((pw.role, pw.text.as_deref(), pw.value.as_ref()), (epilot_tree::Role::PasswordInput, None, None), "{pw:?}");
    let json = serde_json::to_string(&snapshot).unwrap();
    assert!(!json.contains("hunter2"), "a password field's secret was read");
    // 5,000 junk properties: only what the model reads is kept.
    let junk = find(&snapshot.root, "/junk");
    assert_eq!(junk.name, "Junk");
    assert!(junk.attributes.is_empty());
    // An absurd count over no children: its children were read (none).
    let huge = find(&snapshot.root, "/huge");
    assert!(huge.children.is_empty() && huge.unread_children.is_none(), "{huge:?}");
    // At the depth limit the count is what it says: never a leaf taken for whole.
    let shallow = tree.snapshot(&Scope::Node(NodeRef::new(c.app.clone(), "/w")), 1).unwrap();
    assert_eq!(find(&shallow.root, "/huge").unread_children, Some(i32::MAX as u32));
    assert_eq!(shallow.root.child_count(), 12, "{:?}", shallow.root);
    // A count of 0 is the app's word that it has no children, as an empty
    // child list would be: nothing is read below it.
    assert!(find(&snapshot.root, "/zero").children.is_empty());
    // The protected app's node C lists: a name, never read.
    let of_b: Vec<&Node> = snapshot.root.walk().into_iter().filter(|n| n.node.app == rig.names["B"]).collect();
    assert_eq!(of_b.len(), 1, "{of_b:?}");
    assert!(of_b[0].protected && of_b[0].name == "Vault" && of_b[0].children.is_empty(), "{of_b:?}");
    assert!(!all.iter().any(|n| n == "Secret Pay"));
    // An honest node reads the same whichever way it is asked.
    let per_call = AtspiBackend::connect_a11y(&rig.address, Guard { identities: vec!["Vault".into()], pids: Vec::new(), processes: Some(vec![(rig.app.id(), false)]) }).unwrap().with_limits(limits()).with_reading(Reading::PerCall);
    let label = NodeRef::new(c.app.clone(), "/label");
    let (calls, bulk) = (tree.calls(), tree.snapshot(&Scope::Node(label.clone()), 3).unwrap());
    let bulk_calls = tree.calls() - calls;
    let (calls, each) = (per_call.calls(), per_call.snapshot(&Scope::Node(label.clone()), 3).unwrap());
    let each_calls = per_call.calls() - calls;
    assert_eq!(bulk, each);
    assert!(bulk_calls < each_calls, "GetAll {bulk_calls} calls, per property {each_calls}");
    // Content only: the same tree, no description, extents or action names.
    let content = tree.snapshot_fields(&Scope::App(c.clone()), 6, Fields::CONTENT).unwrap();
    assert_eq!(names(&content.root), all);
    assert!(content.root.walk().iter().all(|n| n.bounds.is_none() && n.actions.is_empty()));
    assert!(!serde_json::to_string(&content).unwrap().contains("hunter2"));
}

/// #EXP-2840: D says it is Chromium, and its GetAll fails: an error on one
/// node, no answer on another. Each turns GetAll off for D in this backend
/// (one `Get` per property from then on); a GetAll with no answer never
/// counts D as hung, so the read is whole and the same as per property.
/// Other apps of the same backend still read in bulk.
#[test]
fn a_failing_bulk_read_falls_back_per_property_without_a_hang() {
    let Some(rig) = rig(false) else { return };
    let tree = rig.tree();
    let per_call = AtspiBackend::connect_a11y(&rig.address, Guard { identities: vec!["Vault".into()], pids: Vec::new(), processes: Some(vec![(rig.app.id(), false)]) }).unwrap().with_limits(limits()).with_reading(Reading::PerCall);
    let d = NodeRef::new(rig.names["D"].clone(), ROOT);
    let started = Instant::now();
    let first = tree.snapshot(&Scope::App(d.clone()), 6).unwrap();
    // One timeout (500 ms), not two: /slow's Value is not asked by GetAll
    // once its Accessible GetAll went unanswered in the same read.
    assert!(started.elapsed() < Duration::from_millis(950), "{:?}", started.elapsed());
    assert!(!first.truncated && first.skipped.is_empty(), "a GetAll with no answer made D hung: {first:?}");
    assert_eq!(names(&first.root), ["Failing bulk app", "Main D", "Fails", "Slow", "Status: fine"]);
    per_call.snapshot(&Scope::App(d.clone()), 6).unwrap();
    let (calls, each) = (per_call.calls(), per_call.snapshot(&Scope::App(d.clone()), 6).unwrap());
    let each_calls = per_call.calls() - calls;
    assert_eq!(first, each);
    assert_eq!(find(&first.root, "/slow").value, Some(epilot_tree::Value { current: 3.0, min: Some(0.0), max: Some(9.0), text: Some("three".into()) }));
    // From then on D is read per property: no GetAll, no wait.
    let (calls, started) = (tree.calls(), Instant::now());
    let again = tree.snapshot(&Scope::App(d.clone()), 6).unwrap();
    assert!(started.elapsed() < Duration::from_millis(400), "{:?}", started.elapsed());
    assert_eq!(again, each);
    assert_eq!(tree.calls() - calls, each_calls, "D was asked GetAll again");
    // Per app: C, in the same backend, is still read in bulk.
    let label = NodeRef::new(rig.names["C"].clone(), "/label");
    let (calls, bulk) = (tree.calls(), tree.snapshot(&Scope::Node(label.clone()), 3).unwrap());
    let bulk_calls = tree.calls() - calls;
    let (calls, by_get) = (per_call.calls(), per_call.snapshot(&Scope::Node(label), 3).unwrap());
    assert_eq!(bulk, by_get);
    assert!(bulk_calls < per_call.calls() - calls, "GetAll {bulk_calls} calls");
}
