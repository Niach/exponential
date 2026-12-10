//! #EXP-2302: what the hosts (the IDE and the CLI daemon) call: the
//! `devices.models` items of the local genUI models + their runtime, the
//! availability `effectiveGenuiModel` reads, the owner's model commands,
//! and ONE local completion in the training prompt format.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use etalk::device_models::{ModelItem, Needs};
use serde_json::Value;

use crate::{runtime, server, store};

/// The r6 training rows' system prompt (stage A flavour: theme first, then
/// root), word for word.
pub const SYSTEM: &str = "You build user interfaces as A2UI Express with the eui core catalog. Reply with exactly one <a2ui>…</a2ui> block that builds a single surface whose id is `main`: theme first, then root.";

/// The first try's temperature, then the retries' (the bench's).
pub const TEMPERATURE_FIRST: f32 = 0.2;
pub const TEMPERATURE_RETRY: f32 = 0.7;

/// The user turn as the model was trained on it: the request, then the
/// data (`Data:` + a fenced JSON block, one-space indent); a change to a
/// current block is `Current UI:` + the block, then `Change:` + the request.
pub fn user_text(arguments: &Value) -> Result<String, String> {
    let request = arguments["request"].as_str().map(str::trim).filter(|r| !r.is_empty());
    let Some(request) = request else {
        return Err("generate_ui needs a request: what the view shows and does.".to_string());
    };
    let mut text = match arguments["current"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
        Some(current) => format!("Current UI:\n{current}\n\nChange: {request}"),
        None => request.to_string(),
    };
    let data = &arguments["data"];
    if !data.is_null() {
        text.push_str(&format!("\n\nData:\n```json\n{}\n```", one_space_json(data)));
    }
    Ok(text)
}

/// `json.dumps(data, ensure_ascii=False, indent=1)`.
fn one_space_json(value: &Value) -> String {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    serde::Serialize::serialize(value, &mut serializer).ok();
    String::from_utf8(out).unwrap_or_default()
}

/// What the runtime is doing right now (the report reads it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum RuntimeLive {
    #[default]
    Idle,
    Downloading { received: u64 },
    Failed(String),
}

static RUNTIME: Mutex<RuntimeLive> = Mutex::new(RuntimeLive::Idle);

fn runtime_live() -> RuntimeLive {
    RUNTIME.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_runtime_live(live: RuntimeLive) {
    *RUNTIME.lock().unwrap_or_else(|e| e.into_inner()) = live;
}

/// Start the runtime's download in the background unless it is there,
/// running or failed (a failure waits for Retry).
pub fn ensure_runtime_async(data_dir: &Path, retry: bool) {
    if !runtime::supported() || runtime::is_ready(data_dir) {
        return;
    }
    {
        let mut live = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        match &*live {
            RuntimeLive::Downloading { .. } => return,
            RuntimeLive::Failed(_) if !retry => return,
            _ => *live = RuntimeLive::Downloading { received: 0 },
        }
    }
    let data_dir = data_dir.to_path_buf();
    let _ = std::thread::Builder::new().name("genui-local-runtime".into()).spawn(move || {
        let total = runtime::bytes().max(1);
        let result = runtime::ensure(&data_dir, |received, _| {
            // Whole percent steps (the heartbeat changes at most 100 times).
            let step = received * 100 / total * total / 100;
            set_runtime_live(RuntimeLive::Downloading { received: step });
        });
        match result {
            Ok(()) => set_runtime_live(RuntimeLive::Idle),
            Err(err) => {
                log::warn!("genui-local: the runtime download failed: {err}");
                set_runtime_live(RuntimeLive::Failed(etalk::device_models::failure_sentence(&err)));
            }
        }
    });
}

/// The pick the device's genUI model setting holds (`local:<id>` → `id`):
/// the report's `active`.
static ACTIVE: Mutex<Option<String>> = Mutex::new(None);

/// The host applied its settings: `genui_model` is the clamped pick.
pub fn set_genui_model(genui_model: Option<&str>) {
    let id = genui_model.and_then(|m| m.strip_prefix("local:")).map(str::to_string);
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = id;
}

fn active() -> Option<String> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A pull in progress (the destination side of a model-mode transfer).
#[derive(Clone, Debug)]
struct Pull {
    manifest: store::Manifest,
    received: u64,
    error: Option<String>,
}

static PULLS: Mutex<Vec<Pull>> = Mutex::new(Vec::new());

/// A model-mode transfer began pulling `manifest` here.
pub fn pull_started(manifest: &store::Manifest) {
    let mut pulls = PULLS.lock().unwrap_or_else(|e| e.into_inner());
    pulls.retain(|p| p.manifest.id != manifest.id);
    pulls.push(Pull { manifest: manifest.clone(), received: 0, error: None });
}

/// Its counters (whole percent steps are the caller's).
pub fn pull_progress(id: &str, received: u64) {
    if let Some(pull) = PULLS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|p| p.manifest.id == id) {
        pull.received = received;
    }
}

/// It ended: installed (`Ok`) or failed with the device's sentence.
pub fn pull_ended(data_dir: &Path, id: &str, result: Result<(), String>) {
    let mut pulls = PULLS.lock().unwrap_or_else(|e| e.into_inner());
    match result {
        Ok(()) => {
            pulls.retain(|p| p.manifest.id != id);
            drop(pulls);
            ensure_runtime_async(data_dir, false);
        }
        Err(err) => {
            if let Some(pull) = pulls.iter_mut().find(|p| p.manifest.id == id) {
                pull.error = Some(etalk::device_models::failure_sentence(&err));
            }
        }
    }
}

fn item_of(manifest: &store::Manifest, state: &str) -> ModelItem {
    ModelItem {
        id: manifest.id.clone(),
        kind: "ui".into(),
        role: "ui".into(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        quant: manifest.quant.clone(),
        bytes: manifest.bytes,
        state: state.into(),
        needs: Some(Needs { vram_mb: None, ram_mb: Some(manifest.ram_mb()) }),
        sha256: Some(manifest.sha256.clone()),
        ..Default::default()
    }
}

/// The `ui` items + `runtime.genui` of this machine's report. Also keeps
/// the runtime in step: downloaded once a model is installed, dropped when
/// none is left.
pub fn report_items(data_dir: &Path) -> Vec<ModelItem> {
    let installed = store::list(data_dir);
    let active = active();
    let mut items: Vec<ModelItem> = installed
        .iter()
        .map(|manifest| ModelItem { active: Some(active.as_deref() == Some(manifest.id.as_str())), ..item_of(manifest, "installed") })
        .collect();
    for pull in PULLS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        if items.iter().any(|item| item.id == pull.manifest.id) {
            continue;
        }
        let mut item = item_of(&pull.manifest, if pull.error.is_some() { "failed" } else { "downloading" });
        item.received = pull.error.is_none().then_some(pull.received.min(pull.manifest.bytes));
        item.error = pull.error.clone();
        items.push(item);
    }
    if !runtime::supported() {
        return items;
    }
    if installed.is_empty() {
        if runtime::dir(data_dir).exists() && !matches!(runtime_live(), RuntimeLive::Downloading { .. }) {
            runtime::remove(data_dir);
        }
    } else {
        ensure_runtime_async(data_dir, false);
    }
    let mut runtime_item = ModelItem {
        id: runtime::ITEM_ID.into(),
        kind: "runtime".into(),
        role: "uiRuntime".into(),
        name: "llama.cpp".into(),
        version: Some(runtime::VERSION.into()),
        quant: Some(runtime::BACKEND.into()),
        bytes: runtime::bytes(),
        state: "absent".into(),
        ..Default::default()
    };
    if runtime::is_ready(data_dir) {
        runtime_item.state = "installed".into();
        runtime_item.active = Some(!installed.is_empty());
    } else {
        match runtime_live() {
            RuntimeLive::Downloading { received } => {
                runtime_item.state = "downloading".into();
                runtime_item.received = Some(received);
            }
            RuntimeLive::Failed(error) => {
                runtime_item.state = "failed".into();
                runtime_item.error = Some(error);
            }
            RuntimeLive::Idle => {}
        }
    }
    items.push(runtime_item);
    items
}

/// genui-model.json availability: (the installed `ui` ids, localRuntime).
pub fn availability(data_dir: &Path) -> (Vec<String>, bool) {
    let installed = store::list(data_dir).into_iter().map(|m| m.id).collect();
    (installed, runtime::is_ready(data_dir))
}

/// The owner's command on a `ui` model or the UI runtime (device-models
/// commands): `Ok(sentence)` done, `Err(sentence)` refused or failed.
pub fn run(data_dir: &Path, action: &str, model_id: &str) -> Result<String, String> {
    if model_id == runtime::ITEM_ID {
        return match action {
            "retry" => {
                ensure_runtime_async(data_dir, true);
                Ok("llama.cpp downloads again.".into())
            }
            "download" | "remove" | "activate" => Err("The UI runtime comes and goes with the UI generation models.".into()),
            _ => Err(format!("Unknown model action {action}.")),
        };
    }
    match action {
        "remove" => {
            let manifest = store::remove(data_dir, model_id)?;
            if active().as_deref() == Some(model_id) {
                // The setting stays; the chain falls back until it is back.
                log::info!("genui-local: removed the picked model {model_id}");
            }
            Ok(format!("{} removed.", manifest.name))
        }
        "retry" => {
            PULLS.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p.manifest.id != model_id);
            Err("Download it again from your other device in Models.".into())
        }
        "download" => Err("Download it from your other device in Models.".into()),
        // Make active = the device's genUI model setting, saved by the client.
        "activate" => Err("Pick it as the genUI model in this device's settings.".into()),
        _ => Err(format!("Unknown model action {action}.")),
    }
}

/// Whether `model_id` is one of this module's (a `ui` model or the runtime).
pub fn owns(model_id: &str, report_kind: Option<&str>) -> bool {
    model_id == runtime::ITEM_ID || report_kind == Some("ui")
}

/// ONE completion of the local model `id` (attempt 0 = the first try):
/// the raw answer. The grammar is always on.
pub fn complete(data_dir: &Path, id: &str, arguments: &Value, attempt: u32, timeout: Duration, warm: Duration) -> Result<String, String> {
    if store::installed(data_dir, id).is_none() {
        return Err(format!("{id} is not downloaded"));
    }
    if !runtime::is_ready(data_dir) {
        return Err("no local runtime on this device yet".into());
    }
    let model: PathBuf = store::model_file(data_dir, id)?;
    let request = server::Completion {
        system: SYSTEM.to_string(),
        user: user_text(arguments)?,
        grammar: Some(crate::grammar::express_gbnf().to_string()),
        temperature: if attempt == 0 { TEMPERATURE_FIRST } else { TEMPERATURE_RETRY },
        timeout,
    };
    server::global(data_dir, warm).complete(&model, &request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_user_turn_is_the_training_format() {
        assert_eq!(user_text(&json!({"request": " A login form "})).unwrap(), "A login form");
        assert_eq!(
            user_text(&json!({"request": "Show it", "data": {"a": [1, "ü"]}})).unwrap(),
            "Show it\n\nData:\n```json\n{\n \"a\": [\n  1,\n  \"ü\"\n ]\n}\n```"
        );
        assert_eq!(
            user_text(&json!({"request": "Make it red", "current": "<a2ui>\nroot = Text(text=\"x\")\n</a2ui>"})).unwrap(),
            "Current UI:\n<a2ui>\nroot = Text(text=\"x\")\n</a2ui>\n\nChange: Make it red"
        );
        assert!(user_text(&json!({})).is_err());
    }

    #[test]
    fn the_report_lists_imported_models_and_the_runtime() {
        let data = std::env::temp_dir().join(format!("genui-local-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        assert!(report_items(&data).iter().all(|item| item.kind == "runtime"));
        let source = data.join("in.gguf");
        std::fs::write(&source, b"GGUFweights").unwrap();
        store::import(&data, &source, &store::ImportSpec { id: "r6-2b".into(), name: "Express 2B".into(), ..Default::default() }, |_| {}).unwrap();
        set_genui_model(Some("local:r6-2b"));
        // A finished download only; never a network fetch in a unit test.
        set_runtime_live(RuntimeLive::Failed("Offline.".into()));
        let items = report_items(&data);
        let model = items.iter().find(|item| item.id == "r6-2b").unwrap();
        assert_eq!((model.kind.as_str(), model.state.as_str(), model.active), ("ui", "installed", Some(true)));
        assert_eq!(model.sha256.as_deref().map(str::len), Some(64));
        if runtime::supported() {
            let rt = items.iter().find(|item| item.id == runtime::ITEM_ID).unwrap();
            assert_eq!((rt.role.as_str(), rt.state.as_str(), rt.error.as_deref()), ("uiRuntime", "failed", Some("Offline.")));
        }
        set_genui_model(None);
        set_runtime_live(RuntimeLive::Idle);
    }

    #[test]
    fn the_runtime_and_models_answer_their_commands() {
        let data = std::env::temp_dir().join(format!("genui-local-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(run(&data, "remove", runtime::ITEM_ID).is_err());
        assert_eq!(run(&data, "remove", "r6-2b"), Err("This device has no model r6-2b.".into()));
        assert!(run(&data, "activate", "r6-2b").is_err());
    }
}
