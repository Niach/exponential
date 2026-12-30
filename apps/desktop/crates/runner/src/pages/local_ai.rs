//! #AOS-4: `settings:local-ai`, the models that run on this computer: the
//! base models a person can download while our adapter for them is here
//! (genui-local `base`) and the ones imported here. With neither, arcOS does
//! not list the page. The rows are the Models block's (device-models.json, drawn
//! by [`domain::device_models::row_node`]); works with no account. Which job a
//! model does is the Models page's, so a row offers only Download, Retry
//! and Remove here.

use std::path::{Path, PathBuf};

use api::bus::DocEvent;
use domain::device_models::{copy, device_models_view, row_node, Context, DeviceModels, Row, EVENT_ACTION, EVENT_MENU};
use serde_json::{json, Value};

use super::{Page, Shared, DIALOG_EVENT};

pub const KEY: &str = "settings:local-ai";
pub const SURFACE: &str = "settings-local-ai";

/// What a row does here.
const ACTIONS: [&str; 3] = ["download", "retry", "remove"];

pub struct LocalAi {
    dir: PathBuf,
    /// The model whose Remove waits for its confirm: (seq, id, name).
    confirm: Option<(u64, String, String)>,
    seq: u64,
    /// The goldens' items.
    demo: Option<Value>,
}

impl LocalAi {
    pub fn new(dir: &Path) -> LocalAi {
        LocalAi { dir: dir.to_path_buf(), confirm: None, seq: 0, demo: None }
    }

    /// The goldens: the larger model here, the smaller one not.
    pub fn demo(dir: &Path) -> LocalAi {
        let items: Vec<Value> = genui_local::base::BASES
            .iter()
            .enumerate()
            .map(|(at, base)| {
                let model = base.manifest();
                json!({"id": model.id, "kind": "ui", "role": "ui", "name": model.name, "quant": model.quant, "bytes": model.bytes,
                    "state": if at == 0 { "installed" } else { "absent" }, "needs": {"ramMb": model.ram_mb()}})
            })
            .collect();
        LocalAi { demo: Some(Value::Array(items)), ..LocalAi::new(dir) }
    }

    /// The rows: every model, then the runtime while it loads or failed.
    fn rows(&self) -> Vec<Row> {
        let items = self.demo.clone().unwrap_or_else(|| serde_json::to_value(genui_local::local::report_items(&self.dir)).unwrap_or_default());
        let report = DeviceModels::parse(Some(&json!({"dir": "", "items": items})));
        let here = Context { local: true, owner: true, online: true, capable: true, ..Default::default() };
        let mut rows: Vec<Row> = device_models_view(report.as_ref(), &here)
            .map(|view| view.groups.into_iter().flat_map(|group| {
                let runtime = group.kind == "runtime";
                group.rows.into_iter().filter(move |row| !runtime || row.progress.is_some() || row.alert.is_some())
            }).collect())
            .unwrap_or_default();
        for row in &mut rows {
            row.menu.retain(|item| ACTIONS.contains(&item.action.as_str()));
        }
        rows
    }
}

impl Page for LocalAi {
    fn surface(&self) -> &'static str {
        SURFACE
    }

    fn build(&mut self, _shared: &Shared) -> (Value, Value) {
        let rows: Vec<Value> = self.rows().iter().map(row_node).collect();
        let root = json!({"id": "local_ai_section", "component": "Section", "props": {"title": "Local AI", "icon": "settings-models"}, "children": rows});
        (root, json!({}))
    }

    fn dialog(&self) -> Value {
        let Some((seq, _, name)) = &self.confirm else { return Value::Null };
        json!({"seq": seq, "title": copy("removeConfirm").replace("{name}", name), "message": "", "ok": domain::device_models::DEVICE_MODELS["actions"]["remove"]["label"], "danger": true})
    }

    fn event(&mut self, event: DocEvent, _shared: &Shared) -> Result<(), String> {
        let DocEvent::Action { name, context, payload, .. } = event else { return Ok(()) };
        let (action, id) = match name.as_str() {
            DIALOG_EVENT => {
                let Some((seq, id, _)) = self.confirm.take() else { return Ok(()) };
                if context["ok"] != json!(true) || context["seq"].as_u64() != Some(seq) {
                    return Ok(());
                }
                return genui_local::local::run(&self.dir, "remove", &id).map(|_| ());
            }
            EVENT_ACTION => (context["action"].as_str().unwrap_or_default().to_string(), context["id"].as_str().unwrap_or_default().to_string()),
            EVENT_MENU => {
                let picked = payload.as_ref().and_then(|payload| payload["value"].as_str()).unwrap_or_default();
                (picked.to_string(), context["id"].as_str().unwrap_or_default().to_string())
            }
            _ => return Ok(()),
        };
        // Only what the page offers now.
        let rows = self.rows();
        let Some(row) = rows.iter().find(|row| row.id == id) else { return Ok(()) };
        if action == "remove" && row.menu.iter().any(|item| item.action == action) {
            self.seq += 1;
            self.confirm = Some((self.seq, id, row.title.clone()));
            return Ok(());
        }
        if row.button.as_ref().is_some_and(|button| button.action == action) {
            return genui_local::local::run(&self.dir, &action, &id).map(|_| ());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(page: &mut LocalAi, name: &str, context: Value, payload: Option<Value>) {
        page.event(DocEvent::Action { name: name.into(), event: "press".into(), component_id: String::new(), context, payload }, &Shared::default()).unwrap();
    }

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-local-ai-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Nothing starts by itself: a model waits for its Download, and is
    /// there only with our adapter for it.
    #[test]
    fn a_computer_with_the_adapters_offers_the_downloads_with_their_real_size() {
        if !genui_local::runtime::supported() {
            return;
        }
        let dir = temp();
        assert!(LocalAi::new(&dir).rows().is_empty());
        for base in genui_local::base::BASES {
            let model = genui_local::store::model_dir(&dir, base.id).unwrap();
            std::fs::create_dir_all(&model).unwrap();
            std::fs::write(model.join(genui_local::weights::ADAPTER_FILE), b"GGUFadapter").unwrap();
        }
        let rows = LocalAi::new(&dir).rows();
        let seen: Vec<_> = rows.iter().map(|row| (row.title.as_str(), row.button.as_ref().map(|b| b.action.as_str()))).collect();
        assert_eq!(seen, [("Qwen3.5 4B", Some("download")), ("Qwen3.5 2B", Some("download"))]);
        assert!(rows[0].subtitle.contains("2.7 GB") && rows[1].subtitle.contains("1.3 GB"), "{rows:?}");
        assert!(genui_local::store::list(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_asks_first_and_no_row_picks_a_job() {
        let dir = temp();
        let file = dir.join("m.gguf");
        std::fs::write(&file, b"GGUFweights").unwrap();
        let spec = genui_local::store::ImportSpec { id: "qwen3.5-4b".into(), name: "Qwen3.5 4B".into(), ..Default::default() };
        genui_local::store::import(&dir, &file, &spec, |_| {}).unwrap();
        // The runtime is not fetched in a test: the row alone.
        let mut page = LocalAi { demo: Some(json!([{"id": "qwen3.5-4b", "kind": "ui", "role": "ui", "name": "Qwen3.5 4B", "bytes": 11, "state": "installed"}])), ..LocalAi::new(&dir) };
        assert_eq!(page.rows()[0].menu.iter().map(|item| item.action.as_str()).collect::<Vec<_>>(), ["remove"]);
        act(&mut page, EVENT_MENU, json!({"id": "qwen3.5-4b"}), Some(json!({"value": "activate"})));
        assert_eq!(page.dialog(), Value::Null);
        for (ok, left) in [(false, 1), (true, 0)] {
            act(&mut page, EVENT_MENU, json!({"id": "qwen3.5-4b"}), Some(json!({"value": "remove"})));
            let dialog = page.dialog();
            assert!(dialog["title"].as_str().unwrap().contains("Qwen3.5 4B"), "{dialog}");
            act(&mut page, DIALOG_EVENT, json!({"ok": ok, "seq": dialog["seq"]}), None);
            assert_eq!((page.dialog(), genui_local::store::list(&dir).len()), (Value::Null, left));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
