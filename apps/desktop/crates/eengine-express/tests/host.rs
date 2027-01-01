//! #VAPP-324: replays EVERY case of `packages/eengine/fixtures/express-host.json`
//! through `eengine_express::host` (the Rust twin of `@exp/eengine/express-host`):
//! the answer equals `expect`.

use eengine_express::host;
use serde_json::{json, Value as Json};

fn fixture() -> Json {
    let path = format!("{}/../../../../packages/eengine/fixtures/express-host.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

fn cases<'a>(f: &'a Json, key: &str) -> &'a Vec<Json> {
    let c = f[key].as_array().unwrap();
    assert!(!c.is_empty(), "{key}: no cases");
    c
}

#[test]
fn view_cases() {
    let f = fixture();
    for c in cases(&f, "viewCases") {
        let got: Json = serde_json::from_str(&host::view_json(&c["envelope"].to_string()).unwrap()).unwrap();
        assert_eq!(got, c["expect"], "{}", c["id"]);
    }
}

#[test]
fn state_cases() {
    let f = fixture();
    for c in cases(&f, "stateCases") {
        let req = json!({ "body": f["body"], "rows": c["rows"] });
        let got: Json = serde_json::from_str(&host::state_json(&req.to_string()).unwrap()).unwrap();
        assert_eq!(got, c["expect"], "{}", c["id"]);
    }
}

#[test]
fn change_cases() {
    let f = fixture();
    for c in cases(&f, "changeCases") {
        let req = json!({ "app": f["app"], "body": f["body"], "rows": c["rows"], "post": c["post"] });
        let got: Json = serde_json::from_str(&host::changes_json(&req.to_string()).unwrap()).unwrap();
        assert_eq!(got, c["expect"], "{}", c["id"]);
    }
}

#[test]
fn dec_cases() {
    let f = fixture();
    for c in cases(&f, "decCases") {
        assert_eq!(host::dec_text(c["number"].as_f64().unwrap()), c["expect"].as_str().unwrap(), "{}", c["number"]);
    }
}

#[test]
fn stored_kind_cases() {
    let f = fixture();
    for c in cases(&f, "storedKindCases") {
        let stored: Vec<String> = c["stored"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect();
        assert_eq!(host::stored_kind(c["kind"].as_str().unwrap(), &stored), c["expect"].as_str().unwrap());
    }
}

#[test]
fn every_fixture_section_is_replayed() {
    let f = fixture();
    let mut keys: Vec<&String> = f.as_object().unwrap().keys().collect();
    keys.sort();
    // #VAPP-340's port and screen-call sections (`functionCases`,
    // `outboxCases`, `portBody`, `portCallCases`, `portEnvelope`,
    // `screenBody`, `screenCallCases`, `servedKinds`) replay in crate eengine
    // (`tests/express_ports.rs`), `seqRefused` in crate ui (`app_express`).
    assert_eq!(keys, ["$comment", "app", "argsCases", "body", "changeCases", "decCases", "functionCases", "outboxCases", "portBody", "portCallCases", "portEnvelope", "screenBody", "screenCallCases", "screenCases", "seqRefused", "servedKinds", "stateCases", "storedKindCases", "viewCases"]);
}

#[test]
fn kind_names_and_dates() {
    assert_eq!(host::kind_name7("time_entry"), "TimeEntry");
    assert_eq!(host::kind_name7("TimeEntry"), "TimeEntry");
    assert_eq!(host::kind_name7("entry"), "Entry");
    // Offsets and fractions as Date.parse reads them.
    let req = json!({
        "body": { "records": { "E": { "fields": { "at": { "type": "DateTime" }, "d": { "type": "Dec" } } } } },
        "rows": [{ "id": "x", "kind": "e", "data": { "at": "2026-11-12T10:30:00.1234+01:30", "d": -0.0 } }]
    });
    assert_eq!(host::state(&req).unwrap(), json!({ "E": [{ "id": "x", "at": "2026-11-12T09:00:00.123Z", "d": "0" }] }));
    // Dec text back to a number: integral → an integer, like JSON.stringify(Number(t)).
    let req = json!({
        "app": "a", "body": req["body"], "rows": [],
        "post": { "E": [{ "id": "00000000000000000000000000000001", "at": null, "d": "12.50" }] }
    });
    assert_eq!(
        host::changes(&req).unwrap(),
        json!({ "changes": [{ "op": "insert", "kind": "E", "id": "00000000-0000-0000-0000-000000000001", "data": { "d": 12.5 } }] })
    );
}

#[test]
fn args_cases() {
    let f = fixture();
    for c in cases(&f, "argsCases") {
        let req = json!({ "body": f["body"], "action": c["action"], "args": c["args"], "inputs": c.get("inputs").cloned().unwrap_or(Json::Null), "rows": c.get("rows").cloned().unwrap_or(Json::Null) });
        let got: Json = serde_json::from_str(&host::args_json(&req.to_string()).unwrap()).unwrap();
        assert_eq!(got, c["expect"], "{}", c["id"]);
    }
}

/// #VAPP-337: `screenForms: true` = each outbox entry carries `screenArgs`
/// (Dec a JSON number, Ref the stored uuid); without it the answer is as before.
#[test]
fn screen_cases() {
    struct NoPorts;
    impl eengine_express::PortHost for NoPorts {
        fn call(&mut self, _package: &str, _port: &str, _op: &str, _args: &Json) -> Result<Json, String> {
            Err("unavailable".into())
        }
    }
    let f = fixture();
    for c in cases(&f, "screenCases") {
        let id = c["id"].as_str().unwrap();
        let invocation = json!({ "action": c["action"], "args": c["args"], "origin": "gesture", "now": "2026-12-03T09:00:00.000Z", "rand": "0".repeat(64), "device": "d" });
        for screen in [true, false] {
            let req = json!({ "package": "p", "body": f["body"], "state": c["state"], "invocation": invocation, "screenForms": screen });
            let got: Json = serde_json::from_str(&eengine_express::run(&req.to_string(), &mut NoPorts).unwrap()).unwrap();
            assert_eq!(got["outcome"], "committed", "{id}: {got}");
            let outbox: Vec<Json> = got["outbox"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    let mut e = e.clone();
                    e.as_object_mut().unwrap().remove("key");
                    e
                })
                .collect();
            let want: Vec<Json> = c["expect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    let mut e = e.clone();
                    if !screen {
                        e.as_object_mut().unwrap().remove("screenArgs");
                    }
                    e
                })
                .collect();
            assert_eq!(outbox, want, "{id} (screenForms {screen})");
        }
    }
}
