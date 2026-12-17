//! samples/providers/steam: the first provider, over Steam's own routes,
//! loads from its directory (asset hashes current), runs every recorded
//! test in the worker process on SYNTHETIC data, signs and verifies.

mod common;

use common::{repo, sign, worker};
use eengine_provider::conformance::run_tests;
use eengine_provider::{load, load_dir, ActClass, DestinationKind, LoadOptions, OpClass};
use serde_json::Value;

fn dir() -> std::path::PathBuf {
    repo().join("samples/providers/steam")
}

#[test]
fn loads_with_current_hashes() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap_or_else(|r| panic!("{r} (stale? run: bun samples/providers/pack.ts samples/providers/steam)"));
    assert_eq!((p.id.as_str(), p.spec.kind.as_str()), ("steam", "steam"));
    let classes: Vec<(&str, &str)> = p.spec.ops.values().map(|o| (o.name.as_str(), o.class.name())).collect();
    assert_eq!(classes, [("friends", "read"), ("install", "effect"), ("installedGames", "read"), ("launch", "effect"), ("ownedGames", "read"), ("recentlyPlayed", "read")]);
    // Read-only except the two steam:// links.
    assert!(p.spec.ops.values().filter(|o| o.class == OpClass::Effect).all(|o| o.name == "install" || o.name == "launch"));
    let env: Value = serde_json::from_str(&std::fs::read_to_string(dir().join("package.json")).unwrap()).unwrap();
    assert_eq!(Some(p.hash.as_str()), env["hash"].as_str());
    assert_eq!(
        p.spec.consent().iter().map(|c| (c["port"].as_str().unwrap(), c.get("dangerous").is_some())).collect::<Vec<_>>(),
        [("api", false), ("library", false), ("apiKey", true), ("client", true)]
    );
    assert_eq!(p.spec.ops["friends"].source, ["untrusted:steam", "pii"]);
    assert_eq!(p.spec.ops["ownedGames"].source, ["untrusted:steam"]);
    // #EXP-2791: both effects act on this device only (the Steam client
    // opens its own dialog); the Web API sees the two reads' arguments.
    for name in ["install", "launch"] {
        let op = &p.spec.ops[name];
        assert_eq!((op.act, op.destination.as_ref().unwrap().kind), (Some(ActClass::Other), DestinationKind::None), "{name}");
    }
    let leaving: Vec<&str> = p.spec.ops.values().filter(|o| o.arguments_leave_device).map(|o| o.name.as_str()).collect();
    assert_eq!(leaving, ["ownedGames", "recentlyPlayed"]);
}

#[test]
fn every_recorded_test_passes_in_the_worker() {
    let p = load_dir(&dir(), LoadOptions { allow_unsigned: true }).unwrap();
    assert_eq!(p.tests.len(), 10);
    let reports = run_tests(&p, &worker());
    let failed: Vec<_> = reports.iter().filter(|r| !r.pass).map(|r| format!("{}: {}\n{:#?}", r.path, r.detail, r.trace)).collect();
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
    // The key never shows in a trace.
    let traces = serde_json::to_string(&reports.iter().map(|r| &r.trace).collect::<Vec<_>>()).unwrap();
    assert!(!traces.contains("synthetic-test-key-0000"), "{traces}");
    assert!(traces.contains("api.steampowered.com/IPlayerService/GetOwnedGames/v1/?"), "{traces}");
}

#[test]
fn signed_it_loads_strictly() {
    let text = std::fs::read_to_string(dir().join("package.json")).unwrap();
    let signed = sign(&serde_json::from_str(&text).unwrap());
    let read = |p: &str| std::fs::read(dir().join(p)).ok();
    let p = load(&signed, &read, LoadOptions::default()).unwrap();
    assert!(p.signer.is_some());
    assert_eq!(load(&serde_json::from_str(&text).unwrap(), &read, LoadOptions::default()).unwrap_err().code, "unsigned");
}
