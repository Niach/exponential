//! The fourth review's findings (#332): each one a test that failed
//! before its fix.
//!
//! - a node's classes are handed over whole or the call fails;
//! - a found node's own id, value and classes count toward the call's size;
//! - a space window pairs with a SHOWN main window of the tree by its exact
//!   title, anything left over is a dialog;
//! - a stop while the app is still being launched ends it gracefully too.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use common::*;
use eengine_provider::ports::UiFunction;
use eengine_provider::UiCode;
use epilot_tree::{NodeRef, Role, State};
use epilot_wrap::{RecordedSpace, SpaceWindow, UiPort};
use serde_json::Value;

fn port_with_windows(snapshot: epilot_tree::Snapshot, windows: &[&str]) -> Arc<UiPort> {
    let space = RecordedSpace::new(snapshot).with_pid(PID).with_windows(windows.iter().map(|t| SpaceWindow { title: Some(t.to_string()), pid: Some(PID) }).collect());
    UiPort::new(&package(), Arc::new(space)).unwrap()
}

// --- Classes --------------------------------------------------------------

fn row_with_classes(n: usize) -> epilot_tree::Snapshot {
    let mut w = window();
    let list = w.find_mut(&NodeRef::new(APP, "/w/list")).unwrap();
    let mut part = node("/w/list/0/body", Role::Label, "body");
    let classes: Vec<String> = (0..n).map(|i| if i + 1 == n { "the_body".to_string() } else { format!("c{i:03}") }).collect();
    part.attributes.insert("class".into(), classes.join(" "));
    list.children[0].children = vec![part];
    desktop(vec![w])
}

#[test]
fn every_class_of_a_part_is_handed_over() {
    let (port, _) = port(row_with_classes(20));
    let v = ui(&port, &call(UiFunction::Find, "rows"), 2000).unwrap();
    let classes: Vec<&str> = v[0]["parts"][0]["classes"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    assert!(classes.contains(&"the_body"), "{classes:?}");
}

#[test]
fn more_classes_than_handed_over_fail_truncated() {
    let (port, _) = port(row_with_classes(200));
    let f = failure(ui(&port, &call(UiFunction::Find, "rows"), 2000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Truncated, Some("rows")), "{f:?}");
}

// --- The call's size ------------------------------------------------------

#[test]
fn a_found_nodes_own_id_and_value_count_toward_the_calls_size() {
    let mut w = window();
    let list = w.find_mut(&NodeRef::new(APP, "/w/list")).unwrap();
    list.children = (0..1000)
        .map(|i| {
            let mut row = node(&format!("/w/list/{i}"), Role::ListBoxOption, &format!("r{i}"));
            row.id = Some(format!("{i:0>300}"));
            row.value = Some(epilot_tree::Value { current: 0.0, text: Some("v".repeat(400)), ..Default::default() });
            row
        })
        .collect();
    let (port, _) = port(desktop(vec![w]));
    let f = failure(ui(&port, &call(UiFunction::Find, "rows"), 3000));
    assert_eq!((f.code, f.locator.as_deref()), (UiCode::Truncated, Some("rows")), "{f:?}");
}

// --- Main-window twins ----------------------------------------------------

#[test]
fn a_closed_main_window_in_the_tree_gives_no_twin_a_pass() {
    // The toolkit keeps a closed main window (not shown); the space shows
    // the real one and a native box titled like the app.
    let mut kept = node("/old", Role::Window, "Demo – old");
    kept.states = vec![State::Enabled];
    let port = port_with_windows(desktop(vec![window(), kept]), &["Demo – main", "Demo"]);
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1500));
    assert_eq!(f.code, UiCode::UnexpectedDialog, "{f:?}");
    assert_eq!(f.dialog.as_deref(), Some("Demo"), "{f:?}");
}

#[test]
fn a_box_titled_like_the_app_does_not_take_the_main_windows_place() {
    // At start-up the tree has the main window before the compositor lists
    // it; the compositor lists only a native box titled like the app.
    let port = port_with_windows(desktop(vec![window()]), &["Demo"]);
    let f = failure(ui(&port, &call(UiFunction::Read, "status"), 1500));
    assert_eq!(f.code, UiCode::UnexpectedDialog, "{f:?}");
}

#[test]
fn the_main_window_listed_by_both_passes() {
    let port = port_with_windows(desktop(vec![window()]), &["Demo – main"]);
    assert_eq!(ui(&port, &call(UiFunction::Read, "status"), 1500).unwrap(), Value::String("Status: ready".into()));
}

// --- Stop during a launch -------------------------------------------------

/// A host whose launch waits for `go`, then starts a process that writes
/// `flag` when it gets SIGTERM.
#[cfg(target_os = "linux")]
struct SlowHost {
    go: Mutex<Option<mpsc::Receiver<()>>>,
    flag: std::path::PathBuf,
    terminated_first: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl epilot_wrap::SpaceHost for SlowHost {
    fn launch(&self, _: &eengine_provider::body::UiApp, _: &std::collections::BTreeMap<String, String>) -> Result<epilot_wrap::Launched, String> {
        let go = self.go.lock().unwrap().take().unwrap();
        let _ = go.recv();
        let ready = self.flag.with_extension("ready");
        let script = format!("trap 'touch {}; exit 0' TERM; touch {}; while :; do sleep 0.05; done", self.flag.display(), ready.display());
        let mut child = std::process::Command::new("sh").arg("-c").arg(script).spawn().unwrap();
        while !ready.exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let pid = child.id();
        let mut s = desktop(vec![window()]);
        s.root.children[0].attributes.insert("pid".into(), pid.to_string());
        let (flag, first) = (self.flag.clone(), self.terminated_first.clone());
        Ok(epilot_wrap::Launched {
            backend: Arc::new(epilot_tree::recorded::RecordedBackend::new(s)),
            pid: Some(pid),
            by_window_name: false,
            stop: Box::new(move || {
                first.store(flag.exists(), Ordering::SeqCst);
                let _ = child.kill();
                let _ = child.wait();
            }),
            signal: true,
            started: epilot_wrap::process_start(pid),
            windows: None,
            managed: None,
        })
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_stop_while_the_app_launches_ends_it_gracefully_too() {
    let dir = std::env::temp_dir().join(format!("epilot-wrap-stop-launching-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (tx, rx) = mpsc::channel();
    let first = Arc::new(AtomicBool::new(false));
    let host = SlowHost { go: Mutex::new(Some(rx)), flag: dir.join("terminated"), terminated_first: first.clone() };
    let port = UiPort::new(&package(), Arc::new(host)).unwrap();
    let p = port.clone();
    let starting = std::thread::spawn(move || p.start(Duration::from_secs(10)));
    std::thread::sleep(Duration::from_millis(200));
    port.stop();
    tx.send(()).unwrap();
    let _ = starting.join();
    // The host's stop runs on the launching thread once the launch returns.
    std::thread::sleep(Duration::from_millis(500));
    assert!(first.load(Ordering::SeqCst), "the app launched during a stop was ended without its SIGTERM and grace");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A host that hands over a live process with the start time it says.
#[cfg(target_os = "linux")]
struct Given {
    pid: u32,
    started: Option<u64>,
}

#[cfg(target_os = "linux")]
impl epilot_wrap::SpaceHost for Given {
    fn launch(&self, _: &eengine_provider::body::UiApp, _: &std::collections::BTreeMap<String, String>) -> Result<epilot_wrap::Launched, String> {
        let mut s = desktop(vec![window()]);
        s.root.children[0].attributes.insert("pid".into(), self.pid.to_string());
        Ok(epilot_wrap::Launched { backend: Arc::new(epilot_tree::recorded::RecordedBackend::new(s)), pid: Some(self.pid), by_window_name: false, stop: Box::new(|| {}), signal: true, started: self.started, windows: None, managed: None })
    }
}

#[cfg(target_os = "linux")]
#[test]
fn no_signal_without_the_start_time_the_host_read_at_spawn() {
    let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    let real = epilot_wrap::process_start(pid).unwrap();
    for (what, started) in [("none", None), ("another process's", Some(real + 1))] {
        let port = UiPort::new(&package(), Arc::new(Given { pid, started })).unwrap();
        port.start(Duration::from_secs(5)).unwrap();
        let how = port.stop();
        assert!(matches!(how, epilot_wrap::Stopped::NotAsked | epilot_wrap::Stopped::AlreadyEnded), "{what}: {how:?}");
        assert!(child.try_wait().unwrap().is_none(), "{what}: the process was signalled");
    }
    let _ = child.kill();
    let _ = child.wait();
}
