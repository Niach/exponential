//! #EXP-2248 — THE MODELS BLOCK of a device on the desktop
//! (`fixtures/device-models.json` LAYOUT ×4): the pure view is
//! [`domain::device_models`] (re-exported here, replayed over the fixture's
//! `cases`); this file draws it as ONE genUI document of catalog components
//! (Page / Stack / Section / SettingsRow / Meter / Row / Badge / Button / Menu /
//! Progress / AlertDialog) and runs its actions.
//!
//! [`ModelsSection`] is used two ways:
//! - THIS device (`local`): the This device › Models page, a Page titled
//!   `copy.title` with the hardware line as its subtitle (its sections at
//!   the top level, #EXP-2519), drawn from the
//!   in-process report (`etalk_engine::device_models::report`, read off the
//!   main thread every second while it shows, so a download moves live);
//!   actions run in-process (`etalk::device_models::run`), reveal opens the
//!   talk dir.
//! - ANOTHER device (`remote`): top-level Sections (Models, then one per
//!   group) in its settings after the CI runner section, from the synced `devices.models`; actions queue
//!   `devices.modelCommand`. Remove asks the confirm first everywhere.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eui_gpui::host::ActionEvent;
use gpui::{div, App, Context, IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window};
use serde_json::{json, Value};

pub use domain::device_models::*;
use domain::device_models::Context as ModelsContext;
use domain::rows::DeviceRow;

use crate::queries;

/// How often the local page reads the report while it shows.
const LOCAL_REFRESH: Duration = Duration::from_secs(1);

/// The document's events.
pub(crate) const EVENT_ACTION: &str = "device-model-action";
pub(crate) const EVENT_MENU: &str = "device-model-menu";
pub(crate) const EVENT_REVEAL: &str = "device-model-reveal";
pub(crate) const EVENT_CONFIRM: &str = "device-model-remove-confirm";
pub(crate) const EVENT_CANCEL: &str = "device-model-remove-cancel";

fn press(name: &str, context: Value) -> Value {
    json!({"press": {"event": {"name": name, "context": context}}})
}

fn row_node(row: &Row) -> Value {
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

/// #EXP-2511 / #EXP-2519 (one card level): the notice is an inline row of
/// the Models card (the type's glyph and tone, the title over the muted
/// message), never a framed Alert (web `runnerInlineNotice`).
fn inline_notice(id: &str, notice: &Notice) -> Value {
    let warning = notice.kind == "warning";
    json!({
        "id": id,
        "component": "Box",
        "style": {"display": "flex", "flexDirection": "row", "alignItems": "flex-start", "gap": "$spacing.sm", "paddingHorizontal": "$spacing.md", "paddingVertical": "$spacing.md"},
        "children": [
            {"id": format!("{id}-icon"), "component": "Icon", "props": {"name": if warning { "ui-warning" } else { "ui-info" }, "size": "sm", "tone": if warning { "warning" } else { "info" }}},
            {"id": format!("{id}-body"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "minWidth": 0}, "children": [
                {"id": format!("{id}-title"), "component": "Text", "props": {"text": notice.title, "variant": "label"}},
                {"id": format!("{id}-message"), "component": "Text", "props": {"text": notice.message, "variant": "muted"}},
            ]},
        ],
    })
}

/// The storage line (#EXP-2519): a SettingsRow, the size over the folder on
/// the left, the usage bar as its trailing compact control (+ the reveal
/// icon Button beside it on the device itself).
fn meter_row(section: &str, meter: &Meter, page: bool) -> Value {
    let segments: Vec<Value> = meter.segments.iter().map(|segment| json!({"value": segment.value, "tone": segment.tone, "label": segment.label})).collect();
    let bar = json!({
        "id": format!("{section}-meter"),
        "component": "Meter",
        "props": {"max": meter.max, "segments": segments},
        "style": {"flexGrow": 1, "minWidth": 0},
    });
    let control = if page {
        json!({
            "id": format!("{section}-meter-control"),
            "component": "Stack",
            "props": {"direction": "horizontal", "gap": "sm", "align": "center"},
            "style": {"width": "100%"},
            "children": [
                bar,
                {
                    "id": format!("{section}-reveal"),
                    "component": "Button",
                    "props": {"label": copy("reveal"), "icon": "folder-open", "variant": "ghost", "size": "icon-xs"},
                    "on": press(EVENT_REVEAL, json!({})),
                },
            ],
        })
    } else {
        bar
    };
    json!({
        "id": format!("{section}-meter-row"),
        "component": "SettingsRow",
        "props": {"label": meter.label, "description": meter.value, "stackBelow": "never"},
        "children": [control],
    })
}

/// The block as ONE document (device-models.json LAYOUT, #EXP-2519: top-level
/// Sections). `page` = the IDE's own device (a Page whose first Section is
/// untitled, the reveal beside the meter); else a Stack of Sections, Models
/// first (hardware as its caption). `confirm` = the name of the model whose
/// Remove waits for its confirm.
pub(crate) fn models_tree(view: &View, page: bool, confirm: Option<&str>) -> Value {
    let section = test_id("section", "");
    let mut rows = Vec::new();
    if let Some(notice) = &view.notice {
        rows.push(inline_notice(&format!("{section}-notice"), notice));
    }
    if let Some(meter) = &view.meter {
        rows.push(meter_row(&section, meter, page));
    }
    let mut children = Vec::new();
    if page {
        if !rows.is_empty() {
            children.push(json!({"id": format!("{section}-storage"), "component": "Section", "children": rows}));
        }
    } else {
        let mut props = json!({"title": copy("title")});
        if let Some(hardware) = &view.hardware {
            props["caption"] = json!(hardware);
        }
        children.push(json!({"id": section, "component": "Section", "props": props, "children": rows}));
    }
    for group in &view.groups {
        children.push(json!({
            "id": format!("{section}-group-{}", group.kind),
            "component": "Section",
            "props": {"title": group.title, "icon": group.icon, "count": group.rows.len()},
            "children": group.rows.iter().map(row_node).collect::<Vec<_>>(),
        }));
    }
    if let Some(name) = confirm {
        children.push(json!({
            "id": format!("{section}-remove-confirm"),
            "component": "AlertDialog",
            "props": {
                "open": true,
                "title": copy("removeConfirm").replace("{name}", name),
                "confirmLabel": DEVICE_MODELS["actions"]["remove"]["label"],
                "destructive": true,
            },
            "on": {"confirm": {"event": {"name": EVENT_CONFIRM}}, "cancel": {"event": {"name": EVENT_CANCEL}}},
        }));
    }
    if page {
        let mut props = json!({"title": copy("title"), "padded": false});
        if let Some(hardware) = &view.hardware {
            props["subtitle"] = json!(hardware);
        }
        json!({"id": section, "component": "Page", "props": props, "children": children})
    } else {
        json!({
            "id": format!("{section}-sections"),
            "component": "Stack",
            "props": {"direction": "vertical", "gap": "lg", "align": "stretch"},
            "children": children,
        })
    }
}

/// How [`ModelsSection::run`] carries an action out.
use RunVia::{LocalCall, ServerCall};
enum RunVia {
    LocalCall,
    ServerCall,
}

/// Where the block's report comes from.
#[derive(Clone, PartialEq)]
pub(crate) enum ModelsSource {
    /// The IDE's own device: the in-process report.
    Local,
    /// Another device: its synced row.
    Remote { row: DeviceRow, owner: bool, online: bool },
    /// A shots specimen: a fixture case, writes stay local.
    Specimen { models: Value, ctx: Value },
}

/// A device's Models block.
pub(crate) struct ModelsSection {
    source: Option<ModelsSource>,
    /// The local report (the in-process one, `run`'s input).
    local: Option<etalk::device_models::DeviceModels>,
    /// A model whose Remove waits for the confirm: (id, name).
    confirm: Option<(String, String)>,
    busy: bool,
    /// #EXP-2302: the owner's other devices and this row's report with its
    /// private `ui` items (refreshed each render from the synced rows +
    /// `devices.privateModels`).
    peers: Vec<domain::device_models::Peer>,
    /// The source of the Download being run (a peer row's).
    from: Option<String>,
    merged: Option<DeviceModels>,
    last_render: Option<Instant>,
    part: crate::ci_run::Part,
}

impl ModelsSection {
    pub(crate) fn new(surface_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let part = crate::ci_run::Part::mounted(surface_id, Self::actions(cx), window, cx);
        Self { source: None, local: None, confirm: None, busy: false, peers: Vec::new(), from: None, merged: None, last_render: None, part }
    }

    /// #EDE-359: kept for a page's document (no view of its own).
    pub(crate) fn headless(cx: &mut Context<Self>) -> Self {
        let part = crate::ci_run::Part::headless(Self::actions(cx));
        Self { source: None, local: None, confirm: None, busy: false, peers: Vec::new(), from: None, merged: None, last_render: None, part }
    }

    fn actions(cx: &mut Context<Self>) -> Rc<dyn Fn(ActionEvent, &mut App)> {
        let weak = cx.entity().downgrade();
        Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        })
    }

    pub(crate) fn part(&self) -> &crate::ci_run::Part {
        &self.part
    }

    /// The document as the source reads now (`false` = no block).
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) -> bool {
        self.last_render = Some(Instant::now());
        self.update_private(cx);
        let Some(view) = self.view_model() else {
            return false;
        };
        let tree = models_tree(&view, self.page(), self.confirm.as_ref().map(|(_, name)| name.as_str()));
        self.part.show(tree, cx);
        true
    }

    /// The IDE's own device: reads the in-process report every second while
    /// it renders.
    pub(crate) fn new_local(surface_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(surface_id, window, cx);
        this.source = Some(ModelsSource::Local);
        this.refresh(cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx| loop {
            cx.background_executor().timer(LOCAL_REFRESH).await;
            let Ok(showing) = this.update(cx, |this, _| this.last_render.is_some_and(|at| at.elapsed() < LOCAL_REFRESH * 3)) else {
                return;
            };
            if showing && this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                return;
            }
        })
        .detach();
        this
    }

    /// Another device's row (every render of the host) or a specimen.
    pub(crate) fn set_source(&mut self, source: ModelsSource, cx: &mut Context<Self>) {
        if self.source.as_ref() == Some(&source) {
            return;
        }
        self.source = Some(source);
        cx.notify();
    }

    /// #EXP-2302: this machine's own report as the genUI picker reads it
    /// (the disk: its private `ui` models included).
    pub(crate) fn own_report(cx: &App) -> Option<DeviceModels> {
        let data_dir = Self::data_dir(cx)?;
        DeviceModels::parse(Some(&serde_json::to_value(etalk_engine::device_models::report(&data_dir)).ok()?))
    }

    fn data_dir(cx: &App) -> Option<PathBuf> {
        cx.try_global::<crate::session::AuthContext>().map(|auth| auth.data_dir.clone())
    }

    /// Read the local report off the main thread.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(data_dir) = Self::data_dir(cx) else { return };
        // The worker's live half (in use, failure, no GPU) as of now.
        crate::device_sync::publish_models_live(cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let report = cx.background_executor().spawn(async move { etalk_engine::device_models::report(&data_dir) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.local.as_ref() != Some(&report) {
                    this.local = Some(report);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// #EXP-2302: the peers and this row's merged report, from the synced
    /// rows and `devices.privateModels` (refetched when stale).
    fn update_private(&mut self, cx: &mut Context<Self>) {
        let own = match &self.source {
            Some(ModelsSource::Local) => Self::data_dir(cx).map(|dir| crate::ede_component::device_id(&dir)),
            Some(ModelsSource::Remote { row, owner: true, .. }) => row.device_id.clone(),
            _ => return,
        };
        crate::private_models::refresh(cx);
        self.peers = crate::private_models::peers(own.as_deref(), cx);
        if let Some(ModelsSource::Remote { row, owner, .. }) = &self.source {
            self.merged = crate::private_models::merged(row, *owner, cx);
        }
    }

    fn view_model(&self) -> Option<View> {
        match self.source.as_ref()? {
            ModelsSource::Local => {
                let models = DeviceModels::parse(Some(&serde_json::to_value(self.local.as_ref()?).ok()?));
                let ctx = ModelsContext {
                    local: true,
                    owner: true,
                    online: true,
                    capable: true,
                    device: String::new(),
                    peers: Some(self.peers.clone()),
                };
                device_models_view(models.as_ref(), &ctx)
            }
            ModelsSource::Remote { row, owner, online } => {
                let ctx = ModelsContext {
                    local: false,
                    owner: *owner,
                    online: *online,
                    capable: row.cap_ids().iter().any(|item| item == cap()),
                    device: row.label.clone().unwrap_or_default(),
                    peers: owner.then(|| self.peers.clone()),
                };
                let models = if *owner { self.merged.clone() } else { DeviceModels::parse(row.models.as_ref()) };
                device_models_view(models.as_ref(), &ctx)
            }
            ModelsSource::Specimen { models, ctx } => {
                let models = DeviceModels::parse(Some(models));
                let ctx: ModelsContext = serde_json::from_value(ctx.clone()).ok()?;
                device_models_view(models.as_ref(), &ctx)
            }
        }
    }

    fn page(&self) -> bool {
        match &self.source {
            Some(ModelsSource::Local) => true,
            Some(ModelsSource::Specimen { ctx, .. }) => ctx["local"].as_bool() == Some(true),
            _ => false,
        }
    }

    fn model_name(&self, id: &str) -> String {
        self.view_model()
            .and_then(|view| view.groups.into_iter().flat_map(|group| group.rows).find(|row| row.id == id))
            .map(|row| row.title)
            .unwrap_or_else(|| id.to_string())
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        let id = event.context["id"].as_str().unwrap_or_default().to_string();
        match event.name.as_str() {
            EVENT_REVEAL => self.reveal(cx),
            EVENT_ACTION => {
                let action = event.context["action"].as_str().unwrap_or_default().to_string();
                self.from = event.context["from"].as_str().map(str::to_string);
                self.act(&action, &id, cx);
            }
            EVENT_MENU => match event.payload.as_ref().and_then(|payload| payload["value"].as_str()) {
                Some("reveal") => self.reveal(cx),
                Some(action) => {
                    let action = action.to_string();
                    self.act(&action, &id, cx);
                }
                None => {}
            },
            EVENT_CONFIRM => {
                if let Some((id, _)) = self.confirm.take() {
                    self.run("remove", &id, cx);
                }
                cx.notify();
            }
            EVENT_CANCEL => {
                self.confirm = None;
                cx.notify();
            }
            _ => {}
        }
    }

    /// Remove asks first; the rest run at once.
    fn act(&mut self, action: &str, id: &str, cx: &mut Context<Self>) {
        if id.is_empty() || self.busy {
            return;
        }
        if action == "remove" {
            self.confirm = Some((id.to_string(), self.model_name(id)));
            cx.notify();
            return;
        }
        self.run(action, id, cx);
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.source, Some(ModelsSource::Local)) {
            return;
        }
        let Some(data_dir) = Self::data_dir(cx) else { return };
        let dir = etalk::voice_data_dir(&data_dir);
        let _ = std::fs::create_dir_all(&dir);
        cx.open_with_system(&dir);
    }

    fn run(&mut self, action: &str, id: &str, cx: &mut Context<Self>) {
        let name = self.model_name(id);
        let verb = match action {
            "activate" => "switch to",
            other => other,
        }
        .to_string();
        let from = self.from.take();
        // #EXP-2302: a pull from a peer and Make active on a `ui` model go
        // through the server even on the device itself (it brokers the
        // transfer; the pick is the device's launch defaults).
        let ui = self.local.as_ref().is_some_and(|report| report.items.iter().any(|item| item.id == id && item.kind == "ui"));
        let via_server = from.is_some() || (action == "activate" && ui);
        // The device the server call targets: the row's, or this machine's.
        let server_target = match self.source.clone() {
            Some(ModelsSource::Local) if via_server => Self::data_dir(cx).map(|dir| crate::ede_component::device_id(&dir)),
            Some(ModelsSource::Remote { row, .. }) => row.device_id.clone(),
            _ => None,
        };
        let source = if via_server && server_target.is_some() { Some(ServerCall) } else { self.source.clone().map(|_| LocalCall) };
        match (source, self.source.clone()) {
            (Some(LocalCall), Some(ModelsSource::Local)) => {
                let Some(report) = self.local.clone() else { return };
                let Some(data_dir) = Self::data_dir(cx) else { return };
                let (action, id) = (action.to_string(), id.to_string());
                self.busy = true;
                cx.spawn(async move |this: WeakEntity<Self>, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { etalk_engine::device_models::run(&data_dir, &action, &id, &report) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.busy = false;
                        if let Err(sentence) = result {
                            crate::action_error::failed_action(&verb, &name, Some(sentence), cx);
                        }
                        this.refresh(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            (Some(ServerCall), _) | (Some(LocalCall), Some(ModelsSource::Remote { .. })) => {
                let Some(trpc) = queries::trpc_client(cx) else { return };
                let Some(device_id) = server_target else { return };
                let (action, id) = (action.to_string(), id.to_string());
                self.busy = true;
                cx.spawn(async move |this: WeakEntity<Self>, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { api::devices::model_command(&trpc, &device_id, &action, &id, from.as_deref()) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.busy = false;
                        if let Err(err) = result {
                            crate::action_error::failed_action_err(&verb, &name, &err, cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            // A specimen's writes stay local.
            _ => {}
        }
    }
}

impl Render for ModelsSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "ModelsSection").entered();
        if !self.sync(cx) {
            return div();
        }
        div().w_full().min_w_0().children(self.part.view())
    }
}

/// device-models.json `cases[name]` as a specimen source.
pub(crate) fn specimen_source(case: &str) -> Option<ModelsSource> {
    let case = DEVICE_MODELS["cases"].as_array()?.iter().find(|item| item["name"].as_str() == Some(case))?;
    Some(ModelsSource::Specimen { models: case["models"].clone(), ctx: case["ctx"].clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case_view(name: &str) -> (View, bool) {
        let case = DEVICE_MODELS["cases"].as_array().unwrap().iter().find(|case| case["name"].as_str() == Some(name)).unwrap();
        let ctx: ModelsContext = serde_json::from_value(case["ctx"].clone()).unwrap();
        (device_models_view(DeviceModels::parse(Some(&case["models"])).as_ref(), &ctx).unwrap(), ctx.local)
    }

    fn ids(node: &Value, out: &mut Vec<String>) {
        if let Some(id) = node["id"].as_str() {
            out.push(id.to_string());
        }
        for child in node["children"].as_array().into_iter().flatten() {
            ids(child, out);
        }
        if let Some(slots) = node["slots"].as_object() {
            for slot in slots.values() {
                ids(slot, out);
            }
        }
    }

    /// The This device › Models document of a REAL data dir
    /// (`EXP_MODELS_DATA_DIR`), written to `EXP_MODELS_TREE_OUT` for a
    /// headless picture (`exponential-shot`). Hand-run only.
    #[test]
    #[ignore]
    fn dump_the_local_page_of_a_data_dir() {
        let (Ok(dir), Ok(out)) = (std::env::var("EXP_MODELS_DATA_DIR"), std::env::var("EXP_MODELS_TREE_OUT")) else { return };
        let report = etalk_engine::device_models::report(std::path::Path::new(&dir));
        let models = DeviceModels::parse(Some(&serde_json::to_value(&report).unwrap()));
        let ctx = ModelsContext { local: true, owner: true, online: true, capable: true, device: String::new(), peers: None };
        let view = device_models_view(models.as_ref(), &ctx).unwrap();
        let dump = json!({"report": report, "tree": models_tree(&view, true, None)});
        std::fs::write(out, serde_json::to_string_pretty(&dump).unwrap()).unwrap();
    }

    #[test]
    fn the_own_device_is_a_page_with_the_reveal_beside_the_meter() {
        let (view, local) = case_view("the IDE's own voice device: every voice model in use, reveal only");
        let tree = models_tree(&view, local, None);
        assert_eq!(tree["component"], "Page");
        assert_eq!(tree["props"]["title"], "Models");
        assert_eq!(tree["props"]["subtitle"], "RTX 4090 24 GB · 64 GB RAM");
        let mut all = Vec::new();
        ids(&tree, &mut all);
        assert!(all.contains(&"device-models-reveal".to_string()));
        // #EXP-2519: an untitled storage Section (the meter row), then the
        // groups as top-level Sections.
        let kids: Vec<&str> = tree["children"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(kids, ["device-models-storage", "device-models-group-voice", "device-models-group-runtime"]);
        let row = &tree["children"][0]["children"][0];
        assert_eq!(row["component"], "SettingsRow");
        assert_eq!(row["props"]["label"], "3.7 GB of models");
        assert_eq!(row["props"]["description"], "~/.local/share/exponential/talk");
        assert!(all.contains(&"device-model-voice.stt".to_string()));
        assert!(all.contains(&"device-model-menu-voice.stt".to_string()));
        let unique: std::collections::HashSet<&String> = all.iter().collect();
        assert_eq!(unique.len(), all.len(), "ids are unique");
    }

    #[test]
    fn a_remote_failure_is_top_level_sections_with_retry_and_the_row_alert() {
        let (view, local) = case_view("a failed download offers Retry with the device's sentence");
        let tree = models_tree(&view, local, None);
        assert_eq!(tree["component"], "Stack");
        let models = &tree["children"][0];
        assert_eq!(models["component"], "Section");
        assert_eq!(models["id"], "device-models");
        assert_eq!(models["props"]["caption"], "RTX 4090 24 GB · 64 GB RAM");
        assert!(tree["children"].as_array().unwrap()[1..].iter().all(|group| group["component"] == "Section"));
        let text = tree.to_string();
        assert!(text.contains("device-model-button-voice.stt"));
        assert!(text.contains("Checksum mismatch: the file was discarded."));
        assert!(!text.contains("device-models-reveal"));
    }

    #[test]
    fn the_remove_confirm_names_the_model() {
        let (view, _) = case_view("UI generation from a phone: make active, remove, download");
        let tree = models_tree(&view, false, Some("Express 2B"));
        let text = tree.to_string();
        assert!(text.contains("Remove Express 2B? It downloads again when you need it."));
        assert!(text.contains("AlertDialog"));
    }

    #[test]
    fn a_download_draws_its_progress() {
        let (view, _) = case_view("first download: speech downloading, speech to text waiting");
        let text = models_tree(&view, false, None).to_string();
        assert!(text.contains("\"valueText\":\"1.2 GB of 2.2 GB\""), "{text}");
    }
}
