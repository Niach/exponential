//! VAPP-315 (epic VAPP-310, docs/spec/apps.md Part I A3): THE FORMAT 7
//! PACKAGE ENVELOPE. Mirrors `packages/exponential-ui/src/host/envelope.ts`:
//! the load refusals in the spec's order
//! (`packages/eengine/fixtures/express-package.json` `envelopeCases`), the
//! content address (`hash` = blake3 over "exp.package.v1" + RFC 8785 JCS of
//! the envelope without `hash` and `signature`), assets covered by their own
//! blake3 entries, `uses` pinned by hash, and Ed25519 over the 32 hash bytes
//! (`express-sign.json`). The curve stays the host's: [`verify_envelope`]
//! takes the host's Ed25519 verifier, like the package file's signature.

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::signature::canonical_json;

pub const ENVELOPE_FORMAT: &str = "exponential-app";
pub const ENVELOPE_VERSION: u64 = 7;
/// The engine (stdlib + semantics) this host runs.
pub const ENGINE_VERSION: u64 = 1;
pub const PACKAGE_HASH_DOMAIN: &str = "exp.package.v1";
pub const PACKAGE_ID_PATTERN: &str = "^[a-z][a-z0-9-]{0,63}$";
pub const PACKAGE_HASH_PATTERN: &str = "^blake3:[0-9a-f]{64}$";
/// `(kind, loadable)`: `component` is reserved, refused `kindNotLoadable`;
/// a `provider` (EXP-2784) runs only in a provider runtime, which names it in
/// [`check_package_envelope_for`].
pub const PACKAGE_KINDS: &[(&str, bool)] = &[("app", true), ("catalog", true), ("component", false), ("provider", false)];
/// The port kinds every engine 1 host has.
pub const BUILTIN_PORT_KINDS: &[&str] = &["seq", "app", "ui"];
const SEMVER: &str = "^(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$";

/// The IR schema (a copy of express-package.json `schema`, drift-gated).
pub fn format7_schema() -> &'static Value {
    static SCHEMA: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    SCHEMA.get_or_init(|| serde_json::from_str(include_str!("format7_schema.json")).expect("format7_schema.json"))
}

/// A refusal: `code` and an optional `detail`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub detail: Option<String>,
}

impl Refusal {
    fn new(code: &str) -> Self {
        Refusal { code: code.into(), detail: None }
    }
    fn with(code: &str, detail: impl Into<String>) -> Self {
        Refusal { code: code.into(), detail: Some(detail.into()) }
    }
    /// `{refused, detail?}` (the TS answer).
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        if let Some(d) = &self.detail {
            m.insert("detail".into(), Value::String(d.clone()));
        }
        m.insert("refused".into(), Value::String(self.code.clone()));
        Value::Object(m)
    }
}

fn matches(pattern: &str, s: &str) -> bool {
    crate::regex::regex_test(&Value::String(s.to_string()), pattern).unwrap_or(false)
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// A relative asset path: no leading `/`, no `\`, no empty, `.` or `..` segment.
pub fn asset_path_valid(path: &str) -> bool {
    !path.is_empty() && path.chars().count() <= 200 && !path.contains('\\') && path.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

fn is_integer(v: &Value) -> bool {
    v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0)
}

fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "integer" => is_integer(v),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// The JSON pointer of the FIRST place `value` breaks `s` (see envelope.ts
/// `schemaViolation`), or None.
pub fn schema_violation(s: &Value, value: &Value, at: &str) -> Option<String> {
    let s = s.as_object()?;
    crate::deep(|| schema_violation_in(s, value, at))
}

fn schema_violation_in(s: &Map<String, Value>, value: &Value, at: &str) -> Option<String> {
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        let def = &format7_schema()["$defs"][r.trim_start_matches("#/$defs/")];
        if let Some(hit) = schema_violation(def, value, at) {
            return Some(hit);
        }
    }
    if let Some(t) = s.get("type").and_then(Value::as_str) {
        if !type_ok(t, value) {
            return Some(at.into());
        }
    }
    if let Some(c) = s.get("const") {
        if canonical_json(c) != canonical_json(value) {
            return Some(at.into());
        }
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array) {
        let v = canonical_json(value);
        if !e.iter().any(|x| canonical_json(x) == v) {
            return Some(at.into());
        }
    }
    if let Value::String(text) = value {
        let n = text.chars().count() as f64;
        if s.get("pattern").and_then(Value::as_str).is_some_and(|p| !matches(p, text))
            || s.get("minLength").and_then(Value::as_f64).is_some_and(|m| n < m)
            || s.get("maxLength").and_then(Value::as_f64).is_some_and(|m| n > m)
        {
            return Some(at.into());
        }
    }
    if let Some(n) = value.as_f64() {
        if s.get("minimum").and_then(Value::as_f64).is_some_and(|m| n < m) || s.get("maximum").and_then(Value::as_f64).is_some_and(|m| n > m) {
            return Some(at.into());
        }
    }
    if let Value::Object(obj) = value {
        if let Some(req) = s.get("required").and_then(Value::as_array) {
            for k in req.iter().filter_map(Value::as_str) {
                if !obj.contains_key(k) {
                    return Some(format!("{at}/{}", escape(k)));
                }
            }
        }
        let empty = Map::new();
        let props = s.get("properties").and_then(Value::as_object).unwrap_or(&empty);
        for (k, v) in obj {
            let child = format!("{at}/{}", escape(k));
            if let Some(names) = s.get("propertyNames") {
                if schema_violation(names, &Value::String(k.clone()), &child).is_some() {
                    return Some(child);
                }
            }
            if let Some(p) = props.get(k) {
                if let Some(hit) = schema_violation(p, v, &child) {
                    return Some(hit);
                }
            } else {
                match s.get("additionalProperties") {
                    Some(Value::Bool(false)) => return Some(child),
                    Some(a @ Value::Object(_)) => {
                        if let Some(hit) = schema_violation(a, v, &child) {
                            return Some(hit);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if let Value::Array(items) = value {
        let len = items.len() as f64;
        if s.get("minItems").and_then(Value::as_f64).is_some_and(|m| len < m) || s.get("maxItems").and_then(Value::as_f64).is_some_and(|m| len > m) {
            return Some(at.into());
        }
        if s.get("uniqueItems") == Some(&Value::Bool(true)) {
            let set: HashSet<String> = items.iter().map(canonical_json).collect();
            if set.len() != items.len() {
                return Some(at.into());
            }
        }
        if let Some(item) = s.get("items").filter(|i| i.is_object()) {
            for (i, v) in items.iter().enumerate() {
                if let Some(hit) = schema_violation(item, v, &format!("{at}/{i}")) {
                    return Some(hit);
                }
            }
        }
    }
    if let Some(branches) = s.get("oneOf").and_then(Value::as_array) {
        if branches.iter().filter(|b| schema_violation(b, value, at).is_none()).count() != 1 {
            return Some(at.into());
        }
    }
    if let (Some(cond), Some(then)) = (s.get("if").filter(|v| v.is_object()), s.get("then").filter(|v| v.is_object())) {
        if schema_violation(cond, value, at).is_none() {
            if let Some(hit) = schema_violation(then, value, at) {
                return Some(hit);
            }
        }
    }
    None
}

/// The load refusals of an envelope, the first wins: format, version, kind,
/// kindNotLoadable, engine, id, packageVersion, assetPath, missingPortKind
/// (`port_kinds` = the host profile's kinds; None = not checked), then `ir`
/// with the JSON pointer.
pub fn check_package_envelope(pkg: &Value, port_kinds: Option<&[String]>, engine: u64) -> Result<(), Refusal> {
    check_package_envelope_for(pkg, port_kinds, engine, &[])
}

/// [`check_package_envelope`] for a host that also runs the kinds in `runs`
/// (EXP-2784: a provider runtime passes `["provider"]`); every other rule is
/// the same.
pub fn check_package_envelope_for(pkg: &Value, port_kinds: Option<&[String]>, engine: u64, runs: &[&str]) -> Result<(), Refusal> {
    let Some(obj) = pkg.as_object().filter(|o| o.get("format").and_then(Value::as_str) == Some(ENVELOPE_FORMAT)) else {
        return Err(Refusal::new("format"));
    };
    if !(obj.get("version").is_some_and(|v| is_integer(v) && v.as_f64() == Some(ENVELOPE_VERSION as f64))) {
        return Err(Refusal::new("version"));
    }
    let kind = obj.get("kind").and_then(Value::as_str);
    let Some((_, loadable)) = PACKAGE_KINDS.iter().find(|(k, _)| Some(*k) == kind) else {
        return Err(Refusal::new("kind"));
    };
    if !loadable && !kind.is_some_and(|k| runs.contains(&k)) {
        return Err(Refusal::new("kindNotLoadable"));
    }
    match obj.get("engine") {
        Some(e) if is_integer(e) && e.as_f64().is_some_and(|n| n >= 1.0 && n <= engine as f64) => {}
        _ => return Err(Refusal::new("engine")),
    }
    if !obj.get("id").and_then(Value::as_str).is_some_and(|id| matches(PACKAGE_ID_PATTERN, id)) {
        return Err(Refusal::new("id"));
    }
    if !obj.get("packageVersion").and_then(Value::as_str).is_some_and(|v| matches(SEMVER, v)) {
        return Err(Refusal::new("packageVersion"));
    }
    if let Some(assets) = obj.get("assets").and_then(Value::as_array) {
        let mut seen = HashSet::new();
        for a in assets {
            let path = a.get("path").and_then(Value::as_str);
            match path {
                Some(p) if asset_path_valid(p) && seen.insert(p.to_string()) => {}
                _ => return Err(Refusal::new("assetPath")),
            }
        }
    }
    if let (Some(kinds), Some(requires)) = (port_kinds, obj.get("requires").and_then(Value::as_array)) {
        for k in requires.iter().filter_map(Value::as_str) {
            if !kinds.iter().any(|x| x == k) {
                return Err(Refusal::with("missingPortKind", k));
            }
        }
    }
    if let Some(hit) = schema_violation(format7_schema(), pkg, "") {
        return Err(Refusal::with("ir", hit));
    }
    Ok(())
}

/// The bytes the content address hashes: the domain, then JCS of the
/// envelope without `hash` and `signature`.
pub fn envelope_hashed_bytes(env: &Value) -> Vec<u8> {
    let mut rest = env.clone();
    if let Value::Object(m) = &mut rest {
        m.shift_remove("hash");
        m.shift_remove("signature");
    }
    let mut out = PACKAGE_HASH_DOMAIN.as_bytes().to_vec();
    out.extend_from_slice(canonical_json(&rest).as_bytes());
    out
}

/// The 32 hash bytes of an envelope (what the signature covers).
pub fn envelope_digest(env: &Value) -> [u8; 32] {
    *blake3::hash(&envelope_hashed_bytes(env)).as_bytes()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `blake3:<hex>` of the bytes.
pub fn blake3_hash(bytes: &[u8]) -> String {
    format!("blake3:{}", blake3::hash(bytes).to_hex())
}

/// `blake3:<hex>`: the envelope's content address.
pub fn envelope_hash(env: &Value) -> String {
    format!("blake3:{}", to_hex(&envelope_digest(env)))
}

/// An asset entry for these bytes.
pub fn asset_entry(path: &str, mime: &str, bytes: &[u8]) -> Value {
    serde_json::json!({ "path": path, "mime": mime, "size": bytes.len(), "hash": blake3_hash(bytes) })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Unpadded base64url.
pub fn base64url_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Strict: the url-safe alphabet, no padding; None otherwise.
pub fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = Vec::new();
    for c in text.bytes() {
        let v = B64.iter().position(|x| *x == c)? as u32;
        bits = (bits << 6) | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// What [`verify_envelope`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verification {
    Valid { key: String, hash: String },
    Unsigned { hash: String },
    Invalid { code: String, detail: Option<String> },
}

impl Verification {
    fn invalid(code: &str, detail: Option<&str>) -> Self {
        Verification::Invalid { code: code.into(), detail: detail.map(String::from) }
    }
    /// The TS answer's JSON.
    pub fn to_json(&self) -> Value {
        match self {
            Verification::Valid { key, hash } => serde_json::json!({ "status": "valid", "key": key, "hash": hash }),
            Verification::Unsigned { hash } => serde_json::json!({ "status": "unsigned", "hash": hash }),
            Verification::Invalid { code, detail } => {
                let mut v = serde_json::json!({ "status": "invalid", "code": code });
                if let Some(d) = detail {
                    v["detail"] = Value::String(d.clone());
                }
                v
            }
        }
    }
}

/// Is the envelope what its address and signature claim, in order: `hash`
/// (present and = the content address; required once signed), the assets
/// against their bytes when `assets` is given (`assetMissing`, `assetHash`),
/// then the signature through `ed25519_verify(key 32, message 32, sig 64)`
/// (the host's Ed25519); no signature = unsigned (refused `unsigned` unless
/// `allow_unsigned`).
pub fn verify_envelope(env: &Value, assets: Option<&dyn Fn(&str) -> Option<Vec<u8>>>, allow_unsigned: bool, ed25519_verify: &dyn Fn(&[u8], &[u8], &[u8]) -> bool) -> Verification {
    let Some(obj) = env.as_object() else { return Verification::invalid("format", None) };
    let digest = envelope_digest(env);
    let hash = format!("blake3:{}", to_hex(&digest));
    if (obj.contains_key("hash") || obj.contains_key("signature")) && obj.get("hash").and_then(Value::as_str) != Some(hash.as_str()) {
        return Verification::invalid("hash", None);
    }
    if let (Some(bytes_of), Some(entries)) = (assets, obj.get("assets").and_then(Value::as_array)) {
        for a in entries {
            let path = a.get("path").and_then(Value::as_str).unwrap_or("");
            let Some(bytes) = bytes_of(path) else { return Verification::invalid("assetMissing", Some(path)) };
            if a.get("size").and_then(Value::as_u64) != Some(bytes.len() as u64) || a.get("hash").and_then(Value::as_str) != Some(blake3_hash(&bytes).as_str()) {
                return Verification::invalid("assetHash", Some(path));
            }
        }
    }
    let Some(sig) = obj.get("signature") else {
        return if allow_unsigned { Verification::Unsigned { hash } } else { Verification::invalid("unsigned", None) };
    };
    let key_text = sig.get("key").and_then(Value::as_str);
    let key = key_text.filter(|_| sig.get("alg").and_then(Value::as_str) == Some("ed25519")).and_then(base64url_decode);
    let s = sig.get("sig").and_then(Value::as_str).and_then(base64url_decode);
    match (key, s) {
        (Some(k), Some(s)) if k.len() == 32 && s.len() == 64 && ed25519_verify(&k, &digest, &s) => Verification::Valid { key: key_text.unwrap_or("").into(), hash },
        _ => Verification::invalid("signature", None),
    }
}

/// `uses` pinned by hash: each use finds an installed package of its kind and
/// id (`usesMissing`), with exactly its hash (`usesHash`) and major
/// (`usesMajor`); detail = the id. `installed` = `[{kind, id, packageVersion, hash}]`.
pub fn check_uses(uses: &[Value], installed: &[Value]) -> Result<(), Refusal> {
    for u in uses {
        let (kind, id) = (u.get("kind").and_then(Value::as_str), u.get("id").and_then(Value::as_str).unwrap_or(""));
        let Some(hit) = installed.iter().find(|p| p.get("kind").and_then(Value::as_str) == kind && p.get("id").and_then(Value::as_str) == Some(id)) else {
            return Err(Refusal::with("usesMissing", id));
        };
        if hit.get("hash") != u.get("hash") {
            return Err(Refusal::with("usesHash", id));
        }
        let major = hit.get("packageVersion").and_then(Value::as_str).and_then(|v| v.split('.').next()).and_then(|m| m.parse::<f64>().ok());
        if major != u.get("major").and_then(Value::as_f64) {
            return Err(Refusal::with("usesMajor", id));
        }
    }
    Ok(())
}
