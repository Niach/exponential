//! The recorded tests of a provider (its `tests` assets; the format is
//! `host-api.json` `tests`): each runs one op in the worker against fakes
//! built from the recording, with every declared port granted. A package
//! whose tests fail is not installed (app-wrappers.md 7, 16.1).

use std::sync::Arc;

use serde_json::Value;

use crate::host::{Ports, Step};
use crate::ports::{NoUi, Ui};
use crate::instance::{Grants, Instance};
use crate::package::Provider;
use crate::ports::{MapSecrets, MemFiles, RecordedNet, RecordingOpener, Response};
use crate::Runner;

/// One test's verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct TestReport {
    pub path: String,
    pub pass: bool,
    /// Why it failed (empty when it passed).
    pub detail: String,
    pub trace: Vec<Step>,
}

/// Runs every recorded test of the provider.
pub fn run_tests(provider: &Provider, runner: &Runner) -> Vec<TestReport> {
    provider.tests.iter().map(|(path, bytes)| run_test(provider, runner, path, bytes)).collect()
}

fn report(path: &str, detail: String, trace: Vec<Step>) -> TestReport {
    TestReport { path: path.into(), pass: detail.is_empty(), detail, trace }
}

/// Runs one recorded test. A GUI wrapper's test (one with a `tree`) runs
/// in epilot-wrap's runner, which binds the ui port.
pub fn run_test(provider: &Provider, runner: &Runner, path: &str, bytes: &[u8]) -> TestReport {
    run_test_with(provider, runner, path, bytes, &mut |_| Err("a test with a recorded tree runs in epilot-wrap's runner".into()))
}

/// Runs one recorded test; `ui` binds the ui port for a test with a `tree`.
pub fn run_test_with(provider: &Provider, runner: &Runner, path: &str, bytes: &[u8], ui: &mut dyn FnMut(&Value) -> Result<Arc<dyn Ui>, String>) -> TestReport {
    let case: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => return report(path, format!("not JSON: {e}"), Vec::new()),
    };
    let mut files = MemFiles::new();
    for (slot, entries) in case["files"].as_object().into_iter().flatten() {
        files = files.slot(slot);
        for (p, text) in entries.as_object().into_iter().flatten() {
            files = files.file(slot, p, text.as_str().unwrap_or_default());
        }
    }
    let mut secrets = MapSecrets::default();
    for (slot, value) in case["secrets"].as_object().into_iter().flatten() {
        secrets = secrets.with(slot, value.as_str().unwrap_or_default());
    }
    let exchanges = case["net"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let body = match &x["response"]["body"] {
                Value::String(s) => s.clone().into_bytes(),
                other => other.to_string().into_bytes(),
            };
            (x["request"]["url"].as_str().unwrap_or_default().to_string(), Response { status: x["response"]["status"].as_u64().unwrap_or(200) as u16, body })
        })
        .collect();
    let net = Arc::new(RecordedNet::new(exchanges));
    let opener = Arc::new(RecordingOpener::default());
    let ui: Arc<dyn Ui> = if case.get("tree").is_some() {
        match ui(&case) {
            Ok(u) => u,
            Err(e) => return report(path, e, Vec::new()),
        }
    } else {
        Arc::new(NoUi)
    };
    let ports = Ports { files: Arc::new(files), net: net.clone(), secrets: Arc::new(secrets), open: opener.clone(), ui, ..Ports::default() };
    let instance = match Instance::new(provider.clone(), Grants::all(provider), ports, runner.clone()) {
        Ok(i) => i,
        Err(r) => return report(path, format!("refused: {r}"), Vec::new()),
    };
    let op = case["op"].as_str().unwrap_or_default();
    let got = instance.call(op, &case["args"]);
    let expect = &case["expect"];
    let mut problems = Vec::new();
    match (&got.outcome, expect) {
        (Ok(v), e) if e.get("ok").is_some() => {
            if *v != e["ok"] {
                problems.push(format!("expected {}, got {v}", e["ok"]));
            }
        }
        (Ok(v), e) if e.get("done").is_some() => {
            if v["done"] != Value::Bool(true) {
                problems.push(format!("expected done, got {v}"));
            }
            if let Some(want) = e.get("opened") {
                let opened: Vec<Value> = opener.opened().into_iter().map(Value::String).collect();
                if Value::Array(opened.clone()) != *want {
                    problems.push(format!("expected to open {want}, opened {}", Value::Array(opened)));
                }
            }
        }
        (Err(f), e) if e.get("failure").is_some() => {
            let ui_code = f.ui.as_ref().map(|u| u.code.name());
            if Some(f.kind.name()) != e["failure"].as_str() || e.get("error").is_some_and(|k| Some(k.as_str().unwrap_or_default()) != f.error.map(|x| x.name())) || e.get("ui").is_some_and(|k| k.as_str() != ui_code) {
                problems.push(format!("expected {} {}{}, got {f}", e["failure"], e.get("error").map(Value::to_string).unwrap_or_default(), e.get("ui").map(Value::to_string).unwrap_or_default()));
            }
        }
        (Ok(v), _) => problems.push(format!("unexpected success: {v}")),
        (Err(f), _) => problems.push(format!("unexpected failure: {f}")),
    }
    for want in expect["logs"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !got.trace.iter().any(|s| s.call == "log" && s.target.contains(want)) {
            problems.push(format!("no log line with {want:?}"));
        }
    }
    let unused = net.unused();
    if !unused.is_empty() {
        problems.push(format!("recorded but never asked: {}", unused.join(", ")));
    }
    report(path, problems.join("; "), got.trace)
}
