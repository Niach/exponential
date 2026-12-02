//! #EXP-2312: the Codex version-drift gate. The adapter speaks codex's
//! app-server protocol, whose method enums move every release. This test
//! holds it to a snapshot of the MANAGED pin's own schema
//! (`fixtures/codex/protocol.json`, written by `snapshot-protocol.py` from
//! `codex app-server generate-json-schema`):
//!
//! - the snapshot is of the pinned build (bumping the pin without a fresh
//!   snapshot fails here);
//! - every method name the adapter sends or reads exists in that codex, or is
//!   a documented compat name for an older one;
//! - every top-level param the adapter sends is one that codex declares.

use std::collections::BTreeSet;

use engine::adapters::codex_wire::{self, CodexMode, TurnRequest};
use serde_json::{json, Value};

const SNAPSHOT: &str = include_str!("fixtures/codex/protocol.json");
const SOURCES: [(&str, &str); 3] = [
    ("codex.rs", include_str!("../../eagent/src/engine/adapters/codex.rs")),
    ("codex_wire.rs", include_str!("../../eagent/src/engine/adapters/codex_wire.rs")),
    ("codex_app_server.rs", include_str!("../../eagent/src/codex_app_server.rs")),
];

/// Names the adapter still reads for an OLDER codex (the doctor's floor is
/// `MIN_CODEX_ACP_VERSION`); the pin no longer sends them.
const COMPAT_NAMES: [&str; 2] = [
    // ≤ 0.144: a failed turn had its own notification; now `turn/completed`
    // with `status: failed`.
    "turn/failed",
    // ≤ 0.144: in-place item updates; now `item/completed`.
    "item/updated",
];

fn snapshot() -> Value {
    serde_json::from_str(SNAPSHOT).expect("protocol.json is JSON")
}

fn names(snapshot: &Value, key: &str) -> BTreeSet<String> {
    snapshot[key]
        .as_array()
        .unwrap_or_else(|| panic!("protocol.json has no {key}"))
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect()
}

/// `"word/word…"` string literals of `source` outside its test module and the
/// opt-out list (the app-server ignores an opt-out it does not know).
fn method_literals(source: &str) -> BTreeSet<String> {
    let body = source.split("#[cfg(test)]").next().unwrap_or(source);
    let body = match body.find("pub const OPT_OUT_NOTIFICATIONS") {
        Some(start) => {
            let end = body[start..].find("];").map(|end| start + end + 2).unwrap_or(body.len());
            format!("{}{}", &body[..start], &body[end..])
        }
        None => body.to_string(),
    };
    let mut found = BTreeSet::new();
    for (index, _) in body.match_indices('"') {
        let rest = &body[index + 1..];
        let Some(end) = rest.find('"') else { continue };
        let literal = &rest[..end];
        let shaped = literal.contains('/')
            && literal.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && literal.chars().all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '_')
            && literal.split('/').all(|part| !part.is_empty());
        if shaped {
            found.insert(literal.to_string());
        }
    }
    found
}

#[test]
fn the_snapshot_is_of_the_managed_pin() {
    assert_eq!(
        snapshot()["version"].as_str(),
        Some(coding::managed_codex::PINNED_VERSION),
        "managed_codex::PINNED_VERSION moved: refresh fixtures/codex/protocol.json with snapshot-protocol.py"
    );
}

#[test]
fn every_method_the_adapter_speaks_exists_in_the_pinned_codex() {
    let snapshot = snapshot();
    let mut known = BTreeSet::new();
    for key in ["clientRequests", "clientNotifications", "serverNotifications", "serverRequests"] {
        known.extend(names(&snapshot, key));
    }
    let mut unknown = Vec::new();
    for (file, source) in SOURCES {
        for literal in method_literals(source) {
            if !known.contains(&literal) && !COMPAT_NAMES.contains(&literal.as_str()) {
                unknown.push(format!("{file}: {literal}"));
            }
        }
    }
    assert!(unknown.is_empty(), "methods the pinned codex does not know: {unknown:#?}");
    // The gate actually reads the adapter: its core calls are in there.
    let spoken: BTreeSet<String> = SOURCES.iter().flat_map(|(_, source)| method_literals(source)).collect();
    for core in ["thread/start", "turn/start", "turn/interrupt", "item/completed", "turn/completed"] {
        assert!(spoken.contains(core), "{core} not found in the adapter sources");
    }
}

fn keys(params: &Value) -> BTreeSet<String> {
    params.as_object().expect("params are an object").keys().cloned().collect()
}

#[test]
fn every_param_the_adapter_sends_is_declared_by_the_pinned_codex() {
    let snapshot = snapshot();
    let declared = |method: &str| -> BTreeSet<String> {
        snapshot["params"][method]
            .as_array()
            .unwrap_or_else(|| panic!("protocol.json has no params for {method}"))
            .iter()
            .filter_map(|value| value.as_str().map(str::to_string))
            .collect()
    };
    let cwd = std::path::Path::new("/work/tree");
    let roots = vec![cwd.to_path_buf()];
    let input = [json!({ "type": "text", "text": "hi", "text_elements": [] })];
    let sent = [
        ("thread/start", codex_wire::thread_start_params(cwd, json!({}), Some("be brief"))),
        ("thread/resume", codex_wire::thread_resume_params("t", cwd, json!({}), Some("be brief"))),
        ("thread/read", codex_wire::thread_read_params("t", true)),
        ("thread/list", codex_wire::thread_list_params(Some(cwd), Some("c"))),
        ("thread/compact/start", codex_wire::thread_compact_start_params("t")),
        ("turn/steer", codex_wire::turn_steer_params("t", "u", &input)),
        ("turn/interrupt", codex_wire::turn_interrupt_params("t", "u")),
        ("model/list", codex_wire::model_list_params(Some("c"))),
        ("skills/extraRoots/set", codex_wire::skills_extra_roots_params(cwd)),
        (
            "turn/start",
            codex_wire::turn_start_request(&TurnRequest {
                thread_id: "t",
                input: &input,
                model: Some("gpt-6-luna"),
                effort: Some("low"),
                mode: CodexMode::AgentFullAccess,
                service_tier: Some("fast"),
                writable_roots: &roots,
            }),
        ),
    ];
    let mut undeclared = Vec::new();
    for (method, params) in &sent {
        let declared = declared(method);
        for key in keys(params) {
            if !declared.contains(&key) {
                undeclared.push(format!("{method}.{key}"));
            }
        }
    }
    assert!(undeclared.is_empty(), "params the pinned codex does not declare: {undeclared:#?}");
}
