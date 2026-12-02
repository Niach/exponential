//! #VAPP-317: replays every `packages/eengine/fixtures/express-*.json` case
//! through the JSON surface, the way each binding does (the wasm suite in
//! `packages/eengine/src/express-wasm.test.ts`, the Kotlin and Swift suites
//! in `crates/eengine-ffi/tests/`): build the request from the case, compare
//! the answer with `expect`. The same steps in each host, so a divergence
//! is the binding's, not the replayer's.

use std::cell::RefCell;

use eengine_express as ex;
use serde_json::{json, Value as Json};

fn fixture(name: &str) -> Json {
    let path = format!("{}/../../../../packages/eengine/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).expect("fixture parses")
}

fn j(s: String) -> Json {
    serde_json::from_str(&s).unwrap()
}

/// Every key of `expect` matches the answer (`state: "unchanged"` = no state).
fn matches(id: &str, got: &Json, expect: &Json) {
    for (k, want) in expect.as_object().unwrap() {
        if k == "state" && want == "unchanged" {
            assert!(got.get("state").is_none(), "{id}: state changed");
            continue;
        }
        assert_eq!(got.get(k), Some(want), "{id}: {k} (got {got})");
    }
}

/// A case's body: the fixture's `base` with the case's `body` merged in
/// (sections by name; `invariants` appended, `[]` clears them).
fn merged(base: &Json, body: Option<&Json>) -> Json {
    let mut b = base.clone();
    if let Some(body) = body {
        for (k, v) in body.as_object().unwrap() {
            if k == "invariants" {
                let arr = b["invariants"].as_array_mut().unwrap();
                if v.as_array().unwrap().is_empty() {
                    arr.clear();
                } else {
                    arr.extend(v.as_array().unwrap().iter().cloned());
                }
            } else {
                let section = b.as_object_mut().unwrap().entry(k.clone()).or_insert(json!({}));
                for (name, def) in v.as_object().unwrap() {
                    section[name] = def.clone();
                }
            }
        }
    }
    b
}

#[test]
fn package() {
    let f = fixture("express-package.json");
    for c in f["envelopeCases"].as_array().unwrap() {
        let kinds = c.get("hostPortKinds").cloned().unwrap_or(json!(["seq", "app"]));
        let got = j(ex::load(&c["package"].to_string(), &kinds.to_string()).unwrap());
        matches(c["id"].as_str().unwrap(), &got, &c["expect"]);
    }
}

#[test]
fn grammar() {
    let f = fixture("express-grammar.json");
    for c in f["cases"].as_array().unwrap() {
        assert_eq!(j(ex::parse_ir(&c["ir"]["body"].to_string()).unwrap()), json!({"ok": true}), "{}", c["id"]);
    }
}

#[test]
fn values() {
    let f = fixture("express-values.json");
    for c in f["decimalCases"].as_array().unwrap() {
        let got = j(ex::decimal(c["a"].as_str().unwrap(), c["op"].as_str().unwrap(), c["b"].as_str().unwrap()).unwrap());
        let want = match c.get("value") {
            Some(v) => json!({ "value": v }),
            None => json!({ "error": c["error"] }),
        };
        assert_eq!(got, want, "{}", c["id"]);
    }
    for c in f["celCases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let got = j(ex::eval(&json!({ "records": f["shapes"], "expr": c["expr"], "env": c["env"] }).to_string()).unwrap());
        let exp = &c["expect"];
        match exp.get("error") {
            Some(e) => assert_eq!(got, json!({ "error": e }), "{id}"),
            None => {
                assert_eq!(got["value"], exp["value"], "{id}");
                // Types compare without a trailing `?` on either side (a `T?`
                // expectation is met by a `T`; `coalesce` answers a `T?`).
                let (want, have) = (exp["type"].as_str().unwrap(), got["type"].as_str().unwrap());
                assert_eq!(have.strip_suffix('?').unwrap_or(have), want.strip_suffix('?').unwrap_or(want), "{id}: type");
            }
        }
    }
}

#[test]
fn check() {
    let f = fixture("express-check.json");
    let mut n = 0;
    for list in ["typeCases", "totalityCases", "portCases", "labelCases", "syncCases"] {
        for c in f[list].as_array().unwrap() {
            n += 1;
            let mut req = json!({ "body": merged(&f["base"], c.get("body")), "portKinds": f["portKinds"] });
            for k in ["uses", "installed", "grants"] {
                if let Some(v) = c.get(k) {
                    req[k] = v.clone();
                }
            }
            let got = j(ex::check(&req.to_string()).unwrap());
            let mut want = c["expect"].clone();
            for k in ["errors", "refused", "warnings"] {
                if let Some(list) = want.get_mut(k).and_then(Json::as_array_mut) {
                    list.sort_by_key(|d| (d["code"].as_str().unwrap().to_string(), d["path"].as_str().unwrap().to_string()));
                }
            }
            assert_eq!(got, want, "{}", c["id"]);
        }
    }
    assert!(n > 60);
}

/// The host's ports: answers the case's recorded inputs in order.
struct Replay {
    inputs: Vec<Json>,
    next: RefCell<usize>,
}

impl ex::PortHost for Replay {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Json) -> Result<Json, String> {
        let n = *self.next.borrow();
        let i = self.inputs.get(n).unwrap_or_else(|| panic!("no recorded input for {port}.{op}"));
        *self.next.borrow_mut() += 1;
        assert_eq!((i["port"].as_str(), i["op"].as_str(), &i["args"]), (Some(port), Some(op), args), "input");
        match i.get("error") {
            Some(e) => Err(e.as_str().unwrap().into()),
            None => Ok(i["result"].clone()),
        }
    }
}

#[test]
fn actions() {
    let check = fixture("express-check.json");
    let f = fixture("express-actions.json");
    let mut base = check["base"].clone();
    for (k, v) in f["extraPorts"].as_object().unwrap() {
        base["ports"][k] = v.clone();
    }
    for (k, v) in f["extraActions"].as_object().unwrap() {
        base["actions"][k] = v.clone();
    }
    for c in f["cases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let req = json!({
            "package": f["package"], "body": merged(&base, c.get("body")), "portKinds": check["portKinds"],
            "state": c["state"], "invocation": c["invocation"],
        });
        let mut host = Replay { inputs: c.get("inputs").and_then(Json::as_array).cloned().unwrap_or_default(), next: RefCell::new(0) };
        let got = j(ex::run(&req.to_string(), &mut host).unwrap());
        matches(id, &got, &c["expect"]);
        if got["outcome"] == "committed" {
            assert_eq!(*host.next.borrow(), host.inputs.len(), "{id}: every input consumed");
        }
    }
}

#[test]
fn cross_app() {
    let check = fixture("express-check.json");
    let f = fixture("express-actions.json");
    let mut base = check["base"].clone();
    for (k, v) in f["extraPorts"].as_object().unwrap() {
        base["ports"][k] = v.clone();
    }
    for (k, v) in f["extraActions"].as_object().unwrap() {
        base["actions"][k] = v.clone();
    }
    for c in f["crossAppCases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        // An import's `body: "base"` is the action cases' package.
        let mut imports = c["imports"].clone();
        for (_, i) in imports.as_object_mut().unwrap() {
            if i["body"] == "base" {
                i["body"] = base.clone();
            }
        }
        let req = json!({
            "package": c["callerPackage"], "body": f["crossAppBody"], "portKinds": check["portKinds"],
            "state": c["state"], "imports": imports, "invocation": c["invocation"],
        });
        let mut host = Replay { inputs: vec![], next: RefCell::new(0) };
        matches(id, &j(ex::run(&req.to_string(), &mut host).unwrap()), &c["expect"]);
    }
}

#[test]
fn log() {
    let f = fixture("express-log.json");
    assert_eq!(ex::empty_root(), f["emptyRoot"].as_str().unwrap());
    for c in f["cveCases"].as_array().unwrap() {
        assert_eq!(ex::cve_hex(&c["value"].to_string()).unwrap(), c["hex"].as_str().unwrap(), "{}", c["id"]);
    }
    for c in f["rootCases"].as_array().unwrap() {
        assert_eq!(j(ex::root(&c["records"].to_string()).unwrap()), json!({ "leaves": c["leaves"], "root": c["root"] }), "{}", c["id"]);
    }
    for c in f["entryCases"].as_array().unwrap() {
        assert_eq!(ex::entry_hash(&c["entry"].to_string()).unwrap(), c["entry"]["hash"].as_str().unwrap(), "{}", c["id"]);
    }
}

#[test]
fn malformed_requests_are_errors() {
    assert!(ex::check("{").is_err());
    assert!(ex::check("{}").is_err());
    assert!(ex::decimal("1", "%", "2").is_err());
    let mut host = Replay { inputs: vec![], next: RefCell::new(0) };
    assert!(ex::run(r#"{"package":"p","body":{},"state":{},"invocation":{"action":"a","origin":"nope","now":"x","rand":"","device":"d"}}"#, &mut host).is_err());
}
