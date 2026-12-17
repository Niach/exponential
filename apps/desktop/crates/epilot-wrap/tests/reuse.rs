//! #EXP-2840: one read of the window per op call. The ui calls of ONE op
//! call reuse the read of the app's main windows; anything that can make
//! it stale or exists to observe change drops it: any wait, a dialog
//! check that sees other top-levels, the deadline, its age, the end of
//! the op call, any other host function of the op call, a look that does
//! not find the app. Never shared between op calls nor between instances,
//! never kept by a ui call of an op call that ended, and a "no" is never
//! answered from a reused read. The earlier suites run again with an op
//! call per test (`tests/*_with_op.rs`).

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use eengine_provider::ports::{Ui, UiFunction};
use eengine_provider::UiCode;
use epilot_tree::{ActOutcome, Action, AppInfo, EventStream, Fields, Located, NodeRef, Role, Scope, Snapshot, State, Table, TreeBackend, TreeError};
use epilot_wrap::port::REUSE_FOR;
use epilot_wrap::{RecordedSpace, SpaceWindow, StaticSpace, UiPort};
use serde_json::json;

/// A recorded space that counts the reads (`snapshot`) it answers.
struct Counting {
    inner: RecordedSpace,
    reads: AtomicUsize,
    /// What each read asked for.
    asked: std::sync::Mutex<Vec<Fields>>,
    /// Every read comes back partial (the app did not answer in time).
    partial: std::sync::atomic::AtomicBool,
}

impl Counting {
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl TreeBackend for Counting {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.inner.apps()
    }
    fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut s = self.inner.snapshot(scope, depth)?;
        if self.partial.load(Ordering::SeqCst) {
            s.skipped = vec![APP.into()];
        }
        Ok(s)
    }
    fn snapshot_fields(&self, scope: &Scope, depth: u32, fields: Fields) -> Result<Snapshot, TreeError> {
        self.asked.lock().unwrap().push(fields);
        self.snapshot(scope, depth)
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

/// A port over a counting backend of `snapshot`; the space to change it.
fn counted(snapshot: Snapshot) -> (Arc<UiPort>, Arc<Counting>, RecordedSpace) {
    let space = RecordedSpace::new(snapshot).with_pid(PID);
    let backend = Arc::new(Counting { inner: space.clone(), reads: AtomicUsize::new(0), asked: Default::default(), partial: Default::default() });
    let port = UiPort::new(&package(), Arc::new(StaticSpace::new(backend.clone(), Some(PID)))).unwrap();
    (port, backend, space)
}

/// The window with one more option in its list.
fn with_item(name: &str) -> Snapshot {
    let mut w = window();
    let list = w.find_mut(&NodeRef::new(APP, "/w/list")).unwrap();
    list.children.push(node("/w/list/new", Role::ListBoxOption, name));
    desktop(vec![w])
}

fn item(title: &str, op: u64) -> eengine_provider::ports::UiCall {
    let mut c = op_call(UiFunction::Find, "item", op);
    c.params.insert("title".into(), title.into());
    c
}

#[test]
fn a_locator_resolved_twice_in_one_op_call_reads_once() {
    let (port, backend, _) = counted(desktop(vec![window()]));
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: ready"));
    let once = backend.reads();
    assert!(once >= 1);
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: ready"));
    // Another locator of the same window, in the same op call: no new read.
    assert_eq!(ui(&port, &op_call(UiFunction::Names, "rows", 1), 2000).unwrap(), json!(["Mail", "Bank", "Shop"]));
    assert_eq!(ui(&port, &op_call(UiFunction::Exists, "saveById", 1), 2000).unwrap(), json!(true));
    assert_eq!(backend.reads(), once, "the same op call read its window again");
    // The leaner read: content only (no description, extents, actions).
    let asked = backend.asked.lock().unwrap();
    assert!(!asked.is_empty() && asked.iter().all(|f| *f == Fields::CONTENT), "{asked:?}");
}

#[test]
fn ui_calls_without_an_op_call_reuse_nothing() {
    let (port, backend, _) = counted(desktop(vec![window()]));
    ui(&port, &call(UiFunction::Read, "status"), 2000).unwrap();
    let once = backend.reads();
    ui(&port, &call(UiFunction::Read, "status"), 2000).unwrap();
    assert_eq!(backend.reads(), 2 * once);
}

#[test]
fn a_change_between_two_op_calls_is_seen() {
    let (port, backend, space) = counted(desktop(vec![window()]));
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: ready"));
    let mut w = window();
    w.find_mut(&NodeRef::new(APP, "/w/form/status")).unwrap().text = Some("Status: saved".into());
    space.replace(desktop(vec![w]));
    let before = backend.reads();
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 2), 2000).unwrap(), json!("Status: saved"));
    assert!(backend.reads() > before, "the next op call did not read again");
}

#[test]
fn the_end_of_the_op_call_drops_its_read() {
    let (port, backend, _) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    let once = backend.reads();
    port.end_op(1);
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    assert_eq!(backend.reads(), 2 * once, "a read was kept past its op call's end");
}

#[test]
fn a_read_is_reused_only_for_a_moment() {
    let (port, backend, _) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 5000).unwrap();
    let once = backend.reads();
    std::thread::sleep(REUSE_FOR + Duration::from_millis(50));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 5000).unwrap();
    assert_eq!(backend.reads(), 2 * once, "an old read was reused");
}

#[test]
fn the_deadline_drops_the_read() {
    let (port, backend, _) = counted(desktop(vec![window()]));
    // The first call's deadline is close: its read is kept only until then.
    port.call(&op_call(UiFunction::Read, "status", 1), Instant::now() + Duration::from_millis(400)).unwrap();
    let once = backend.reads();
    std::thread::sleep(Duration::from_millis(200));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    assert_eq!(backend.reads(), 2 * once, "a read was reused past the deadline it was taken under");
}

#[test]
fn two_instances_never_share_a_read() {
    let space = RecordedSpace::new(desktop(vec![window()])).with_pid(PID);
    let backend = Arc::new(Counting { inner: space, reads: AtomicUsize::new(0), asked: Default::default(), partial: Default::default() });
    let one = UiPort::new(&package(), Arc::new(StaticSpace::new(backend.clone(), Some(PID)))).unwrap();
    let two = UiPort::new(&package(), Arc::new(StaticSpace::new(backend.clone(), Some(PID)))).unwrap();
    ui(&one, &op_call(UiFunction::Read, "status", 7), 2000).unwrap();
    let once = backend.reads();
    ui(&two, &op_call(UiFunction::Read, "status", 7), 2000).unwrap();
    assert_eq!(backend.reads(), 2 * once, "the second instance used the first one's read");
}

#[test]
fn a_wait_reads_fresh_and_drops_the_read() {
    let (port, backend, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    let once = backend.reads();
    // ui_wait_for exists to see change: it never answers from the kept read.
    space.replace(with_item("Fresh"));
    let mut wait = item("Fresh", 1);
    wait.function = UiFunction::WaitFor;
    wait.timeout_ms = Some(500);
    assert_eq!(ui(&port, &wait, 2000).unwrap(), json!(null));
    assert!(backend.reads() > once, "ui_wait_for answered from the kept read");
    // And the read it held is gone: the next call reads again.
    let after = backend.reads();
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    assert!(backend.reads() > after, "a read was kept across a wait");
}

#[test]
fn a_no_is_never_answered_from_a_reused_read() {
    let (port, _, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    // Appears after the read was taken, in the same op call: ui_exists does
    // not wait, so its "no" would be final. It reads again first.
    space.replace(with_item("Late"));
    let mut exists = item("Late", 1);
    exists.function = UiFunction::Exists;
    assert_eq!(ui(&port, &exists, 2000).unwrap(), json!(true), "a reused read hid a node that is there");
}

#[test]
fn auto_wait_retries_read_fresh() {
    let (port, _, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 3000).unwrap();
    // The item appears while the call auto-waits for it.
    let later = space.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        later.replace(with_item("Soon"));
    });
    let found = ui(&port, &item("Soon", 1), 3000);
    t.join().unwrap();
    assert_eq!(found.unwrap(), json!({ "role": "ListBoxOption", "name": "Soon", "states": [] }));
}

#[test]
fn a_dialog_appearing_in_the_op_call_is_seen() {
    let (port, _, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    space.replace(desktop(vec![window(), dialog("/d", Role::Dialog, "Delete everything?")]));
    let f = failure(ui(&port, &op_call(UiFunction::Read, "status", 1), 600));
    assert_eq!(f.code, UiCode::UnexpectedDialog);
    assert_eq!(f.dialog.as_deref(), Some("Delete everything?"));
}

#[test]
fn other_top_levels_drop_the_read() {
    let (port, backend, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    let once = backend.reads();
    // A declared dialog the call may go on beside: a new set of top-levels,
    // so the window is read again (it may have changed with it).
    space.replace(desktop(vec![window(), dialog("/tip", Role::Dialog, "Tip of the day")]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    assert_eq!(backend.reads(), 2 * once, "the read outlived a change of the top-levels");
}

#[test]
fn a_new_space_window_drops_the_read() {
    // A window the compositor lists (outside the tree) counts like one in
    // the tree. Seen by what the read says: the status changes without a
    // change of the tree's top-levels (the kept read still answers), then
    // a space window opens (the window is read again).
    let space = RecordedSpace::new(desktop(vec![window()])).with_pid(PID).with_windows(vec![SpaceWindow { title: Some("Demo – main".into()), pid: Some(PID) }]);
    let port = UiPort::new(&package(), Arc::new(space.clone())).unwrap();
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: ready"));
    let mut w = window();
    w.find_mut(&NodeRef::new(APP, "/w/form/status")).unwrap().text = Some("Status: saved".into());
    space.replace(desktop(vec![w]));
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: ready"), "the op call's own read, reused");
    space.set_windows(Some(vec![SpaceWindow { title: Some("Demo – main".into()), pid: Some(PID) }, SpaceWindow { title: Some("Tip of the day".into()), pid: Some(PID) }]));
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: saved"), "the read outlived a new space window");
}

#[test]
fn a_reused_read_still_fails_what_the_guard_fails() {
    // The guard runs on every call: a stopped instance, a protected app,
    // an app gone from the bus are never hidden by a kept read.
    let (port, _, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    let mut gone = desktop(vec![window()]);
    gone.root.children.remove(0);
    space.replace(gone);
    let f = failure(ui(&port, &op_call(UiFunction::Read, "status", 1), 400));
    assert_eq!(f.code, UiCode::Unavailable);
}

/// eengine-provider hands every op call a number of its own and ends it
/// when the call ends: what the port keeps never outlives its op call.
#[test]
fn each_op_call_has_its_own_number_and_ends() {
    use eengine_provider::host::Ports;
    use eengine_provider::ports::{UiCall, UiError};
    use eengine_provider::{Grants, Instance, Runner};
    struct Recorder {
        inner: Arc<UiPort>,
        seen: std::sync::Mutex<Vec<Option<u64>>>,
        ended: std::sync::Mutex<Vec<u64>>,
    }
    impl Ui for Recorder {
        fn call(&self, call: &UiCall, deadline: Instant) -> Result<serde_json::Value, UiError> {
            self.seen.lock().unwrap().push(call.op);
            self.inner.call(call, deadline)
        }
        fn end_op(&self, op: u64) {
            self.ended.lock().unwrap().push(op);
            self.inner.end_op(op);
        }
    }
    let p = package();
    let (port, backend, _) = counted(desktop(vec![window()]));
    let recorder = Arc::new(Recorder { inner: port, seen: Default::default(), ended: Default::default() });
    let instance = Instance::new(p.clone(), Grants::all(&p), Ports { ui: recorder.clone(), ..Ports::default() }, Runner::InProcess).unwrap();
    assert_eq!(instance.call("status", &json!({})).outcome, Ok(json!("Status: ready")));
    let once = backend.reads();
    assert_eq!(instance.call("status", &json!({})).outcome, Ok(json!("Status: ready")));
    assert_eq!(backend.reads(), 2 * once, "the second op call used the first one's read");
    let seen = recorder.seen.lock().unwrap().clone();
    let ended = recorder.ended.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(Option::is_some) && seen[0] != seen[1], "{seen:?}");
    assert_eq!(ended, seen.iter().flatten().copied().collect::<Vec<_>>(), "each op call ended once, after its ui calls");
}

/// A ui call of an op call that already ended (a late thread: cut off by
/// its deadline, still reading) keeps nothing: the op call's number is
/// not answered from it, whatever comes with it later.
#[test]
fn a_late_call_keeps_nothing_after_its_op_call_ended() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Barrier;
    struct Late {
        inner: RecordedSpace,
        reads: AtomicUsize,
        hold: AtomicBool,
        entered: Barrier,
        go: Barrier,
    }
    impl TreeBackend for Late {
        fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
            self.inner.apps()
        }
        fn snapshot(&self, scope: &Scope, depth: u32) -> Result<Snapshot, TreeError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.hold.swap(false, Ordering::SeqCst) {
                self.entered.wait();
                self.go.wait();
            }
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
    let space = RecordedSpace::new(desktop(vec![window()])).with_pid(PID);
    let backend = Arc::new(Late { inner: space, reads: AtomicUsize::new(0), hold: AtomicBool::new(true), entered: Barrier::new(2), go: Barrier::new(2) });
    let port = UiPort::new(&package(), Arc::new(StaticSpace::new(backend.clone(), Some(PID)))).unwrap();
    let late = {
        let port = port.clone();
        std::thread::spawn(move || ui(&port, &op_call(UiFunction::Read, "status", 9), 3000))
    };
    // The call reads; meanwhile its op call ends; then the read comes back.
    backend.entered.wait();
    port.end_op(9);
    backend.go.wait();
    assert_eq!(late.join().unwrap().unwrap(), json!("Status: ready"));
    let once = backend.reads.load(Ordering::SeqCst);
    ui(&port, &op_call(UiFunction::Read, "status", 9), 2000).unwrap();
    assert!(backend.reads.load(Ordering::SeqCst) > once, "a read kept after its op call ended was used");
}

/// The app not running, not on its bus or not recognised: the look ends
/// before the guard, and what the op call kept goes too (the app may come
/// back another app, or the same one changed).
#[test]
fn a_look_that_does_not_find_the_app_drops_the_read() {
    let (port, _, space) = counted(desktop(vec![window()]));
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 3000).unwrap(), json!("Status: ready"));
    let mut gone = desktop(vec![window()]);
    gone.root.children.remove(0);
    space.replace(gone);
    assert_eq!(failure(ui(&port, &op_call(UiFunction::Read, "status", 1), 300)).code, UiCode::Unavailable);
    // Back, changed, with the same top-levels as before.
    let mut w = window();
    w.find_mut(&NodeRef::new(APP, "/w/form/status")).unwrap().text = Some("Status: saved".into());
    space.replace(desktop(vec![w]));
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: saved"), "a read kept across an app that was not there");
}

/// Any host function of the op call that is not a ui call (here a request
/// whose answer comes while the app changes) drops what it kept: the next
/// ui call reads afresh.
#[test]
fn a_host_call_between_two_ui_calls_drops_the_read() {
    use eengine_provider::host::Ports;
    use eengine_provider::ports::{Net, Request, Response};
    use eengine_provider::{Grants, HostError, Instance, Runner};
    struct Changes(RecordedSpace);
    impl Net for Changes {
        fn fetch(&self, _: &Request, _: usize, _: Duration) -> Result<Response, HostError> {
            let mut w = window();
            w.find_mut(&NodeRef::new(APP, "/w/form/status")).unwrap().text = Some("Status: saved".into());
            self.0.replace(desktop(vec![w]));
            Ok(Response { status: 200, body: b"ok".to_vec() })
        }
    }
    let mut b = body(locators(), dialogs(), {
        let mut ops = ops();
        ops["twice"] = json!({ "class": "read", "params": [], "result": "List<Text>" });
        ops
    });
    b["ports"]["api"] = json!({ "kind": "net", "why": "Test.", "group": "normal", "scope": { "origins": ["https://api.example.com"] } });
    let script = format!("{SCRIPT}\nfn twice() {{ let a = ui_read(locator(\"status\")); net_get(#{{ url: \"https://api.example.com/x\" }}); let b = ui_read(locator(\"status\")); [a, b] }}\n");
    let p = package_with(b, &script).unwrap_or_else(|r| panic!("{r}"));
    let space = RecordedSpace::new(desktop(vec![window()])).with_pid(PID);
    let port = UiPort::new(&p, Arc::new(space.clone())).unwrap();
    let instance = Instance::new(p.clone(), Grants::all(&p), Ports { ui: port, net: Arc::new(Changes(space)), ..Ports::default() }, Runner::InProcess).unwrap();
    assert_eq!(instance.call("twice", &json!({})).outcome, Ok(json!(["Status: ready", "Status: saved"])), "a ui call after a request answered from the read before it");
}

/// A window with a second "Save" button in its form.
fn with_second_save() -> Snapshot {
    let mut w = window();
    let form = w.find_mut(&NodeRef::new(APP, "/w/form")).unwrap();
    form.children.push(node("/w/form/save2", Role::Button, "Save"));
    desktop(vec![w])
}

/// A second match appears after the read was kept. The intended answer
/// (port docs, spec 4.4): within the op call a POSITIVE answer may come
/// from the kept read, up to [`REUSE_FOR`] old, so the next locator still
/// finds its one match; a wait, the read's age or the next op call make
/// it `ambiguous`. Never a confident match past those.
#[test]
fn a_second_match_after_the_read_is_ambiguous_after_a_wait_its_age_or_the_op_call() {
    let ambiguous = |port: &UiPort, op: u64| {
        let f = failure(ui(port, &op_call(UiFunction::Find, "saveByName", op), 600));
        assert_eq!((f.code, f.locator.as_deref()), (UiCode::Ambiguous, Some("saveByName")), "{f:?}");
    };
    // Within the op call: the kept read's one match (documented).
    let (port, backend, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    let once = backend.reads();
    space.replace(with_second_save());
    assert_eq!(ui(&port, &op_call(UiFunction::Find, "saveByName", 1), 2000).unwrap()["name"], json!("Save"));
    assert_eq!(backend.reads(), once, "not the kept read");
    // After a wait in the same op call: ambiguous.
    let mut wait = op_call(UiFunction::WaitFor, "status", 1);
    wait.timeout_ms = Some(200);
    ui(&port, &wait, 2000).unwrap();
    ambiguous(&port, 1);
    // After the read's age, in the same op call: ambiguous.
    let (port, _, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 5000).unwrap();
    space.replace(with_second_save());
    std::thread::sleep(REUSE_FOR + Duration::from_millis(50));
    ambiguous(&port, 1);
    // The next op call: ambiguous.
    let (port, _, space) = counted(desktop(vec![window()]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    space.replace(with_second_save());
    ambiguous(&port, 2);
}

/// A password field answered from a kept read: no text, no value, nothing
/// below it, and `ui_read` of it still refused.
#[test]
fn a_password_field_from_a_kept_read_gives_nothing_away() {
    let mut w = window();
    let secret = w.find_mut(&NodeRef::new(APP, "/w/form/secret")).unwrap();
    secret.text = Some("hunter2".into());
    secret.value = Some(epilot_tree::Value { current: 0.0, min: None, max: None, text: Some("hunter2".into()) });
    let mut inner = node("/w/form/secret/t", Role::Label, "hunter2");
    inner.text = Some("hunter2".into());
    secret.children = vec![inner];
    let (port, backend, _) = counted(desktop(vec![w]));
    ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap();
    let once = backend.reads();
    let found = ui(&port, &op_call(UiFunction::Find, "secret", 1), 2000).unwrap();
    assert_eq!(backend.reads(), once, "not the kept read");
    assert_eq!(found["name"], json!("Secret"));
    assert!(!found.to_string().contains("hunter2"), "{found}");
    match ui(&port, &op_call(UiFunction::Read, "secret", 1), 2000) {
        Err(eengine_provider::ports::UiError::Host(e)) => assert!(!e.message.contains("hunter2"), "{e:?}"),
        other => panic!("a password field read: {other:?}"),
    }
    assert_eq!(backend.reads(), once, "not the kept read");
}

/// A read that comes back partial is never kept: the next call of the op
/// call reads again and fails `truncated` too, and once the app answers
/// whole the call answers what it shows now.
#[test]
fn a_truncated_read_is_not_kept() {
    let (port, backend, space) = counted(desktop(vec![window()]));
    backend.partial.store(true, Ordering::SeqCst);
    assert_eq!(failure(ui(&port, &op_call(UiFunction::Read, "status", 1), 500)).code, UiCode::Truncated);
    let after_first = backend.reads();
    assert_eq!(failure(ui(&port, &op_call(UiFunction::Read, "status", 1), 500)).code, UiCode::Truncated);
    assert!(backend.reads() > after_first, "the second call did not read again");
    let mut w = window();
    w.find_mut(&NodeRef::new(APP, "/w/form/status")).unwrap().text = Some("Status: saved".into());
    space.replace(desktop(vec![w]));
    backend.partial.store(false, Ordering::SeqCst);
    assert_eq!(ui(&port, &op_call(UiFunction::Read, "status", 1), 2000).unwrap(), json!("Status: saved"));
}

/// Two main windows: the kept read holds both, so a locator unique in one
/// is answered from it, and one that matches in both stays `ambiguous`,
/// never the first window's match.
#[test]
fn two_main_windows_from_a_kept_read_stay_strict() {
    let mut second = node("/w2", Role::Window, "Demo – second");
    second.states = vec![State::Showing];
    let mut form = node("/w2/form", Role::Pane, "Form");
    let mut status = node("/w2/form/status", Role::Label, "Status: second");
    status.text = Some("Status: second".into());
    form.children = vec![status];
    second.children = vec![form];
    let (port, backend, _) = counted(desktop(vec![window(), second]));
    assert_eq!(ui(&port, &op_call(UiFunction::Names, "rows", 1), 2000).unwrap(), json!(["Mail", "Bank", "Shop"]));
    let once = backend.reads();
    assert_eq!(ui(&port, &op_call(UiFunction::Exists, "list", 1), 2000).unwrap(), json!(true));
    assert_eq!(backend.reads(), once, "not the kept read");
    let f = failure(ui(&port, &op_call(UiFunction::Read, "status", 1), 600));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Ambiguous, Some("form")), "{f:?}");
}
