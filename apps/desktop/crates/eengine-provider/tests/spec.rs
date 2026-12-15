//! `host-api.json` is the truth: the worker registers exactly its
//! functions, its limits and error kinds are the Rust ones, every example
//! compiles, and every host function names a port of the fixture.

use std::collections::BTreeSet;

use eengine_provider::engine::{compile_check, registered_functions, HOST_FUNCTIONS};
use eengine_provider::{ErrorKind, Limits, HOST_API, PROVIDER_FIXTURE};
use serde_json::Value;

fn spec() -> Value {
    serde_json::from_str(HOST_API).unwrap()
}

fn functions() -> Vec<Value> {
    spec()["functions"].as_array().unwrap().clone()
}

#[test]
fn the_worker_registers_exactly_the_spec() {
    let want: BTreeSet<(String, usize)> = functions().iter().map(|f| (f["name"].as_str().unwrap().to_string(), f["params"].as_array().unwrap().len())).collect();
    let got = registered_functions();
    let missing: Vec<_> = want.difference(&got).collect();
    let extra: Vec<_> = got.difference(&want).collect();
    assert!(missing.is_empty() && extra.is_empty(), "in host-api.json but not registered: {missing:?}\nregistered but not in host-api.json: {extra:?}");
}

#[test]
fn host_functions_are_the_ones_that_cross() {
    let host: BTreeSet<String> = functions().iter().filter(|f| f["kind"] == "host").map(|f| f["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(host, HOST_FUNCTIONS.iter().map(|s| s.to_string()).collect());
}

#[test]
fn every_function_is_documented_and_names_a_port() {
    let fixture: Value = serde_json::from_str(PROVIDER_FIXTURE).unwrap();
    let mut ports: BTreeSet<String> = fixture["hostPorts"].as_object().unwrap().keys().cloned().collect();
    ports.extend(fixture["implicitPorts"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()));
    let kinds: BTreeSet<String> = spec()["errors"]["kinds"].as_object().unwrap().keys().cloned().collect();
    let mut problems = Vec::new();
    let mut port_functions = BTreeSet::new();
    for f in functions() {
        let name = f["name"].as_str().unwrap_or("?");
        match f["kind"].as_str() {
            Some("host" | "capability") => match f["port"].as_str() {
                Some(p) if ports.contains(p) => {
                    port_functions.insert(name.to_string());
                }
                _ => problems.push(format!("{name}: port")),
            },
            Some("helper") => {
                if f.get("port").is_some() {
                    problems.push(format!("{name}: a helper needs no port"));
                }
            }
            _ => problems.push(format!("{name}: kind")),
        }
        for key in ["summary", "example"] {
            if f[key].as_str().is_none_or(str::is_empty) {
                problems.push(format!("{name}: no {key}"));
            }
        }
        for p in f["params"].as_array().into_iter().flatten() {
            for key in ["name", "type", "description"] {
                if p[key].as_str().is_none_or(str::is_empty) {
                    problems.push(format!("{name}: a param without {key}"));
                }
            }
        }
        for e in f["errors"].as_array().into_iter().flatten() {
            if !kinds.contains(e["kind"].as_str().unwrap_or("?")) || e["when"].as_str().is_none() {
                problems.push(format!("{name}: error {e}"));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
    // The fixture's `functions` per port are host-api.json's.
    let listed: BTreeSet<String> = fixture["hostPorts"].as_object().unwrap().values().flat_map(|p| p["functions"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string())).collect();
    let mut want = port_functions.clone();
    want.remove("log");
    assert_eq!(listed, want);
}

#[test]
fn error_kinds_and_limits_are_the_rust_ones() {
    let s = spec();
    let kinds: BTreeSet<String> = s["errors"]["kinds"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(kinds, ErrorKind::ALL.iter().map(|k| k.name().to_string()).collect());
    let mut limits = s["limits"].clone();
    limits.as_object_mut().unwrap().remove("description");
    let limits: Limits = serde_json::from_value(limits).unwrap();
    assert_eq!(limits, Limits::default());
}

/// The WHOLE callable surface (our functions and Rhai's packages) is pinned
/// in `rhai-surface.txt`: a Rhai upgrade or a new registration shows up as
/// a diff, and nothing that sleeps, exits, reads the clock or evaluates
/// code is reachable. `UPDATE_SURFACE=1` rewrites the file.
#[test]
fn the_whole_rhai_surface_is_pinned() {
    let got: Vec<String> = eengine_provider::engine::callable_surface();
    for name in got.iter().map(|s| s.split('(').next().unwrap_or_default()) {
        for banned in ["sleep", "exit", "eval", "timestamp", "elapsed", "import"] {
            assert!(name != banned, "{banned} is callable");
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("rhai-surface.txt");
    let text = got.join("\n") + "\n";
    if std::env::var_os("UPDATE_SURFACE").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(want == text, "the callable surface moved: rerun with UPDATE_SURFACE=1 and review rhai-surface.txt");
}

#[test]
fn every_example_compiles() {
    let s = spec();
    let mut examples = vec![("entry".to_string(), s["entry"]["example"].as_str().unwrap().to_string()), ("errors".to_string(), s["errors"]["example"].as_str().unwrap().to_string())];
    for f in functions() {
        examples.push((f["name"].as_str().unwrap().to_string(), f["example"].as_str().unwrap().to_string()));
    }
    let bad: Vec<String> = examples.iter().filter_map(|(name, code)| compile_check(code).err().map(|e| format!("{name}: {e}"))).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}
