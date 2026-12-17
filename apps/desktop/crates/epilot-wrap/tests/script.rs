//! Script level: locators are typed values a script cannot make from a
//! string, and an element the package does not declare fails at load.

mod common;

use std::sync::Arc;

use common::*;
use eengine_provider::host::Ports;
use eengine_provider::{FailureKind, Grants, Instance, Runner};
use epilot_wrap::{RecordedSpace, UiPort};
use serde_json::{json, Value};

fn one_op(script_body: &str) -> (Value, String) {
    let ops = json!({ "probe": { "class": "read", "params": [], "result": "Text" } });
    let locators = json!({ "status": { "role": "Label", "name": "Status:*" } });
    (body(locators, json!({}), ops), format!("// The locator is used (top level, run before each op).\nlocator(\"status\");\n\nfn probe() {{\n    {script_body}\n}}\n"))
}

fn run(script_body: &str) -> Result<Value, eengine_provider::Failure> {
    let (body, script) = one_op(script_body);
    let p = package_with(body, &script).unwrap_or_else(|r| panic!("{r}"));
    let port = UiPort::new(&p, Arc::new(RecordedSpace::new(desktop(vec![window()])).with_pid(PID))).unwrap();
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    instance.call("probe", &json!({})).outcome
}

#[test]
fn a_typed_locator_reads() {
    assert_eq!(run(r#"ui_read(locator("status"))"#), Ok(json!("Status: ready")));
}

#[test]
fn a_string_where_a_locator_is_expected_is_refused() {
    // There is no ui_read(string): the call fails, the port is never asked.
    let f = run(r#"let s = "status"; ui_read(s)"#).unwrap_err();
    assert_eq!(f.kind, FailureKind::Script, "{f}");
    assert!(f.message.contains("ui_read"), "{f}");
}

#[test]
fn a_map_dressed_as_a_locator_is_refused() {
    // The capability's wire form, built by hand, never crosses as one.
    let f = run(r##"let fake = #{}; fake["$locator"] = #{ name: "status" }; json_string(fake)"##).unwrap_err();
    assert_eq!(f.kind, FailureKind::Script, "{f}");
    // ...nor does a map passed to a ui function.
    let f = run(r##"ui_read(#{ "$locator": #{ name: "status" } })"##).unwrap_err();
    assert_eq!(f.kind, FailureKind::Script, "{f}");
}

#[test]
fn a_locator_cannot_be_returned_as_data() {
    let f = run(r#"locator("status")"#).unwrap_err();
    assert_eq!(f.kind, FailureKind::BadResult, "{f}");
}

#[test]
fn a_parameter_the_locator_lacks_is_refused() {
    let f = run(r#"ui_read(locator("status", #{ title: "x" }))"#).unwrap_err();
    assert_eq!(f.kind, FailureKind::Script, "{f}");
}

#[test]
fn an_undeclared_locator_fails_at_load() {
    let (body, _) = one_op("");
    let r = package_with(body.clone(), "locator(\"status\");\nfn probe() { ui_read(locator(\"statusLine\")) }\n").unwrap_err();
    assert_eq!((r.code.as_str(), r.detail.as_deref()), ("locatorUndeclared", Some("statusLine")));
    let r = package_with(body.clone(), "fn probe() { let n = \"status\"; ui_read(locator(n)) }\n").unwrap_err();
    assert_eq!(r.code, "locatorNotLiteral");
    let r = package_with(body.clone(), "fn probe() { ui_read(Fn(\"locator\").call(\"status\")) }\n").unwrap_err();
    assert_eq!(r.code, "locatorNotLiteral");
    let r = package_with(body.clone(), "fn probe() { let f = \"loc\" + \"ator\"; ui_read(Fn(f).call(\"status\")) }\n").unwrap_err();
    assert_eq!(r.code, "locatorNotLiteral");
    // A call in statement position is a different AST node: still checked.
    let r = package_with(body.clone(), "fn probe() { let n = \"status\"; locator(n); ui_read(locator(\"status\")) }\n").unwrap_err();
    assert_eq!(r.code, "locatorNotLiteral");
    let r = package_with(body, "fn probe() { ui_read(\"status\".locator()) }\n").unwrap_err();
    assert_eq!(r.code, "locatorNotLiteral");
    // Closures stay allowed.
    let (body, _) = one_op("");
    package_with(body, "fn probe() { let f = |x| x + \"!\"; f.call(ui_read(locator(\"status\"))) }\n").unwrap_or_else(|r| panic!("{r}"));
}

/// The roles of the fixture (`ui.roles`, the schema's enum) are
/// epilot-tree's neutral roles, every one but Unknown.
#[test]
fn the_fixtures_roles_are_epilot_trees() {
    let fx: Value = serde_json::from_str(eengine_provider::PROVIDER_FIXTURE).unwrap();
    let listed: Vec<String> = fx["ui"]["roles"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
    assert_eq!(fx["schema"]["properties"]["locators"]["additionalProperties"]["properties"]["role"]["enum"], fx["ui"]["roles"]);
    let src = std::fs::read_to_string(repo().join("apps/desktop/crates/epilot-tree/src/lib.rs")).unwrap();
    let block = &src[src.find("pub enum Role {").unwrap()..];
    let block = &block[..block.find('}').unwrap()];
    let variants: Vec<String> = block.lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//")).map(|l| l.trim_end_matches(',').to_string()).filter(|v| v != "Unknown").collect();
    assert_eq!(listed, variants);
    for r in &listed {
        assert!(epilot_wrap::locate::role_of(r).is_some(), "{r}");
    }
}
