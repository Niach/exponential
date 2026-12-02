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
fn text_cue_cases() {
    let f = fixture();
    for case in cases(&f, "textCueCases") {
        assert_eq!(json!(scope_text_cues(case["input"].as_str().unwrap())), case["expected"], "{}", case["name"]);
    }
    assert_eq!(scope_text_cues("ä#EXP-1 ü/issues/EXP-2ö").issue_refs, ["EXP-1", "EXP-2"], "never splits a character");
}

#[test]
fn repository_cue_cases() {
    let f = fixture();
    let repositories: Vec<ScopeRepository> = serde_json::from_value(f["world"]["repositories"].clone()).unwrap();
    for case in cases(&f, "repositoryCueCases") {
        let device: Vec<String> = serde_json::from_value(case["input"]["deviceRepositories"].clone()).unwrap();
        let got = scope_repository_cue(case["input"]["picked"].as_str(), &device, &repositories);
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn follow_cases() {
    let f = fixture();
    for case in cases(&f, "followCases") {
        let scope = |key: &str| -> ScopeDefault { serde_json::from_value(case["input"][key].clone()).unwrap() };
        let (next, flash) = scope_follow(&scope("opened"), &scope("held"), &scope("fresh"), case["input"]["picked"].as_bool().unwrap());
        assert_eq!(json!({ "scope": next, "flash": flash }), case["expected"], "{}", case["name"]);
    }
}

fn world_teams(f: &Value) -> Vec<ScopeTeam> {
    serde_json::from_value(f["world"]["teams"].clone()).unwrap()
}

fn team_ids(input: &Value) -> Option<Vec<String>> {
    serde_json::from_value(input["teamIds"].clone()).unwrap()
}

#[test]
fn multi_toggle_cases() {
    let f = fixture();
    let teams = world_teams(&f);
    for case in cases(&f["multiPick"], "toggleCases") {
        let input = &case["input"];
        let got = scope_multi_toggle(&teams, team_ids(input).as_deref(), input["toggle"].as_str().unwrap(), input["locked"].as_str());
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn multi_shortcut_cases() {
    let f = fixture();
    let teams = world_teams(&f);
    for case in cases(&f["multiPick"], "shortcutCases") {
        let input = &case["input"];
        let got = scope_multi_shortcuts(&teams, team_ids(input).as_deref(), input["current"].as_str());
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn multi_key_cases() {
    let f = fixture();
    for case in cases(&f["multiPick"], "keyCases") {
        let input = &case["input"];
        let got = scope_multi_key(input["key"].as_str().unwrap(), input["query"].as_str().unwrap());
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn multi_names_cases() {
    let f = fixture();
    let teams = world_teams(&f);
    for case in cases(&f["multiPick"], "namesCases") {
        let got = scope_multi_names(&teams, team_ids(&case["input"]).as_deref());
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

fn device_ids(input: &Value) -> Vec<String> {
    serde_json::from_value(input["teamIds"].clone()).unwrap()
}

/// #EXP-2305 `devicePick`: toggle, shortcuts, label.
#[test]
fn device_toggle_cases() {
    let f = fixture();
    let teams = world_teams(&f);
    for case in cases(&f["devicePick"], "toggleCases") {
        let input = &case["input"];
        let got = scope_device_toggle(&teams, &device_ids(input), input["toggle"].as_str().unwrap());
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn device_shortcut_cases() {
    let f = fixture();
    let teams = world_teams(&f);
    for case in cases(&f["devicePick"], "shortcutCases") {
        let got = scope_device_shortcuts(&teams, &device_ids(&case["input"]));
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn device_label_cases() {
    let f = fixture();
    let teams = world_teams(&f);
    for case in cases(&f["devicePick"], "labelCases") {
        let got = scope_device_label(&teams, &device_ids(&case["input"]));
        assert_eq!(json!(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn constants() {
    let f = fixture();
    assert_eq!(scope_recent_key("acc1", "share"), "scope-recent:v1:acc1:share");
    assert_eq!(SCOPE_PICKER.shortcut.desktop, "secondary-shift-e");
    assert_eq!(SCOPE_PICKER.flash.duration_ms, f["flash"]["durationMs"].as_u64().unwrap());
    assert_eq!(SCOPE_PICKER.recent_max as u64, f["recentMax"].as_u64().unwrap());
    assert_eq!(SCOPE_PICKER.multi_pick.copy.all, f["multiPick"]["copy"]["all"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.multi_pick.copy.only, f["multiPick"]["copy"]["only"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.multi_pick.copy.done, f["multiPick"]["copy"]["done"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.multi_pick.test_ids.all, f["multiPick"]["testIds"]["all"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.multi_pick.test_ids.only, f["multiPick"]["testIds"]["only"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.device_pick.copy.empty, f["devicePick"]["copy"]["empty"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.device_pick.copy.none, f["devicePick"]["copy"]["none"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.device_pick.test_ids.none, f["devicePick"]["testIds"]["none"].as_str().unwrap());
    assert_eq!(SCOPE_PICKER.reason_hints["cue:repo"].as_deref(), f["reasonHints"]["cue:repo"].as_str());
}
