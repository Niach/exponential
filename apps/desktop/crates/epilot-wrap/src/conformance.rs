//! The recorded tests of a GUI wrapper: eengine-provider's format
//! (`host-api.json` `tests`) plus `tree`, the app's recorded tree (an
//! epilot-tree `Node`: a desktop with the app, or the app itself), served
//! by a [`RecordedSpace`]; `pid` (optional) = the app's process;
//! `windows` (optional) = the space's top-level windows as its compositor
//! reported them (`[{ "title": …, "pid": … }]`, [`crate::SpaceWindow`]); and
//! `expect.health`, the instance's health after the call. A test without
//! `tree` runs as eengine-provider runs it.

use std::sync::Arc;

use eengine_provider::conformance::{run_test_with, TestReport};
use eengine_provider::ports::Ui;
use eengine_provider::{Provider, Runner};
use epilot_tree::{Node, Snapshot};
use serde_json::Value;

use crate::{RecordedSpace, SpaceWindow, UiPort};

/// Runs every recorded test of the provider.
pub fn run_tests(provider: &Provider, runner: &Runner) -> Vec<TestReport> {
    provider.tests.iter().map(|(path, bytes)| run_test(provider, runner, path, bytes)).collect()
}

/// Runs one recorded test.
pub fn run_test(provider: &Provider, runner: &Runner, path: &str, bytes: &[u8]) -> TestReport {
    let case: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    let mut port: Option<Arc<UiPort>> = None;
    let mut report = run_test_with(provider, runner, path, bytes, &mut |case: &Value| -> Result<Arc<dyn Ui>, String> {
        let root: Node = serde_json::from_value(case["tree"].clone()).map_err(|e| format!("tree: {e}"))?;
        let mut space = RecordedSpace::new(Snapshot::new(root, false));
        if !case["windows"].is_null() {
            let windows: Vec<SpaceWindow> = serde_json::from_value(case["windows"].clone()).map_err(|e| format!("windows: {e}"))?;
            space = space.with_windows(windows);
        }
        if let Some(pid) = case["pid"].as_u64() {
            space = space.with_pid(pid as u32);
        }
        let p = UiPort::new(provider, Arc::new(space))?;
        port = Some(p.clone());
        Ok(p as Arc<dyn Ui>)
    });
    if let (Some(want), Some(port)) = (case["expect"]["health"].as_str(), &port) {
        let got = port.health();
        if got.name() != want {
            let line = format!("expected health {want}, got {}", got.name());
            report.detail = if report.detail.is_empty() { line } else { format!("{}; {line}", report.detail) };
            report.pass = false;
        }
    }
    report
}
