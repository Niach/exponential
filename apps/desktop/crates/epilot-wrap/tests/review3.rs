//! The third review's findings (#332, the Element wrapper): each one a
//! test that failed before its fix.
//!
//! - B1: a main window rooted in another app or protected never panics the
//!   port, and a panic in a port call is a typed failure;
//! - B2: parts are never cut silently, and a password's subtree never leaves;
//! - B3: parts cost one pass per call, within the deadline and a total size;
//! - the window-list reader failing never lets a call through;
//! - stopping ends the app gracefully and waits for it.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use common::*;
use eengine_provider::host::Ports;
use eengine_provider::ports::UiFunction;
use eengine_provider::{FailureKind, Grants, Instance, Runner, UiCode};
use epilot_tree::recorded::RecordedBackend;
use epilot_tree::{ActOutcome, Action, AppInfo, EventStream, Located, Node, NodeRef, Role, Scope, Snapshot, Table, TreeBackend, TreeError};
use epilot_wrap::{Launched, SpaceHost, StaticSpace, Stopped, UiPort};
use serde_json::Value;

fn find_rows(snapshot: Snapshot, ms: u64) -> Result<Value, eengine_provider::ports::UiError> {
    let (port, _) = port(snapshot);
    ui(&port, &call(UiFunction::Find, "rows"), ms)
}

/// The window with its list's first row replaced by `row`.
fn with_first_row(edit: impl FnOnce(&mut Node)) -> Snapshot {
    let mut w = window();
    let list = w.find_mut(&NodeRef::new(APP, "/w/list")).unwrap();
    edit(&mut list.children[0]);
    desktop(vec![w])
}

fn parts_of_first(v: &Value) -> Vec<String> {
    v[0]["parts"].as_array().map(|ps| ps.iter().map(|p| format!("{} {}", p["name"].as_str().unwrap_or(""), p["text"].as_str().unwrap_or(""))).collect()).unwrap_or_default()
}

// --- B1 -------------------------------------------------------------------

/// The app's top-level is a reference to another app's window named like
/// the main one (a hostile app can list any node as its child).
fn foreign_rooted() -> Snapshot {
    let mut s = desktop(vec![]);
    let foreign = Node { node: NodeRef::new(":1.10", "/ow"), role: Role::Window, name: "Demo – main".into(), ..Node::default() };
    s.root.children[0].children = vec![foreign];
    s
}

fn protected_main() -> Snapshot {
    let mut w = window();
    w.protected = true;
    desktop(vec![w])
}

#[test]
fn a_main_window_of_another_app_or_protected_is_not_found_never_a_panic() {
    for (what, snapshot) in [("foreign", foreign_rooted()), ("protected", protected_main())] {
        let (port, _) = port(snapshot);
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ui(&port, &call(UiFunction::Read, "status"), 600)));
        let got = got.unwrap_or_else(|_| panic!("{what}: the port panicked"));
        let f = failure(got);
        assert_eq!(f.code, UiCode::NotFound, "{what}: {f:?}");
        assert_eq!(f.locator.as_deref(), Some("form"), "{what}: {f:?}");
    }
}

/// A backend whose reads panic (a bug in a backend or the port).
struct Panics {
    inner: Arc<RecordedBackend>,
}

impl TreeBackend for Panics {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.inner.apps()
    }
    fn snapshot(&self, _: &Scope, _: u32) -> Result<Snapshot, TreeError> {
        panic!("a bug in a read")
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
fn a_panic_in_a_port_call_is_a_typed_failure_and_holds_nothing() {
    let p = package();
    let backend = Arc::new(Panics { inner: Arc::new(RecordedBackend::new(desktop(vec![window()]))) });
    let port = UiPort::new(&p, Arc::new(StaticSpace::new(backend, Some(PID)))).unwrap();
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    // More calls than the instance's hung-call limit (8): a panic is not a
    // call that never returned.
    for i in 0..12 {
        let f = instance.call("status", &serde_json::json!({})).outcome.unwrap_err();
        assert_eq!(f.kind, FailureKind::Ui, "call {i}: {f}");
        assert_eq!(f.ui.as_ref().map(|u| u.code), Some(UiCode::Unavailable), "call {i}: {f}");
    }
}

// --- B2 -------------------------------------------------------------------

#[test]
fn unnamed_wrappers_do_not_count_against_the_parts_cap() {
    // 70 nested unnamed wrappers, then the row's body: Chromium's divs.
    let snapshot = with_first_row(|row| {
        let mut inner = node("/w/list/0/body", Role::Label, "deep body");
        inner.text = Some("deep body".into());
        for i in (0..70).rev() {
            let mut wrap = node(&format!("/w/list/0/wrap{i}"), Role::Section, "");
            wrap.children = vec![inner];
            inner = wrap;
        }
        row.children = vec![inner];
    });
    let v = find_rows(snapshot, 2000).unwrap();
    assert!(parts_of_first(&v).iter().any(|p| p.contains("deep body")), "{v}");
}

#[test]
fn more_parts_than_the_cap_fail_truncated() {
    let snapshot = with_first_row(|row| {
        row.children = (0..300).map(|i| node(&format!("/w/list/0/p{i}"), Role::Label, &format!("part {i}"))).collect();
    });
    let f = failure(find_rows(snapshot, 2000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Truncated, Some("rows")), "{f:?}");
}

#[test]
fn parts_over_the_text_budget_fail_truncated() {
    let snapshot = with_first_row(|row| {
        row.children = (0..10)
            .map(|i| {
                let mut n = node(&format!("/w/list/0/p{i}"), Role::Paragraph, "");
                n.text = Some("x".repeat(5000));
                n
            })
            .collect();
    });
    let f = failure(find_rows(snapshot, 2000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Truncated, Some("rows")), "{f:?}");
}

#[test]
fn nothing_below_a_password_field_leaves() {
    let snapshot = with_first_row(|row| {
        let mut field = node("/w/list/0/pw", Role::PasswordInput, "Secret");
        field.text = Some("hunter2".into());
        let mut inner = node("/w/list/0/pw/t", Role::Label, "hunter2");
        inner.text = Some("hunter2".into());
        field.children = vec![inner];
        row.children = vec![field, node("/w/list/0/after", Role::Label, "after")];
    });
    let v = find_rows(snapshot, 2000).unwrap();
    assert!(!v.to_string().contains("hunter2"), "{v}");
    assert!(parts_of_first(&v).iter().any(|p| p.contains("after")), "{v}");
}

#[test]
fn another_apps_node_below_a_hit_is_no_part() {
    let snapshot = with_first_row(|row| {
        let mut foreign = Node { node: NodeRef::new(":1.10", "/x"), role: Role::Label, name: "foreign words".into(), ..Node::default() };
        foreign.children = vec![Node { node: NodeRef::new(":1.10", "/x/y"), role: Role::Label, name: "deeper foreign".into(), ..Node::default() }];
        row.children = vec![foreign, node("/w/list/0/own", Role::Label, "own words")];
    });
    let v = find_rows(snapshot, 2000).unwrap();
    assert!(!v.to_string().contains("foreign"), "{v}");
    assert!(parts_of_first(&v).iter().any(|p| p.contains("own words")), "{v}");
}

// --- B3 -------------------------------------------------------------------

#[test]
fn many_hits_with_parts_end_within_the_deadline_and_a_total_size() {
    let mut w = window();
    let list = w.find_mut(&NodeRef::new(APP, "/w/list")).unwrap();
    list.children = (0..20_000)
        .map(|i| {
            let mut row = node(&format!("/w/list/{i}"), Role::ListBoxOption, &format!("row {i}"));
            row.children = vec![node(&format!("/w/list/{i}/p"), Role::Label, &format!("part of row {i}"))];
            row
        })
        .collect();
    let snapshot = desktop(vec![w]);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        let r = find_rows(snapshot, 3000);
        let _ = tx.send((r, started.elapsed()));
    });
    let (r, took) = rx.recv_timeout(Duration::from_secs(10)).expect("find took longer than 10 s");
    assert!(took < Duration::from_millis(4000), "{took:?}");
    let f = failure(r);
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Truncated, Some("rows")), "{f:?}");
}

// --- The window list ------------------------------------------------------

/// A host whose window list cannot be read.
struct NoWindowList;

impl SpaceHost for NoWindowList {
    fn launch(&self, _: &eengine_provider::body::UiApp, _: &std::collections::BTreeMap<String, String>) -> Result<Launched, String> {
        Ok(Launched {
            backend: Arc::new(RecordedBackend::new(desktop(vec![window()]))),
            pid: Some(PID),
            by_window_name: false,
            stop: Box::new(|| {}),
            signal: false,
            started: None,
            windows: Some(Arc::new(|| Err("the compositor went away".into()))),
            managed: None,
        })
    }
}

#[test]
fn a_window_list_that_cannot_be_read_never_lets_a_call_through() {
    let port = UiPort::new(&package(), Arc::new(NoWindowList)).unwrap();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 800));
    assert_eq!(f.code, UiCode::Unavailable, "{f:?}");
}

// --- Stop -----------------------------------------------------------------

/// A process that ends on SIGTERM after writing `flag` (or ignores it),
/// returned once its handler is in place.
#[cfg(target_os = "linux")]
fn graceful_child(flag: &std::path::Path, ignore_term: bool) -> std::process::Child {
    let ready = flag.with_extension(format!("ready{}", if ignore_term { "-ignoring" } else { "" }));
    let _ = std::fs::remove_file(&ready);
    let trap = if ignore_term { "trap '' TERM".to_string() } else { format!("trap 'touch {}; exit 0' TERM", flag.display()) };
    let script = format!("{trap}; touch {}; while :; do sleep 0.05; done", ready.display());
    let child = std::process::Command::new("sh").arg("-c").arg(script).spawn().unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while !ready.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = std::fs::remove_file(&ready);
    child
}

#[cfg(target_os = "linux")]
fn tree_of(pid: u32) -> Arc<RecordedBackend> {
    let mut s = desktop(vec![window()]);
    s.root.children[0].attributes.insert("pid".into(), pid.to_string());
    Arc::new(RecordedBackend::new(s))
}

#[cfg(target_os = "linux")]
#[test]
fn stopping_ends_the_app_with_sigterm_and_waits_before_the_host_cleans_up() {
    let dir = std::env::temp_dir().join(format!("epilot-wrap-stop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let flag = dir.join("terminated");
    let _ = std::fs::remove_file(&flag);
    let child = Arc::new(std::sync::Mutex::new(graceful_child(&flag, false)));
    let pid = child.lock().unwrap().id();
    // What the host sees when its own stop runs: the app already gone?
    let ended_first = Arc::new(AtomicBool::new(false));
    let (c, e, f) = (child.clone(), ended_first.clone(), flag.clone());
    let space = StaticSpace::new(tree_of(pid), Some(pid)).signalled().on_stop(move || {
        let mut child = c.lock().unwrap();
        e.store(f.exists(), Ordering::SeqCst);
        let _ = child.kill();
        let _ = child.wait();
    });
    let port = UiPort::new(&package(), Arc::new(space)).unwrap();
    port.start(Duration::from_secs(5)).unwrap();
    let how = port.stop();
    assert!(ended_first.load(Ordering::SeqCst), "the host's stop ran before the app had its SIGTERM and ended");
    assert!(matches!(how, Stopped::Graceful { after } if after < Duration::from_secs(5)), "{how:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
fn an_app_that_ignores_sigterm_is_ended_by_the_host_after_its_grace_and_says_so() {
    let mut b = body(locators(), dialogs(), ops());
    b["app"]["stop_grace"] = 1.into();
    let p = package_with(b, SCRIPT).unwrap();
    let dir = std::env::temp_dir().join(format!("epilot-wrap-stop-ignoring-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let child = Arc::new(std::sync::Mutex::new(graceful_child(&dir.join("never"), true)));
    let pid = child.lock().unwrap().id();
    let still_there = Arc::new(AtomicBool::new(false));
    let (c, still) = (child.clone(), still_there.clone());
    let space = StaticSpace::new(tree_of(pid), Some(pid)).signalled().on_stop(move || {
        let mut child = c.lock().unwrap();
        still.store(child.try_wait().ok().flatten().is_none(), Ordering::SeqCst);
        let _ = child.kill();
        let _ = child.wait();
    });
    let port = UiPort::new(&p, Arc::new(space)).unwrap();
    port.start(Duration::from_secs(5)).unwrap();
    let started = Instant::now();
    let how = port.stop();
    assert_eq!(how, Stopped::Forced { grace: Duration::from_secs(1) });
    assert!(started.elapsed() >= Duration::from_secs(1) && started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    assert!(still_there.load(Ordering::SeqCst), "the host's stop found it running");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A recorded space's pid is only a number: it is never signalled.
#[test]
fn a_recorded_spaces_pid_is_never_signalled() {
    let (port, _) = port(desktop(vec![window()]));
    port.start(Duration::from_secs(2)).unwrap();
    assert_eq!(port.stop(), Stopped::NotAsked);
}
