//! #EDE-359: a device's settings page (This device › General's body,
//! `device:<id>`) drawn HEADLESS over a seeded store: the pictures its move
//! onto one genUI document is judged by. `EXP_SETTINGS_PANE_HEIGHT=2200
//! EXP_SETTINGS_SHOTS=<dir> cargo test -p ui --release -- --ignored
//! settings_device_ --nocapture`.
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::device_settings::DeviceSettingsView;

const DOCTOR: &str = include_str!("../../../../../../packages/domain-contract/fixtures/device-doctor.json");

/// A device-doctor.json case's report, its `checkedAt` now.
fn doctor(case: &str) -> Value {
    let fixture: Value = serde_json::from_str(DOCTOR).expect("the fixture");
    let mut doctor = fixture["cases"].as_array().expect("cases").iter().find(|c| c["name"].as_str() == Some(case)).expect("the case")["doctor"].clone();
    doctor["checkedAt"] = json!(chrono::Utc::now().to_rfc3339());
    doctor
}

/// The signed-in member (`u1`) on a store holding two teams and `row`.
pub(super) fn seeded(row: Value, cx: &mut gpui::App) {
    let root = crate::test_home::tempdir().expect("a home");
    let data = root.path().to_path_buf();
    std::mem::forget(root);
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "https://app.exponential.at", "userId": "u1", "email": "demo@exponential.at", "name": "Demo", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).expect("accounts");
    let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
    cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
    let (changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    std::mem::forget(changes);
    sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
    let c = sync::Store::global(cx).collections().clone();
    c.teams.update(cx, |teams, cx| {
        for team in [json!({"id": "t1", "name": "Exponential", "slug": "exponential"}), json!({"id": "t2", "name": "Acme", "slug": "acme"})] {
            let team: domain::rows::Team = serde_json::from_value(team).expect("a team");
            teams.seed(sync::ShapeRow::key(&team), team);
        }
        cx.notify();
    });
    c.devices.update(cx, |devices, cx| {
        let row: domain::rows::DeviceRow = serde_json::from_value(row).expect("a device row");
        devices.seed(sync::ShapeRow::key(&row), row);
        cx.notify();
    });
}

fn shoot(name: &str, row: Value) {
    shoot_pane_settled(
        name,
        move |window, cx| {
            seeded(row, cx);
            DeviceSettingsView::new_page("row-1".into(), window, cx)
        },
        |_, _| {},
        Some(std::time::Duration::from_millis(900)),
    );
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// A shared server: identity, Default device, Teams (#EXP-2305: Sessions
/// one team, CI, Members' Assistants), Sandbox with a host, the readiness block, the agent defaults,
/// Update and the Danger zone.
#[test]
#[ignore]
fn settings_device_server() {
    shoot("device-server", json!({
        "id": "row-1", "user_id": "u1", "device_id": "dev-build", "label": "build-01", "kind": "server", "platform": "linux", "version": "0.9.0",
        "agents": ["claude", "codex"], "caps": [], "last_seen_at": now(), "shared_team_ids": ["t1"], "assistant_team_ids": [],
        "is_default": false, "sandbox": true, "sandbox_hosts": ["github.com"],
        "launch_defaults": {"agents": {"claude": {"model": "opus", "effort": "high"}, "codex": {"model": "gpt-5.5", "effort": "medium"}}, "defaultAgent": "claude"},
        "doctor": doctor("ready: git + claude, codex missing, computer use off"),
    }));
}

/// Its band carries the model and Work screen rows.
#[test]
#[ignore]
fn settings_device_desktop() {
    shoot("device-desktop", desktop_row());
}

/// Another desktop of mine with Computer use on (also eDE's demo This
/// Device).
pub(super) fn desktop_row() -> Value {
    json!({
        "id": "row-1", "user_id": "u1", "device_id": "dev-laptop", "label": "Laptop", "kind": "desktop", "platform": "linux", "version": "0.9.0",
        "agents": ["claude", "codex"], "caps": [], "last_seen_at": now(), "shared_team_ids": [], "assistant_team_ids": [],
        "is_default": true, "sandbox": false, "sandbox_hosts": [],
        "launch_defaults": {"agents": {"claude": {"model": "opus", "effort": "high"}}, "defaultAgent": "claude", "computerUse": true},
        "doctor": doctor("#EXP-1514: Exponential Desktop offering agent spaces"),
    })
}

/// #EDE-359: the page headless (eDE's This Device): one document with the
/// device's sections, a typed name lands in its `/pane/name`, an agent tab
/// switches the defaults' rows.
#[test]
#[cfg(target_os = "linux")]
fn a_headless_device_page_takes_its_events() {
    let mut cx = headless();
    let view = cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        seeded(desktop_row(), cx);
        cx.new(|cx| DeviceSettingsView::headless("row-1".into(), crate::device_settings::DevicePart::General, std::rc::Rc::new(|_| {}), cx))
    });
    cx.run_until_parked();
    let doc = cx.update(|cx| view.read(cx).document());
    let text = doc["root"].to_string();
    for id in ["identity_group", "default_group", "readiness_block", "defaults_group", "danger_group"] {
        assert!(text.contains(&format!("\"{id}\"")), "{id} is on the page");
    }
    // #EXP-2305 (device-sharing.json `rowCases`): any own device kind has
    // the Teams section; an unshared Linux desktop = Sessions + CI, no
    // Members' Assistants, no Sandbox group or members list.
    for id in ["teams", "teams_sessions", "teams_ci"] {
        assert!(text.contains(&format!("\"{id}\"")), "{id} is on the page");
    }
    for id in ["teams_assistants", "sandbox_group", "members", "runner_block"] {
        assert!(!text.contains(&format!("\"{id}\"")), "{id} is not on the page");
    }
    assert_eq!(doc["data"]["pane"]["name"], "Laptop");
    let (seed, rev) = (doc["seeds"]["pane"].as_u64().expect("the name's seed"), doc["rev"].as_u64());
    let typed = api::bus::DocEvent::Input { name: crate::settings::device_doc::NAME.into(), component_id: "device_name".into(), path: None, value: json!("Laptop 2"), revision: 1, commit: false };
    cx.update(|cx| crate::device_settings::headless_event(&view, typed, cx));
    let tab = api::bus::DocEvent::Action { name: crate::settings::device_doc::AGENT_TAB.into(), event: "change".into(), component_id: "defaults_agent_tabs".into(), context: json!({}), payload: Some(json!({"value": "codex"})) };
    cx.update(|cx| crate::device_settings::headless_event(&view, tab, cx));
    cx.run_until_parked();
    let doc = cx.update(|cx| view.read(cx).document());
    assert_eq!(doc["data"]["pane"]["name"], "Laptop 2");
    assert_eq!(doc["seeds"]["pane"].as_u64(), Some(seed), "typing never moves the seed: the shell takes no echo of it");
    assert_eq!(doc["rev"].as_u64(), rev);
    // A refused host (or label) leaves the stored list as it was, yet the
    // document moves so the shell puts the field back.
    let hosts = api::bus::DocEvent::Action { name: crate::device_sandbox::HOSTS_EVENT.into(), event: "change".into(), component_id: "sandbox_hosts".into(), context: json!({"values": ["not a host!"]}), payload: None };
    cx.update(|cx| crate::device_settings::headless_event(&view, hosts, cx));
    let labels = api::bus::DocEvent::Action { name: crate::ci_run::EVENT_LABELS.into(), event: "change".into(), component_id: "runner-labels".into(), context: json!({}), payload: Some(json!({"values": ["bad label!"]})) };
    cx.update(|cx| crate::device_settings::headless_event(&view, labels, cx));
    cx.run_until_parked();
    let doc = cx.update(|cx| view.read(cx).document());
    assert_eq!(doc["rev"].as_u64(), rev.map(|rev| rev + 2), "each entry moves the document");
    // The row's own rename replaces an untouched draft under a new seed.
    let fresh = cx.update(|cx| cx.new(|cx| DeviceSettingsView::headless("row-1".into(), crate::device_settings::DevicePart::General, std::rc::Rc::new(|_| {}), cx)));
    cx.run_until_parked();
    let renamed = cx.update(|cx| fresh.read(cx).document());
    assert_ne!(renamed["seeds"]["pane"].as_u64(), Some(seed), "another page never reuses a seed the shell took");
    assert!(doc["root"].to_string().contains("Reasoning") || doc["root"].to_string().contains(coding::CodingAgent::Codex.effort_label()), "the Codex rows show");
    std::mem::forget((view, fresh, cx));
}

/// #EDE-359: This Device asked before this machine's row synced answers
/// `{noDevice: true}` (#AOS-1: "not connected to your account yet"), and is built
/// once the row lands (the board never keeps the answer).
#[test]
#[cfg(target_os = "linux")]
fn this_device_is_built_once_its_row_lands() {
    let mut cx = headless();
    let key = "settings:this-device";
    let board = crate::ede_docs::doc_board();
    let own = cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        seeded(json!({"id": "row-0", "user_id": "u1", "device_id": "another", "label": "Other", "kind": "desktop", "platform": "linux", "last_seen_at": now()}), cx);
        crate::ede_docs::show(key, cx);
        steer::persistent_device_id(&cx.global::<crate::AuthContext>().data_dir)
    });
    cx.run_until_parked();
    assert_eq!(board.wait(key, None, std::time::Duration::ZERO).1, json!({"noDevice": true}), "no row yet: not connected (#AOS-1)");
    let mut row = desktop_row();
    row["device_id"] = json!(own);
    cx.update(|cx| {
        let devices = sync::Store::global(cx).collections().devices.clone();
        devices.update(cx, |devices, cx| {
            let row: domain::rows::DeviceRow = serde_json::from_value(row).expect("a device row");
            devices.seed(sync::ShapeRow::key(&row), row);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let doc = board.wait(key, None, std::time::Duration::ZERO).1;
    assert!(doc["root"].is_object() && doc["data"]["pane"]["name"] == "Laptop", "the row landed: the page: {doc}");
    std::mem::forget(cx);
}
