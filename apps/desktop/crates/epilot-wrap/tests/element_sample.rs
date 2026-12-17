//! samples/providers/element: the read-only Element wrapper loads (asset
//! hashes current), declares read ops only, and passes its recorded tests,
//! cut from real trees of Element Desktop in the rig (tests/element.rs).

mod common;

use common::repo;
use eengine_provider::{load_dir, LoadOptions, OpClass};
use epilot_wrap::conformance::{run_test, run_tests};

fn dir() -> std::path::PathBuf {
    repo().join("samples/providers/element")
}

#[test]
fn its_script_compiles() {
    let script = std::fs::read_to_string(dir().join("main.rhai")).unwrap();
    eengine_provider::engine::script_functions(&script).unwrap_or_else(|e| panic!("main.rhai: {e}"));
}

#[test]
fn loads_read_only() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap_or_else(|r| panic!("{r} (stale? run: bun samples/providers/pack.ts samples/providers/element)"));
    assert!(p.spec.ops.values().all(|o| o.class == OpClass::Read));
    assert!(p.spec.ops.values().all(|o| o.source.iter().any(|s| s == "untrusted:element")));
}

#[test]
fn every_recorded_test_passes() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap();
    assert!(!p.tests.is_empty());
    let reports = run_tests(&p, &eengine_provider::Runner::InProcess);
    let failed: Vec<_> = reports.iter().filter(|r| !r.pass).map(|r| format!("{}: {}\n{:#?}", r.path, r.detail, r.trace)).collect();
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// Element's room list is virtualised (it draws only the rows in view)
/// and says how many rows it has (ARIA setsize on every row): `rooms`
/// hands over what is exposed and says it is not all. The recorded room
/// list with a setsize of 40 stands for a list scrolled out of view.
#[test]
fn a_virtualised_room_list_says_it_is_not_complete() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap();
    let mut case: serde_json::Value = serde_json::from_slice(&std::fs::read(dir().join("tests/rooms.json")).unwrap()).unwrap();
    fn more(n: &mut serde_json::Value) {
        // `get_mut`: indexing a missing key mutably would insert a null.
        if n.get("role").is_some_and(|r| r == "ListItem") {
            if let Some(size) = n.get_mut("attributes").and_then(|a| a.get_mut("setsize")) {
                *size = "40".into();
            }
        }
        for c in n.get_mut("children").and_then(|c| c.as_array_mut()).into_iter().flatten() {
            more(c);
        }
    }
    more(&mut case["tree"]);
    case["expect"]["ok"]["complete"] = false.into();
    case["expect"]["ok"]["total"] = 40.into();
    let r = run_test(&p, &eengine_provider::Runner::InProcess, "virtualised", &serde_json::to_vec(&case).unwrap());
    assert!(r.pass, "{}\n{:#?}", r.detail, r.trace);
}

/// A recorded backend that counts its reads.
mod counting {
    use epilot_tree::{recorded::RecordedBackend, ActOutcome, Action, AppInfo, EventStream, Located, NodeRef, Scope, Snapshot, Table, TreeBackend, TreeError};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    pub struct Counting {
        pub inner: RecordedBackend,
        pub snapshots: Arc<AtomicUsize>,
    }
    impl TreeBackend for Counting {
        fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
            self.inner.apps()
        }
        fn snapshot(&self, scope: &Scope, max_depth: u32) -> Result<Snapshot, TreeError> {
            self.snapshots.fetch_add(1, Ordering::SeqCst);
            self.inner.snapshot(scope, max_depth)
        }
        fn act(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError> {
            self.inner.act(node, action)
        }
        fn table(&self, node: &NodeRef) -> Result<Table, TreeError> {
            self.inner.table(node)
        }
        fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
            self.inner.focus()
        }
        fn events(&self, app: &NodeRef) -> Result<EventStream, TreeError> {
            self.inner.events(app)
        }
        fn locate(&self, node: &NodeRef) -> Result<Located, TreeError> {
            self.inner.locate(node)
        }
    }
}
use counting::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The cost of a `within` chain on a Chromium tree: Element's room rows
/// sit three locators deep (window > left_panel > room_list > rooms). The
/// window is read whole once; its parts below are searched in that same
/// read, not read again level by level (measured on the real Element: a
/// read of its window is ~3,500 D-Bus calls, each further level re-read
/// the subtree below it).
#[test]
fn a_within_chain_reads_its_window_once() {
    use epilot_tree::{recorded::RecordedBackend, Snapshot};
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap();
    let case: serde_json::Value = serde_json::from_slice(&std::fs::read(dir().join("tests/rooms.json")).unwrap()).unwrap();
    let root: epilot_tree::Node = serde_json::from_value(case["tree"].clone()).unwrap();
    let snapshots = Arc::new(AtomicUsize::new(0));
    let backend = Arc::new(Counting { inner: RecordedBackend::new(Snapshot::new(root, false)), snapshots: snapshots.clone() });
    let port = epilot_wrap::UiPort::new(&p, Arc::new(epilot_wrap::StaticSpace::new(backend, Some(4242)))).unwrap();
    let instance = eengine_provider::Instance::new(p.clone(), eengine_provider::Grants::all(&p), port.ports(eengine_provider::host::Ports::default()), eengine_provider::Runner::InProcess).unwrap();
    let out = instance.call("rooms", &serde_json::json!({}));
    assert!(out.outcome.is_ok(), "{:?}", out.outcome);
    // One ui_find, one scope read.
    assert_eq!(snapshots.load(Ordering::SeqCst), 1, "the window and the levels below it were read separately");
}

/// #EXP-2840: `status` asks three locators (the window, the left panel,
/// the room list) in one op call: one read of the window, not three
/// (measured on the real Element: 10,452 D-Bus calls before).
#[test]
fn status_reads_its_window_once() {
    use epilot_tree::{recorded::RecordedBackend, Snapshot};
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap();
    let case: serde_json::Value = serde_json::from_slice(&std::fs::read(dir().join("tests/status.json")).unwrap()).unwrap();
    let root: epilot_tree::Node = serde_json::from_value(case["tree"].clone()).unwrap();
    let snapshots = Arc::new(AtomicUsize::new(0));
    let backend = Arc::new(Counting { inner: RecordedBackend::new(Snapshot::new(root, false)), snapshots: snapshots.clone() });
    let port = epilot_wrap::UiPort::new(&p, Arc::new(epilot_wrap::StaticSpace::new(backend, Some(4242)))).unwrap();
    let instance = eengine_provider::Instance::new(p.clone(), eengine_provider::Grants::all(&p), port.ports(eengine_provider::host::Ports::default()), eengine_provider::Runner::InProcess).unwrap();
    let out = instance.call("status", &serde_json::json!({}));
    assert_eq!(out.outcome.as_ref().map(|v| v["state"].clone()).ok(), Some(serde_json::json!("ready")), "{:?}", out.outcome);
    assert_eq!(snapshots.load(Ordering::SeqCst), 1, "one op call read its window more than once");
    // The next op call reads again: nothing is kept across op calls.
    let out = instance.call("status", &serde_json::json!({}));
    assert!(out.outcome.is_ok(), "{:?}", out.outcome);
    assert_eq!(snapshots.load(Ordering::SeqCst), 2, "a read was kept across op calls");
}
