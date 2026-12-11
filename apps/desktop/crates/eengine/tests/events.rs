//! #VAPP-347: replays every section of `packages/eengine/fixtures/express-events.json`
//! through `eengine::events` (the Rust twin of `@exp/eengine/express-events`),
//! each case twice: the function, and the JSON entry eengine-ffi wraps.

use eengine::events::{self, express_events};
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/express-events.json")).unwrap()
}

fn cases(f: &Value, key: &str) -> Vec<Value> {
    let cases = f[key].as_array().unwrap_or_else(|| panic!("{key} is a list")).clone();
    assert!(!cases.is_empty(), "{key} is empty");
    cases
}

fn entry(request: Value) -> Value {
    express_events(&request).unwrap_or_else(|e| panic!("{request}: {e}"))
}

#[test]
fn limits() {
    let f = fixture();
    assert_eq!(events::events_limits(), f["limits"]);
    assert_eq!(entry(json!({ "fn": "limits" })), f["limits"]);
}

#[test]
fn name_cases() {
    let f = fixture();
    for c in cases(&f, "nameCases") {
        let a: Vec<&str> = c["args"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        let fname = c["fn"].as_str().unwrap();
        let (got, request) = match fname {
            "appEventName" => (events::app_event_name(a[0], a[1]), json!({ "fn": "names", "slug": a[0], "name": a[1] })),
            "recordEventName" => (events::record_event_name(a[0], a[1]), json!({ "fn": "names", "slug": a[0], "op": a[1] })),
            "hookEventName" => (events::hook_event_name(a[0], a[1]), json!({ "fn": "names", "slug": a[0], "hook": a[1] })),
            "runOrigin" => (events::run_origin(a[0]), json!({ "fn": "names", "appId": a[0] })),
            other => panic!("unknown name fn {other}"),
        };
        assert_eq!(json!(got), c["expect"], "{fname}");
        assert_eq!(entry(request)[fname], c["expect"], "{fname} (entry)");
    }
}

#[test]
fn declare_cases() {
    let f = fixture();
    for c in cases(&f, "declareCases") {
        assert_eq!(events::event_decls(&c["body"]), c["expect"], "{}", c["id"]);
        assert_eq!(entry(json!({ "fn": "decls", "body": c["body"] })), c["expect"], "{} (entry)", c["id"]);
    }
}

#[test]
fn emit_cases() {
    let f = fixture();
    for c in cases(&f, "emitCases") {
        let (slug, name) = (c["slug"].as_str().unwrap(), c["emit"]["name"].as_str().unwrap());
        assert_eq!(events::emit_name(slug, &c["body"], name, &c["emit"]["payload"]), c["expect"], "{}", c["id"]);
        let request = json!({ "fn": "emit", "slug": slug, "body": c["body"], "name": name, "payload": c["emit"]["payload"] });
        assert_eq!(entry(request), c["expect"], "{} (entry)", c["id"]);
    }
}

#[test]
fn descriptor_cases() {
    let f = fixture();
    for c in cases(&f, "descriptorCases") {
        let slug = c["slug"].as_str().unwrap();
        assert_eq!(events::app_event_descriptors(slug, &c["body"]), c["expect"], "{}", c["id"]);
        assert_eq!(entry(json!({ "fn": "descriptors", "slug": slug, "body": c["body"] })), c["expect"], "{} (entry)", c["id"]);
    }
}

#[test]
fn pattern_cases() {
    let f = fixture();
    for c in cases(&f, "patternCases") {
        let (p, n, s) = (c["pattern"].as_str().unwrap(), c["name"].as_str().unwrap(), c["slug"].as_str().unwrap());
        assert_eq!(json!(events::pattern_matches(p, n, s)), c["expect"], "{p} ~ {n}");
        assert_eq!(entry(json!({ "fn": "pattern", "pattern": p, "name": n, "slug": s })), json!({ "matches": c["expect"] }), "{p} ~ {n} (entry)");
    }
}

#[test]
fn match_cases() {
    let f = fixture();
    for c in cases(&f, "matchCases") {
        let slug = c["slug"].as_str().unwrap();
        assert_eq!(Value::Array(events::match_handlers(slug, &c["body"], &c["event"], &c["params"])), c["expect"], "{}", c["id"]);
        let request = json!({ "fn": "match", "app": { "slug": slug }, "body": c["body"], "event": c["event"], "params": c["params"] });
        assert_eq!(entry(request), c["expect"], "{} (entry)", c["id"]);
    }
}

#[test]
fn replay_cases() {
    let f = fixture();
    for c in cases(&f, "replayCases") {
        let slug = c["slug"].as_str().unwrap();
        let evs = c["events"].as_array().unwrap();
        assert_eq!(events::replay_handlers(slug, &c["body"], &c["cursor"], evs), c["expect"], "{}", c["id"]);
        let request = json!({ "fn": "replay", "app": { "slug": slug }, "body": c["body"], "cursor": c["cursor"], "events": c["events"] });
        assert_eq!(entry(request), c["expect"], "{} (entry)", c["id"]);
    }
}

#[test]
fn unknown_fn_is_an_error() {
    assert!(express_events(&json!({ "fn": "nope" })).is_err());
    assert!(express_events(&json!({})).is_err());
}
