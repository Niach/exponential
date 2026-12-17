//! Shared by the tests: envelopes from a body and scripts, signing with the
//! public test key of express-sign.json (RFC 8032's first vector), the
//! worker binary.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use eengine_provider::{load, LoadOptions, Provider, Runner};
use eui_core::host::package7::{asset_entry, base64url_encode, envelope_digest, envelope_hash};
use serde_json::{json, Value};

/// The worker process cargo built for these tests.
pub fn worker() -> Runner {
    // A test is its own host (macOS refuses without a hook).
    eengine_provider::spawn_policy::install(|_, _| Ok(()));
    Runner::process(env!("CARGO_BIN_EXE_eengine-provider-worker"))
}

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

/// An unsigned envelope over `body` whose assets are `assets` (path -> text).
pub fn envelope(id: &str, body: Value, assets: &BTreeMap<String, String>) -> Value {
    let entries: Vec<Value> = assets.iter().map(|(p, t)| asset_entry(p, if p.ends_with(".json") { "application/json" } else { "text/plain" }, t.as_bytes())).collect();
    json!({ "format": "exponential-app", "version": 7, "kind": "provider", "id": id, "packageVersion": "1.0.0", "engine": 1, "name": "Test", "assets": entries, "body": body })
}

/// Load an envelope over in-memory assets, unsigned allowed.
pub fn load_mem(env: &Value, assets: &BTreeMap<String, String>) -> Result<Provider, eengine_provider::Refusal> {
    load(env, &|p: &str| assets.get(p).map(|t| t.clone().into_bytes()), LoadOptions { allow_unsigned: true })
}

/// `env` signed with the test seed.
pub fn sign(env: &Value) -> Value {
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(repo().join("packages/eengine/fixtures/express-sign.json")).unwrap()).unwrap();
    let hex = fixture["key"]["seed"].as_str().unwrap();
    let seed: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect();
    let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let mut e = env.clone();
    let o = e.as_object_mut().unwrap();
    o.remove("hash");
    o.remove("signature");
    let digest = envelope_digest(&e);
    let hash = envelope_hash(&e);
    use ring::signature::KeyPair;
    let o = e.as_object_mut().unwrap();
    o.insert("hash".into(), Value::String(hash));
    o.insert("signature".into(), json!({ "alg": "ed25519", "key": base64url_encode(pair.public_key().as_ref()), "sig": base64url_encode(pair.sign(&digest).as_ref()) }));
    e
}

/// RFC 7396: `patch` merged into `target` (null deletes).
pub fn merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(p) = patch {
        if !target.is_object() {
            *target = json!({});
        }
        let t = target.as_object_mut().unwrap();
        for (k, v) in p {
            if v.is_null() {
                t.remove(k);
            } else {
                merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    } else {
        *target = patch.clone();
    }
}
