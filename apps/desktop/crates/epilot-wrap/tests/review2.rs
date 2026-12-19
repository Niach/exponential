//! The second review of #266: the port must work on deep and large apps
//! (R1, R3), survive what is transient (R2), and four leftovers (L2, L3).
//! B1's guarantee stays: a region is read whole or the call fails.

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use eengine_provider::body::UiApp;
use eengine_provider::ports::UiFunction;
use eengine_provider::{Provider, UiCode};
use epilot_tree::{ActOutcome, Action, AppInfo, EventStream, Located, Node, NodeRef, Role, Scope, Snapshot, State, Table, TreeBackend, TreeError, WindowNode};
use epilot_wrap::{Launched, RecordedSpace, SpaceHost, StaticSpace, UiPort};
use serde_json::{json, Value};

/// A package with the common locators plus `extra`, every locator used by
/// an op of its own, and `dialogs`.
fn pkg(extra: Value, dialogs: Value) -> Provider {
    let mut locs = locators();
    let mut o = ops();
    let mut script = SCRIPT.to_string();
    for (name, def) in extra.as_object().unwrap() {
        locs[name.as_str()] = def.clone();
        o[name.as_str()] = json!({ "class": "read", "params": [], "result": "Text" });
        script.push_str(&format!("fn {name}() {{ ui_exists(locator(\"{name}\")) }}\n"));
    }
    package_with(body(locs, dialogs, o), &script).unwrap_or_else(|r| panic!("{r}"))
}

fn port_over(p: &Provider, backend: Arc<dyn TreeBackend>) -> Arc<UiPort> {
    UiPort::new(p, Arc::new(StaticSpace::new(backend, Some(PID)))).unwrap()
}

fn deep_locators() -> Value {
    json!({
        "deepPane": { "role": "Pane", "name": "Deep pane" },
        "deepButton": { "role": "Button", "name": "Deep button", "within": "deepPane" }
    })
}

/// The deep pane with its button (three levels below it), `levels`
/// containers below the window.
fn deep_window(levels: usize) -> Node {
    let mut path = "/w".to_string();
    let mut paths = Vec::new();
    for i in 0..levels {
        path = format!("{path}/c{i}");
        paths.push(path.clone());
    }
    let pane_path = format!("{path}/pane");
    let mut b = node(&format!("{pane_path}/a/b"), Role::GenericContainer, "");
    b.children = vec![node(&format!("{pane_path}/a/b/button"), Role::Button, "Deep button")];
    let mut a = node(&format!("{pane_path}/a"), Role::GenericContainer, "");
    a.children = vec![b];
    let mut inner = node(&pane_path, Role::Pane, "Deep pane");
    inner.children = vec![a];
    for p in paths.iter().rev() {
        let mut c = node(p, Role::GenericContainer, "");
        c.children = vec![inner];
        inner = c;
    }
    let mut w = window();
    w.children.push(inner);
    w
}

/// A backend that reads at most `cap` nodes per snapshot, breadth first,
/// and marks where it stopped like the AT-SPI backend does.
struct Capped {
    inner: RecordedSpace,
    cap: usize,
    calls: AtomicUsize,
}

fn cap_bfs(root: &Node, cap: usize) -> (Node, bool) {
    // Breadth first: keep the first `cap` nodes, mark parents of the rest.
    let mut out = root.clone();
    let mut kept = 1usize;
    let mut cut = false;
    let mut level: Vec<*mut Node> = vec![&mut out as *mut Node];
    while !level.is_empty() {
        let mut next = Vec::new();
        for &p in &level {
            // SAFETY: the pointers point into `out`, which outlives the loop
            // and is not moved; each node is visited once.
            let n = unsafe { &mut *p };
            let room = cap.saturating_sub(kept);
            if n.children.len() > room {
                cut = true;
                n.unread_children = Some((n.children.len() - room) as u32);
                n.children.truncate(room);
            }
            kept += n.children.len();
            for c in n.children.iter_mut() {
                next.push(c as *mut Node);
            }
        }
        level = next;
    }
    (out, cut)
}

impl TreeBackend for Capped {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.inner.apps()
    }
    fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let s = self.inner.snapshot(scope, depth)?;
        let (root, cut) = cap_bfs(&s.root, self.cap);
        let mut out = Snapshot::new(root, cut);
        out.skipped = s.skipped;
        Ok(out)
    }
    fn act(&self, n: &NodeRef, a: &Action) -> Result<ActOutcome, TreeError> {
        self.inner.act(n, a)
    }
    fn table(&self, n: &NodeRef) -> Result<Table, TreeError> {
        self.inner.table(n)
    }
    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        self.inner.focus()
    }
    fn events(&self, n: &NodeRef) -> Result<EventStream, TreeError> {
        self.inner.events(n)
    }
    fn locate(&self, n: &NodeRef) -> Result<Located, TreeError> {
        self.inner.locate(n)
    }
}

// ---- R1: deep and large apps ----

#[test]
fn r1_a_tree_60_levels_deep_resolves_under_within() {
    let p = pkg(deep_locators(), dialogs());
    let space = RecordedSpace::new(desktop(vec![deep_window(60)])).with_pid(PID);
    let port = UiPort::new(&p, Arc::new(space)).unwrap();
    assert_eq!(ui(&port, &call(UiFunction::Exists, "deepButton"), 3000).unwrap(), json!(true));
    assert_eq!(ui(&port, &call(UiFunction::Read, "deepButton"), 3000).unwrap(), json!("Deep button"));
}

/// The window with `groups` lists of 100 rows each (the deep pane beside
/// them, 5 levels down).
fn big_window(groups: usize) -> Node {
    let mut w = deep_window(5);
    let mut big = node("/w/big", Role::Group, "Big");
    big.children = (0..groups)
        .map(|g| {
            let mut list = node(&format!("/w/big/{g}"), Role::List, "");
            list.children = (0..100).map(|i| node(&format!("/w/big/{g}/{i}"), Role::ListItem, "row")).collect();
            list
        })
        .collect();
    w.children.insert(0, big);
    w
}

#[test]
fn r1_a_tree_of_20000_nodes_read_2000_at_a_time_resolves_under_within() {
    let p = pkg(deep_locators(), dialogs());
    let backend = Arc::new(Capped { inner: RecordedSpace::new(desktop(vec![big_window(200)])), cap: 2000, calls: AtomicUsize::new(0) });
    let port = port_over(&p, backend);
    assert_eq!(ui(&port, &call(UiFunction::Read, "deepButton"), 5000).unwrap(), json!("Deep button"));
    // A locator that is absent is absent once everything was read.
    let p2 = pkg(json!({ "nothing": { "role": "Button", "name": "Nothing" } }), dialogs());
    let backend = Arc::new(Capped { inner: RecordedSpace::new(desktop(vec![big_window(200)])), cap: 2000, calls: AtomicUsize::new(0) });
    assert_eq!(ui(&port_over(&p2, backend), &call(UiFunction::Exists, "nothing"), 5000).unwrap(), json!(false));
}

#[test]
fn r1_a_tree_over_the_budget_fails_truncated_never_absent() {
    let p = pkg(json!({ "nothing": { "role": "Button", "name": "Nothing" } }), dialogs());
    let backend = Arc::new(Capped { inner: RecordedSpace::new(desktop(vec![big_window(600)])), cap: 2000, calls: AtomicUsize::new(0) });
    let f = failure(ui(&port_over(&p, backend), &call(UiFunction::Exists, "nothing"), 10_000));
    assert_eq!(f.code, UiCode::Truncated);
}

// ---- R3: tables of large apps ----

fn big_table_window(rows: usize) -> Node {
    let mut w = window();
    let table = w.find_mut(&NodeRef::new(APP, "/w/table")).unwrap();
    for i in 0..rows {
        let mut row = node(&format!("/w/table/b{i}"), Role::Row, "");
        row.children = (0..4).map(|c| node(&format!("/w/table/b{i}/{c}"), Role::Cell, &format!("v{i}.{c}"))).collect();
        table.children.push(row);
    }
    w
}

#[test]
fn r3_a_table_of_500_rows_over_2000_nodes_reads() {
    let backend = Arc::new(Capped { inner: RecordedSpace::new(desktop(vec![big_table_window(498)])), cap: 2000, calls: AtomicUsize::new(0) });
    let v = ui(&port_over(&package(), backend), &call(UiFunction::Table, "table"), 5000).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 500);
}

// ---- R2: what is transient ----

/// A backend whose first `n` reads miss a child of the form (a list
/// update while it was read), marked as unread.
struct Flaky {
    inner: RecordedSpace,
    left: AtomicUsize,
}

impl TreeBackend for Flaky {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.inner.apps()
    }
    fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
        let mut s = self.inner.snapshot(scope, depth)?;
        if self.left.load(Ordering::SeqCst) > 0 {
            if let Some(form) = s.root.find_mut(&NodeRef::new(APP, "/w/form")) {
                self.left.fetch_sub(1, Ordering::SeqCst);
                form.children.pop();
                form.unread_children = Some(1);
            }
        }
        Ok(s)
    }
    fn act(&self, n: &NodeRef, a: &Action) -> Result<ActOutcome, TreeError> {
        self.inner.act(n, a)
    }
    fn table(&self, n: &NodeRef) -> Result<Table, TreeError> {
        self.inner.table(n)
    }
    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        self.inner.focus()
    }
    fn events(&self, n: &NodeRef) -> Result<EventStream, TreeError> {
        self.inner.events(n)
    }
    fn locate(&self, n: &NodeRef) -> Result<Located, TreeError> {
        self.inner.locate(n)
    }
}

#[test]
fn r2_a_child_that_vanished_for_a_moment_is_read_again() {
    // Two reads in a row miss the child (a re-read of the node misses it too).
    let backend = Arc::new(Flaky { inner: RecordedSpace::new(desktop(vec![window()])), left: AtomicUsize::new(4) });
    assert_eq!(ui(&port_over(&package(), backend), &call(UiFunction::Read, "status"), 3000).unwrap(), json!("Status: ready"));
}

/// A backend whose app shows extra top-levels (the recorded backend lists
/// window roles only; AT-SPI lists every top-level).
struct Tops {
    inner: RecordedSpace,
    extra: Arc<Mutex<Vec<WindowNode>>>,
}

impl TreeBackend for Tops {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        let mut apps = self.inner.apps()?;
        for a in apps.iter_mut().filter(|a| a.pid == Some(PID)) {
            a.windows.extend(self.extra.lock().unwrap().iter().cloned());
        }
        Ok(apps)
    }
    fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
        self.inner.snapshot(scope, depth)
    }
    fn act(&self, n: &NodeRef, a: &Action) -> Result<ActOutcome, TreeError> {
        self.inner.act(n, a)
    }
    fn table(&self, n: &NodeRef) -> Result<Table, TreeError> {
        self.inner.table(n)
    }
    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        self.inner.focus()
    }
    fn events(&self, n: &NodeRef) -> Result<EventStream, TreeError> {
        self.inner.events(n)
    }
    fn locate(&self, n: &NodeRef) -> Result<Located, TreeError> {
        self.inner.locate(n)
    }
}

fn top(path: &str, role: Role, name: &str) -> WindowNode {
    WindowNode { node: NodeRef::new(APP, path), role, name: name.into(), states: vec![State::Showing] }
}

fn tops(p: &Provider, extra: Vec<WindowNode>) -> (Arc<UiPort>, Arc<Mutex<Vec<WindowNode>>>) {
    let shared = Arc::new(Mutex::new(extra));
    let backend = Arc::new(Tops { inner: RecordedSpace::new(desktop(vec![window()])), extra: shared.clone() });
    (port_over(p, backend), shared)
}

#[test]
fn r2_a_tooltip_that_goes_away_does_not_fail_the_call() {
    let (port, extra) = tops(&package(), vec![top("/tip", Role::Window, "")]);
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        extra.lock().unwrap().clear();
    });
    assert_eq!(ui(&port, &call(UiFunction::Read, "status"), 3000).unwrap(), json!("Status: ready"));
    t.join().unwrap();
}

#[test]
fn r2_an_undeclared_dialog_that_stays_fails_when_the_wait_ends() {
    let (port, _) = tops(&package(), vec![top("/d", Role::Dialog, "Delete everything?")]);
    let started = Instant::now();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 5000));
    assert_eq!(f.code, UiCode::UnexpectedDialog);
    assert!(started.elapsed() >= Duration::from_millis(1500), "{:?}", started.elapsed());
}

#[test]
fn r2_an_unnamed_popup_is_declared_by_role_and_a_real_dialog_still_fails() {
    let mut d = dialogs();
    d["tooltips"] = json!({ "role": "Tooltip", "means": "ignore" });
    let p = pkg(json!({}), d);
    let (port, extra) = tops(&p, vec![top("/tip", Role::Tooltip, "")]);
    assert_eq!(ui(&port, &call(UiFunction::Read, "status"), 2000).unwrap(), json!("Status: ready"));
    extra.lock().unwrap().push(top("/d", Role::Dialog, ""));
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2600)).code, UiCode::UnexpectedDialog);
}

// ---- L2: a cell wrapping a password field ----

struct LeakyCells(RecordedSpace);

impl TreeBackend for LeakyCells {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.0.apps()
    }
    fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
        self.0.snapshot(scope, depth)
    }
    fn act(&self, n: &NodeRef, a: &Action) -> Result<ActOutcome, TreeError> {
        self.0.act(n, a)
    }
    fn table(&self, n: &NodeRef) -> Result<Table, TreeError> {
        let mut t = self.0.table(n)?;
        for cell in t.rows.iter_mut().flatten().filter(|c| c.node.path == "/w/table/r9/1") {
            cell.text = "hunter2".into();
        }
        Ok(t)
    }
    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        self.0.focus()
    }
    fn events(&self, n: &NodeRef) -> Result<EventStream, TreeError> {
        self.0.events(n)
    }
    fn locate(&self, n: &NodeRef) -> Result<Located, TreeError> {
        self.0.locate(n)
    }
}

#[test]
fn l2_a_cell_wrapping_a_password_field_is_blank() {
    let mut w = window();
    let table = w.find_mut(&NodeRef::new(APP, "/w/table")).unwrap();
    let mut row = node("/w/table/r9", Role::Row, "");
    let mut cell = node("/w/table/r9/1", Role::Cell, "");
    cell.children = vec![node("/w/table/r9/1/pw", Role::PasswordInput, "")];
    row.children = vec![node("/w/table/r9/0", Role::Cell, "Vault"), cell];
    table.children.push(row);
    let backend = Arc::new(LeakyCells(RecordedSpace::new(desktop(vec![w]))));
    let v = ui(&port_over(&package(), backend), &call(UiFunction::Table, "table"), 2000).unwrap();
    assert!(!v.to_string().contains("hunter2"), "{v}");
    assert!(v.to_string().contains("Vault"), "{v}");
}

// ---- L3: launching ----

struct NoPid(AtomicUsize);

impl SpaceHost for NoPid {
    fn launch(&self, _: &UiApp, _: &BTreeMap<String, String>) -> Result<Launched, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Launched { backend: Arc::new(RecordedSpace::new(desktop(vec![window()]))), pid: None, by_window_name: false, stop: Box::new(|| {}), signal: false, started: None, windows: None, managed: None })
    }
}

#[test]
fn l3_a_host_without_a_pid_backs_off_too() {
    let host = Arc::new(NoPid(AtomicUsize::new(0)));
    let port = UiPort::new(&package(), host.clone()).unwrap();
    for _ in 0..4 {
        assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 1000)).code, UiCode::Unavailable);
    }
    assert_eq!(host.0.load(Ordering::SeqCst), 1);
}

struct Panics;

impl SpaceHost for Panics {
    fn launch(&self, _: &UiApp, _: &BTreeMap<String, String>) -> Result<Launched, String> {
        panic!("the host broke");
    }
}

#[test]
fn l3_a_launch_that_panics_leaves_the_port_usable() {
    let port = UiPort::new(&package(), Arc::new(Panics)).unwrap();
    let p = port.clone();
    let _ = std::thread::spawn(move || ui(&p, &call(UiFunction::Read, "status"), 1000)).join();
    // Not "the app is starting" for good.
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1000));
    assert!(!f.detail.clone().unwrap_or_default().contains("starting"), "{f:?}");
}

struct Hangs;

impl SpaceHost for Hangs {
    fn launch(&self, _: &UiApp, _: &BTreeMap<String, String>) -> Result<Launched, String> {
        std::thread::sleep(Duration::from_secs(30));
        Err("late".into())
    }
}

#[test]
fn l3_a_hung_launch_ends_at_the_calls_deadline() {
    let port = UiPort::new(&package(), Arc::new(Hangs)).unwrap();
    let started = Instant::now();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1500));
    assert_eq!(f.code, UiCode::Unavailable);
    assert!(started.elapsed() < Duration::from_millis(1600), "{:?}", started.elapsed());
}
