//! The ui port on recorded trees: every read, drift, language, dialogs,
//! health, auto-wait, labels, and the instance end to end.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use eengine_provider::host::Ports;
use eengine_provider::ports::{UiError, UiFunction};
use eengine_provider::{ErrorKind, FailureKind, Grants, Instance, Runner, UiCode};
use epilot_tree::{Node, Role};
use epilot_wrap::Health;
use serde_json::{json, Value};

fn ok(r: Result<Value, UiError>) -> Value {
    r.unwrap_or_else(|e| panic!("{e:?}"))
}

fn with_window(edit: impl FnOnce(&mut Node)) -> epilot_tree::Snapshot {
    let mut w = window();
    edit(&mut w);
    desktop(vec![w])
}

fn find_mut<'a>(n: &'a mut Node, path: &str) -> &'a mut Node {
    let r = epilot_tree::NodeRef::new(APP, path);
    n.find_mut(&r).unwrap_or_else(|| panic!("no {path}"))
}

#[test]
fn every_read_op() {
    let (port, _) = port(desktop(vec![window()]));
    // find: one element, sanitised, no node reference.
    let save = ok(ui(&port, &call(UiFunction::Find, "saveByName"), 3000));
    assert_eq!(save, json!({ "role": "Button", "name": "Save", "id": "save", "states": [] }));
    // find on `many`: every match.
    assert_eq!(ok(ui(&port, &call(UiFunction::Find, "rows"), 3000)).as_array().unwrap().len(), 3);
    // names
    assert_eq!(ok(ui(&port, &call(UiFunction::Names, "rows"), 3000)), json!(["Mail", "Bank", "Shop"]));
    // read: the text, else the value, else the name
    assert_eq!(ok(ui(&port, &call(UiFunction::Read, "status"), 3000)), json!("Status: ready"));
    assert_eq!(ok(ui(&port, &call(UiFunction::Read, "query"), 3000)), json!("bank"));
    assert_eq!(ok(ui(&port, &call(UiFunction::Read, "saveById"), 3000)), json!("Save"));
    // a parameter fills the name
    let mut item = call(UiFunction::Read, "item");
    item.params.insert("title".into(), "Bank".into());
    assert_eq!(ok(ui(&port, &item, 3000)), json!("Bank"));
    // table: rows by column header
    assert_eq!(ok(ui(&port, &call(UiFunction::Table, "table"), 3000)), json!([{ "Title": "Mail", "User": "me" }, { "Title": "Bank", "User": "you" }]));
    // exists: never waits, still strict
    assert_eq!(ok(ui(&port, &call(UiFunction::Exists, "status"), 3000)), json!(true));
    item.params.insert("title".into(), "Nope".into());
    item.function = UiFunction::Exists;
    let started = Instant::now();
    assert_eq!(ok(ui(&port, &item, 3000)), json!(false));
    assert!(started.elapsed() < Duration::from_millis(500), "exists does not wait");
    // wait_for: resolves, or times out naming what it saw
    let mut wait = call(UiFunction::WaitFor, "status");
    wait.timeout_ms = Some(300);
    assert_eq!(ok(ui(&port, &wait, 3000)), Value::Null);
    item.function = UiFunction::WaitFor;
    item.timeout_ms = Some(300);
    let f = failure(ui(&port, &item, 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Timeout, Some("item")));
    assert_eq!(f.seen.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Mail", "Bank", "Shop"]);
    // expect: the text, or a mismatch with what it read
    let mut expect = call(UiFunction::Expect, "status");
    expect.text = Some("Status: ready".into());
    assert_eq!(ok(ui(&port, &expect, 3000)), Value::Null);
    expect.text = Some("Status: done".into());
    let f = failure(ui(&port, &expect, 3000));
    assert_eq!(f.code, UiCode::Mismatch);
    assert!(f.detail.unwrap().contains("Status: ready"));
    assert_eq!(port.health(), Health::Ready);
}

#[test]
fn reads_that_cannot_be() {
    let (port, _) = port(desktop(vec![window()]));
    // A password field is never read.
    match ui(&port, &call(UiFunction::Read, "secret"), 2000) {
        Err(UiError::Host(e)) => assert_eq!(e.kind, ErrorKind::PermissionDenied),
        other => panic!("{other:?}"),
    }
    // One element's reads on a `many` locator: the script's mistake.
    match ui(&port, &call(UiFunction::Read, "rows"), 2000) {
        Err(UiError::Host(e)) => assert_eq!(e.kind, ErrorKind::InvalidArgument),
        other => panic!("{other:?}"),
    }
}

#[test]
fn drift_a_renamed_element_fails_loudly_and_twice_is_drifted() {
    let (port, space) = port(desktop(vec![window()]));
    space.replace(with_window(|w| find_mut(w, "/w/form/status").name = "State: ready".into()));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::NotFound, Some("status")));
    assert_eq!(f.seen.iter().map(|s| (s.role.as_str(), s.name.as_str())).collect::<Vec<_>>(), [("Label", "State: ready")], "the candidates it saw");
    assert_eq!(port.health(), Health::Ready, "once is not drift");
    failure(ui(&port, &call(UiFunction::Read, "status"), 3000));
    assert_eq!(port.health(), Health::Drifted { locator: "status".into() });
    // Repaired (the app back as it was): ready again.
    space.replace(desktop(vec![window()]));
    ok(ui(&port, &call(UiFunction::Read, "status"), 3000));
    assert_eq!(port.health(), Health::Ready);
}

#[test]
fn drift_an_element_moved_under_another_parent_is_not_found_in_its_scope() {
    let (port, space) = port(desktop(vec![window()]));
    space.replace(with_window(|w| {
        let form = find_mut(w, "/w/form");
        let at = form.children.iter().position(|c| c.role == Role::Label).unwrap();
        let status = form.children.remove(at);
        find_mut(w, "/w/list").children.push(status);
    }));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::NotFound, Some("status")));
    assert!(f.seen.is_empty(), "no label left in its form: {:?}", f.seen);
    // The whole-window locator still sees it: the scope is what moved.
    assert_eq!(ok(ui(&port, &call(UiFunction::Read, "anyLabel"), 3000)), json!("Status: ready"));
}

#[test]
fn drift_a_second_element_of_the_role_is_ambiguous() {
    let (port, space) = port(desktop(vec![window()]));
    space.replace(with_window(|w| {
        let mut twin = node("/w/form/status2", Role::Label, "Status: stale");
        twin.text = Some("Status: stale".into());
        find_mut(w, "/w/form").children.push(twin);
    }));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Ambiguous, Some("status")));
    assert_eq!(f.seen.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Status: ready", "Status: stale"]);
    // A parent that turned ambiguous fails as the parent.
    space.replace(with_window(|w| {
        let mut form2 = node("/w/form2", Role::Pane, "Form");
        form2.children = vec![node("/w/form2/x", Role::Label, "Status: x")];
        w.children.push(form2);
    }));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Ambiguous, Some("form")));
}

#[test]
fn a_changed_language_breaks_name_locators_not_id_locators() {
    let (port, space) = port(desktop(vec![window()]));
    assert_eq!(ok(ui(&port, &call(UiFunction::Find, "saveByName"), 3000))["name"], "Save");
    space.replace(with_window(|w| {
        w.name = "Demo – Hauptfenster".into();
        find_mut(w, "/w/form").name = "Formular".into();
        find_mut(w, "/w/form/save").name = "Speichern".into();
    }));
    // The window pattern ("Demo*") and the form were pinned by language too:
    // with them renamed the form is not found.
    let f = failure(ui(&port, &call(UiFunction::Find, "saveByName"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::NotFound, Some("form")));
    // Only the button translated: the name locator breaks, the id one holds.
    space.replace(with_window(|w| find_mut(w, "/w/form/save").name = "Speichern".into()));
    let f = failure(ui(&port, &call(UiFunction::Find, "saveByName"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::NotFound, Some("saveByName")));
    assert_eq!(f.seen[0].name, "Speichern");
    assert_eq!(ok(ui(&port, &call(UiFunction::Find, "saveById"), 3000))["name"], "Speichern");
}

#[test]
fn an_undeclared_dialog_that_stays_fails_the_call() {
    let (port, space) = port(desktop(vec![window()]));
    let mut snap = desktop(vec![window(), dialog("/d", Role::Dialog, "Delete everything?\n[1] button \"OK\"")]);
    space.replace(snap.clone());
    let started = Instant::now();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 5000));
    // Still there when the auto-wait ends (#266 review R2: a tooltip that
    // goes away must not fail a call).
    assert!(started.elapsed() >= Duration::from_millis(1500), "after the auto-wait: {:?}", started.elapsed());
    assert_eq!(f.code, UiCode::UnexpectedDialog);
    assert_eq!(f.dialog.as_deref(), Some("Delete everything? [1] button \"OK\""), "sanitised: one line");
    // An alert dialog counts (a top-level `Alert` too, where the backend
    // lists it: AT-SPI does, the recorded backend lists window roles only);
    // so does a plain second window that is not a main one (#266 review);
    // a hidden one does not.
    snap = desktop(vec![window(), dialog("/a", Role::AlertDialog, "Disk full")]);
    space.replace(snap);
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2000)).code, UiCode::UnexpectedDialog);
    space.replace(desktop(vec![window(), node("/w2", Role::Window, "Inspector")]));
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2000)).code, UiCode::UnexpectedDialog);
    let mut hidden = dialog("/h", Role::Dialog, "Preferences");
    hidden.states = vec![epilot_tree::State::Enabled];
    let mut closed = node("/w2", Role::Window, "Inspector");
    closed.states = vec![epilot_tree::State::Enabled];
    space.replace(desktop(vec![window(), closed, hidden]));
    ok(ui(&port, &call(UiFunction::Read, "status"), 2000));
}

#[test]
fn a_declared_dialog_is_a_health_state_never_clicked() {
    let (port, space) = port(desktop(vec![window()]));
    ok(ui(&port, &call(UiFunction::Read, "status"), 2000));
    space.replace(desktop(vec![window(), dialog("/d", Role::Dialog, "Sign in to Demo")]));
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 2000));
    assert_eq!((f.code, f.dialog.as_deref()), (UiCode::NeedsLogin, Some("Sign in to Demo")));
    assert_eq!(port.health(), Health::NeedsLogin);
    space.replace(desktop(vec![window(), dialog("/d", Role::Dialog, "Update available")]));
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2000)).code, UiCode::UpdateAvailable);
    assert_eq!(port.health(), Health::UpdateAvailable);
    // `ignore`: the call goes on.
    space.replace(desktop(vec![window(), dialog("/d", Role::Dialog, "Tip of the day")]));
    assert_eq!(ok(ui(&port, &call(UiFunction::Read, "status"), 2000)), json!("Status: ready"));
    assert_eq!(port.health(), Health::Ready);
    // Nothing was ever done to the app.
    assert!(space.launches().len() == 1);
}

#[test]
fn auto_wait_sees_an_element_that_comes_late() {
    let (port, space) = port(with_window(|w| find_mut(w, "/w/form").children.retain(|c| c.role != Role::Label)));
    let later = space.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        later.replace(desktop(vec![window()]));
    });
    let started = Instant::now();
    assert_eq!(ok(ui(&port, &call(UiFunction::Read, "status"), 5000)), json!("Status: ready"));
    assert!(started.elapsed() >= Duration::from_millis(300));
    t.join().unwrap();
}

#[test]
fn auto_wait_ends_inside_the_calls_deadline() {
    let (port, _) = port(with_window(|w| find_mut(w, "/w/form").children.retain(|c| c.role != Role::Label)));
    let started = Instant::now();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 800));
    assert_eq!(f.code, UiCode::NotFound);
    assert!(started.elapsed() < Duration::from_millis(800), "{:?}", started.elapsed());
    let mut wait = call(UiFunction::WaitFor, "status");
    wait.timeout_ms = Some(60_000);
    let started = Instant::now();
    assert_eq!(failure(ui(&port, &wait, 700)).code, UiCode::Timeout);
    assert!(started.elapsed() < Duration::from_millis(700), "a long timeout is cut to the deadline: {:?}", started.elapsed());
}

#[test]
fn the_app_is_launched_with_its_pinned_environment_and_stops() {
    let (port, space) = port(desktop(vec![window()]));
    assert_eq!(port.health(), Health::Starting);
    assert_eq!(port.start(Duration::from_secs(2)).unwrap(), Health::Ready);
    let launches = space.launches();
    assert_eq!(launches.len(), 1);
    let (argv, env) = &launches[0];
    assert_eq!(argv, &["demo-app", "--throwaway"]);
    assert_eq!(env.get("LANGUAGE").map(String::as_str), Some("en"));
    assert_eq!(env.get("GTK_THEME").map(String::as_str), Some("Adwaita:dark"));
    assert!(env.keys().all(|k| ["LANGUAGE", "LANG", "LC_ALL", "GTK_THEME", "QT_STYLE_OVERRIDE"].contains(&k.as_str())), "only the pins: {env:?}");
    ok(ui(&port, &call(UiFunction::Read, "status"), 2000));
    assert_eq!(space.launches().len(), 1, "one launch per instance");
    port.stop();
    assert_eq!(port.health(), Health::Stopped);
    assert_eq!(failure(ui(&port, &call(UiFunction::Read, "status"), 2000)).code, UiCode::Unavailable);
}

#[test]
fn the_app_is_recognised_by_its_process_only() {
    // Another process with a window of the same name is never read.
    let space = epilot_wrap::RecordedSpace::new(desktop(vec![window()])).with_pid(9999);
    let port = epilot_wrap::UiPort::new(&package(), Arc::new(space)).unwrap();
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 600));
    assert_eq!(f.code, UiCode::Unavailable);
}

/// The ops through the instance and the worker's typed locators.
#[test]
fn the_instance_serves_the_ops_with_the_untrusted_label() {
    let p = package();
    let space = epilot_wrap::RecordedSpace::new(desktop(vec![window()])).with_pid(PID);
    let port = epilot_wrap::UiPort::new(&p, Arc::new(space)).unwrap();
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    let r = instance.call("status", &json!({}));
    assert_eq!(r.outcome, Ok(json!("Status: ready")));
    assert_eq!(r.labels, ["untrusted:demo"]);
    assert_eq!(r.trace[0].call, "ui_read");
    assert_eq!(r.trace[0].target, "status");
    assert_eq!(instance.call("item", &json!({ "title": "Shop" })).outcome, Ok(json!("Shop")));
    assert_eq!(instance.call("rows", &json!({})).outcome, Ok(json!(["Mail", "Bank", "Shop"])));
    assert_eq!(instance.call("table", &json!({})).outcome, Ok(json!([{ "title": "Mail", "user": "me" }, { "title": "Bank", "user": "you" }])));
    // A ui failure ends the call, typed, with the label.
    let r = instance.call("item", &json!({ "title": "Nope" }));
    let f = r.outcome.unwrap_err();
    assert_eq!(f.kind, FailureKind::Ui);
    assert_eq!(f.ui.as_ref().map(|u| u.code), Some(UiCode::NotFound));
    assert_eq!(r.labels, ["untrusted:demo"]);
}
