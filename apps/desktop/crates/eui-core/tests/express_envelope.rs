//! VAPP-315: the format 7 envelope (`packages/eengine/fixtures/express-package.json`
//! `envelopeCases`), its bytes (`express-sign.json`) and the 6 → 7 converter
//! (`express-convert.json`), replayed by the Rust core exactly as the TS
//! reference (`packages/eengine/src/express-package.test.ts`) does.

use std::path::PathBuf;

use ed25519_dalek::{Signature, VerifyingKey};
use eui_core::host::convert::{convert_package6, CAPABILITY_PORT_KINDS, CAPABILITY_SCOPE_TOOLS, CAPABILITY_UNMAPPED};
use eui_core::host::package7::{
    asset_entry, base64url_decode, base64url_encode, check_package_envelope, check_uses, envelope_hash, envelope_hashed_bytes, format7_schema, verify_envelope, Refusal, BUILTIN_PORT_KINDS, ENGINE_VERSION, PACKAGE_HASH_DOMAIN, PACKAGE_HASH_PATTERN, PACKAGE_ID_PATTERN,
};
use serde_json::{json, Value};

fn eengine_fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/eengine/fixtures").join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap()
}

fn ed25519(key: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    let (Ok(key), Ok(sig)) = (<[u8; 32]>::try_from(key), <[u8; 64]>::try_from(sig)) else { return false };
    VerifyingKey::from_bytes(&key).is_ok_and(|k| k.verify_strict(msg, &Signature::from_bytes(&sig)).is_ok())
}

fn refusal_json(r: Result<(), Refusal>) -> Value {
    match r {
        Ok(()) => json!({ "ok": true }),
        Err(r) => r.to_json(),
    }
}

#[test]
fn the_schema_copy_is_the_fixtures() {
    let pkg = eengine_fixture("express-package.json");
    assert_eq!(format7_schema(), &pkg["schema"]);
    assert_eq!(pkg["idPattern"], PACKAGE_ID_PATTERN);
    assert_eq!(pkg["hashPattern"], PACKAGE_HASH_PATTERN);
    assert_eq!(pkg["builtinPortKinds"], json!(BUILTIN_PORT_KINDS));
}

#[test]
fn every_envelope_case_equals_the_reference() {
    let pkg = eengine_fixture("express-package.json");
    let mut failed = vec![];
    for c in pkg["envelopeCases"].as_array().unwrap() {
        let kinds: Option<Vec<String>> = c.get("hostPortKinds").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect());
        let got = refusal_json(check_package_envelope(&c["package"], kinds.as_deref(), ENGINE_VERSION));
        if got != c["expect"] {
            failed.push(format!("{}: {got} != {}", c["id"], c["expect"]));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn every_sign_case_equals_the_reference() {
    let f = eengine_fixture("express-sign.json");
    for c in f["blake3Cases"].as_array().unwrap() {
        let bytes: Vec<u8> = match c.get("text").and_then(Value::as_str) {
            Some(t) => t.as_bytes().to_vec(),
            None => (0..c["length"].as_u64().unwrap()).map(|i| (i % 251) as u8).collect(),
        };
        assert_eq!(blake3::hash(&bytes).to_hex().as_str(), c["expect"].as_str().unwrap(), "{}", c["id"]);
    }
    for c in f["signCases"].as_array().unwrap() {
        let e = &c["expect"];
        let assets: Vec<Value> = c["assets"].as_array().unwrap().iter().map(|a| asset_entry(a["path"].as_str().unwrap(), a["mime"].as_str().unwrap(), a["text"].as_str().unwrap().as_bytes())).collect();
        assert_eq!(Value::Array(assets.clone()), e["assets"], "{}", c["id"]);
        let mut env = c["envelope"].clone();
        if !assets.is_empty() {
            env["assets"] = Value::Array(assets);
        }
        let hashed = String::from_utf8(envelope_hashed_bytes(&env)).unwrap();
        assert_eq!(&hashed[PACKAGE_HASH_DOMAIN.len()..], e["jcs"].as_str().unwrap(), "{}", c["id"]);
        assert_eq!(envelope_hash(&env), e["hash"].as_str().unwrap(), "{}", c["id"]);
        // The signature verifies over the 32 hash bytes.
        let digest = eui_core::host::package7::envelope_digest(&env);
        let key = base64url_decode(e["signature"]["key"].as_str().unwrap()).unwrap();
        let sig = base64url_decode(e["signature"]["sig"].as_str().unwrap()).unwrap();
        assert!(ed25519(&key, &digest, &sig), "{}", c["id"]);
        assert_eq!(base64url_encode(&key), e["signature"]["key"].as_str().unwrap());
    }
    let mut failed = vec![];
    for c in f["verifyCases"].as_array().unwrap() {
        let texts = c.get("assets").cloned();
        let bytes_of = |path: &str| -> Option<Vec<u8>> { texts.as_ref()?.get(path)?.as_str().map(|t| t.as_bytes().to_vec()) };
        let assets: Option<&dyn Fn(&str) -> Option<Vec<u8>>> = if texts.is_some() { Some(&bytes_of) } else { None };
        let got = verify_envelope(&c["envelope"], assets, c.get("allowUnsigned") == Some(&Value::Bool(true)), &ed25519).to_json();
        if got != c["expect"] {
            failed.push(format!("{}: {got} != {}", c["id"], c["expect"]));
        }
    }
    for c in f["usesCases"].as_array().unwrap() {
        let got = refusal_json(check_uses(c["uses"].as_array().unwrap(), c["installed"].as_array().unwrap()));
        if got != c["expect"] {
            failed.push(format!("{}: {got} != {}", c["id"], c["expect"]));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn every_convert_case_equals_the_reference() {
    let f = eengine_fixture("express-convert.json");
    let mut failed = vec![];
    for c in f["cases"].as_array().unwrap() {
        let got = convert_package6(&c["input"]);
        if got != c["expect"] {
            failed.push(format!("{}:\n  got    {got}\n  expect {}", c["id"], c["expect"]));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_committed_format7_samples_are_the_converters_output() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../samples/apps");
    for id in ["crm", "leave-planner", "photobook", "standup", "time-tracker"] {
        let file: Value = serde_json::from_str(&std::fs::read_to_string(root.join(format!("{id}.app.json"))).unwrap()).unwrap();
        let converted = convert_package6(&json!({ "file": file }));
        let mut committed: Value = serde_json::from_str(&std::fs::read_to_string(root.join("v7").join(id).join("package.json")).unwrap()).unwrap();
        let assets = converted["assets"].as_object().unwrap().clone();
        let bytes_of = |path: &str| -> Option<Vec<u8>> { std::fs::read(root.join("v7").join(id).join(path)).ok() };
        assert!(matches!(verify_envelope(&committed, Some(&bytes_of), false, &ed25519), eui_core::host::package7::Verification::Valid { .. }), "{id}");
        let m = committed.as_object_mut().unwrap();
        m.shift_remove("hash");
        m.shift_remove("signature");
        assert_eq!(committed, converted["envelope"], "{id}");
        for (path, text) in assets {
            assert_eq!(std::fs::read_to_string(root.join("v7").join(id).join(&path)).unwrap(), text.as_str().unwrap());
        }
    }
}

#[test]
fn the_capability_tables_are_the_fixtures() {
    let caps = eengine_fixture("capabilities.json");
    let mut scopes = serde_json::Map::new();
    for cap in caps["capabilities"].as_array().unwrap() {
        for s in cap["scopes"].as_array().unwrap() {
            scopes.insert(s["id"].as_str().unwrap().into(), s["tools"].clone());
        }
        let name = cap["name"].as_str().unwrap();
        assert!(CAPABILITY_PORT_KINDS.iter().any(|(k, _)| *k == name) || CAPABILITY_UNMAPPED.iter().any(|(k, _)| *k == name), "{name}");
    }
    let ours: serde_json::Map<String, Value> = CAPABILITY_SCOPE_TOOLS.iter().map(|(k, v)| ((*k).into(), json!(v))).collect();
    assert_eq!(Value::Object(ours), Value::Object(scopes));
    let ports = eengine_fixture("ports.json");
    if let Some(mapped) = ports.get("capabilityPorts") {
        let kinds: serde_json::Map<String, Value> = CAPABILITY_PORT_KINDS.iter().map(|(k, v)| ((*k).into(), json!(v))).collect();
        assert_eq!(mapped["kinds"], Value::Object(kinds));
        let unmapped: serde_json::Map<String, Value> = CAPABILITY_UNMAPPED.iter().map(|(k, v)| ((*k).into(), json!(v))).collect();
        assert_eq!(mapped["unmapped"], Value::Object(unmapped));
    }
}
