//! #VAPP-318 A: both packages compile with a2ui-express against the test
//! host's port kinds, pass the core's checker, and every package test (each
//! action, its rollbacks) passes on eengine-core.

use std::collections::BTreeMap;

use eengine_core::check::{check, Installed, LoadContext, UseEntry, Verdict};
use eengine_core::ir::{builtin_kinds, parse_body, parse_port_kinds, PortKind};
use eengine_core::packtest::run_tests;
use erechner_sample::{compile, package_hash, resolved_of, test_ports, RECHNUNGEN, SHOPIFY};
use serde_json::Value;

fn kinds(registry: &eengine::ports::PortRegistry) -> BTreeMap<String, PortKind> {
    let mut k = builtin_kinds();
    k.extend(parse_port_kinds(&Value::Object(registry.port_kinds())).expect("port kinds"));
    k
}

fn addr() -> std::net::SocketAddr {
    "127.0.0.1:9".parse().unwrap()
}

fn passes(id: &str, ir: &Value, kinds: &BTreeMap<String, PortKind>, ctx: &LoadContext) -> usize {
    let body_json = &ir["body"];
    let body = parse_body(body_json).unwrap_or_else(|e| panic!("{id} ir: {e:?}"));
    match check(&body, kinds, ctx) {
        Verdict::Ok { warnings, disabled } => {
            assert!(disabled.is_empty(), "{id}: {disabled:?}");
            assert!(warnings.is_empty(), "{id}: {warnings:?}");
        }
        other => panic!("{id} check: {other:?}"),
    }
    let results = run_tests(id, body_json, &body, kinds);
    let failed: Vec<_> = results.iter().filter(|r| r.failure.is_some()).collect();
    assert!(failed.is_empty(), "{id}: {failed:#?}");
    results.len()
}

#[test]
fn rechnungen_compiles_checks_and_passes_its_tests() {
    let dir = tempfile::tempdir().unwrap();
    let ports = test_ports(addr(), addr(), dir.path());
    let ir = compile(RECHNUNGEN, &ports.registry, None).unwrap_or_else(|e| panic!("compile: {e:?}"));
    if std::env::var("ERECHNER_DUMP").is_ok() {
        println!("{}", serde_json::to_string_pretty(&ir).unwrap());
    }
    assert_eq!((ir["id"].as_str(), ir["version"].as_u64(), ir["engine"].as_u64()), (Some("rechnungen"), Some(7), Some(1)));
    assert_eq!(passes("rechnungen", &ir, &kinds(&ports.registry), &LoadContext::default()), 12);
}

#[test]
fn shopify_compiles_against_the_installed_rechnungen() {
    let dir = tempfile::tempdir().unwrap();
    let ports = test_ports(addr(), addr(), dir.path());
    let base = compile(RECHNUNGEN, &ports.registry, None).unwrap();
    let resolved = resolved_of(&base);
    let ir = compile(SHOPIFY, &ports.registry, Some(&resolved)).unwrap_or_else(|e| panic!("compile: {e:?}"));
    let hash = package_hash(&base);
    assert_eq!(ir["uses"][0]["hash"], hash.as_str());
    assert_eq!(ir["body"]["ports"]["rechnungen"]["target"]["hash"], hash.as_str());
    let mut ctx = LoadContext::default();
    ctx.uses.push(UseEntry { kind: "app".into(), id: "rechnungen".into(), major: 1, hash: hash.clone() });
    let actions = base["body"]["actions"].as_object().unwrap().keys().cloned().collect();
    let records = base["body"]["records"].as_object().unwrap().keys().cloned().collect();
    ctx.installed.insert("rechnungen".into(), Installed { hash, records, actions });
    let k = kinds(&ports.registry);
    assert_eq!(passes("shopify-rechnungen", &ir, &k, &ctx), 4);
}
