//! The phone's `devices.models` block (fixtures/device-models.json): its
//! local LLMs as `llm` items, so every client's Models block shows what the
//! phone holds, what it downloads and which one is active.

use phone_runner::catalog;
use serde_json::{json, Value};

use crate::runner::{LocalModelInfo, ModelStatus};

/// The report's item id of a catalog model.
pub fn item_id(model_id: &str) -> String {
    format!("llm.{model_id}")
}

/// The quantisation in a catalog file name (`…-Q4_K_M.gguf`).
fn quant(file: &str) -> Option<&str> {
    file.strip_suffix(".gguf")?.rsplit('-').next()
}

/// The block as JSON (the `models` input of `devices.register` and
/// `devices.heartbeat`): `downloading` = the model downloading now and
/// its bytes so far, `active` = the loaded (or picked) one.
#[uniffi::export]
pub fn models_report(
    models: Vec<LocalModelInfo>,
    downloading: Option<String>,
    received: u64,
    active: Option<String>,
    ram_bytes: u64,
    free_bytes: Option<u64>,
) -> String {
    let items: Vec<Value> = models
        .iter()
        .map(|model| {
            let spec = catalog::find(&model.id);
            let mut item = json!({
                "id": item_id(&model.id),
                "kind": "llm",
                "role": "llm",
                "name": model.name,
                "bytes": model.bytes,
                "active": active.as_deref() == Some(model.id.as_str()) && model.status == ModelStatus::Ready,
            });
            let state = if downloading.as_deref() == Some(model.id.as_str()) {
                item["received"] = json!(received);
                "downloading"
            } else {
                match model.status {
                    ModelStatus::Ready => "installed",
                    ModelStatus::Absent | ModelStatus::Partial { .. } => "absent",
                }
            };
            item["state"] = json!(state);
            if let Some(spec) = spec {
                if let Some(quant) = quant(spec.file) {
                    item["quant"] = json!(quant);
                }
                item["needs"] = json!({ "ramMb": spec.min_ram >> 20 });
            }
            item
        })
        .collect();
    let mut report = json!({
        "dir": "",
        "hardware": { "ramMb": ram_bytes >> 20 },
        "items": items,
    });
    if let Some(free) = free_bytes {
        report["freeBytes"] = json!(free);
    }
    report.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, status: ModelStatus) -> LocalModelInfo {
        let spec = catalog::find(id).unwrap();
        LocalModelInfo {
            id: id.into(),
            name: spec.name.into(),
            licence: spec.licence.into(),
            bytes: spec.total_bytes(),
            status,
            consented: true,
            recommended: false,
        }
    }

    #[test]
    fn the_block_lists_every_model_with_its_state() {
        let report = models_report(
            vec![info("qwen3.5-2b", ModelStatus::Ready), info("qwen3.5-0.8b", ModelStatus::Partial { bytes: 9 })],
            Some("qwen3.5-0.8b".into()),
            42,
            Some("qwen3.5-2b".into()),
            8 << 30,
            Some(1000),
        );
        let report: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(report["hardware"]["ramMb"], 8192);
        assert_eq!(report["freeBytes"], 1000);
        let items = report["items"].as_array().unwrap();
        assert_eq!(items[0]["id"], "llm.qwen3.5-2b");
        assert_eq!((items[0]["state"].as_str(), items[0]["active"].as_bool()), (Some("installed"), Some(true)));
        assert_eq!(items[0]["quant"], "Q4_K_M");
        assert_eq!(items[0]["needs"]["ramMb"], 6144);
        assert_eq!((items[1]["state"].as_str(), items[1]["received"].as_u64()), (Some("downloading"), Some(42)));
        assert_eq!(items[1]["active"], false);
    }
}
