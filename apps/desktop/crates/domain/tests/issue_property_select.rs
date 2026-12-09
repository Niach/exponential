//! #EXP-2628: replays EVERY case list of `issue-property-select.json` through
//! `domain::issue_property_select`.

use domain::issue_property_select::*;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/issue-property-select.json")).unwrap()
}

fn cases<'a>(f: &'a Value, list: &str) -> &'a Vec<Value> {
    let cases = f[list].as_array().unwrap();
    assert!(!cases.is_empty(), "{list} is empty");
    cases
}

#[test]
fn status_cases() {
    let f = fixture();
    for case in cases(&f, "statusCases") {
        let i = &case["input"];
        let statuses: Vec<PropertySelectStatus> = serde_json::from_value(i["statuses"].clone()).unwrap();
        let got = status_select_props(&statuses, i["value"].as_str(), i["none"].as_bool().unwrap_or(false), i["title"].as_str());
        assert_eq!(got, case["expected"], "{}", case["name"]);
    }
}

#[test]
fn priority_cases() {
    let f = fixture();
    for case in cases(&f, "priorityCases") {
        let i = &case["input"];
        assert_eq!(priority_select_props(i["value"].as_str(), i["title"].as_str()), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn estimate_cases() {
    let f = fixture();
    for case in cases(&f, "estimateCases") {
        let i = &case["input"];
        let got = estimate_select_props(i["scale"].as_str().unwrap(), i["value"].as_i64(), i["title"].as_str());
        assert_eq!(got, case["expected"], "{}", case["name"]);
    }
}

#[test]
fn estimate_change_cases() {
    let f = fixture();
    for case in cases(&f, "estimateChangeCases") {
        let value = case["value"].as_str().unwrap();
        assert_eq!(estimate_select_change(value), case["expected"].as_i64(), "{value}");
    }
}
