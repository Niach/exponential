//! Loading a provider package: the format 7 envelope (eui-core's
//! `host::package7`: the checks with `provider` loadable here, the content
//! address, every asset against its hash, the Ed25519 signature), then the
//! body ([`crate::body::check`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use eui_core::host::package7::{check_package_envelope_for, verify_envelope, Verification, ENGINE_VERSION};
use serde_json::Value;

use crate::body::{check, Refusal, Spec};

/// How strict loading is.
#[derive(Debug, Clone, Copy, Default)]
pub struct LoadOptions {
    /// Load an unsigned package (dev builds and tests only).
    pub allow_unsigned: bool,
}

/// A loaded provider.
#[derive(Debug, Clone)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The content address (`blake3:…`); a grant is tied to it.
    pub hash: String,
    /// The signer's key (base64url), None when unsigned.
    pub signer: Option<String>,
    pub spec: Spec,
    /// The entry script.
    pub script: String,
    /// The recorded tests: `(path, bytes)`.
    pub tests: Vec<(String, Vec<u8>)>,
}

fn ed25519(key: &[u8], message: &[u8], sig: &[u8]) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(message, sig).is_ok()
}

fn refused(code: &str, detail: Option<String>) -> Refusal {
    Refusal { code: code.into(), detail }
}

/// Load a provider envelope whose assets come from `asset(path)`.
pub fn load(envelope: &Value, asset: &dyn Fn(&str) -> Option<Vec<u8>>, options: LoadOptions) -> Result<Provider, Refusal> {
    check_package_envelope_for(envelope, None, ENGINE_VERSION, &["provider"]).map_err(|r| refused(&r.code, r.detail))?;
    if envelope["kind"] != "provider" {
        return Err(refused("kind", Some("not a provider".into())));
    }
    // `requires` and `uses` mean nothing for a provider yet.
    for field in ["requires", "uses"] {
        if envelope[field].as_array().is_some_and(|a| !a.is_empty()) {
            return Err(refused("notForProviders", Some(field.into())));
        }
    }
    // Every asset is read ONCE; the bytes that are verified are the bytes
    // that run.
    let paths: BTreeSet<String> = envelope["assets"].as_array().into_iter().flatten().filter_map(|a| a["path"].as_str()).map(String::from).collect();
    let mut bytes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for p in &paths {
        bytes.insert(p.clone(), asset(p).ok_or_else(|| refused("assetMissing", Some(p.clone())))?);
    }
    let from_map = |p: &str| bytes.get(p).cloned();
    let (hash, signer) = match verify_envelope(envelope, Some(&from_map), options.allow_unsigned, &ed25519) {
        Verification::Valid { key, hash } => (hash, Some(key)),
        Verification::Unsigned { hash } => (hash, None),
        Verification::Invalid { code, detail } => return Err(refused(&code, detail)),
    };
    let text = |p: &str| bytes.get(p).and_then(|b| String::from_utf8(b.clone()).ok());
    let id = envelope["id"].as_str().unwrap_or_default().to_string();
    let spec = check(&id, &envelope["body"], &paths, &text)?;
    let script = text(&spec.entry).unwrap_or_default();
    let tests = spec.tests.iter().map(|p| (p.clone(), bytes.get(p).cloned().unwrap_or_default())).collect();
    Ok(Provider {
        id,
        name: envelope["name"].as_str().unwrap_or_default().into(),
        version: envelope["packageVersion"].as_str().unwrap_or_default().into(),
        hash,
        signer,
        spec,
        script,
        tests,
    })
}

/// Load `dir/package.json` with its assets beside it.
pub fn load_dir(dir: &Path, options: LoadOptions) -> Result<Provider, Refusal> {
    let text = std::fs::read_to_string(dir.join("package.json")).map_err(|e| refused("format", Some(format!("package.json: {e}"))))?;
    let envelope: Value = serde_json::from_str(&text).map_err(|e| refused("format", Some(format!("package.json: {e}"))))?;
    // Asset paths are checked relative (no `..`, root or `\`) before any read.
    load(&envelope, &|p: &str| std::fs::read(dir.join(p)).ok(), options)
}
