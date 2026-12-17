//! Shared by the tests: a recorded tree shaped like epilot-tree's GTK3
//! fixture app, packages built in memory, a port over a recorded space.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eengine_provider::ports::{Ui, UiCall, UiError, UiFunction};
use eengine_provider::{load, LoadOptions, Provider, Refusal};
use epilot_tree::{Node, NodeRef, Role, Snapshot, State};
use epilot_wrap::{RecordedSpace, UiPort};
use eui_core::host::package7::asset_entry;
use serde_json::{json, Value};

pub const APP: &str = ":1.9";
pub const PID: u32 = 4242;

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

pub fn node(path: &str, role: Role, name: &str) -> Node {
    Node { node: NodeRef::new(APP, path), role, name: name.into(), ..Node::default() }
}

/// The fixture app's window: a form pane (an entry, a button with an id, a
/// status label), a list of rows, and its table.
pub fn window() -> Node {
    let mut save = node("/w/form/save", Role::Button, "Save");
    save.id = Some("save".into());
    save.actions = vec!["click".into()];
    let mut status = node("/w/form/status", Role::Label, "Status: ready");
    status.text = Some("Status: ready".into());
    let mut query = node("/w/form/query", Role::TextInput, "Query");
    query.text = Some("bank".into());
    query.id = Some("query".into());
    let secret = node("/w/form/secret", Role::PasswordInput, "Secret");
    let mut form = node("/w/form", Role::Pane, "Form");
    form.children = vec![query, secret, save, status];
    let mut list = node("/w/list", Role::ListBox, "Items");
    list.children = ["Mail", "Bank", "Shop"].iter().enumerate().map(|(i, n)| node(&format!("/w/list/{i}"), Role::ListBoxOption, n)).collect();
    let mut table = node("/w/table", Role::Table, "Entries");
    table.children = vec![node("/w/table/h0", Role::ColumnHeader, "Title"), node("/w/table/h1", Role::ColumnHeader, "User")];
    for (i, (t, u)) in [("Mail", "me"), ("Bank", "you")].into_iter().enumerate() {
        let mut row = node(&format!("/w/table/r{i}"), Role::Row, "");
        row.children = vec![node(&format!("/w/table/r{i}/0"), Role::Cell, t), node(&format!("/w/table/r{i}/1"), Role::Cell, u)];
        table.children.push(row);
    }
    let mut w = node("/w", Role::Window, "Demo – main");
    w.states = vec![State::Active, State::Showing];
    w.children = vec![form, list, table];
    w
}

/// A desktop with the app (its windows) and, beside it, another app.
pub fn desktop(windows: Vec<Node>) -> Snapshot {
    let mut app = node("/app", Role::Application, "demo");
    app.attributes.insert("pid".into(), PID.to_string());
    app.children = windows;
    let mut other = Node { node: NodeRef::new(":1.10", "/root"), role: Role::Application, name: "other".into(), ..Node::default() };
    other.attributes.insert("pid".into(), "5000".into());
    let mut ow = Node { node: NodeRef::new(":1.10", "/ow"), role: Role::Window, name: "Demo – main".into(), ..Node::default() };
    ow.children = vec![Node { node: NodeRef::new(":1.10", "/ow/l"), role: Role::Label, name: "Status: other".into(), ..Node::default() }];
    other.children = vec![ow];
    Snapshot::new(Node { node: NodeRef::new("desktop", "/"), role: Role::GenericContainer, name: "desktop".into(), children: vec![app, other], ..Node::default() }, false)
}

pub fn dialog(path: &str, role: Role, name: &str) -> Node {
    let mut d = node(path, role, name);
    d.states = vec![State::Showing];
    d
}

/// The locators most tests use.
pub fn locators() -> Value {
    json!({
        "form": { "role": "Pane", "name": "Form" },
        "status": { "role": "Label", "name": "Status:*", "within": "form" },
        "query": { "role": "TextInput", "name": "Query", "within": "form" },
        "queryById": { "role": "TextInput", "id": "query", "within": "form" },
        "saveByName": { "role": "Button", "name": "Save", "within": "form" },
        "saveById": { "role": "Button", "id": "save", "within": "form" },
        "secret": { "role": "PasswordInput", "name": "Secret", "within": "form" },
        "list": { "role": "ListBox", "name": "Items" },
        "rows": { "role": "ListBoxOption", "within": "list", "many": true },
        "item": { "role": "ListBoxOption", "name": "{title}", "within": "list" },
        "table": { "role": "Table", "name": "Entries" },
        "anyLabel": { "role": "Label" }
    })
}

/// A script that names every locator of [`locators`] (so none is unused).
pub const SCRIPT: &str = r#"
fn status() { ui_read(locator("status")) }
fn query() { ui_read(locator("query")) }
fn queryById() { ui_read(locator("queryById")) }
fn saveByName() { ui_find(locator("saveByName")).name }
fn saveById() { ui_find(locator("saveById")).name }
fn password() { ui_read(locator("secret")) }
fn rows() { ui_names(locator("rows")) }
fn item(title) { ui_find(locator("item", #{ title: title })).name }
fn table() {
    let out = [];
    for r in ui_table(locator("table")) { out.push(#{ title: r.Title, user: r.User }); }
    out
}
fn anyLabel() { ui_read(locator("anyLabel")) }
"#;

/// The ops of [`SCRIPT`].
pub fn ops() -> Value {
    let text = |name: &str| (name.to_string(), json!({ "class": "read", "params": [], "result": "Text" }));
    let mut ops: serde_json::Map<String, Value> = ["status", "query", "queryById", "saveByName", "saveById", "password", "anyLabel"].iter().map(|n| text(n)).collect();
    ops.insert("rows".into(), json!({ "class": "read", "params": [], "result": "List<Text>" }));
    ops.insert("item".into(), json!({ "class": "read", "params": [{ "name": "title", "type": "Text" }], "result": "Text" }));
    ops.insert("table".into(), json!({ "class": "read", "params": [], "result": "List<Row>" }));
    Value::Object(ops)
}

pub fn body(locators: Value, dialogs: Value, ops: Value) -> Value {
    json!({
        "interface": { "kind": "demo.window", "ops": ops, "types": { "Row": { "fields": { "title": { "type": "Text" }, "user": { "type": "Text" } } } } },
        "runtime": "rhai",
        "entry": "main.rhai",
        "ports": { "screen": { "kind": "ui", "why": "Read the demo's window.", "group": "window", "scope": {} } },
        "app": { "name": "Demo", "argv": ["demo-app", "--throwaway"], "window": "Demo*", "language": "en", "theme": "dark", "size": { "width": 800, "height": 600 }, "versions": ["1.0"] },
        "locators": locators,
        "dialogs": dialogs
    })
}

pub fn dialogs() -> Value {
    json!({
        "login": { "window": "Sign in*", "means": "needs_login" },
        "update": { "window": "Update available", "means": "update_available" },
        "tip": { "window": "Tip of the day", "means": "ignore" }
    })
}

/// A package over `body` and `script`, loaded unsigned.
pub fn package_with(body: Value, script: &str) -> Result<Provider, Refusal> {
    let assets: BTreeMap<String, String> = [("main.rhai".to_string(), script.to_string())].into();
    let entries: Vec<Value> = assets.iter().map(|(p, t)| asset_entry(p, "text/plain", t.as_bytes())).collect();
    let env = json!({ "format": "exponential-app", "version": 7, "kind": "provider", "id": "demo", "packageVersion": "1.0.0", "engine": 1, "name": "Demo", "assets": entries, "body": body });
    load(&env, &|p: &str| assets.get(p).map(|t| t.clone().into_bytes()), LoadOptions { allow_unsigned: true })
}

pub fn package() -> Provider {
    package_with(body(locators(), dialogs(), ops()), SCRIPT).unwrap_or_else(|r| panic!("{r}"))
}

/// The port over a recorded space of `snapshot`, the app known by its pid.
pub fn port(snapshot: Snapshot) -> (Arc<UiPort>, RecordedSpace) {
    let space = RecordedSpace::new(snapshot).with_pid(PID);
    (UiPort::new(&package(), Arc::new(space.clone())).unwrap(), space)
}

pub fn call(function: UiFunction, locator: &str) -> UiCall {
    UiCall { function, locator: locator.into(), params: BTreeMap::new(), timeout_ms: None, text: None, op: test_op() }
}

/// Whether this test binary is a `*_with_op` one (`tests/*_with_op.rs`: a
/// suite again, #EXP-2840): there every ui call [`call`] makes belongs to
/// ONE op call per test thread, so the port may answer it from a read an
/// earlier call of the test kept. Elsewhere `None`: nothing is reused.
pub fn with_op() -> bool {
    env!("CARGO_CRATE_NAME").ends_with("_with_op")
}

/// The op call of this test thread ([`with_op`]), else `None`.
pub fn test_op() -> Option<u64> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    thread_local!(static OP: u64 = NEXT.fetch_add(1, Ordering::Relaxed));
    with_op().then(|| OP.with(|op| *op))
}

/// [`call`] as a ui call of the op call `op` (#EXP-2840).
pub fn op_call(function: UiFunction, locator: &str, op: u64) -> UiCall {
    UiCall { op: Some(op), ..call(function, locator) }
}

/// One ui call with a deadline `ms` away.
pub fn ui(port: &UiPort, c: &UiCall, ms: u64) -> Result<Value, UiError> {
    port.call(c, Instant::now() + Duration::from_millis(ms))
}

/// The failure of a ui call (panics on success or a host error).
pub fn failure(r: Result<Value, UiError>) -> eengine_provider::UiFailure {
    match r {
        Err(UiError::Failure(f)) => f,
        other => panic!("expected a ui failure, got {other:?}"),
    }
}
