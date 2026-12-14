//! #EXP-2746 (`packages/domain-contract/fixtures/phone-runner.json`): a
//! phone as a device that runs sessions on its on-device model, as the
//! desktop's launch composer offers it. The Rust twin of the web's
//! `@exp/domain-contract/phone-runner` reference (the agent's and models'
//! labels, what a phone's models report holds); the phones themselves run
//! `phone-runner-ffi`.

use crate::device_models::DeviceModels;
use crate::rows::DeviceRow;

/// The device kind of a phone (contract `deviceKind`).
pub const PHONE_KIND: &str = "phone";

/// The phone's agent (contract `localAgent`).
pub const LOCAL_AGENT: &str = crate::contract::LOCAL_AGENT_VALUES[0];

/// The cap a phone that runs sessions advertises.
pub const LOCAL_MODEL_CAP: &str = "local-model";

/// The fixture's `agentLabel`: the `local` agent's display label.
pub const AGENT_LABEL: &str = "On-device";

/// The fixture's `modelLabels`, in contract `localModel` order.
pub const MODEL_LABELS: &[(&str, &str)] = &[("qwen3.5-2b", "Qwen 3.5 2B"), ("qwen3.5-0.8b", "Qwen 3.5 0.8B")];

/// The `devices.models` item id prefix a phone reports a local model under.
const ITEM_PREFIX: &str = "llm.";

/// `agent` is a phone's on-device agent (no login, effort, MCP servers,
/// skills, computer use or repository).
pub fn is_local_agent(agent: Option<&str>) -> bool {
    agent == Some(LOCAL_AGENT)
}

/// A local model's label (`modelLabels`); the id for one this build does
/// not know.
pub fn model_label(id: &str) -> String {
    MODEL_LABELS
        .iter()
        .find(|(model, _)| *model == id)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| id.to_string())
}

/// The `devices.models` item id of the local model `id`.
pub fn model_item_id(id: &str) -> String {
    format!("{ITEM_PREFIX}{id}")
}

/// The local models the phone's report holds (state `installed`), by their
/// `localModel` id, in report order.
pub fn installed_local_models(models: Option<&DeviceModels>) -> Vec<String> {
    models
        .map(|models| {
            models
                .items
                .iter()
                .filter(|item| item.state == "installed")
                .filter_map(|item| item.id.strip_prefix(ITEM_PREFIX).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The model a send without a pick runs on: the active installed one, else
/// the first installed one, else `None` (no model = no pickup).
pub fn active_local_model(models: Option<&DeviceModels>) -> Option<String> {
    let models = models?;
    let installed = models.items.iter().filter(|item| item.state == "installed" && item.id.starts_with(ITEM_PREFIX));
    let pick = installed.clone().find(|item| item.active == Some(true)).or_else(|| installed.clone().next())?;
    pick.id.strip_prefix(ITEM_PREFIX).map(str::to_string)
}

/// One row of a phone's Model picker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LocalModelChoice {
    /// The contract `localModel` id (what the send's `model` carries).
    pub id: String,
    /// `modelLabels`.
    pub label: String,
    /// The phone does not hold it (no `llm.<id>` installed): shown, never
    /// pickable.
    pub disabled: bool,
}

/// The Model picker's rows for a phone: every contract `localModel` by its
/// label, each disabled until the phone's report holds it installed.
pub fn local_model_choices(models: Option<&DeviceModels>) -> Vec<LocalModelChoice> {
    let installed = installed_local_models(models);
    crate::contract::LOCAL_MODEL_VALUES
        .iter()
        .map(|id| LocalModelChoice {
            id: (*id).to_string(),
            label: model_label(id),
            disabled: !installed.iter().any(|held| held == id),
        })
        .collect()
}

/// The model a phone's launch starts on: its active model, else the first
/// contract model (the send is then refused by the phone's own gate, never
/// silently re-targeted).
pub fn seed_local_model(models: Option<&DeviceModels>) -> String {
    active_local_model(models).unwrap_or_else(|| crate::contract::LOCAL_MODEL_VALUES[0].to_string())
}

/// What the launch composer runs on a phone row: `Some(models report)` when
/// the row is a phone advertising the `local` agent (it holds a model), else
/// `None`. A desktop or server never runs `local`; a phone never runs a
/// coding agent.
pub fn runnable_phone(row: &DeviceRow) -> Option<Option<DeviceModels>> {
    if !row.is_phone() || !row.agent_ids().iter().any(|agent| agent == LOCAL_AGENT) {
        return None;
    }
    Some(DeviceModels::parse(row.models.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/phone-runner.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }

    fn report(items: Value) -> DeviceModels {
        DeviceModels::parse(Some(&json!({ "items": items }))).unwrap()
    }

    #[test]
    fn the_labels_are_the_fixtures() {
        let f = fixture();
        assert_eq!(f["agentLabel"], AGENT_LABEL);
        let labels = f["modelLabels"].as_object().unwrap();
        assert_eq!(labels.len(), MODEL_LABELS.len());
        for (id, label) in MODEL_LABELS {
            assert_eq!(labels[*id], *label);
        }
        // Every contract model has a label.
        for id in crate::contract::LOCAL_MODEL_VALUES {
            assert!(labels.contains_key(*id), "{id}");
        }
        assert_eq!(f["doctor"]["key"], LOCAL_AGENT);
        assert_eq!(model_label("qwen3.5-2b"), "Qwen 3.5 2B");
        assert_eq!(model_label("future-model"), "future-model");
    }

    #[test]
    fn a_model_is_pickable_only_while_installed() {
        let models = report(json!([
            { "id": "llm.qwen3.5-0.8b", "state": "installed", "active": true },
            { "id": "llm.qwen3.5-2b", "state": "downloading" },
            { "id": "ui.something", "state": "installed" },
        ]));
        assert_eq!(installed_local_models(Some(&models)), vec!["qwen3.5-0.8b"]);
        let choices = local_model_choices(Some(&models));
        assert_eq!(
            choices,
            vec![
                LocalModelChoice { id: "qwen3.5-2b".into(), label: "Qwen 3.5 2B".into(), disabled: true },
                LocalModelChoice { id: "qwen3.5-0.8b".into(), label: "Qwen 3.5 0.8B".into(), disabled: false },
            ]
        );
        // No report: every model listed, none pickable.
        assert!(local_model_choices(None).iter().all(|choice| choice.disabled));
    }

    #[test]
    fn the_seed_is_the_active_model() {
        let active = report(json!([
            { "id": "llm.qwen3.5-2b", "state": "installed" },
            { "id": "llm.qwen3.5-0.8b", "state": "installed", "active": true },
        ]));
        assert_eq!(active_local_model(Some(&active)).as_deref(), Some("qwen3.5-0.8b"));
        assert_eq!(seed_local_model(Some(&active)), "qwen3.5-0.8b");
        // None active: the first installed one.
        let first = report(json!([
            { "id": "llm.qwen3.5-2b", "state": "absent", "active": true },
            { "id": "llm.qwen3.5-0.8b", "state": "installed" },
        ]));
        assert_eq!(seed_local_model(Some(&first)), "qwen3.5-0.8b");
        // Nothing installed: no active model, the seed is the first contract model.
        assert_eq!(active_local_model(None), None);
        assert_eq!(seed_local_model(None), "qwen3.5-2b");
    }

    fn row(kind: &str, agents: Value) -> DeviceRow {
        serde_json::from_value(json!({
            "id": "row-1",
            "kind": kind,
            "agents": agents,
            "models": { "items": [{ "id": "llm.qwen3.5-2b", "state": "installed", "active": true }] },
        }))
        .unwrap()
    }

    #[test]
    fn only_a_phone_advertising_local_runs_it() {
        let phone = runnable_phone(&row("phone", json!(["local"]))).expect("a phone with a model runs local");
        assert_eq!(seed_local_model(phone.as_ref()), "qwen3.5-2b");
        // A phone without a model advertises no agent.
        assert!(runnable_phone(&row("phone", json!([]))).is_none());
        // A desktop or server never runs `local`, whatever it advertises.
        assert!(runnable_phone(&row("desktop", json!(["local", "claude"]))).is_none());
        assert!(runnable_phone(&row("server", json!(["local"]))).is_none());
        assert!(is_local_agent(Some("local")));
        assert!(!is_local_agent(Some("claude")));
        assert!(!is_local_agent(None));
    }
}
