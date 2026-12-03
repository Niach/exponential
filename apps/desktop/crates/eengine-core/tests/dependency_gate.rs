//! #VAPP-312: eengine-core stays pure, so it compiles unchanged to wasm,
//! UniFFI and a zkVM guest: `no_std`, serde_json (alloc) and blake3 only,
//! no floats, no I/O, no clock, no threads, no unsafe.

const ALLOWED: &[&str] = &["serde_json", "blake3"];
const DEV_ALLOWED: &[&str] = &["toml"];
const FORBIDDEN_IN_SRC: &[&str] = &[
    "std::", "f32", "f64", "as_f64", "SystemTime", "Instant", "thread", "async ", ".await", "unsafe ", "rand::", "HashMap", "HashSet",
];
/// The source budget in bytes: raise it only with a reason in the PR.
const SRC_BUDGET_BYTES: usize = 256 * 1024;

const SOURCES: &[(&str, &str)] = &[
    ("lib.rs", include_str!("../src/lib.rs")),
    ("cel.rs", include_str!("../src/cel.rs")),
    ("check.rs", include_str!("../src/check.rs")),
    ("dec.rs", include_str!("../src/dec.rs")),
    ("envelope.rs", include_str!("../src/envelope.rs")),
    ("eval.rs", include_str!("../src/eval.rs")),
    ("ir.rs", include_str!("../src/ir.rs")),
    ("log.rs", include_str!("../src/log.rs")),
    ("packtest.rs", include_str!("../src/packtest.rs")),
    ("proofs.rs", include_str!("../src/proofs.rs")),
    ("root.rs", include_str!("../src/root.rs")),
    ("run.rs", include_str!("../src/run.rs")),
    ("typeck.rs", include_str!("../src/typeck.rs")),
    ("value.rs", include_str!("../src/value.rs")),
];

#[test]
fn every_source_is_listed() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut on_disk: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    on_disk.sort();
    let mut listed: Vec<String> = SOURCES.iter().map(|(n, _)| n.to_string()).collect();
    listed.sort();
    assert_eq!(on_disk, listed, "list every src file in SOURCES");
}

#[test]
fn depends_on_serde_json_and_blake3_only_without_std() {
    let manifest: toml::Table = include_str!("../Cargo.toml").parse().expect("Cargo.toml parses");
    for (section, allowed) in [("dependencies", ALLOWED), ("build-dependencies", &[][..]), ("dev-dependencies", DEV_ALLOWED)] {
        let Some(deps) = manifest.get(section).and_then(|v| v.as_table()) else { continue };
        for (name, spec) in deps {
            assert!(allowed.contains(&name.as_str()) && spec.get("path").is_none() && spec.get("git").is_none(), "eengine-core must not depend on `{name}` ({section})");
            if section == "dependencies" {
                assert_eq!(spec.get("default-features").and_then(|v| v.as_bool()), Some(false), "`{name}` without its std default features");
            }
        }
    }
    assert!(manifest.get("features").is_none(), "one shape everywhere: no features");
}

#[test]
fn sources_are_pure() {
    let lib = SOURCES[0].1;
    assert!(lib.contains("#![no_std]") && lib.contains("#![forbid(unsafe_code)]"));
    let mut total = 0;
    for (name, src) in SOURCES {
        total += src.len();
        for (i, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for bad in FORBIDDEN_IN_SRC {
                assert!(!code.contains(bad), "{name}:{}: `{bad}` in a pure crate", i + 1);
            }
        }
    }
    assert!(total <= SRC_BUDGET_BYTES, "sources are {total} bytes (budget {SRC_BUDGET_BYTES})");
}
