//! #EXP-2524 — THE genUI MODEL of a device, the pure half ×4
//! (`packages/domain-contract/fixtures/genui-model.json`; TS reference
//! `packages/domain-contract/src/genui-model.ts`): the device-settings block
//! (`genui_model_view`), the device's own pick of what `generate_ui` runs on
//! (`effective_genui_model`), the clamp, the login rule and the tool's error
//! text. The fixture's `$comment` holds the rules; copy, the hosted list and
//! the tool definition are read off the fixture itself. Replayed over every
//! case list below, byte for byte.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::device_models::{device_model_items, DeviceModels, Peer};

const GENUI_MODEL_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/genui-model.json");

/// genui-model.json as parsed once.
pub static GENUI_MODEL: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(GENUI_MODEL_JSON).expect("genui-model.json parses"));

static LOCAL_ID: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(str_at(&GENUI_MODEL["localIdPattern"])).expect("localIdPattern compiles"));

fn str_at(value: &'static Value) -> &'static str {
    value.as_str().unwrap_or_default()
}

/// genui-model.json `copy.<path>`.
pub fn copy(path: &str) -> &'static str {
    str_at(path.split('.').fold(&GENUI_MODEL["copy"], |value, key| &value[key]))
}

/// genui-model.json `testIds.<key>`.
pub fn test_id(key: &str) -> &'static str {
    str_at(&GENUI_MODEL["testIds"][key])
}

/// The device cap of a build that reads the setting and serves the tool.
pub fn cap() -> &'static str {
    str_at(&GENUI_MODEL["cap"])
}

/// The stored value of Off (never stored for the model, only the fallback).
pub fn off() -> &'static str {
    str_at(&GENUI_MODEL["off"])
}

pub fn local_prefix() -> &'static str {
    str_at(&GENUI_MODEL["localPrefix"])
}

pub fn fallback_default() -> &'static str {
    str_at(&GENUI_MODEL["fallbackDefault"])
}

/// The block's icon (concept name).
pub fn icon() -> &'static str {
    str_at(&GENUI_MODEL["icon"])
}

/// `hosted`: (alias, label) in order.
pub fn hosted() -> Vec<(&'static str, &'static str)> {
    GENUI_MODEL["hosted"]
        .as_array()
        .map(|list| list.iter().map(|h| (str_at(&h["value"]), str_at(&h["label"]))).collect())
        .unwrap_or_default()
}

fn is_hosted(model: &str) -> bool {
    hosted().iter().any(|(value, _)| *value == model)
}

/// The `generate_ui` tool the device serves while the setting is on
/// (`tool`: server, name, retries, timeoutSeconds, description,
/// inputSchema, promptLine).
pub fn tool() -> &'static Value {
    &GENUI_MODEL["tool"]
}

/// The two `launchDefaults` keys.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenuiSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genui_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genui_fallback: Option<String>,
}

/// #EXP-2302: the local model `local` / `local:` alone means (`localDefault`).
pub fn local_default() -> &'static str {
    str_at(&GENUI_MODEL["localDefault"])
}

/// #EXP-2717: (`localLowRam.model`, `localLowRam.belowRamMb`): the local
/// model the default runs as on a device with less RAM.
pub fn local_low_ram() -> (&'static str, u64) {
    let low = &GENUI_MODEL["localLowRam"];
    (str_at(&low["model"]), low["belowRamMb"].as_u64().unwrap_or(0))
}

/// #EXP-2717: below `belowRamMb` the default local model runs as the
/// low-RAM one, when that one is installed.
fn low_ram_model(chosen: String, a: &Availability) -> String {
    let (low, below) = local_low_ram();
    let low_ram = a.ram_mb.is_some_and(|mb| mb < below);
    if low_ram && chosen == format!("{}{}", local_prefix(), local_default()) && a.installed.iter().any(|i| i == low) {
        format!("{}{low}", local_prefix())
    } else {
        chosen
    }
}

fn is_local(model: &str) -> bool {
    model.strip_prefix(local_prefix()).is_some_and(|id| LOCAL_ID.is_match(id))
}

/// The clamp: a model that is not hosted or a well-formed `local:` id is
/// dropped (= Off), a fallback that is not Off or hosted is dropped (= the
/// default).
pub fn clamp(input: &GenuiSettings) -> GenuiSettings {
    // #EXP-2302: `local` / `local:` alone = the default local model.
    let bare = local_prefix().strip_suffix(':').unwrap_or(local_prefix());
    let model = input.genui_model.as_deref().map(|m| {
        if m == bare || m == local_prefix() {
            format!("{}{}", local_prefix(), local_default())
        } else {
            m.to_string()
        }
    });
    GenuiSettings {
        genui_model: model.filter(|m| is_hosted(m) || is_local(m)),
        genui_fallback: input.genui_fallback.clone().filter(|f| f == off() || is_hosted(f)),
    }
}

/// The stored model, Off when absent or unknown.
pub fn model_value(settings: &GenuiSettings) -> String {
    clamp(settings).genui_model.unwrap_or_else(|| off().to_string())
}

/// The stored fallback, the default when absent or unknown.
pub fn fallback_value(settings: &GenuiSettings) -> String {
    clamp(settings).genui_fallback.unwrap_or_else(|| fallback_default().to_string())
}

/// `agent_accounts.claude.signedIn` or any of its profiles signed in.
pub fn claude_signed_in(agent_accounts: Option<&Value>) -> bool {
    let Some(claude) = agent_accounts.map(|a| &a["claude"]).filter(|c| c.is_object()) else {
        return false;
    };
    claude["signedIn"].as_bool() == Some(true)
        || claude["profiles"]
            .as_array()
            .is_some_and(|profiles| profiles.iter().any(|p| p["signedIn"].as_bool() == Some(true)))
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    #[serde(default)]
    pub settings: GenuiSettings,
    #[serde(default, deserialize_with = "models_or_null")]
    pub models: Option<DeviceModels>,
    /// #EXP-2302: the owner's other devices (device-models.json ctx.peers).
    #[serde(default)]
    pub peers: Option<Vec<Peer>>,
    #[serde(default)]
    pub claude_signed_in: bool,
    /// The client IS this device (its own IDE).
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub owner: bool,
    #[serde(default)]
    pub online: bool,
    /// The device's caps carry [`cap`].
    #[serde(default)]
    pub capable: bool,
    #[serde(default)]
    pub device: String,
}

fn models_or_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<DeviceModels>, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(DeviceModels::parse(Some(&value)))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub disabled: bool,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notice {
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelPick {
    pub label: String,
    pub value: String,
    pub disabled: bool,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FallbackPick {
    pub title: String,
    pub subtitle: String,
    pub value: String,
    pub disabled: bool,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub title: String,
    pub icon: String,
    pub notice: Option<Notice>,
    pub model: ModelPick,
    pub fallback: Option<FallbackPick>,
}

fn hosted_choices(ctx: &Context) -> Vec<Choice> {
    hosted()
        .into_iter()
        .map(|(value, label)| Choice {
            value: value.to_string(),
            label: label.to_string(),
            disabled: !ctx.claude_signed_in,
            description: (!ctx.claude_signed_in).then(|| copy("reasons.noLogin").replace("{device}", &ctx.device)),
        })
        .collect()
}

fn off_choice() -> Choice {
    Choice { value: off().to_string(), label: copy("off").to_string(), disabled: false, description: None }
}

fn notice(ctx: &Context) -> Option<Notice> {
    if ctx.local {
        return None;
    }
    let key = if !ctx.owner {
        "readOnly"
    } else if !ctx.capable {
        "update"
    } else if !ctx.online {
        "offline"
    } else {
        return None;
    };
    let fill = |field: &str| copy(&format!("notices.{key}.{field}")).replace("{device}", &ctx.device);
    Some(Notice { kind: fill("type"), title: fill("title"), message: fill("message") })
}

/// #EXP-2524: the genUI block of one device's settings.
pub fn genui_model_view(ctx: &Context) -> View {
    let disabled = !ctx.local && (!ctx.owner || !ctx.capable);
    let mut options = vec![off_choice()];
    let entries = device_model_items(ctx.models.as_ref(), ctx.owner, ctx.local, ctx.peers.as_deref());
    for item in entries.iter().map(|entry| &entry.item).filter(|item| item.kind == "ui") {
        let ready = item.state == "installed" || item.state == "bundled";
        options.push(Choice {
            value: format!("{}{}", local_prefix(), item.id),
            label: copy("local").replace("{name}", &item.name),
            disabled: !ready,
            description: (!ready).then(|| copy("reasons.notDownloaded").to_string()),
        });
    }
    options.extend(hosted_choices(ctx));
    let stored = model_value(&ctx.settings);
    let value = if options.iter().any(|o| o.value == stored) { stored } else { off().to_string() };
    let fallback = (value != off()).then(|| FallbackPick {
        title: copy("fallback").to_string(),
        subtitle: copy("fallbackSubtitle").to_string(),
        value: fallback_value(&ctx.settings),
        disabled,
        options: std::iter::once(off_choice()).chain(hosted_choices(ctx)).collect(),
    });
    View {
        title: copy("title").to_string(),
        icon: icon().to_string(),
        notice: notice(ctx),
        model: ModelPick { label: copy("model").to_string(), value, disabled, options },
        fallback,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub claude_signed_in: bool,
    /// The ids of the `ui` models the device holds (installed or bundled).
    #[serde(default)]
    pub installed: Vec<String>,
    /// This build carries the UI runtime and `runtime.genui` is installed.
    #[serde(default)]
    pub local_runtime: bool,
    /// #EXP-2717: the device's total RAM in MiB (`None` = unknown).
    #[serde(default)]
    pub ram_mb: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub model: String,
    /// `noLogin` | `notDownloaded` | `noRuntime`.
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Effective {
    /// Runs get `generate_ui` (Off = no tool, no prompt line).
    pub on: bool,
    /// The first model the tool tries, `off` when none is usable.
    pub model: String,
    /// Every usable model in order: the chosen one, then the fallback.
    pub chain: Vec<String>,
    /// What was passed over and why (never silent).
    pub skipped: Vec<Skipped>,
}

fn unavailable(model: &str, a: &Availability) -> Option<&'static str> {
    if is_hosted(model) {
        return (!a.claude_signed_in).then_some("noLogin");
    }
    let id = model.strip_prefix(local_prefix()).unwrap_or(model);
    if !a.installed.iter().any(|i| i == id) {
        return Some("notDownloaded");
    }
    (!a.local_runtime).then_some("noRuntime")
}

/// #EXP-2524: what the device's `generate_ui` runs on: the chosen model,
/// else the fallback, else nothing.
pub fn effective_genui_model(settings: &GenuiSettings, availability: &Availability) -> Effective {
    let chosen = low_ram_model(model_value(settings), availability);
    if chosen == off() {
        return Effective { on: false, model: off().to_string(), chain: Vec::new(), skipped: Vec::new() };
    }
    let mut chain: Vec<String> = Vec::new();
    let mut skipped: Vec<Skipped> = Vec::new();
    for model in [chosen, fallback_value(settings)] {
        if model == off() || chain.contains(&model) || skipped.iter().any(|s| s.model == model) {
            continue;
        }
        match unavailable(&model, availability) {
            Some(reason) => skipped.push(Skipped { model, reason: reason.to_string() }),
            None => chain.push(model),
        }
    }
    Effective { on: true, model: chain.first().cloned().unwrap_or_else(|| off().to_string()), chain, skipped }
}

/// A model's name in sentences (`Claude Haiku`, a local model's id, `Off`).
pub fn model_label(model: &str) -> String {
    if model == off() {
        return copy("off").to_string();
    }
    if let Some((_, label)) = hosted().into_iter().find(|(value, _)| *value == model) {
        return label.to_string();
    }
    model.strip_prefix(local_prefix()).unwrap_or(model).to_string()
}

/// One passed-over or failed model for [`unavailable_message`]: `reason` =
/// `noLogin` | `notDownloaded` | `noAdapter` | `noRuntime` | `failedChecks` | `failedCall`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Failure {
    pub model: String,
    pub reason: String,
    #[serde(default)]
    pub message: Option<String>,
}

/// The tool's error text: `copy.errors.unavailable` over `{label}: {why}`
/// parts joined by `; ` (`copy.errors.none` when empty).
pub fn unavailable_message(parts: &[Failure]) -> String {
    let list = parts
        .iter()
        .map(|p| {
            let why = copy(&format!("errors.reasons.{}", p.reason)).replace("{message}", p.message.as_deref().unwrap_or(""));
            format!("{}: {why}", model_label(&p.model))
        })
        .collect::<Vec<_>>()
        .join("; ");
    let reasons = if list.is_empty() { copy("errors.none").to_string() } else { list };
    copy("errors.unavailable").replace("{reasons}", &reasons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(key: &str) -> &'static Vec<Value> {
        let list = GENUI_MODEL[key].as_array().expect(key);
        assert!(!list.is_empty(), "{key}");
        list
    }

    #[test]
    fn replays_the_view_cases() {
        for case in cases("cases") {
            let ctx: Context = serde_json::from_value(case["ctx"].clone()).expect("ctx");
            let got = serde_json::to_value(genui_model_view(&ctx)).unwrap();
            assert_eq!(got, case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_the_effective_cases() {
        for case in cases("effectiveCases") {
            let settings: GenuiSettings = serde_json::from_value(case["settings"].clone()).expect("settings");
            let availability: Availability = serde_json::from_value(case["availability"].clone()).expect("availability");
            let got = serde_json::to_value(effective_genui_model(&settings, &availability)).unwrap();
            assert_eq!(got, case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_the_clamp_cases() {
        for case in cases("clampCases") {
            let input: GenuiSettings = serde_json::from_value(case["input"].clone()).expect("input");
            assert_eq!(serde_json::to_value(clamp(&input)).unwrap(), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_the_signed_in_cases() {
        for case in cases("signedInCases") {
            assert_eq!(claude_signed_in(Some(&case["agentAccounts"])), case["expect"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn replays_the_message_cases() {
        for case in cases("messageCases") {
            let parts: Vec<Failure> = serde_json::from_value(case["parts"].clone()).expect("parts");
            assert_eq!(unavailable_message(&parts), case["expect"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn the_tool_and_ids_come_off_the_fixture() {
        assert_eq!(cap(), "genui-model");
        assert_eq!(tool()["name"], "generate_ui");
        assert_eq!(tool()["retries"], 2);
        assert_eq!(test_id("model"), "device-genui-model");
        assert_eq!(fallback_default(), "haiku");
    }
}
