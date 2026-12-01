//! #EXP-2254: replays EVERY case list of `scope-picker.json` through
//! `domain::scope_picker` (a case's `input` merged over `world`).

use domain::scope_picker::*;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/scope-picker.json")).unwrap()
}

fn cases<'a>(f: &'a Value, list: &str) -> &'a Vec<Value> {
    let cases = f[list].as_array().unwrap();
    assert!(!cases.is_empty(), "{list} is empty");
    cases
}

fn merged(f: &Value, input: &Value) -> Value {
    let mut out = f["world"].clone();
    for (key, value) in input.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

#[test]
fn resolve_cases() {
    let f = fixture();
    for case in cases(&f, "resolveCases") {
        let input: ScopeResolveInput = serde_json::from_value(merged(&f, &case["input"])).unwrap();
        assert_eq!(json!(resolve_scope_default(&input)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn option_cases() {
    let f = fixture();
    for case in cases(&f, "optionCases") {
        let input: ScopeOptionsInput = serde_json::from_value(merged(&f, &case["input"])).unwrap();
        assert_eq!(json!(scope_options(&input)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn pill_cases() {
    let f = fixture();
    for case in cases(&f, "pillCases") {
        let input: ScopePillInput = serde_json::from_value(merged(&f, &case["input"])).unwrap();
        assert_eq!(json!(scope_pill_label(&input)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn record_cases() {
    let f = fixture();
    for case in cases(&f, "recordCases") {
        let recents: Vec<ScopeEntry> = serde_json::from_value(case["input"]["recents"].clone()).unwrap();
        let entry: ScopeEntry = serde_json::from_value(case["input"]["entry"].clone()).unwrap();
        assert_eq!(json!(record_scope_use(&recents, &entry)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn constants() {
    let f = fixture();
    assert_eq!(scope_recent_key("acc1", "share"), "scope-recent:v1:acc1:share");
    assert_eq!(SCOPE_PICKER.recent_max as u64, f["recentMax"].as_u64().unwrap());
    assert_eq!(SCOPE_PICKER.reason_hints["cue:repo"].as_deref(), f["reasonHints"]["cue:repo"].as_str());
}
