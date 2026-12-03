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
