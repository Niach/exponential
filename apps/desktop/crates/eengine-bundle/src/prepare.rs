//! Step 1 (`prepareCases`): the package file and bundle.toml → what every
//! target bundles, or the first refusal.

use std::collections::BTreeMap;

use eengine::package::validate;
use eengine::express_ports;
use eengine::runner::{runner_config, RunnerConfig};
use eui_core::host::convert::CAPABILITY_SCOPE_TOOLS;
use eui_core::host::package7::{verify_envelope, Verification};
use serde_json::{json, Map, Value};

use crate::contract::strings;

/// What every target bundles.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// The package file as given: `app/package.app.json` byte for byte.
    pub file_bytes: Vec<u8>,
    /// The app's screens (its envelope's view).
    pub package: Value,
    /// bundle.toml's runner keys = `app/runner.json`.
    pub config: RunnerConfig,
    /// The capability scopes the app declares (a device port's ops, by the
    /// scope that has them), sorted, de-duplicated.
    pub scopes: Vec<String>,
    /// The functions its screens and actions may call (`package.functions`).
    pub functions: Vec<String>,
    /// Each scope's `why` (the purpose strings).
    pub whys: BTreeMap<String, String>,
    /// bundle.toml's `[signing]` table (the author's keys), never written into the bundle.
    pub signing: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub detail: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = match self.code {
            "notJson" => "the package file is not JSON",
            "format" => "the file is not a format 7 app. For an app in the old format: import it into Exponential, export it again and bundle that file's `package`",
            "signature" => "the package's signature does not verify",
            "unsigned" => "the package is unsigned (sign it, or pass --allow-unsigned)",
            "catalog" => "the package uses the Exponential-app catalog, which runs only inside Exponential",
            "invalid" => "genUI refuses the package",
            "port" => "the app needs something an exported app does not have",
            "engine" => "the engine refuses the app",
            "config" => "bundle.toml has issues",
            _ => "refused",
        };
        if self.detail.is_empty() { write!(f, "{why}") } else { write!(f, "{why}: {}", self.detail) }
    }
}

impl std::error::Error for Refusal {}

fn refuse(code: &'static str, detail: impl Into<String>) -> Refusal {
    Refusal { code, detail: detail.into() }
}

/// The run's `runner.json` value: `{id, name, version, network}`.
pub fn config_value(config: &RunnerConfig) -> Value {
    serde_json::to_value(config).unwrap_or(Value::Null)
}

/// `prepare(file, bundleToml, options)`. `bundle_toml` is bundle.toml as JSON.
pub fn prepare(file_bytes: &[u8], bundle_toml: &Value, allow_unsigned: bool) -> Result<Prepared, Refusal> {
    let file: Value = serde_json::from_slice(file_bytes).map_err(|e| refuse("notJson", e.to_string()))?;
    if file["format"] != "exponential-app" {
        return Err(refuse("format", ""));
    }
    let app = declared(&file, allow_unsigned)?;
    let issues = validate(&app.package, &[]);
    if !issues.is_empty() {
        return Err(refuse("invalid", issues.iter().map(|i| format!("{} {}", i.path, i.message)).collect::<Vec<_>>().join("; ")));
    }
    let mut scopes = app.scopes;
    scopes.sort();
    scopes.dedup();
    let functions = app.package["functions"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    let (config, signing) = read_config(bundle_toml)?;
    Ok(Prepared { file_bytes: file_bytes.to_vec(), package: app.package, config, scopes, functions, whys: app.whys, signing })
}

/// What the app declares, before genUI's check.
struct Declared {
    package: Value,
    scopes: Vec<String>,
    whys: BTreeMap<String, String>,
}

fn refuse_catalog(package: &Value) -> Result<(), Refusal> {
    let catalog = package.get("catalogId").and_then(Value::as_str).unwrap_or_default();
    if strings("/refuse/catalogs").iter().any(|c| c == catalog) {
        return Err(refuse("catalog", catalog));
    }
    Ok(())
}

/// `body` without the ports `left_out`, the actions that use one and their
/// tests: what is left must run here.
fn without_ports(mut body: Value, left_out: &[&str]) -> Value {
    if left_out.is_empty() {
        return body;
    }
    if let Some(ports) = body["ports"].as_object_mut() {
        ports.retain(|name, _| !left_out.contains(&name.as_str()));
    }
    let mut gone = Vec::new();
    if let Some(actions) = body["actions"].as_object_mut() {
        actions.retain(|name, a| {
            let uses = a["uses"].as_array().is_some_and(|u| u.iter().any(|p| p.as_str().is_some_and(|p| left_out.contains(&p))));
            if uses {
                gone.push(name.clone());
            }
            !uses
        });
    }
    if let Some(tests) = body.get_mut("tests").and_then(Value::as_array_mut) {
        tests.retain(|t| !gone.iter().any(|name| t["run"]["action"] == name.as_str()));
    }
    body
}

/// The envelope: its address and signature, the ports an exported app
/// has (bundle.json `ports.kinds` and device-ports.json `exported`), then the engine's own check.
fn declared(envelope: &Value, allow_unsigned: bool) -> Result<Declared, Refusal> {
    let ed25519 = |key: &[u8], msg: &[u8], sig: &[u8]| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(msg, sig).is_ok();
    match verify_envelope(envelope, None, true, &ed25519) {
        Verification::Valid { .. } => {}
        Verification::Invalid { code, .. } => return Err(refuse("signature", code)),
        Verification::Unsigned { .. } if allow_unsigned => {}
        Verification::Unsigned { .. } => return Err(refuse("unsigned", "")),
    }
    let devices = express_ports::exported_devices();
    let kinds = [strings("/ports/kinds"), devices.clone()].concat();
    let projected = eengine_plan::project(envelope, &devices).map_err(|why| refuse("invalid", why))?;
    refuse_catalog(&projected.view)?;
    let body = &envelope["body"];
    let (mut scopes, mut whys, mut left_out) = (Vec::new(), BTreeMap::new(), Vec::new());
    for (name, port) in body["ports"].as_object().into_iter().flatten() {
        let kind = port["kind"].as_str().unwrap_or_default();
        if !kinds.iter().any(|k| k == kind) {
            if port["optional"] == true {
                left_out.push(name.as_str());
                continue;
            }
            return Err(refuse("port", kind));
        }
        let Some(capability) = kind.strip_prefix("device.") else { continue };
        for (scope, tools) in CAPABILITY_SCOPE_TOOLS.iter().filter(|(s, _)| s.split('.').next() == Some(capability)) {
            if !port["ops"].as_array().is_some_and(|ops| ops.iter().any(|op| tools.iter().any(|t| op == t))) {
                continue;
            }
            if let Some(why) = port["why"].as_str().filter(|w| !w.trim().is_empty()) {
                whys.entry(scope.to_string()).or_insert_with(|| why.to_string());
            }
            scopes.push(scope.to_string());
        }
    }
    let request = json!({"body": without_ports(projected.engine_body, &left_out), "portKinds": express_ports::served_kinds(&devices)});
    let checked: Value = eengine_express::check(&request.to_string()).ok().and_then(|a| serde_json::from_str(&a).ok()).unwrap_or(Value::Null);
    if checked["ok"] != true {
        let found: Vec<String> = ["refused", "errors"].iter().flat_map(|k| checked[k].as_array().cloned().unwrap_or_default()).map(|d| format!("{} {}", d["code"].as_str().unwrap_or_default(), d["path"].as_str().unwrap_or_default())).collect();
        return Err(refuse("engine", found.join("; ")));
    }
    if let Some((call, _)) = express_ports::screen_calls(body, &devices).into_iter().find(|(_, served)| !served) {
        return Err(refuse("port", call));
    }
    Ok(Declared { package: projected.view, scopes, whys })
}

/// bundle.toml → the runner config (runner.json's `runnerConfig`) + the `[signing]` table.
fn read_config(bundle_toml: &Value) -> Result<(RunnerConfig, Map<String, Value>), Refusal> {
    let Some(table) = bundle_toml.as_object() else { return Err(refuse("config", ":notAnObject")) };
    let sections = strings("/config/sections");
    let runner_keys: Map<String, Value> = table.iter().filter(|(k, _)| !sections.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let (config, issues) = runner_config(&Value::Object(runner_keys));
    if !issues.is_empty() {
        return Err(refuse("config", issues.iter().map(|i| format!("{}:{}", i.key, i.code)).collect::<Vec<_>>().join(",")));
    }
    let signing = table.get("signing").and_then(Value::as_object).cloned().unwrap_or_default();
    Ok((config.expect("no issues = a config"), signing))
}

/// The fixture's view of a run: `{ok: {config, scopes}}` or `{refused: {code, detail?}}`.
pub fn prepare_value(file_bytes: &[u8], bundle_toml: &Value, allow_unsigned: bool) -> Value {
    match prepare(file_bytes, bundle_toml, allow_unsigned) {
        Ok(p) => json!({"ok": {"config": config_value(&p.config), "scopes": p.scopes}}),
        Err(r) => json!({"refused": {"code": r.code, "detail": r.detail}}),
    }
}

/// `BUNDLE.targets`.
pub fn targets() -> Vec<String> {
    strings("/targets")
}
