//! The package envelope's refusals, in order (spec A3,
//! `express-package.json` `envelopeCases`). Signature checks are the host's
//! (it holds the crypto); `hash` is recomputed by `package_hash`.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};

use serde_json::Value as Json;

use crate::ir::{parse_body, Body};
use crate::log::jcs;
use crate::value::blake3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub detail: Option<String>,
}

fn no(code: &'static str) -> Refusal {
    Refusal { code, detail: None }
}

fn semver(s: &str) -> bool {
    let (core, pre) = match s.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let parts: alloc::vec::Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p.len() == 1 || !p.starts_with('0')))
        && pre.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
}

pub fn id_valid(s: &str) -> bool {
    let mut b = s.bytes();
    matches!(b.next(), Some(c) if c.is_ascii_lowercase()) && b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') && s.len() <= 64
}

/// What loading the envelope yields: its kind and, for an app, the body.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub kind: String,
    pub id: String,
    pub body: Option<Body>,
}

/// Check an envelope against the host's port kinds; the first refusal wins.
pub fn load(pkg: &Json, host_port_kinds: &BTreeSet<String>) -> Result<Loaded, Refusal> {
    let o = pkg.as_object().ok_or(no("format"))?;
    if o.get("format").and_then(Json::as_str) != Some("exponential-app") {
        return Err(no("format"));
    }
    if o.get("version").and_then(Json::as_u64) != Some(7) {
        return Err(no("version"));
    }
    let kind = o.get("kind").and_then(Json::as_str).ok_or(no("kind"))?;
    match kind {
        "app" | "catalog" => {}
        // EXP-2784: a `provider` runs in a desktop provider runtime
        // (eengine-provider), never in the pure engine.
        "component" | "provider" => return Err(no("kindNotLoadable")),
        _ => return Err(no("kind")),
    }
    match o.get("engine").and_then(Json::as_u64) {
        Some(e) if (1..=crate::ENGINE).contains(&e) => {}
        _ => return Err(no("engine")),
    }
    let id = o.get("id").and_then(Json::as_str).filter(|s| id_valid(s)).ok_or(no("id"))?;
    if !o.get("packageVersion").and_then(Json::as_str).is_some_and(semver) {
        return Err(no("packageVersion"));
    }
    if let Some(assets) = o.get("assets") {
        let arr = assets.as_array().ok_or(no("assetPath"))?;
        let mut seen = BTreeSet::new();
        for a in arr {
            let p = a.get("path").and_then(Json::as_str).ok_or(no("assetPath"))?;
            let bad = p.is_empty() || p.starts_with('/') || p.split('/').any(|seg| seg == ".." || seg == "." || seg.is_empty()) || p.contains('\\');
            if bad || !seen.insert(p.to_string()) {
                return Err(no("assetPath"));
            }
        }
    }
    if let Some(req) = o.get("requires").and_then(Json::as_array) {
        for r in req {
            let r = r.as_str().unwrap_or("");
            if !host_port_kinds.contains(r) {
                return Err(Refusal { code: "missingPortKind", detail: Some(r.to_string()) });
            }
        }
    }
    let body_json = o.get("body").ok_or(Refusal { code: "ir", detail: Some("/body".into()) })?;
    let body = if kind == "app" {
        Some(parse_body(body_json).map_err(|e| Refusal { code: "ir", detail: Some(format!("/body{}", e.path)) })?)
    } else {
        if !body_json.is_object() {
            return Err(Refusal { code: "ir", detail: Some("/body".into()) });
        }
        None
    };
    Ok(Loaded { kind: kind.to_string(), id: id.to_string(), body })
}

/// `"blake3:" + hex(blake3("exp.package.v1" || JCS(envelope without hash, signature)))`.
pub fn package_hash(pkg: &Json) -> String {
    let mut e = pkg.clone();
    if let Json::Object(o) = &mut e {
        o.remove("hash");
        o.remove("signature");
    }
    let mut s = String::new();
    jcs(&e, &mut s);
    format!("blake3:{}", crate::value::hex(&blake3(&[b"exp.package.v1", s.as_bytes()])))
}
