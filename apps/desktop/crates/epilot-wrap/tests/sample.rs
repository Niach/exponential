//! samples/providers/tree-fixture: the read-only sample wrapper of
//! epilot-tree's throwaway GTK3 test app loads (asset hashes current),
//! shows its ui port on the consent sheet, and passes its recorded tests.

mod common;

use common::repo;
use eengine_provider::{load_dir, LoadOptions, OpClass};
use epilot_wrap::conformance::run_tests;
use serde_json::json;

fn dir() -> std::path::PathBuf {
    repo().join("samples/providers/tree-fixture")
}

#[test]
fn loads_read_only_with_its_consent_line() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap_or_else(|r| panic!("{r} (stale? run: bun samples/providers/pack.ts samples/providers/tree-fixture)"));
    assert!(p.spec.ops.values().all(|o| o.class == OpClass::Read));
    assert_eq!(p.spec.consent(), [
            json!({ "port": "screen", "kind": "ui", "group": "launch", "why": "Read the fixture's table and status label.", "scope": { "app": "Tree Fixture", "launches": ["python3", "tree_app.py", "gtk3", "at.exponential.TreeFixture.gtk3"] }, "dangerous": true }),
            json!({ "port": "screen", "kind": "ui", "group": "window", "why": "Read the fixture's table and status label.", "scope": { "app": "Tree Fixture", "reads": "window content" }, "dangerous": true }),
        ]);
    let ui = p.spec.ui.as_ref().unwrap();
    assert_eq!(ui.locators.keys().collect::<Vec<_>>(), ["entries", "status", "window"]);
    assert_eq!(ui.dialogs.len(), 2);
    assert!(p.spec.ops.values().all(|o| o.source == ["untrusted:tree-fixture"]));
}

#[test]
fn every_recorded_test_passes() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap();
    assert_eq!(p.tests.len(), 4);
    let reports = run_tests(&p, &eengine_provider::Runner::InProcess);
    let failed: Vec<_> = reports.iter().filter(|r| !r.pass).map(|r| format!("{}: {}\n{:#?}", r.path, r.detail, r.trace)).collect();
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}
