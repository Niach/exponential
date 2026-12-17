//! packages/eengine/fixtures/express-provider.json, case by case: the body
//! of a `provider` package and its refusals, through the loader.

mod common;

use std::collections::BTreeMap;

use common::{envelope, load_mem, merge_patch};
use eengine_provider::conformance::run_tests;
use eengine_provider::host::Ports;
use eengine_provider::{ActClass, DestinationKind, Grants, Instance, Op, Runner, PROVIDER_FIXTURE};
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(PROVIDER_FIXTURE).unwrap()
}

fn case_package(fx: &Value, case: &Value) -> (Value, BTreeMap<String, String>) {
    let base = &fx["base"];
    let mut body = base["body"].clone();
    if let Some(p) = case.get("patch") {
        merge_patch(&mut body, p);
    }
    let mut assets: BTreeMap<String, String> = base["assets"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
    if let Some(s) = case["script"].as_str() {
        assets.insert(base["body"]["entry"].as_str().unwrap().into(), s.into());
    }
    let declared: BTreeMap<String, String> = match case["declaredAssets"].as_array() {
        Some(paths) => paths.iter().map(|p| p.as_str().unwrap()).map(|p| (p.to_string(), assets[p].clone())).collect(),
        None => assets.clone(),
    };
    let mut env = envelope(base["id"].as_str().unwrap(), body, &declared);
    for (k, v) in case["envelope"].as_object().into_iter().flatten() {
        env[k] = v.clone();
    }
    (env, assets)
}

/// An op as the cases' `acts` write it.
fn act_json(op: &Op) -> Value {
    match &op.destination {
        Some(d) => {
            let mut to = json!({ "kind": d.kind.name() });
            if let Some(p) = &d.param {
                to["param"] = json!(p);
            }
            json!({ "actClass": op.act.map(ActClass::name), "destination": to })
        }
        None => json!({ "argumentsLeaveDevice": op.arguments_leave_device }),
    }
}

/// #EXP-2791: the crate's closed lists are the fixture's, and the schema's.
#[test]
fn the_act_lists_are_the_fixtures() {
    let fx = fixture();
    let classes: Vec<&str> = ActClass::ALL.iter().map(|c| c.name()).collect();
    assert_eq!(json!(classes), fx["acts"]["classes"]);
    let kinds: Vec<&str> = DestinationKind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(json!(kinds), fx["acts"]["destinationKinds"]);
    let op = &fx["schema"]["properties"]["interface"]["properties"]["ops"]["additionalProperties"]["properties"];
    assert_eq!(op["actClass"]["enum"], fx["acts"]["classes"]);
}

#[test]
fn every_case() {
    let fx = fixture();
    let codes: Vec<&str> = fx["codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    let mut failures = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for case in fx["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let (env, assets) = case_package(&fx, case);
        let want = &case["expect"];
        let got = load_mem(&env, &assets);
        match (&got, want.get("refused")) {
            (Err(r), Some(_)) => {
                seen.insert(r.code.clone());
                if r.to_json() != *want {
                    failures.push(format!("{id}: expected {want}, got {}", r.to_json()));
                }
            }
            (Ok(p), None) => {
                if let Some(ops) = want.get("ops") {
                    let got: serde_json::Map<String, Value> = p.spec.ops.values().map(|o| (o.name.clone(), json!({ "class": o.class.name(), "source": o.source }))).collect();
                    if Value::Object(got.clone()) != *ops {
                        failures.push(format!("{id}: ops {}", Value::Object(got)));
                    }
                }
                if let Some(acts) = want.get("acts") {
                    let got: serde_json::Map<String, Value> = p.spec.ops.values().map(|o| (o.name.clone(), act_json(o))).collect();
                    if Value::Object(got.clone()) != *acts {
                        failures.push(format!("{id}: acts {}", Value::Object(got)));
                    }
                }
                if let Some(consent) = want.get("consent") {
                    if Value::Array(p.spec.consent()) != *consent {
                        failures.push(format!("{id}: consent {}", Value::Array(p.spec.consent())));
                    }
                }
            }
            (Err(r), None) => failures.push(format!("{id}: refused {r}")),
            (Ok(_), Some(_)) => failures.push(format!("{id}: loaded, expected {want}")),
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    for code in codes {
        assert!(seen.contains(code), "no case refuses {code}");
    }
}

/// `grantCases`: an instance starts only with every declared port granted.
#[test]
fn every_grant_case() {
    let fx = fixture();
    let (env, assets) = case_package(&fx, &json!({}));
    let p = load_mem(&env, &assets).unwrap();
    for case in fx["grantCases"].as_array().unwrap() {
        let mut grants = Grants::all(&p);
        for port in case["refuse"].as_array().unwrap() {
            grants.ports.remove(port.as_str().unwrap());
        }
        let got = match Instance::new(p.clone(), grants, Ports::default(), Runner::InProcess) {
            Ok(_) => json!({ "ok": true }),
            Err(r) => r.to_json(),
        };
        assert_eq!(got, case["expect"], "{}", case["id"]);
    }
    let codes: Vec<&Value> = fx["grantCases"].as_array().unwrap().iter().filter_map(|c| c["expect"].get("refused")).collect();
    for code in fx["grantCodes"].as_array().unwrap() {
        assert!(codes.contains(&code), "no grant case refuses {code}");
    }
}

/// The base package's own recorded test passes (in process).
#[test]
fn the_base_package_passes_its_recorded_test() {
    let fx = fixture();
    let (env, assets) = case_package(&fx, &json!({}));
    let p = load_mem(&env, &assets).unwrap();
    let reports = run_tests(&p, &Runner::InProcess);
    assert_eq!(reports.len(), 1);
    assert!(reports.iter().all(|r| r.pass), "{reports:#?}");
}

/// The pure engine refuses the kind, like every SDK reader
/// (express-package.json `provider-not-run-by-the-engine`).
#[test]
fn the_pure_engine_refuses_a_provider() {
    let fx = fixture();
    let (env, _) = case_package(&fx, &json!({}));
    let kinds = std::collections::BTreeSet::from(["seq".to_string(), "app".to_string()]);
    let r = eengine_core::envelope::load(&env, &kinds).map(|_| ()).unwrap_err();
    assert_eq!(r.code, "kindNotLoadable");
    let r = eui_core::host::package7::check_package_envelope(&env, None, 1).unwrap_err();
    assert_eq!(r.code, "kindNotLoadable");
}
