//! #EXP-2444 (P4a of #EXP-2408): the phones' copy of the fixtures the
//! runtime reads.
//!
//! A few modules read their fixture at RUNTIME (copy, testIds, limits,
//! status tables, the specimen scenario) through `include_str!`. On the
//! desktop the whole file ships, unchanged. The phones link `domain` through
//! `domain-ffi` (in `exponential-mobile-ffi`), where the rest of each file
//! (the `*Cases` test vectors, the `$comment` spec) would be dead weight: for
//! an Android or iOS target this writes each file with only the top-level
//! keys below into `$OUT_DIR/slim/`, and sets `cfg(domain_slim_fixtures)` so
//! `runtime_fixture!` reads those instead.
//!
//! `DOMAIN_SLIM_FIXTURES=1` turns it on for a host build too: the domain
//! suite replays every case against the slim copies that way (the cases
//! themselves come from the full files in the tests), which is what proves
//! the lists below keep everything the runtime reads.

use std::{env, fs, path::Path};

/// (fixture, the top-level keys the runtime reads). Every module that reads
/// a fixture at runtime through `runtime_fixture!` is listed here.
const RUNTIME_KEYS: &[(&str, &[&str])] = &[
    ("ci-page.json", &["copy", "limits", "testIds", "statusTones", "scenario"]),
    ("ci-run.json", &["copy", "liveTailMs", "logMaxLines", "testIds", "jobFilterAbove", "diagnostics"]),
    ("runner-settings.json", &["copy", "defaults", "limits", "testIds", "timeoutOptions", "memoryOptions", "onboarding"]),
    ("code-view.json", &["copy"]),
    ("merge-train.json", &["limits", "copy", "testIds"]),
    ("repo-ci.json", &["copy", "limits", "testIds"]),
    // #EXP-2493 (P5a): the agent settings, dock and prompt group. Their
    // nested blocks carry test vectors too: `prune` drops every `*Cases` /
    // `cases` key and `$comment` below the kept keys.
    ("agent-settings.json", &["fields", "copy", "testIds", "mcpRow", "listRow", "assistant", "coordinator", "lead", "voice", "repository", "rotationAccounts"]),
    ("dock.json", &["copy", "icons", "testIds", "stack", "sheet", "motion", "order", "autoOpenGraceMs"]),
    ("ask-dock.json", &["copy", "icons", "planOptions"]),
    ("schedule-picker.json", &["repeatValues", "dayOfMonthMax", "everyValues", "defaults", "copy", "testIds"]),
    // #EXP-2547 (P6a): the session tree and the Chats list (`SessionIndex`)
    // and what their rows read (previews, titles, badges, sealed rows).
    ("chats.json", &["copy", "testIds", "agentMenu", "surfaceCard", "shell", "transcript", "agentHint", "agentChat"]),
    ("chat-list.json", &["copy", "agentDefaults", "testIds", "recent", "recentChildMinutes"]),
    ("session-card.json", &["copy", "icons", "tones", "testIds", "banner", "bannerIcons", "bannerLabels", "bannerActions", "bannerDevice", "waitingMax", "call"]),
    ("session-chat.json", &["copy", "testIds"]),
    ("chat-express.json", &["gate", "replyEvent", "limits", "copy", "prompt", "layout"]),
    ("sealed-content.json", &["placeholder"]),
    ("transcript-grouping.json", &["layout", "copy", "notices", "checkInSpecimen", "checkInSpecimenAgent", "blank", "ask"]),
    ("plan-card.json", &["copy", "testIds", "tiles", "card", "uploadScheme", "answerText", "stepper", "pages", "answerAttachmentsCaps"]),
    // #EXP-2740: annotate a picture (the viewer's annotate mode, the answer text).
    ("annotation.json", &["copy", "icons", "testIds", "tools", "swatches", "limits", "geometry", "layout", "answerText", "specimen"]),
    ("nav-badges.json", &["max", "tones", "geometry", "destinations", "teamMark"]),
];

/// Drops the test vectors (`*Cases`, `cases`) and the spec prose
/// (`$comment`) nested anywhere under a kept key.
fn prune(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.retain(|key, _| !(key.ends_with("Cases") || key == "cases" || key == "$comment"));
            map.values_mut().for_each(prune);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(prune),
        _ => {}
    }
}

fn main() {
    println!("cargo::rustc-check-cfg=cfg(domain_slim_fixtures)");
    println!("cargo::rerun-if-env-changed=DOMAIN_SLIM_FIXTURES");
    println!("cargo::rerun-if-changed=build.rs");
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let fixtures = Path::new(&manifest).join("../../../../packages/domain-contract/fixtures");
    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("slim");
    fs::create_dir_all(&out).expect("create OUT_DIR/slim");
    for (name, keys) in RUNTIME_KEYS {
        let path = fixtures.join(name);
        println!("cargo::rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let full: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&text).unwrap_or_else(|err| panic!("{name} parses: {err}"));
        let mut slim = serde_json::Map::new();
        for key in *keys {
            let value = full.get(*key).unwrap_or_else(|| panic!("{name} has no top-level `{key}` (build.rs RUNTIME_KEYS)"));
            let mut value = value.clone();
            prune(&mut value);
            slim.insert((*key).to_string(), value);
        }
        fs::write(out.join(name), serde_json::to_string(&slim).expect("serialize")).expect("write slim fixture");
    }
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(target_os.as_str(), "android" | "ios") || env::var("DOMAIN_SLIM_FIXTURES").is_ok_and(|v| v == "1") {
        println!("cargo::rustc-cfg=domain_slim_fixtures");
    }
}
