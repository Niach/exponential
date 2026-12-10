//! #EXP-2248: the host side of `devices.models` (fixtures/device-models.json):
//! the report's wire shape, what the host knows live about the speech
//! worker's downloads (the files on disk are read by
//! `etalk_engine::device_models::report`), and the owner's model commands.
//!
//! Both hosts of the speech worker (the IDE and the CLI daemon) fill
//! [`Live`] from their worker's events and register a [`set_retry`] hook;
//! every register and heartbeat builds the report off it, and a
//! `model_*` command runs through [`run`].

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// The device cap of a build that runs the model commands
/// (device-models.json `cap`).
pub const CAP: &str = "models";

/// `device_commands.kind` → the action (device-models.json `commands`).
pub const COMMANDS: [(&str, &str); 4] =
    [("model_download", "download"), ("model_retry", "retry"), ("model_remove", "remove"), ("model_activate", "activate")];

/// The action of a `model_*` command kind, if it is one.
pub fn action_of(kind: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|(command, _)| *command == kind).map(|(_, action)| *action)
}

/// `devices.models`: what this device holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceModels {
    /// The talk dir, `~`-abbreviated.
    pub dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<Hardware>,
    pub items: Vec<ModelItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpu: Option<String>,
    pub vram_mb: Option<u64>,
    pub ram_mb: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Needs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_mb: Option<u64>,
}

/// One logical model (`voice.stt`, …): several files summed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelItem {
    pub id: String,
    /// voice | ui | llm | runtime
    pub kind: String,
    /// stt | vad | tts | wake | runtime | ui | llm
    pub role: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quant: Option<String>,
    pub bytes: u64,
    /// installed | bundled | downloading | queued | failed | absent | unsupported
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Needs>,
    /// #EXP-2302: an imported `ui` model's manifest hash (the server moves
    /// `ui` items into the owner-only `models_private`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// The kinds Voice manages (device-models.json `kinds[].managed`): it
/// downloads them on the voice device and drops them when the device stops
/// being one, so nobody downloads or removes them by hand.
pub fn managed(kind: &str) -> bool {
    matches!(kind, "voice" | "runtime")
}

/// What the host knows of its speech worker right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// The worker runs here for the voice (speech to text, voice activity,
    /// speech and their runtime are in use).
    pub voice: bool,
    /// The wake word listens here with a model (its files are in use).
    pub wake: bool,
    /// The worker said there is no usable GPU for the speech.
    pub no_gpu: bool,
    /// The last download failure (the worker's sentence) while it stands.
    pub failure: Option<String>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

type RetryHook = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;
static RETRY: Mutex<Option<RetryHook>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The host's live state (the report reads it).
pub fn set_live(live: Live) {
    *lock(&LIVE) = Some(live);
}

pub fn live() -> Live {
    lock(&LIVE).clone().unwrap_or_default()
}

/// The host's "start the downloads now" (the worker skips its backoff).
pub fn set_retry(hook: impl Fn() -> Result<(), String> + Send + Sync + 'static) {
    *lock(&RETRY) = Some(Arc::new(hook));
}

/// Run the host's retry hook.
pub fn retry() -> Result<(), String> {
    let hook = lock(&RETRY).clone();
    match hook {
        Some(hook) => hook(),
        None => Err(VOICE_OFF.into()),
    }
}

/// What an action on one model does on this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Start its download now (the worker skips its backoff).
    Retry,
}

const VOICE_OFF: &str = "Voice is off on this device, so it downloads nothing.";

/// The device's answer to `action` on `model_id` (`report` = its report
/// now): what to do, or the sentence a refusal completes the command with.
pub fn plan(action: &str, model_id: &str, report: &DeviceModels) -> Result<Plan, String> {
    let Some(item) = report.items.iter().find(|item| item.id == model_id) else {
        return Err(format!("This device has no model {model_id}."));
    };
    if managed(&item.kind) {
        return match action {
            "retry" => match item.state.as_str() {
                "installed" | "bundled" => Err(format!("{} is already on this device.", item.name)),
                "unsupported" => Err(format!("{} does not run on this device.", item.name)),
                _ if item.active != Some(true) && item.kind != "runtime" => Err(VOICE_OFF.into()),
                _ => Ok(Plan::Retry),
            },
            "download" => Err("Voice downloads its models itself on your voice device.".into()),
            "remove" => Err("Voice manages its models: they go when this device stops being your voice device.".into()),
            "activate" => Err("Voice picks its models itself.".into()),
            _ => Err(format!("Unknown model action {action}.")),
        };
    }
    // UI generation (#EXP-2302) runs through `genui_local::local::run` on
    // the hosts; anything else ships in no build yet.
    Err(format!("{} cannot be managed by this version of the app.", item.name))
}

/// Run `action` on `model_id`: `Ok` = done (the completion's sentence),
/// `Err` = refused or failed (the sentence).
pub fn run(action: &str, model_id: &str, report: &DeviceModels) -> Result<String, String> {
    match plan(action, model_id, report)? {
        Plan::Retry => retry().map(|()| format!("{} downloads again.", name_of(model_id, report))),
    }
}

fn name_of<'a>(model_id: &'a str, report: &'a DeviceModels) -> &'a str {
    report.items.iter().find(|item| item.id == model_id).map_or(model_id, |item| item.name.as_str())
}

/// A failure as the report says it: the worker's own sentence, a checksum
/// mismatch in words, at most 200 characters.
pub fn failure_sentence(error: &str) -> String {
    if error.contains("failed verification") || error.contains("larger than its pinned") {
        return "Checksum mismatch: the file was discarded.".into();
    }
    let error = error.trim();
    let mut sentence: String = error.chars().take(200).collect();
    if let Some(first) = sentence.get(..1) {
        sentence = format!("{}{}", first.to_uppercase(), &sentence[1..]);
    }
    if !sentence.is_empty() && !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

/// `path` with the home directory written `~`.
pub fn abbreviate_home(path: &std::path::Path, home: Option<&std::path::Path>) -> String {
    if let Some(rest) = home.and_then(|home| path.strip_prefix(home).ok()) {
        let rest = rest.to_string_lossy();
        return if rest.is_empty() { "~".into() } else { format!("~/{rest}") };
    }
    path.to_string_lossy().into_owned()
}

/// The report's change key for the heartbeat (`received` already moves in
/// whole percent steps, see the builder).
pub fn key(report: &DeviceModels) -> String {
    serde_json::to_string(report).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: &str, state: &str, active: bool) -> ModelItem {
        ModelItem {
            id: id.into(),
            kind: kind.into(),
            role: id.split('.').nth(1).unwrap_or("ui").into(),
            name: format!("{id} model"),
            bytes: 10,
            state: state.into(),
            active: Some(active),
            ..Default::default()
        }
    }

    fn report(items: Vec<ModelItem>) -> DeviceModels {
        DeviceModels { dir: "~/talk".into(), items, ..Default::default() }
    }

    #[test]
    fn the_wire_is_camel_case_and_skips_what_is_unknown() {
        let mut stt = item("voice.stt", "voice", "downloading", true);
        stt.received = Some(5);
        stt.needs = Some(Needs { vram_mb: Some(1638), ram_mb: None });
        let models = DeviceModels {
            dir: "~/talk".into(),
            free_bytes: Some(7),
            hardware: Some(Hardware { gpu: Some("RTX".into()), vram_mb: Some(24564), ram_mb: None }),
            items: vec![stt],
        };
        let json = serde_json::to_value(&models).unwrap();
        assert_eq!(json["freeBytes"], 7);
        assert_eq!(json["hardware"]["vramMb"], 24564);
        assert_eq!(json["hardware"]["ramMb"], serde_json::Value::Null);
        assert_eq!(json["items"][0]["needs"], serde_json::json!({"vramMb": 1638}));
        assert!(json["items"][0].get("error").is_none());
        assert_eq!(serde_json::from_value::<DeviceModels>(json).unwrap(), models);
    }

    /// device-models.json's `cap` and `commands`, and the managed kinds.
    #[test]
    fn the_contract_matches_the_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/device-models.json")).unwrap();
        assert_eq!(fixture["cap"], CAP);
        for (command, action) in COMMANDS {
            assert_eq!(fixture["commands"][action], command);
        }
        assert_eq!(fixture["commands"].as_object().unwrap().len(), COMMANDS.len());
        for kind in fixture["kinds"].as_array().unwrap() {
            assert_eq!(kind["managed"].as_bool().unwrap(), managed(kind["kind"].as_str().unwrap()), "{kind}");
        }
    }

    #[test]
    fn commands_map_to_actions() {
        assert_eq!(action_of("model_retry"), Some("retry"));
        assert_eq!(action_of("model_remove"), Some("remove"));
        assert_eq!(action_of("agent_login"), None);
    }

    #[test]
    fn managed_models_only_retry() {
        let models = report(vec![
            item("voice.stt", "voice", "failed", true),
            item("voice.tts", "voice", "installed", true),
            item("voice.vad", "voice", "absent", false),
            item("runtime.speech", "runtime", "failed", false),
            item("ui.2b", "ui", "absent", false),
        ]);
        assert_eq!(plan("retry", "voice.stt", &models), Ok(Plan::Retry));
        assert_eq!(plan("retry", "runtime.speech", &models), Ok(Plan::Retry));
        assert!(plan("retry", "voice.tts", &models).unwrap_err().contains("already"));
        assert_eq!(plan("retry", "voice.vad", &models), Err(VOICE_OFF.into()));
        for action in ["download", "remove", "activate"] {
            assert!(plan(action, "voice.stt", &models).is_err(), "{action}");
        }
        assert!(plan("download", "ui.2b", &models).unwrap_err().contains("this version"));
        assert_eq!(plan("retry", "llm.x", &models), Err("This device has no model llm.x.".into()));
    }

    #[test]
    fn retry_runs_the_hosts_hook() {
        let models = report(vec![item("voice.stt", "voice", "failed", true)]);
        *lock(&RETRY) = None;
        assert_eq!(run("retry", "voice.stt", &models), Err(VOICE_OFF.into()));
        set_retry(|| Ok(()));
        assert_eq!(run("retry", "voice.stt", &models), Ok("voice.stt model downloads again.".into()));
        set_retry(|| Err("the worker is gone".into()));
        assert_eq!(run("retry", "voice.stt", &models), Err("the worker is gone".into()));
        *lock(&RETRY) = None;
    }

    #[test]
    fn failures_read_as_sentences() {
        assert_eq!(failure_sentence("parakeet failed verification (sha256 00)"), "Checksum mismatch: the file was discarded.");
        assert_eq!(failure_sentence("download https://x: connection refused"), "Download https://x: connection refused.");
        assert_eq!(failure_sentence("Network unreachable."), "Network unreachable.");
        assert_eq!(failure_sentence(&"x".repeat(300)).chars().count(), 201);
    }

    #[test]
    fn home_is_abbreviated() {
        let home = std::path::Path::new("/home/a");
        assert_eq!(abbreviate_home(std::path::Path::new("/home/a/.local/share/exponential/talk"), Some(home)), "~/.local/share/exponential/talk");
        assert_eq!(abbreviate_home(std::path::Path::new("/srv/talk"), Some(home)), "/srv/talk");
    }
}
