//! #VAPP-324: a MARKED view (a format 7 app's screens, `express: {actions}`,
//! crate eengine-express `host::view` of samples/apps/v7/time-tracker) passes
//! the package check: PascalCase kinds, presses `actions_<name>` checked
//! against `express.actions` without format 6 args.

use eui_core::host::validate_package;
use serde_json::{json, Value};

fn view() -> Value {
    serde_json::from_str(include_str!("fixtures/express-view-time-tracker.json")).unwrap()
}

const CATALOG: &[&str] = &["https://ui.exponential.at/catalogs/exponential-app/v1"];

#[test]
fn a_marked_view_installs() {
    let issues = validate_package(&view(), CATALOG);
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn a_press_names_a_marked_action() {
    let mut v = view();
    v["express"] = json!({ "actions": ["log"] });
    let issues = validate_package(&v, CATALOG);
    assert!(!issues.is_empty() && issues.iter().all(|i| i.message.contains("names no package action")), "{issues:#?}");
}

#[test]
fn an_unmarked_view_keeps_the_lowercase_kinds() {
    let mut v = view();
    v.as_object_mut().unwrap().remove("express");
    let issues = validate_package(&v, CATALOG);
    assert!(issues.iter().any(|i| i.message == "a kind is lowercase letters, digits and underscores"), "{issues:#?}");
}
