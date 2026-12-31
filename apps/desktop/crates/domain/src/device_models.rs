//! #EXP-2248 — THE MODELS BLOCK of a device, the pure half ×4
//! (`packages/domain-contract/fixtures/device-models.json`; TS reference
//! `packages/domain-contract/src/device-models.ts`): which local models the
//! machine holds, their size, state and the owner's actions. The fixture's
//! `$comment` holds the rules; the copy is read off the fixture itself.
//! Replayed over `cases` below, byte for byte.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const DEVICE_MODELS_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/device-models.json");

/// device-models.json as parsed once.
pub static DEVICE_MODELS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(DEVICE_MODELS_JSON).expect("device-models.json parses"));

fn text_at(root: &'static Value, path: &str) -> &'static str {
    path.split('.').fold(root, |value, key| &value[key]).as_str().unwrap_or_default()
}

/// device-models.json `copy.<path>`.
pub fn copy(path: &str) -> &'static str {
    text_at(&DEVICE_MODELS["copy"], path)
}

/// device-models.json `testIds.<key>` with `{id}` filled.
pub fn test_id(key: &str, id: &str) -> String {
    text_at(&DEVICE_MODELS["testIds"], key).replace("{id}", id)
}

/// The device cap of a build that runs the model commands.
pub fn cap() -> &'static str {
    DEVICE_MODELS["cap"].as_str().unwrap_or("models")
}

/// `device_commands.kind` per remote action.
pub fn command_of(action: &str) -> Option<&'static str> {
    DEVICE_MODELS["commands"][action].as_str()
}

/// One model as the device reports it (`devices.models.items[]`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub quant: Option<String>,
    #[serde(default)]
    pub bytes: i64,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub received: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub needs: Option<Needs>,
    /// #EXP-2302: an imported `ui` model's manifest hash.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// #EXP-2302: where a peer row pulls from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub device_id: String,
    pub device: String,
}

/// #EXP-2302: one of the viewer's OTHER devices of the same owner.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub models: Option<DeviceModels>,
}

/// A report item, or a peer row (state `absent` + its source).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub item: ModelItem,
    pub source: Option<Source>,
    pub source_online: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Needs {
    #[serde(default)]
    pub vram_mb: Option<i64>,
    #[serde(default)]
    pub ram_mb: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    #[serde(default)]
    pub gpu: Option<String>,
    #[serde(default)]
    pub vram_mb: Option<i64>,
    #[serde(default)]
    pub ram_mb: Option<i64>,
}

/// `devices.models`: the device's report.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceModels {
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub free_bytes: Option<i64>,
    #[serde(default)]
    pub hardware: Option<Hardware>,
    #[serde(default)]
    pub items: Vec<ModelItem>,
}

impl DeviceModels {
    /// A synced `devices.models` (null / unreadable = never reported).
    pub fn parse(value: Option<&Value>) -> Option<DeviceModels> {
        let value = value.filter(|value| value.is_object())?;
        serde_json::from_value(value.clone()).ok()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Context {
    /// The client IS this device (its own IDE): actions run in-process.
    pub local: bool,
    /// The viewer owns the device.
    pub owner: bool,
    pub online: bool,
    /// The device's caps carry [`cap`].
    pub capable: bool,
    /// The device's label, for the notices.
    pub device: String,
    /// #EXP-2302: the owner's other devices (used only when `owner`).
    #[serde(default)]
    pub peers: Option<Vec<Peer>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuItem {
    pub action: String,
    pub label: String,
    pub icon: String,
    pub destructive: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Badge {
    pub text: String,
    pub variant: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RowButton {
    pub action: String,
    pub label: String,
    pub icon: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RowProgress {
    pub value: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RowAlert {
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    pub badge: Option<Badge>,
    pub button: Option<RowButton>,
    pub progress: Option<RowProgress>,
    pub alert: Option<RowAlert>,
    pub menu: Vec<MenuItem>,
    /// #EXP-2302: a peer row's source (Download sends `fromDeviceId`).
    pub source: Option<Source>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub kind: String,
    pub title: String,
    pub icon: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Segment {
    pub kind: String,
    pub label: String,
    pub value: i64,
    pub tone: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Meter {
    pub label: String,
    pub value: String,
    pub max: i64,
    pub segments: Vec<Segment>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notice {
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub hardware: Option<String>,
    pub meter: Option<Meter>,
    pub notice: Option<Notice>,
    pub groups: Vec<Group>,
}

struct Kind {
    kind: &'static str,
    icon: &'static str,
    tone: &'static str,
    managed: bool,
}

fn kinds() -> Vec<Kind> {
    DEVICE_MODELS["kinds"]
        .as_array()
        .map(|kinds| {
            kinds
                .iter()
                .map(|kind| Kind {
                    kind: kind["kind"].as_str().unwrap_or_default(),
                    icon: kind["icon"].as_str().unwrap_or_default(),
                    tone: kind["tone"].as_str().unwrap_or_default(),
                    managed: kind["managed"].as_bool().unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn role_icon(key: &str) -> Option<&'static str> {
    DEVICE_MODELS["roleIcons"][key].as_str()
}

fn action(name: &str) -> MenuItem {
    let spec = &DEVICE_MODELS["actions"][name];
    MenuItem {
        action: name.to_string(),
        label: spec["label"].as_str().unwrap_or_default().to_string(),
        icon: spec["icon"].as_str().unwrap_or_default().to_string(),
        destructive: spec["destructive"].as_bool().unwrap_or(false),
    }
}

fn button(name: &str) -> RowButton {
    let item = action(name);
    RowButton { action: item.action, label: item.label, icon: item.icon }
}

const GB: i64 = 1_000_000_000;
const MB: i64 = 1_000_000;

fn round_half_up(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

/// MB below 1 GB, else GB with one decimal; `down` rounds down (voice.json's
/// download sizes, the same rule).
pub fn model_size(bytes: i64, down: bool) -> String {
    let round = |value: f64| if down { value.floor() as i64 } else { round_half_up(value) };
    if bytes < GB {
        return format!("{} MB", round(bytes as f64 / MB as f64));
    }
    let tenths = round(bytes as f64 / (GB / 10) as f64);
    format!("{}.{} GB", tenths.div_euclid(10), tenths.rem_euclid(10))
}

/// Mebibytes as whole GB, or one decimal when not whole.
fn gib(mb: i64) -> String {
    let tenths = round_half_up(mb as f64 / 1024.0 * 10.0);
    if tenths % 10 == 0 {
        format!("{}", tenths / 10)
    } else {
        format!("{}.{}", tenths.div_euclid(10), tenths.rem_euclid(10))
    }
}

fn needs_text(item: &ModelItem) -> Option<String> {
    let needs = item.needs.as_ref()?;
    if let Some(vram) = needs.vram_mb.filter(|mb| *mb != 0) {
        return Some(copy("needsGpu").replace("{gb}", &gib(vram)));
    }
    if let Some(ram) = needs.ram_mb.filter(|mb| *mb != 0) {
        return Some(copy("needsRam").replace("{gb}", &gib(ram)));
    }
    None
}

fn badge(key: &str, variant: &str) -> Option<Badge> {
    Some(Badge { text: copy(&format!("badges.{key}")).to_string(), variant: variant.to_string() })
}

fn row(entry: &Entry, kind: &Kind, ctx: &Context) -> Row {
    let item = &entry.item;
    let role_title = DEVICE_MODELS["copy"]["roles"][item.role.as_str()].as_str();
    let title = role_title.map_or_else(|| item.name.clone(), str::to_string);
    let size = model_size(item.bytes, false);
    let needs = needs_text(item);
    let on_peer = entry.source.as_ref().map(|source| copy("onPeer").replace("{device}", &source.device));
    let subtitle = [
        on_peer.as_deref(),
        role_title.map(|_| item.name.as_str()),
        item.version.as_deref(),
        item.quant.as_deref(),
        Some(size.as_str()),
        needs.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let act = ctx.local || (ctx.owner && ctx.online && ctx.capable);
    let mut out = Row {
        id: item.id.clone(),
        title,
        subtitle,
        icon: role_icon(&item.role).or_else(|| role_icon(kind.kind)).unwrap_or_default().to_string(),
        badge: None,
        button: None,
        progress: None,
        alert: None,
        menu: Vec::new(),
        source: entry.source.clone(),
    };
    match item.state.as_str() {
        "installed" => {
            // #AOS-4: what a `ui` model is used for is picked in Settings ›
            // Models.
            let ui = kind.kind == "ui";
            out.badge = if item.active == Some(true) && !ui { badge("active", "default") } else { badge("installed", "secondary") };
            if act && !kind.managed && !ui && item.active != Some(true) {
                out.menu.push(action("activate"));
            }
            if ctx.local {
                out.menu.push(action("reveal"));
            }
            if act && !kind.managed {
                out.menu.push(action("remove"));
            }
        }
        "bundled" => out.badge = badge("bundled", "outline"),
        "downloading" => {
            let received = item.received.unwrap_or(0).min(item.bytes).max(0);
            let value = if item.bytes > 0 { (received as i128 * 100 / item.bytes as i128) as i64 } else { 0 };
            out.progress = Some(RowProgress {
                value,
                text: copy("progress").replace("{received}", &model_size(received, true)).replace("{total}", &model_size(item.bytes, false)),
            });
        }
        "queued" => out.badge = badge("queued", "secondary"),
        "failed" => {
            let message = item.error.as_deref().filter(|error| !error.is_empty()).unwrap_or(copy("failedUnknown"));
            out.alert = Some(RowAlert { title: copy("failed").to_string(), message: message.to_string() });
            if act {
                out.button = Some(button("retry"));
            }
        }
        "absent" => {
            if kind.managed || !act || (entry.source.is_some() && !entry.source_online) {
                out.badge = badge("absent", "ghost");
            } else {
                out.button = Some(button("download"));
            }
        }
        "unsupported" => {
            let gpu = item.needs.as_ref().and_then(|needs| needs.vram_mb).is_some_and(|mb| mb != 0);
            out.badge = badge(if gpu { "unsupportedGpu" } else { "unsupported" }, "outline");
        }
        _ => out.badge = badge("unknown", "ghost"),
    }
    out
}

fn hardware_line(models: &DeviceModels) -> Option<String> {
    let hardware = models.hardware.as_ref()?;
    let mut parts = Vec::new();
    if let Some(gpu) = hardware.gpu.as_deref().filter(|gpu| !gpu.is_empty()) {
        parts.push(match hardware.vram_mb.filter(|mb| *mb != 0) {
            Some(vram) => format!("{gpu} {} GB", gib(vram)),
            None => gpu.to_string(),
        });
    }
    if let Some(ram) = hardware.ram_mb.filter(|mb| *mb != 0) {
        parts.push(copy("ram").replace("{gb}", &gib(ram)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn notice(ctx: &Context) -> Option<Notice> {
    if ctx.local || !ctx.owner {
        return None;
    }
    let key = if !ctx.capable {
        "update"
    } else if !ctx.online {
        "offline"
    } else {
        return None;
    };
    let fill = |field: &str| copy(&format!("notices.{key}.{field}")).replace("{device}", &ctx.device);
    Some(Notice { kind: fill("type"), title: fill("title"), message: fill("message") })
}

/// #EXP-2302: the report's items (a non-owner, not local, gets no `ui`
/// item), then (owner only) the peer rows: every installed `ui` item with a
/// sha256 on the owner's other devices whose id the report lacks, `absent`,
/// sourced from the first online peer holding it, else the first.
pub fn device_model_items(models: Option<&DeviceModels>, owner: bool, local: bool, peers: Option<&[Peer]>) -> Vec<Entry> {
    let mut out: Vec<Entry> = models
        .map(|models| models.items.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|item| owner || local || item.kind != "ui")
        .map(|item| Entry { item: item.clone(), source: None, source_online: false })
        .collect();
    let (true, Some(peers)) = (owner, peers) else { return out };
    let shareable = |item: &ModelItem| item.kind == "ui" && item.state == "installed" && item.sha256.as_deref().is_some_and(|sha| !sha.is_empty());
    let holds = |peer: &Peer, id: &str| peer.models.as_ref().is_some_and(|models| models.items.iter().any(|i| i.id == id && shareable(i)));
    for peer in peers {
        for item in peer.models.as_ref().map(|models| models.items.as_slice()).unwrap_or_default() {
            if !shareable(item) || out.iter().any(|entry| entry.item.id == item.id) {
                continue;
            }
            let source = peers.iter().find(|p| p.online && holds(p, &item.id)).unwrap_or(peer);
            out.push(Entry {
                item: ModelItem { state: "absent".into(), active: Some(false), received: None, error: None, ..item.clone() },
                source: Some(Source { device_id: source.device_id.clone(), device: source.device.clone() }),
                source_online: source.online,
            });
        }
    }
    out
}

/// THE Models block for one device report; `None` models (never reported)
/// = no block at all.
pub fn device_models_view(models: Option<&DeviceModels>, ctx: &Context) -> Option<View> {
    let models = models?;
    let kinds = kinds();
    let all = device_model_items(Some(models), ctx.owner, ctx.local, ctx.peers.as_deref());
    let groups = kinds
        .iter()
        .filter_map(|kind| {
            let rows: Vec<Row> =
                all.iter().filter(|entry| entry.item.kind == kind.kind).map(|entry| row(entry, kind, ctx)).collect();
            (!rows.is_empty()).then(|| Group {
                kind: kind.kind.to_string(),
                title: copy(&format!("groups.{}", kind.kind)).to_string(),
                icon: kind.icon.to_string(),
                rows,
            })
        })
        .collect();
    let segments: Vec<Segment> = kinds
        .iter()
        .map(|kind| Segment {
            kind: kind.kind.to_string(),
            label: copy(&format!("groups.{}", kind.kind)).to_string(),
            value: all.iter().map(|entry| &entry.item).filter(|item| item.kind == kind.kind && item.state == "installed").map(|item| item.bytes).sum(),
            tone: kind.tone.to_string(),
        })
        .filter(|segment| segment.value > 0)
        .collect();
    let used: i64 = segments.iter().map(|segment| segment.value).sum();
    Some(View {
        hardware: hardware_line(models),
        meter: (used > 0).then(|| Meter {
            label: copy("used").replace("{size}", &model_size(used, false)),
            value: models.dir.clone(),
            max: used + models.free_bytes.unwrap_or(0).max(0),
            segments,
        }),
        notice: notice(ctx),
        groups,
    })
}

/// The document's events.
pub const EVENT_ACTION: &str = "device-model-action";
pub const EVENT_MENU: &str = "device-model-menu";
pub const EVENT_REVEAL: &str = "device-model-reveal";
pub const EVENT_CONFIRM: &str = "device-model-remove-confirm";
pub const EVENT_CANCEL: &str = "device-model-remove-cancel";

pub fn press(name: &str, context: Value) -> Value {
    json!({"press": {"event": {"name": name, "context": context}}})
}

/// One model as a catalogue Row (the app's Models block and arcOS' Local AI
/// page draw the same one).
pub fn row_node(row: &Row) -> Value {
    let mut trailing = Vec::new();
    if let Some(badge) = &row.badge {
        trailing.push(json!({
            "id": format!("{}.badge", test_id("row", &row.id)),
            "component": "Badge",
            "props": {"text": badge.text, "variant": badge.variant},
        }));
    }
    if let Some(button) = &row.button {
        trailing.push(json!({
            "id": test_id("button", &row.id),
            "component": "Button",
            "props": {"label": button.label, "icon": button.icon, "variant": "outline", "size": "sm"},
            // #EXP-2302: a peer row's Download names its source.
            "on": press(EVENT_ACTION, json!({"action": button.action, "id": row.id, "from": row.source.as_ref().map(|s| s.device_id.clone())})),
        }));
    }
    if !row.menu.is_empty() {
        let items: Vec<Value> = row
            .menu
            .iter()
            .map(|item| json!({"label": item.label, "value": item.action, "icon": item.icon, "destructive": item.destructive}))
            .collect();
        let id = test_id("menu", &row.id);
        trailing.push(json!({
            "id": id,
            "component": "Menu",
            "props": {"label": copy("title"), "align": "end", "items": items},
            "on": {"select": {"event": {"name": EVENT_MENU, "context": {"id": row.id}}}},
            "children": [{"id": format!("{id}.button"), "component": "Button", "props": {"icon": "ellipsis", "variant": "ghost", "size": "icon-xs", "label": row.title}}],
        }));
    }
    let mut children = Vec::new();
    if let Some(progress) = &row.progress {
        children.push(json!({
            "id": format!("{}.progress", test_id("row", &row.id)),
            "component": "Progress",
            "props": {"value": progress.value, "valueText": progress.text},
        }));
    }
    if let Some(alert) = &row.alert {
        children.push(json!({
            "id": format!("{}.alert", test_id("row", &row.id)),
            "component": "Alert",
            "props": {"type": "error", "title": alert.title, "message": alert.message},
        }));
    }
    let mut node = json!({
        "id": test_id("row", &row.id),
        "component": "Row",
        "props": {"title": row.title, "subtitle": row.subtitle, "icon": row.icon},
    });
    if !trailing.is_empty() {
        node["slots"] = json!({"trailing": {
            "id": format!("{}.trailing", test_id("row", &row.id)),
            "component": "Stack",
            "props": {"direction": "horizontal", "gap": "sm", "align": "center"},
            "children": trailing,
        }});
    }
    if !children.is_empty() {
        node["props"]["open"] = json!(true);
        node["children"] = json!(children);
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normalized(value: &Value) -> Value {
        match value {
            Value::Number(number) => serde_json::json!(number.as_f64().unwrap_or_default()),
            Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
            Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), normalized(value))).collect()),
            other => other.clone(),
        }
    }

    /// Every fixture case, byte for byte with the TS reference.
    #[test]
    fn replays_the_fixture_cases() {
        let cases = DEVICE_MODELS["cases"].as_array().expect("cases");
        assert!(cases.len() >= 10);
        for case in cases {
            let name = case["name"].as_str().unwrap_or_default();
            let models = DeviceModels::parse(Some(&case["models"]));
            let ctx: Context = serde_json::from_value(case["ctx"].clone()).expect("ctx");
            let got = serde_json::to_value(device_models_view(models.as_ref(), &ctx)).unwrap();
            assert_eq!(normalized(&got), normalized(&case["expect"]), "{name}");
        }
    }

    #[test]
    fn sizes_follow_the_voice_rule() {
        assert_eq!(model_size(674_342_336, false), "674 MB");
        assert_eq!(model_size(1_299_999_999, true), "1.2 GB");
        assert_eq!(model_size(1_250_000_000, false), "1.3 GB");
    }

    #[test]
    fn copy_and_ids_come_off_the_fixture() {
        assert_eq!(cap(), "models");
        assert_eq!(command_of("retry"), Some("model_retry"));
        assert_eq!(command_of("reveal"), None);
        assert_eq!(test_id("row", "voice.stt"), "device-model-voice.stt");
        assert_eq!(copy("title"), "Models");
    }
}
