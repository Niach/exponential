//! The findings of #266's independent review, one test each: partial reads
//! never answer as whole ones (B1), patterns that match everything are
//! refused (B2), every top-level that is not the main window is judged by
//! the dialog guard, a password field's value never leaves, launching is
//! bounded, the app is known by its process, params are checked, a ui
//! failure is redacted like any other, tables are capped.

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use eengine_provider::body::UiApp;
use eengine_provider::host::Ports;
use eengine_provider::ports::{MapSecrets, UiFunction};
use eengine_provider::{FailureKind, Grants, Instance, Provider, Runner, UiCode};
use epilot_tree::{ActOutcome, Action, AppInfo, Cell, EventStream, Located, Node, NodeRef, Role, Scope, Snapshot, State, Table, TreeBackend, TreeError};
use epilot_wrap::{Health, Launched, RecordedSpace, SpaceHost, StaticSpace, UiPort};
use serde_json::json;

/// The common package plus a `deep` locator (a button in a main window).
fn deep_package() -> Provider {
    let mut locs = locators();
    locs["deep"] = json!({ "role": "Button", "name": "Deep" });
    let mut o = ops();
    o["deep"] = json!({ "class": "read", "params": [], "result": "Text" });
    package_with(body(locs, dialogs(), o), &format!("{SCRIPT}\nfn deep() {{ ui_exists(locator(\"deep\")) }}\n")).unwrap_or_else(|r| panic!("{r}"))
}

fn deep_port(snapshot: Snapshot) -> (Arc<UiPort>, RecordedSpace) {
    let space = RecordedSpace::new(snapshot).with_pid(PID);
    (UiPort::new(&deep_package(), Arc::new(space.clone())).unwrap(), space)
}

/// `levels` nested containers under `parent`, `leaf` at the bottom.
fn chain(parent: &str, levels: usize, leaf: Node) -> Node {
    let mut paths: Vec<String> = Vec::new();
    let mut at = parent.to_string();
    for i in 0..levels {
        at = format!("{at}/c{i}");
        paths.push(at.clone());
    }
    let mut leaf = leaf;
    leaf.node = NodeRef::new(APP, &format!("{at}/leaf"));
    let mut inner = leaf;
    for p in paths.iter().rev() {
        let mut c = node(p, Role::GenericContainer, "");
        c.children = vec![inner];
        inner = c;
    }
    inner
}

// ---- B1: a partial tree is never answered as if it were whole ----

// Since the second review (R1) a walk continues below the depth limit, so
// these read the whole tree: the element is found, and two matches are
// ambiguous. Never "absent", never one confident match.
#[test]
fn b1_an_element_below_the_depth_limit_is_never_absent() {
    let mut w = window();
    w.children.push(chain("/w", 40, node("", Role::Button, "Deep")));
    let (port, _) = deep_port(desktop(vec![w]));
    assert_eq!(ui(&port, &call(UiFunction::Exists, "deep"), 2000).unwrap(), json!(true));
    assert_eq!(ui(&port, &call(UiFunction::Find, "deep"), 2000).unwrap()["name"], json!("Deep"));
}

#[test]
fn b1_a_second_match_below_the_depth_limit_is_not_one_confident_match() {
    let mut w = window();
    let form = w.find_mut(&NodeRef::new(APP, "/w/form")).unwrap();
    let mut hidden = node("", Role::Label, "Status: hidden");
    hidden.text = Some("Status: hidden".into());
    form.children.push(chain("/w/form", 40, hidden));
    let (port, _) = port(desktop(vec![w]));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 2000));
    assert_eq!(f.code, UiCode::Ambiguous);
}

/// A backend over a recorded space that edits what it answers.
struct Wrap {
    inner: RecordedSpace,
    snapshot: fn(&Scope, &mut Snapshot),
    table: Option<fn() -> Table>,
}

impl TreeBackend for Wrap {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.inner.apps()
    }
    fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
        let mut s = self.inner.snapshot(scope, depth)?;
        (self.snapshot)(scope, &mut s);
        Ok(s)
    }
    fn act(&self, n: &NodeRef, a: &Action) -> Result<ActOutcome, TreeError> {
        self.inner.act(n, a)
    }
    fn table(&self, n: &NodeRef) -> Result<Table, TreeError> {
        match self.table {
            Some(t) => Ok(t()),
            None => self.inner.table(n),
        }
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

fn wrapped(snapshot: fn(&Scope, &mut Snapshot), table: Option<fn() -> Table>) -> Arc<UiPort> {
    let backend = Arc::new(Wrap { inner: RecordedSpace::new(desktop(vec![window()])), snapshot, table });
    UiPort::new(&deep_package(), Arc::new(StaticSpace::new(backend, Some(PID)))).unwrap()
}

#[test]
fn b1_a_node_that_did_not_answer_makes_the_read_partial() {
    // AT-SPI leaves out what timed out and lists it in `skipped`.
    let port = wrapped(|_, s| s.skipped = vec![APP.into()], None);
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2000)).code, UiCode::Truncated);
    assert_eq!(failure(ui(&port, &call(UiFunction::Exists, "deep"), 2000)).code, UiCode::Truncated);
}

#[test]
fn b1_a_dropped_child_makes_the_read_partial() {
    // A child the backend could not read (gone, a toolkit error) is marked
    // on its parent as unread.
    let port = wrapped(
        |_, s| {
            if let Some(form) = s.root.find_mut(&NodeRef::new(APP, "/w/form")) {
                form.unread_children = Some(1);
            }
            if s.root.node == NodeRef::new(APP, "/w/form") {
                s.root.unread_children = Some(1);
            }
        },
        None,
    );
    assert_eq!(failure(ui(&port, &call(UiFunction::Exists, "deep"), 2000)).code, UiCode::Truncated);
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2000)).code, UiCode::Truncated);
}

// ---- B2 and the dialog guard ----

#[test]
fn b2_a_star_window_is_refused_at_load() {
    let mut b = body(locators(), dialogs(), ops());
    b["app"]["window"] = json!("*");
    let r = package_with(b, SCRIPT).unwrap_err();
    assert_eq!((r.code.as_str(), r.detail.as_deref()), ("patternWide", Some("/body/app/window")));
}

#[test]
fn a_dialog_named_like_the_main_window_is_still_a_dialog() {
    let (port, _) = port(desktop(vec![window(), dialog("/d", Role::Dialog, "Demo – delete everything?")]));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1000));
    assert_eq!(f.code, UiCode::UnexpectedDialog, "{f:?}");
}

#[test]
fn a_top_level_window_that_is_not_the_main_one_is_judged() {
    let mut prefs = node("/p", Role::Window, "Preferences");
    prefs.states = vec![State::Showing];
    let (port, _) = port(desktop(vec![window(), prefs]));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1000));
    assert_eq!((f.code, f.dialog.as_deref()), (UiCode::UnexpectedDialog, Some("Preferences")));
}

#[test]
fn two_main_windows_are_searched_strictly() {
    let mut second = node("/w2", Role::Window, "Demo – second");
    second.states = vec![State::Showing];
    let mut form = node("/w2/form", Role::Pane, "Form");
    form.children = vec![node("/w2/form/status", Role::Label, "Status: second")];
    second.children = vec![form];
    let (port, _) = port(desktop(vec![window(), second]));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 600));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Ambiguous, Some("form")));
}

#[test]
fn a_dialog_that_opens_during_wait_for_and_stays_fails_it() {
    let (port, space) = deep_port(desktop(vec![window()]));
    let later = space.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        later.replace(desktop(vec![window(), dialog("/d", Role::Dialog, "Something else")]));
    });
    let started = Instant::now();
    let mut c = call(UiFunction::WaitFor, "deep");
    c.timeout_ms = Some(4000);
    let f = failure(ui(&port, &c, 5000));
    t.join().unwrap();
    assert_eq!(f.code, UiCode::UnexpectedDialog);
    // It stays: the call fails when its wait ends, not with a timeout.
    assert!(started.elapsed() >= Duration::from_millis(3500), "{:?}", started.elapsed());
}

// ---- 3: a password field's value never leaves ----

#[test]
fn a_password_value_never_leaves_through_find() {
    let mut w = window();
    let secret = w.find_mut(&NodeRef::new(APP, "/w/form/secret")).unwrap();
    secret.text = Some("hunter2".into());
    secret.value = Some(epilot_tree::Value { current: 0.0, min: None, max: None, text: Some("hunter2".into()) });
    let (port, _) = port(desktop(vec![w]));
    let v = ui(&port, &call(UiFunction::Find, "secret"), 2000).unwrap();
    assert!(!v.to_string().contains("hunter2"), "{v}");
}

/// The window with a table row whose second cell is a password field.
fn with_password_row() -> Snapshot {
    let mut w = window();
    let table = w.find_mut(&NodeRef::new(APP, "/w/table")).unwrap();
    let mut row = node("/w/table/r9", Role::Row, "");
    row.children = vec![node("/w/table/r9/0", Role::Cell, "Vault"), node("/w/table/r9/1", Role::PasswordInput, "")];
    table.children.push(row);
    desktop(vec![w])
}

/// A backend whose table hands over a password cell's text (epilot-tree's
/// backends do not; the port must not rely on that).
struct LeakyTable(RecordedSpace);

impl TreeBackend for LeakyTable {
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
        for row in &mut t.rows {
            for cell in row.iter_mut().filter(|c| c.node.path.ends_with("/r9/1")) {
                cell.text = "hunter2".into();
            }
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
fn a_password_cell_never_leaves_through_a_table() {
    let backend = Arc::new(LeakyTable(RecordedSpace::new(with_password_row())));
    let port = UiPort::new(&package(), Arc::new(StaticSpace::new(backend, Some(PID)))).unwrap();
    let v = ui(&port, &call(UiFunction::Table, "table"), 2000).unwrap();
    assert!(!v.to_string().contains("hunter2"), "{v}");
    assert!(v.to_string().contains("Vault"), "{v}");
}

// ---- 4: launching ----

struct FailingHost(AtomicUsize);

impl SpaceHost for FailingHost {
    fn launch(&self, _: &UiApp, _: &BTreeMap<String, String>) -> Result<Launched, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err("no such program".into())
    }
}

#[test]
fn a_failing_launch_is_not_retried_on_every_call() {
    let host = Arc::new(FailingHost(AtomicUsize::new(0)));
    let port = UiPort::new(&package(), host.clone()).unwrap();
    for _ in 0..5 {
        assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 1000)).code, UiCode::Unavailable);
    }
    assert_eq!(host.0.load(Ordering::SeqCst), 1);
}

struct SlowHost(RecordedSpace);

impl SpaceHost for SlowHost {
    fn launch(&self, app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String> {
        std::thread::sleep(Duration::from_millis(1500));
        self.0.launch(app, env)
    }
}

#[test]
fn a_hung_launch_does_not_hold_the_port() {
    let port = UiPort::new(&package(), Arc::new(SlowHost(RecordedSpace::new(desktop(vec![window()])).with_pid(PID)))).unwrap();
    let p = port.clone();
    let t = std::thread::spawn(move || ui(&p, &call(UiFunction::Read, "status"), 3000));
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    assert_eq!(port.health(), Health::Starting);
    assert!(started.elapsed() < Duration::from_millis(300), "{:?}", started.elapsed());
    let _ = t.join();
}

// ---- 5: the app is known by its process ----

#[test]
fn a_host_without_the_apps_process_is_refused() {
    // Only this app on the bus, so a match by window name would be unique.
    let mut d = desktop(vec![window()]);
    d.root.children.truncate(1);
    let port = UiPort::new(&package(), Arc::new(StaticSpace::new(Arc::new(RecordedSpace::new(d)), None))).unwrap();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1000));
    assert_eq!(f.code, UiCode::Unavailable, "{f:?}");
}

// ---- 6: params ----

fn item(title: &str) -> eengine_provider::Failure {
    let p = package();
    let port = UiPort::new(&p, Arc::new(RecordedSpace::new(desktop(vec![window()])).with_pid(PID))).unwrap();
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    instance.call("item", &json!({ "title": title })).outcome.unwrap_err()
}

#[test]
fn an_empty_or_huge_param_is_refused_by_the_host() {
    for title in [String::new(), "x".repeat(5000)] {
        let f = item(&title);
        assert_ne!(f.kind, FailureKind::Ui, "{f}");
        assert!(f.message.contains("title"), "{f}");
    }
}

// ---- 7: a ui failure is redacted like any other ----

#[test]
fn a_secret_the_window_shows_is_redacted_from_a_ui_failure() {
    const KEY: &str = "sk-live-7f3a9c";
    let mut b = body(locators(), dialogs(), ops());
    b["ports"]["api"] = json!({ "kind": "net", "why": "Ask the service.", "group": "normal", "scope": { "origins": ["https://api.example.com"] } });
    b["ports"]["apiKey"] = json!({ "kind": "secret", "why": "Your key.", "group": "secret", "scope": { "slot": "apiKey", "origins": ["https://api.example.com"], "in": ["query:key"], "paths": ["/v1/"] } });
    let script = format!("{SCRIPT}\nfn check() {{ ui_expect(locator(\"status\"), \"Status: ready\") }}\n");
    let mut o = ops();
    o["check"] = json!({ "class": "read", "params": [], "result": "Text" });
    b["interface"]["ops"] = o;
    let p = package_with(b, &script).unwrap_or_else(|r| panic!("{r}"));
    let mut w = window();
    let status = w.find_mut(&NodeRef::new(APP, "/w/form/status")).unwrap();
    status.name = format!("Status: {KEY}");
    status.text = Some(format!("Status: {KEY}"));
    let port = UiPort::new(&p, Arc::new(RecordedSpace::new(desktop(vec![w])).with_pid(PID))).unwrap();
    let ports = port.ports(Ports { secrets: Arc::new(MapSecrets::default().with("apiKey", KEY)), ..Ports::default() });
    let instance = Instance::new(p.clone(), Grants::all(&p), ports, Runner::InProcess).unwrap();
    let out = instance.call("check", &json!({}));
    let f = out.outcome.unwrap_err();
    assert_eq!(f.kind, FailureKind::Ui);
    let all = format!("{f} {}", serde_json::to_string(&f).unwrap());
    assert!(!all.contains(KEY), "{all}");
    assert!(!format!("{:?}", out.trace).contains(KEY));
}

// ---- 8: tables are capped ----

fn wide() -> Table {
    let columns: Vec<String> = (0..100).map(|i| format!("c{i}")).collect();
    let rows = vec![(0..100).map(|i| Cell { text: "x".into(), node: NodeRef::new(APP, &format!("/w/table/x{i}")) }).collect()];
    Table { columns, rows, row_count: 1, truncated: false }
}

fn heavy() -> Table {
    let cell = |r: usize, c: usize| Cell { text: "y".repeat(1000), node: NodeRef::new(APP, &format!("/w/table/{r}/{c}")) };
    let rows: Vec<Vec<Cell>> = (0..2000).map(|r| vec![cell(r, 0), cell(r, 1)]).collect();
    Table { columns: vec!["A".into(), "B".into()], row_count: rows.len(), rows, truncated: false }
}

#[test]
fn a_table_too_wide_or_too_big_fails_truncated() {
    for t in [wide as fn() -> Table, heavy] {
        let port = wrapped(|_, _| {}, Some(t));
        let f = failure(ui(&port, &call(UiFunction::Table, "table"), 3000));
        assert_eq!(f.code, UiCode::Truncated);
    }
}
