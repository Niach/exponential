//! #VAPP-340: replays `packages/eengine/fixtures/express-host.json`'s
//! `portCallCases` and `outboxCases` through `eengine::express_ports` (the
//! Rust twin of `@exp/eengine/express-host`'s `hostPortCall` / `hostOutbox`).

use eengine::express_ports;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/express-host.json")).unwrap()
}

#[test]
fn port_call_cases() {
    let f = fixture();
    let cases = f["portCallCases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let req = json!({ "body": f["portBody"], "port": c["port"], "op": c["op"], "args": c["args"] });
        assert_eq!(express_ports::port_call_json(&req), c["expect"], "{}", c["id"]);
    }
}

#[test]
fn outbox_cases() {
    let f = fixture();
    let cases = f["outboxCases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let req = json!({ "body": f["portBody"], "outbox": c["outbox"] });
        assert_eq!(express_ports::outbox_json(&req), c["expect"], "{}", c["id"]);
    }
}

#[test]
fn served_kinds() {
    let mut served: Vec<&str> = express_ports::SERVED_KINDS.to_vec();
    served.sort();
    assert_eq!(json!(served), fixture()["servedKinds"]);
}

#[test]
fn function_cases() {
    let f = fixture();
    for c in f["functionCases"].as_array().unwrap() {
        assert_eq!(json!(express_ports::host_functions(&c["body"], &[])), c["expect"], "{}", c["id"]);
    }
}

#[test]
fn screen_call_cases() {
    let f = fixture();
    for c in f["screenCallCases"].as_array().unwrap() {
        let got: Vec<Value> = express_ports::screen_calls(&c["body"], &[]).into_iter().map(|(name, served)| json!({ "name": name, "served": served })).collect();
        assert_eq!(json!(got), c["expect"], "{}", c["id"]);
    }
}

fn device_fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/device-ports.json")).unwrap()
}

/// #AOS-3: device-ports.json `portKinds` is what the capabilities' tools generate.
#[test]
fn device_port_kinds_are_the_tools() {
    let f = device_fixture();
    let kinds = f["portKinds"].as_object().unwrap();
    assert_eq!(kinds.len(), 8);
    for (kind, spec) in kinds {
        let generated = eengine::ports::capability::capability_spec(kind.strip_prefix("device.").unwrap()).unwrap();
        assert_eq!(&generated.kind_json(), spec, "{kind}");
    }
}

#[test]
fn device_cancel_cases() {
    for c in device_fixture()["cancelCases"].as_array().unwrap() {
        assert_eq!(json!(express_ports::cancelled(c["function"].as_str().unwrap(), &c["answer"])), c["expect"], "{c}");
    }
}

#[test]
fn device_call_cases() {
    let f = device_fixture();
    for c in f["callCases"].as_array().unwrap() {
        let req = json!({ "body": f["body"], "devices": f["served"], "port": c["port"], "op": c["op"], "args": c["args"] });
        assert_eq!(express_ports::port_call_json(&req), c["expect"], "{}", c["id"]);
    }
    for c in f["outboxCases"].as_array().unwrap() {
        let req = json!({ "body": f["body"], "devices": f["served"], "outbox": c["outbox"] });
        assert_eq!(express_ports::outbox_json(&req), c["expect"], "{}", c["id"]);
    }
    for c in f["functionCases"].as_array().unwrap() {
        let served: Vec<String> = serde_json::from_value(c["served"].clone()).unwrap();
        assert_eq!(json!(express_ports::host_functions(&f["body"], &served)), c["expect"], "{}", c["id"]);
    }
}
