//! #EXP-2329: THE DESIGN SYSTEM EDITOR (design-system-pages.json THE
//! EDITOR; settings section `design-system-editor:<id>`), the app editor's
//! layout (apps.json THE EDITOR): the header (Back, the name, the `Draft`
//! pill while the saved row has one, Save draft while DIRTY, Publish while
//! not dirty with a draft, the `…` without publish) over two panes — THE
//! CHAT ([`DesignSystemChat`]: the viewer's in-place editor session over THE
//! composer, its first send `sessions.send {designSystemId}`) : the TAB pane
//! (`5 : 7`, a hairline between) whose Segmented picks Preview (the mode
//! Segmented over the specimen of the EDITED document, THE THEMED RENDER),
//! Tokens (THE TOKEN EDITOR, data-driven from `tokenGroups`) or Details
//! (name, description, guidance, the extensions and sources, a linked
//! source's Unlink).
//!
//! SAVE = `designSystems.update {id, expectedRevision, document, name?,
//! description?, unlink?}` (never publishes); a CONFLICT keeps the edits.
//! While NOT dirty a synced draft change (the chat's agent saved) is taken
//! at once, so the preview follows the agent live.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, AppContext as _, Entity, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window,
};
use gpui_component::input::{InputEvent, TextareaState};
use gpui_component::{h_flex, v_flex, ActiveTheme as _};
use serde_json::{json, Map, Value};

use domain::design_systems::{self as spec, EditorTab, FieldKind, Mode, TokenField, VersionPick};
use eui_gpui::binding::Binding;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::SurfaceView;

use crate::composer_images::{self, PendingImages, StagedFile};
use crate::queries;
use crate::sidebar::select_settings_section;

use super::design_systems::{
    binding_for, confirm_delete, menu_items, mode_items, sources_nodes, sources_state, specimen_nodes, spawn_publish, spawn_set_default, system_row, team_default,
    toolbar_nodes, value_str, write_failed, Specimen, SpecimenPlugin, GLYPH,
};
use super::doc::{mount_with, path, Ink};
use super::SettingsSection;

/// What the next editor of a system opens on (the import's tab) and the
/// first message its chat sends (a screenshot import's picture + prompt).
#[derive(Default)]
struct EditorRequests(HashMap<String, (EditorTab, Option<(StagedFile, String)>)>);

impl gpui::Global for EditorRequests {}

/// Ask the next editor of `system_id` to open on `tab` (and its chat to
/// send `first`).
pub(crate) fn request_tab(system_id: String, tab: EditorTab, first: Option<(StagedFile, String)>, cx: &mut App) {
    cx.default_global::<EditorRequests>().0.insert(system_id, (tab, first));
}

/// DEV-ONLY: `EXP_DEV_DS_TAB=tokens|details|preview` opens the editor drive
/// on that tab (`EXP_DEV_SETTINGS=design-system-editor:<id>`).
fn dev_tab() -> Option<EditorTab> {
    std::env::var("EXP_DEV_DS_TAB").ok().as_deref().map(str::trim).and_then(EditorTab::parse)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Load {
    Loading,
    Ready,
    Failed,
}

/// THE EDITOR of one system.
pub struct DesignSystemEditor {
    system_id: String,
    team_id: String,
    tab: EditorTab,
    /// The Preview tab's mode and the colour group's.
    preview_mode: Mode,
    color_mode: Mode,
    /// The saved document (the synced draft, else the newest published)
    /// and the EDITED one.
    baseline: Option<Value>,
    edited: Option<Value>,
    saved_name: String,
    saved_description: String,
    name: String,
    description: String,
    /// The linked sources the next save unlinks.
    unlink: Vec<String>,
    /// A colour field's typed hex, while it is not one yet.
    hex_drafts: HashMap<String, String>,
    /// The hex fields whose committed text is not a colour.
    hex_invalid: std::collections::HashSet<String>,
    load: Load,
    saving: bool,
    seen_synced: bool,
    /// The base themes serialized, by id (the token editor's fallbacks).
    bases: RefCell<HashMap<String, Value>>,
    specimen: Rc<Specimen>,
    chat: Entity<DesignSystemChat>,
    header_binding: Entity<Binding<Value>>,
    header_view: Entity<SurfaceView>,
    tab_binding: Entity<Binding<Value>>,
    tab_view: Entity<SurfaceView>,
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl DesignSystemEditor {
    pub(crate) fn new(system_id: String, team_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let request = cx.try_global::<EditorRequests>().and_then(|requests| requests.0.get(&system_id).map(|(tab, _)| *tab));
        let first = if cx.has_global::<EditorRequests>() { cx.global_mut::<EditorRequests>().0.remove(&system_id).and_then(|(_, first)| first) } else { None };
        let tab = spec::editor_tab(false, request.or_else(dev_tab).map(EditorTab::id));
        let mut subscriptions = Vec::new();
        let watched = sync::Store::try_global(cx).map(|store| {
            let collections = store.collections();
            (collections.design_systems.clone(), collections.design_system_defaults.clone())
        });
        if let Some((design_systems, design_system_defaults)) = watched {
            subscriptions.push(cx.observe(&design_systems, |this, _, cx| this.on_rows_changed(cx)));
            subscriptions.push(cx.observe(&design_system_defaults, |_, _, cx| cx.notify()));
        }
        let header_binding = binding_for(&["back", "save", "publish", "menu"], window, cx, |this: &mut Self, name, context, payload, window, cx| this.action(name, context, payload, window, cx));
        let tab_binding = binding_for(
            &["tab", "mode", "colorMode", "token", "tokenHex", "tokenHexDraft", "reset", "edit", "unlink"],
            window,
            cx,
            |this: &mut Self, name, context, payload, window, cx| this.action(name, context, payload, window, cx),
        );
        let ink = Ink::of(cx);
        let header_view = mount_with("design-system-editor-header", header_document(&ink), &header_binding, Rc::new(super::doc::ide_plugin()), false, window, cx);
        let specimen = Specimen::new("ed_");
        let plugin: Rc<dyn HostPlugin> = SpecimenPlugin::new(specimen.clone());
        let tab_view = mount_with("design-system-editor-tabs", tab_document(&ink), &tab_binding, plugin, true, window, cx);
        let chat = cx.new(|cx| DesignSystemChat::new(system_id.clone(), team_id.clone(), first, window, cx));
        let mut this = Self {
            system_id,
            team_id,
            tab,
            preview_mode: spec::default_mode(),
            color_mode: spec::default_mode(),
            baseline: None,
            edited: None,
            saved_name: String::new(),
            saved_description: String::new(),
            name: String::new(),
            description: String::new(),
            unlink: Vec::new(),
            hex_drafts: HashMap::new(),
            hex_invalid: Default::default(),
            load: Load::Loading,
            saving: false,
            seen_synced: false,
            bases: RefCell::new(HashMap::new()),
            specimen,
            chat,
            header_binding,
            header_view,
            tab_binding,
            tab_view,
            scroll: gpui::ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.ensure_loaded(window, cx);
        this
    }

    pub(crate) fn system_id(&self) -> &str {
        &self.system_id
    }

    /// The editor's system was deleted (seen, then gone from a ready shape).
    pub(crate) fn is_gone(&self, cx: &App) -> bool {
        let Some(store) = sync::Store::try_global(cx) else { return false };
        let systems = store.collections().design_systems.read(cx);
        self.seen_synced && systems.is_ready() && systems.get(&self.system_id).is_none()
    }

    fn dirty(&self) -> bool {
        self.edited != self.baseline || self.name.trim() != self.saved_name || self.description != self.saved_description || !self.unlink.is_empty()
    }

    /// The saved document: the synced draft, else `designSystems.get` (the
    /// newest published).
    fn ensure_loaded(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.baseline.is_some() || self.load == Load::Failed {
            return;
        }
        let Some(row) = system_row(cx, &self.system_id) else { return };
        self.seen_synced = true;
        self.saved_name = row.name.clone();
        self.name = row.name.clone();
        self.saved_description = row.description.clone();
        self.description = row.description.clone();
        if let Some(draft) = row.draft_document() {
            self.baseline = Some(draft.clone());
            self.edited = Some(draft.clone());
            self.load = Load::Ready;
            return;
        }
        if row.published() <= 0 {
            // Never published, no draft: the model's empty document.
            self.baseline = Some(spec::empty_document());
            self.edited = Some(spec::empty_document());
            self.load = Load::Ready;
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else { return };
        let id = self.system_id.clone();
        self.load = Load::Loading;
        // One read at a time: the baseline stays None until it lands.
        self.baseline = Some(Value::Null);
        cx.spawn_in(window, async move |this, window| {
            let result = window.background_executor().spawn(async move { api::design_systems::get(&trpc, &id, None) }).await;
            let _ = this.update_in(window, |this, _, cx| {
                match result {
                    Ok(read) => {
                        this.baseline = Some(read.document.clone());
                        this.edited = Some(read.document);
                        this.load = Load::Ready;
                    }
                    Err(err) => {
                        this.baseline = None;
                        this.load = Load::Failed;
                        crate::action_error::failed_action_err("load", "the design system", &err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The synced row moved: while NOT dirty the editor takes the new draft
    /// (and name, description) at once; while dirty it keeps the edits.
    fn on_rows_changed(&mut self, cx: &mut gpui::Context<Self>) {
        if let Some(row) = system_row(cx, &self.system_id) {
            self.seen_synced = true;
            if !self.dirty() && self.load == Load::Ready {
                if let Some(draft) = row.draft_document() {
                    if self.baseline.as_ref() != Some(draft) {
                        self.baseline = Some(draft.clone());
                        self.edited = Some(draft.clone());
                    }
                }
                self.saved_name = row.name.clone();
                self.name = row.name.clone();
                self.saved_description = row.description.clone();
                self.description = row.description.clone();
            }
        }
        cx.notify();
    }

    fn action(&mut self, name: &str, context: &Value, payload: &Value, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let field_key = context.get("field").and_then(Value::as_str).unwrap_or_default().to_string();
        match name {
            "back" => select_settings_section(window, cx, SettingsSection::DesignSystem(self.system_id.clone())),
            "save" => self.save(window, cx),
            "publish" => {
                if let Some(row) = system_row(cx, &self.system_id) {
                    spawn_publish(cx, row.id.clone(), row.revision.unwrap_or(0));
                }
            }
            "menu" => {
                let Some(row) = system_row(cx, &self.system_id) else { return };
                match value_str(payload).as_deref().and_then(spec::MenuItem::parse) {
                    Some(spec::MenuItem::SetDefault) => spawn_set_default(cx, self.team_id.clone(), Some(row.id.clone())),
                    Some(spec::MenuItem::ClearDefault) => spawn_set_default(cx, self.team_id.clone(), None),
                    Some(spec::MenuItem::Delete) => confirm_delete(row.id.clone(), &row.name, window, cx),
                    _ => {}
                }
            }
            "tab" => {
                if let Some(tab) = value_str(payload).as_deref().and_then(EditorTab::parse) {
                    self.tab = spec::editor_tab(false, Some(tab.id()));
                    self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                }
            }
            "mode" => {
                if let Some(mode) = value_str(payload).as_deref().and_then(Mode::parse) {
                    self.preview_mode = mode;
                }
            }
            "colorMode" => {
                if let Some(mode) = value_str(payload).as_deref().and_then(Mode::parse) {
                    self.color_mode = mode;
                    self.hex_drafts.clear();
                    self.hex_invalid.clear();
                }
            }
            "token" => {
                let Some(field) = field_of(&field_key) else { return };
                let value = match field.kind {
                    FieldKind::Number => payload.get("value").and_then(|value| match value {
                        Value::Number(n) => n.as_f64(),
                        Value::String(text) => text.trim().parse::<f64>().ok(),
                        _ => None,
                    }).map(|n| json!(n)),
                    FieldKind::Select | FieldKind::Color => value_str(payload).filter(|value| !value.is_empty()).map(|value| json!(value.to_lowercase_if(field.kind == FieldKind::Color))),
                };
                let Some(value) = value else { return };
                self.hex_drafts.remove(&field_key);
                self.set(field, Some(value));
            }
            // THE hex Input: typing keeps the text, Enter or blur commits
            // it (`normalize_hex`); anything else shows `copy.colorInvalid`.
            "tokenHexDraft" => {
                if let Some(text) = value_str(payload) {
                    self.hex_invalid.remove(&field_key);
                    self.hex_drafts.insert(field_key, text);
                }
            }
            "tokenHex" => {
                let Some(field) = field_of(&field_key) else { return };
                let Some(text) = value_str(payload).or_else(|| self.hex_drafts.get(&field_key).cloned()) else { return };
                match spec::normalize_hex(&text) {
                    Some(hex) => {
                        self.hex_drafts.remove(&field_key);
                        self.hex_invalid.remove(&field_key);
                        self.set(field, Some(json!(hex)));
                    }
                    None => {
                        self.hex_drafts.insert(field_key.clone(), text);
                        self.hex_invalid.insert(field_key);
                    }
                }
            }
            "reset" => {
                let Some(field) = field_of(&field_key) else { return };
                self.hex_drafts.remove(&field_key);
                self.hex_invalid.remove(&field_key);
                self.set(field, None);
            }
            "edit" => {
                let text = value_str(payload).unwrap_or_default();
                match field_key.as_str() {
                    "name" => self.name = text,
                    "description" => self.description = text,
                    "guidance" => {
                        if let Some(Value::Object(document)) = self.edited.as_mut() {
                            document.insert("guidance".into(), Value::String(text));
                        }
                    }
                    _ => return,
                }
            }
            "unlink" => {
                let Some(reference) = context.get("ref").and_then(Value::as_str).map(str::to_string) else { return };
                if let Some(edited) = self.edited.as_ref() {
                    self.edited = Some(spec::without_source(edited, &reference));
                    if !self.unlink.contains(&reference) {
                        self.unlink.push(reference);
                    }
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// One token edit (`setField`) in the colour group's mode.
    fn set(&mut self, field: &TokenField, value: Option<Value>) {
        if let Some(edited) = self.edited.as_ref() {
            self.edited = Some(spec::set_field(edited, &field.path, self.color_mode, value));
        }
    }

    /// SAVE: never publishes; a CONFLICT keeps the edits.
    fn save(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.saving || !self.dirty() {
            return;
        }
        let (Some(row), Some(trpc), Some(document)) = (system_row(cx, &self.system_id), queries::trpc_client(cx), self.edited.clone()) else { return };
        let name = self.name.replace(['\r', '\n'], " ").trim().to_string();
        let input = api::design_systems::Update {
            id: row.id.clone(),
            expected_revision: row.revision.unwrap_or(0),
            document: Some(document.clone()),
            name: Some(name.clone()).filter(|name| !name.is_empty() && *name != self.saved_name),
            description: Some(self.description.clone()).filter(|description| *description != self.saved_description),
            unlink: Some(self.unlink.clone()).filter(|refs| !refs.is_empty()),
        };
        let sent = (document, name, self.description.clone());
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, window| {
            let result = window.background_executor().spawn(async move { api::design_systems::update(&trpc, &input) }).await;
            let _ = this.update_in(window, |this, _, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        let (document, name, description) = sent;
                        this.baseline = Some(document);
                        if !name.is_empty() {
                            this.saved_name = name;
                        }
                        this.saved_description = description;
                        this.unlink.clear();
                        crate::toast::show_in_active_window(crate::toast::Toast::success(spec::copy("/savedToast")), cx);
                    }
                    Err(err) => write_failed("save", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A field's base value (the BASE theme's: the resolved `extends`, by
    /// mode for colours; the model's empty document for the rest).
    fn base_value(&self, document: &Value, field: &TokenField) -> Option<Value> {
        let segments: Vec<String> = field.path.replace("{mode}", self.color_mode.id()).split('.').map(str::to_string).collect();
        if segments.first().map(String::as_str) == Some("theme") {
            if segments.get(1).map(String::as_str) == Some("extends") {
                return Some(json!(eui_core::themes::DEFAULT_THEME_ID));
            }
            let extends = document.pointer("/theme/extends").and_then(Value::as_str).unwrap_or(eui_core::themes::DEFAULT_THEME_ID).to_string();
            let mut bases = self.bases.borrow_mut();
            let base = bases.entry(extends.clone()).or_insert_with(|| {
                eui_core::themes::builtin_theme(&extends).and_then(|theme| serde_json::to_value(&*theme).ok()).unwrap_or(Value::Null)
            });
            let pointer = format!("/{}", segments[1..].join("/"));
            return base.pointer(&pointer).cloned();
        }
        spec::empty_document().pointer(&format!("/{}", segments.join("/"))).cloned()
    }

    fn tokens_state(&self, document: &Value) -> Value {
        let mut out = Map::new();
        for (gi, group) in spec::TOKEN_GROUPS.iter().enumerate() {
            for (fi, field) in group.fields.iter().enumerate() {
                let key = field_key(gi, fi);
                let own = spec::field_value(document, &field.path, self.color_mode);
                let value = own.clone().or_else(|| self.base_value(document, field)).unwrap_or(Value::Null);
                let text = match &value {
                    Value::String(text) => text.clone(),
                    Value::Number(n) => n.as_f64().map(spec::number_text).unwrap_or_default(),
                    _ => String::new(),
                };
                let value = match field.kind {
                    FieldKind::Number => json!(value.as_f64().unwrap_or(field.min.unwrap_or(0.))),
                    _ => json!(text),
                };
                let hex = self.hex_drafts.get(&key).cloned().unwrap_or_else(|| text.clone());
                let invalid = self.hex_invalid.contains(&key);
                out.insert(key, json!({"value": value, "text": text, "hex": hex, "invalid": invalid, "set": own.is_some() && field.resettable()}));
            }
        }
        Value::Object(out)
    }

    fn header_state(&self, cx: &App) -> Value {
        let row = system_row(cx, &self.system_id);
        let has_draft = row.as_ref().is_some_and(|row| row.has_draft());
        let is_default = team_default(cx, &self.team_id).as_deref() == Some(self.system_id.as_str());
        let dirty = self.dirty();
        let name = row.as_ref().map(|row| row.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| spec::copy("/untitled").to_string());
        json!({
            "name": name,
            "hasDraft": has_draft,
            "dirty": dirty,
            "saving": self.saving,
            "canPublish": !dirty && has_draft,
            "menu": menu_items(&spec::detail_menu(has_draft, is_default, true)),
        })
    }

    fn tab_state(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> Value {
        let document = self.edited.clone().filter(|document| document.is_object());
        if let Some(document) = &document {
            let name = if self.name.trim().is_empty() { self.saved_name.clone() } else { self.name.trim().to_string() };
            self.specimen.sync(document, &self.system_id, &name, VersionPick::Draft, self.preview_mode, window, cx);
        }
        let (sources, extensions) = document.as_ref().map(sources_state).unwrap_or((json!([]), json!([])));
        let tabs: Vec<Value> = spec::editor_tabs(false).into_iter().map(|tab| json!({"label": tab.label(), "value": tab.id()})).collect();
        json!({
            "tabs": tabs,
            "tab": self.tab.id(),
            "isPreview": self.tab == EditorTab::Preview,
            "isTokens": self.tab == EditorTab::Tokens,
            "isDetails": self.tab == EditorTab::Details,
            "loading": self.load == Load::Loading,
            "ready": document.is_some(),
            "failed": self.load == Load::Failed,
            "mode": self.preview_mode.id(),
            "colorMode": self.color_mode.id(),
            "tokens": document.as_ref().map(|document| self.tokens_state(document)).unwrap_or(json!({})),
            "fields": {
                "name": self.name,
                "description": self.description,
                "guidance": document.as_ref().and_then(|document| document.get("guidance")).and_then(Value::as_str).unwrap_or_default(),
            },
            "hasSources": sources.as_array().is_some_and(|items| !items.is_empty()),
            "hasExtensions": extensions.as_array().is_some_and(|items| !items.is_empty()),
            "sources": sources,
            "extensions": extensions,
        })
    }
}

trait LowercaseIf {
    fn to_lowercase_if(&self, on: bool) -> String;
}

impl LowercaseIf for String {
    fn to_lowercase_if(&self, on: bool) -> String {
        if on {
            self.to_lowercase()
        } else {
            self.clone()
        }
    }
}

/// A field's key in the documents (`f<group>_<field>`).
fn field_key(group: usize, field: usize) -> String {
    format!("f{group}_{field}")
}

/// The token field of a key.
fn field_of(key: &str) -> Option<&'static TokenField> {
    let (group, field) = key.strip_prefix('f')?.split_once('_')?;
    spec::TOKEN_GROUPS.get(group.parse::<usize>().ok()?)?.fields.get(field.parse::<usize>().ok()?)
}

/// The chat placeholder over two lines: a gpui field's placeholder breaks
/// only at a newline, so the narrow pane would cut the copy off (web wraps
/// it). The words stay the fixture's (`chatEmpty`).
fn wrapped_placeholder() -> String {
    let copy = spec::copy("/chatEmpty").to_string();
    match copy.find(" or ") {
        Some(at) => format!("{}\n{}", &copy[..at], &copy[at + 1..]),
        None => copy,
    }
}

/// The header: Back, the name and its Draft pill, Save draft / Publish, `…`.
fn header_document(ink: &Ink) -> Value {
    // a11y: named by the caller ("Back", the node's accessibility label).
    let back = ink.ghost_icon_button("back", "ui-back", json!("Back"), json!({"name": "back"}), &ink.fill_active);
    let glyph = json!({"id": "glyph", "component": "Icon", "props": {"name": GLYPH}, "style": {"width": 16, "height": 16, "color": ink.muted_glyph, "flexShrink": 0}});
    let mut name = ink.text("name", path("/pane/name"), 1.0, &ink.foreground);
    name["props"]["lines"] = json!(1);
    name["style"]["fontWeight"] = json!(600);
    name["style"]["minWidth"] = json!(0);
    name["style"]["flexShrink"] = json!(1);
    let pill = json!({"id": "draft_pill", "component": "Badge", "visible": path("/pane/hasDraft"), "props": {"text": spec::copy("/draft"), "variant": "secondary"}, "style": {"flexShrink": 0, "alignSelf": "center"}});
    let spacer = json!({"id": "spacer", "component": "Box", "style": {"flexGrow": 1}});
    let save = json!({"id": spec::test_id("save"), "component": "Button", "visible": path("/pane/dirty"), "props": {"label": spec::copy("/save"), "size": "sm", "loading": path("/pane/saving")},
        "on": {"press": {"event": {"name": "save"}}}});
    let publish = json!({"id": spec::test_id("publish"), "component": "Button", "visible": path("/pane/canPublish"), "props": {"label": spec::copy("/publish"), "variant": "outline", "size": "sm"},
        "on": {"press": {"event": {"name": "publish"}}}});
    // a11y: named by the caller ("More", the node's accessibility label).
    let mut more = ink.ghost_icon_button("more", "ui-more", json!("More"), Value::Null, &ink.fill_active);
    more.as_object_mut().expect("the trigger").remove("on");
    let menu = json!({"id": "menu", "component": "Menu", "props": {"items": path("/pane/menu"), "align": "end"}, "on": {"select": {"event": {"name": "menu"}}}, "children": [more]});
    json!({"id": spec::test_id("editor"), "component": "Box",
        "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.5), "width": "100%", "minWidth": 0, "paddingHorizontal": ink.r(0.75), "paddingVertical": ink.r(0.5)},
        "children": [back, glyph, name, pill, spacer, save, publish, menu]})
}

/// One token row: the SettingsRow labelled `field.label` around its
/// control and the ghost Reset (while the document sets the path).
fn token_row(gi: usize, fi: usize, field: &TokenField) -> Value {
    let key = field_key(gi, fi);
    let at = |leaf: &str| path(&format!("/pane/tokens/{key}/{leaf}"));
    let change = json!({"change": {"event": {"name": "token", "context": {"field": key}}}});
    let control = match field.kind {
        FieldKind::Select => {
            let options: Vec<Value> = spec::field_options(field).into_iter().map(|option| json!({"label": option, "value": option})).collect();
            json!({"id": format!("{key}_select"), "component": "Select", "props": {"name": key, "options": options, "value": at("value"), "triggerVariant": "pill"}, "on": change})
        }
        FieldKind::Color => json!({"id": format!("{key}_color"), "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": [
            {"id": format!("{key}_picker"), "component": "ColorPicker", "props": {"value": at("value")}, "on": change},
            {"id": format!("{key}_hex"), "component": "Input", "props": {"label": "", "name": format!("{key}_hex"), "variant": "code", "size": "sm", "value": at("hex")}, "style": {"width": 96},
                "on": {
                    "change": {"event": {"name": "tokenHexDraft", "context": {"field": key}}},
                    "submit": {"event": {"name": "tokenHex", "context": {"field": key}}},
                    "blur": {"event": {"name": "tokenHex", "context": {"field": key}}},
                }},
        ]}),
        FieldKind::Number => {
            let mut props = json!({"label": "", "name": key, "value": at("value")});
            for (name, value) in [("min", field.min), ("max", field.max), ("step", field.step)] {
                if let Some(value) = value {
                    props[name] = json!(value);
                }
            }
            if let Some(unit) = &field.unit {
                props["unit"] = json!(unit);
            }
            json!({"id": format!("{key}_number"), "component": "NumberField", "props": props, "style": {"width": 140}, "on": change})
        }
    };
    let mut children = vec![control];
    if field.resettable() {
        children.push(json!({"id": format!("{key}_reset"), "component": "Button", "visible": at("set"), "props": {"label": spec::copy("/reset"), "variant": "ghost", "size": "sm"},
            "on": {"press": {"event": {"name": "reset", "context": {"field": key}}}}}));
    }
    let controls = json!({"id": format!("{key}_controls"), "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": children});
    let body = if field.kind == FieldKind::Color {
        // THE inline invalid-input error under the hex field.
        json!({"id": format!("{key}_body"), "component": "Stack", "props": {"direction": "vertical", "gap": "xs", "align": "end"}, "children": [
            controls,
            {"id": format!("{key}_invalid"), "component": "Text", "visible": at("invalid"), "props": {"text": spec::copy("/colorInvalid"), "variant": "caption", "tone": "danger"}},
        ]})
    } else {
        controls
    };
    json!({"id": format!("{key}_row"), "component": "SettingsRow", "props": {"label": field.label}, "children": [body]})
}

/// THE TOKEN EDITOR: one Section per `tokenGroups` entry (the colour
/// group's mode Segmented first), a Group of its rows.
fn tokens_nodes() -> Value {
    let groups: Vec<Value> = spec::TOKEN_GROUPS
        .iter()
        .enumerate()
        .map(|(gi, group)| {
            let rows: Vec<Value> = group.fields.iter().enumerate().map(|(fi, field)| token_row(gi, fi, field)).collect();
            let mut children = Vec::new();
            if group.mode_switch {
                children.push(json!({"id": format!("g{gi}_mode"), "component": "Segmented", "props": {"items": mode_items(), "value": path("/pane/colorMode"), "size": "sm"},
                    "on": {"change": {"event": {"name": "colorMode"}}}}));
            }
            children.push(json!({"id": format!("g{gi}_group"), "component": "Group", "children": rows}));
            json!({"id": format!("g{gi}"), "component": "Section", "props": {"title": group.title()}, "children": children})
        })
        .collect();
    json!({"id": "tokens", "component": "Stack", "visible": path("/pane/isTokens"), "props": {"gap": "lg"}, "children": groups})
}

/// Details: name, description, guidance, then the extensions and sources
/// (a linked source's Unlink).
fn details_nodes() -> Value {
    let edit = |field: &str| json!({"change": {"event": {"name": "edit", "context": {"field": field}}}});
    let name = json!({"id": "details_name", "component": "Input", "props": {"label": spec::copy("/details/name"), "name": "name", "value": path("/pane/fields/name")}, "on": edit("name")});
    let description = json!({"id": "details_description", "component": "Textarea", "props": {"label": spec::copy("/details/description"), "name": "description", "rows": 2, "autosize": true, "maxRows": 6, "value": path("/pane/fields/description")}, "on": edit("description")});
    let guidance = json!({"id": "details_guidance", "component": "Textarea", "props": {"label": spec::copy("/details/guidance"), "name": "guidance", "rows": 8, "autosize": true, "maxRows": 24, "value": path("/pane/fields/guidance")}, "on": edit("guidance")});
    json!({"id": "details", "component": "Stack", "visible": path("/pane/isDetails"), "props": {"gap": "lg"}, "children": [
        {"id": "details_fields", "component": "Stack", "props": {"gap": "md"}, "children": [name, description, guidance]},
        sources_nodes("ed_", true),
    ]})
}

/// The tab pane: THE Segmented of `tabs.wide`, then the shown tab.
fn tab_document(ink: &Ink) -> Value {
    let tabs = json!({"id": spec::test_id("tabs"), "component": "Segmented", "props": {"items": path("/pane/tabs"), "value": path("/pane/tab")}, "on": {"change": {"event": {"name": "tab"}}}});
    let preview = json!({"id": "preview", "component": "Stack", "visible": and_ready("/pane/isPreview"), "props": {"gap": "lg"}, "children": [toolbar_nodes("ed_", false), specimen_nodes("ed_", json!(true))]});
    let loading = json!({"id": "loading", "component": "Skeleton", "visible": path("/pane/loading"), "props": {"rows": 4, "rowHeight": 40}});
    let failed = json!({"id": "failed", "component": "EmptyState", "visible": path("/pane/failed"), "props": {"icon": GLYPH, "title": spec::copy("/empty"), "size": "list"}});
    let mut tokens = tokens_nodes();
    tokens["visible"] = and_ready("/pane/isTokens");
    let mut details = details_nodes();
    details["visible"] = and_ready("/pane/isDetails");
    json!({"id": "tab_pane", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(1.), "width": "100%", "minWidth": 0},
        "children": [tabs, loading, failed, preview, tokens, details]})
}

fn and_ready(flag: &str) -> Value {
    super::doc::and(path(flag), path("/pane/ready"))
}

impl Render for DesignSystemEditor {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DesignSystemEditor").entered();
        self.ensure_loaded(window, cx);
        let header = self.header_state(cx);
        self.header_binding.update(cx, |binding, cx| binding.update_state(|state| *state = header, cx));
        let tabs = self.tab_state(window, cx);
        self.tab_binding.update(cx, |binding, cx| binding.update_state(|state| *state = tabs, cx));
        let hairline = super::row_stroke(cx);
        let chat_min = spec::pages("/panes/chatMinWidth").as_f64().unwrap_or(360.) as f32;
        let chat_share = spec::pages("/panes/chat").as_f64().unwrap_or(5.) as f32;
        let preview_share = spec::pages("/panes/preview").as_f64().unwrap_or(7.) as f32;
        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .child(div().w_full().flex_shrink_0().child(crate::controls::web_rem(div().w_full().child(self.header_view.clone()))))
            .child(div().h(px(1.)).w_full().flex_shrink_0().bg(hairline))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .child(div().h_full().min_h_0().min_w(px(chat_min)).w(relative(chat_share / (chat_share + preview_share))).flex_shrink_0().child(self.chat.clone()))
                    .child(div().w(px(1.)).h_full().flex_shrink_0().bg(hairline))
                    .child(
                        v_flex().flex_1().h_full().min_h_0().min_w_0().child(crate::scroll_pane::v_scroll_pane(
                            SharedString::from(format!("ds-editor-{}", self.system_id)),
                            &self.scroll,
                            div().w_full().min_w_0().p(px(24.)).child(crate::controls::web_rem(div().w_full().min_w_0().child(self.tab_view.clone()))),
                        )),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// THE EDITOR CHAT
// ---------------------------------------------------------------------------

/// The viewer's own editor chat of a system: `designSystems.editorSession`
/// names it; once it exists, its root session view (THE transcript, THE
/// root composer); before, the chat-size empty state over THE composer
/// whose send opens it (`sessions.send {teamId, designSystemId, deviceId,
/// text, attachmentIds}` on the viewer's default device).
pub struct DesignSystemChat {
    system_id: String,
    team_id: String,
    session_id: Option<String>,
    root_view: Option<(String, Entity<crate::session_screen::SessionScreenView>)>,
    input: Entity<TextareaState>,
    mention: Entity<crate::mention_input::MentionInput>,
    images: PendingImages,
    notice: Option<SharedString>,
    sending: bool,
    /// A screenshot import's first message, sent once the composer is up.
    first: Option<(StagedFile, String)>,
    empty_view: Entity<SurfaceView>,
    _empty_binding: Entity<Binding<Value>>,
    _subscriptions: Vec<Subscription>,
}

impl DesignSystemChat {
    fn new(system_id: String, team_id: String, first: Option<(StagedFile, String)>, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        // The chat screen's composer field (two lines tall, so the long
        // placeholder wraps in the narrow pane instead of being cut off),
        // growing to ten before it scrolls.
        let input = cx.new(|cx| crate::controls::web_textarea(2, 10, window, cx).submit_on_enter(true).placeholder(wrapped_placeholder()));
        let mention = cx.new(|cx| {
            let mut mention = crate::mention_input::MentionInput::new(input.clone(), cx);
            mention.set_appearance(false);
            mention
        });
        let subscriptions = vec![cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.send_first(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })];
        let empty_binding = cx.new(|_| Binding::new("/pane", Value::Null, |state: &Value, _| state.clone()));
        let tree = json!({"id": "chat_empty", "component": "EmptyState", "props": {"icon": GLYPH, "title": spec::copy("/chatEmpty"), "size": "page"}});
        let empty_view = mount_with("design-system-chat-empty", tree, &empty_binding, Rc::new(super::doc::ide_plugin()), false, window, cx);
        let mut this = Self {
            system_id,
            team_id,
            session_id: None,
            root_view: None,
            input,
            mention,
            images: PendingImages::default(),
            notice: None,
            sending: false,
            first,
            empty_view,
            _empty_binding: empty_binding,
            _subscriptions: subscriptions,
        };
        this.ask_session(window, cx);
        this
    }

    /// `designSystems.editorSession {id}`; a screenshot import sends its
    /// first message once the answer says there is none yet.
    fn ask_session(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(trpc) = queries::trpc_client(cx) else { return };
        let id = self.system_id.clone();
        cx.spawn_in(window, async move |this, window| {
            let result = window.background_executor().spawn(async move { api::design_systems::editor_session(&trpc, &id) }).await;
            let _ = this.update_in(window, |this, window, cx| {
                match result {
                    Ok(session_id) => this.session_id = session_id,
                    Err(err) => log::warn!("[design systems] editorSession failed: {err}"),
                }
                if let Some((file, prompt)) = this.first.take() {
                    this.notice = this.images.stage(vec![file], &this.input, window, cx);
                    let text = this.input.read(cx).value().to_string();
                    let text = if text.trim().is_empty() { prompt } else { format!("{prompt}\n\n{text}") };
                    this.input.update(cx, |input, cx| input.set_value(text, window, cx));
                    this.send_first(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The default launch device of the team (the viewer's default, else
    /// the first online); none = `copy.noDevice`.
    fn device(&self, cx: &mut gpui::Context<Self>) -> Option<String> {
        let devices = queries::launch_devices(Some(self.team_id.as_str()), cx);
        devices.iter().find(|device| device.is_default).or_else(|| devices.first()).map(|device| device.device_id.clone())
    }

    fn can_send(&self, cx: &App) -> bool {
        !self.sending && (!self.input.read(cx).value().trim().is_empty() || !self.images.is_empty())
    }

    /// THE first send: uploads to the team route, then ONE
    /// `sessions.send {designSystemId}` (a message to the editor session
    /// once one exists).
    fn send_first(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.can_send(cx) {
            return;
        }
        let existing = self.session_id.clone();
        let device = if existing.is_some() { None } else { self.device(cx) };
        if existing.is_none() && device.is_none() {
            crate::toast::show_in_active_window(crate::toast::Toast::error(spec::copy("/noDevice")), cx);
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            crate::action_error::failed_action("send", "the message", None, cx);
            return;
        };
        let text = self.input.read(cx).value().to_string();
        let sent = self.images.content(text.clone());
        let jobs = self.images.jobs();
        let file_keys = composer_images::file_keys(&jobs);
        let transport = if jobs.is_empty() {
            None
        } else {
            match queries::attachment_transport(cx) {
                Some(transport) => Some(transport),
                None => {
                    crate::action_error::failed_action("upload", "the attachment", None, cx);
                    return;
                }
            }
        };
        let team_id = self.team_id.clone();
        let system_id = self.system_id.clone();
        let send_input = move |text: &str, attachment_ids: Vec<String>| {
            let text = text.trim();
            let text = (!text.is_empty()).then(|| text.to_string());
            let attachment_ids = Some(attachment_ids).filter(|ids| !ids.is_empty());
            match &existing {
                Some(session_id) => api::sessions::SendInput { session_id: Some(session_id.clone()), text, attachment_ids, ..Default::default() },
                None => api::sessions::SendInput {
                    team_id: Some(team_id.clone()),
                    design_system_id: Some(system_id.clone()),
                    device_id: device.clone(),
                    text,
                    attachment_ids,
                    ..Default::default()
                },
            }
        };
        let plan = crate::sealing::plan_send(&send_input(&text, Vec::new()), cx);
        let upload_team = self.team_id.clone();
        self.sending = true;
        self.notice = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let resolved = match transport {
                        None => Vec::new(),
                        Some(transport) => composer_images::upload_all(jobs, |filename, content_type, bytes| transport.upload_team_session_file(&upload_team, filename, content_type, bytes))
                            .map_err(|(resolved, error)| composer_images::UploadSendError::Upload(resolved, error))?,
                    };
                    let message = composer_images::uploaded_message(&text, &file_keys, &resolved);
                    let parsed = domain::image_message::parse_steer_message(&message);
                    let mut attachment_ids = parsed.attachment_ids;
                    attachment_ids.extend(parsed.files.into_iter().map(|file| file.id));
                    let input = send_input(&parsed.text, attachment_ids);
                    crate::sealing::send_blocking(&trpc, &input, &plan).map_err(|err| composer_images::UploadSendError::Send(resolved, err))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                match outcome {
                    Ok(output) => {
                        composer_images::settle_sent(&this.input, &mut this.images, &sent, window, cx);
                        this.session_id = Some(output.session_id);
                    }
                    Err(composer_images::UploadSendError::Upload(resolved, error)) => {
                        this.images.note_uploaded(&resolved);
                        log::warn!("[design systems] chat upload failed: {error}");
                        crate::action_error::failed_action("upload", "the attachment", None, cx);
                    }
                    Err(composer_images::UploadSendError::Send(resolved, err)) => {
                        this.images.note_uploaded(&resolved);
                        crate::action_error::failed_action_err("send", "the message", &err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_file(&mut self, key: u64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.images.remove(key, &self.input, window, cx);
        cx.notify();
    }

    /// The root's own session view, built once the session exists.
    fn sync_root(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(session_id) = self.session_id.clone() else { return };
        if self.root_view.as_ref().map(|(id, _)| id.as_str()) == Some(session_id.as_str()) {
            return;
        }
        let view = cx.new(|cx| crate::session_screen::SessionScreenView::new(session_id.clone(), window, cx));
        let inner = view.read(cx).inner().clone();
        inner.update(cx, |composer, cx| {
            composer.host_root_composer(
                wrapped_placeholder(),
                crate::steer_viewer::ComposerIds::new("ds-send", "ds-attach", "ds-model", "ds-context"),
                window,
                cx,
            );
            composer.hide_empty_replay(cx);
            // The long placeholder wraps in the narrow pane (never cut off).
            composer.composer_rows(2, 10, cx);
        });
        self._subscriptions.push(cx.observe(&view, |_, _, cx| cx.notify()));
        self.root_view = Some((session_id, view));
    }

    fn render_composer(&self, cx: &mut gpui::Context<Self>) -> AnyElement {
        let disabled = !self.can_send(cx);
        let view = cx.entity().downgrade();
        let submit = crate::composer::SessionComposerSubmit::send("ds-send", disabled, move |_, window, cx| {
            let _ = view.update(cx, |this, cx| this.send_first(window, cx));
        })
        .loading(self.sending);
        let strip = (!self.images.is_empty()).then(|| self.images.render_strip("ds-pending-remove", self.sending, Self::remove_file, cx));
        let card = crate::composer::SessionComposerBox::new(self.mention.clone(), submit)
            .strip(strip)
            .on_files(cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                this.notice = this.images.stage(composer_images::dropped_files(paths), &this.input, window, cx);
                cx.notify();
            }));
        let composer = crate::composer::session_composer_card(card, cx);
        v_flex()
            .w_full()
            .gap_1()
            .child(composer)
            .when_some(self.notice.clone(), |column, notice| column.child(div().w_full().text_xs().text_color(cx.theme().muted_foreground).child(notice)))
            .into_any_element()
    }
}

impl Render for DesignSystemChat {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DesignSystemChat").entered();
        self.sync_root(window, cx);
        // The transcript in place, headerless (the editor's header names
        // the system; session_chat's in-place pattern).
        if let Some((_, view)) = &self.root_view {
            let inner = view.read(cx).inner().clone();
            return div().id("ds-chat").size_full().min_h_0().child(inner).into_any_element();
        }
        v_flex()
            .id("ds-chat")
            .size_full()
            .min_h_0()
            .p(px(16.))
            .gap(px(12.))
            .child(div().flex_1().min_h_0().flex().items_center().justify_center().child(crate::controls::web_rem(div().w_full().child(self.empty_view.clone()))))
            .child(self.render_composer(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(tree: Value) {
        let bound = super::super::doc::bound_values(&tree);
        let mut surface = eui_core::surface::Surface::new("design-system-editor", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
        let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn the_documents_raise_no_unexpected_issue() {
        let ink = super::super::readiness::tests::test_ink();
        check(header_document(&ink));
        check(tab_document(&ink));
    }

    /// The token editor is data-driven: one row per fixture field, keyed
    /// back to its field.
    #[test]
    fn every_token_field_has_a_row() {
        let tree = tokens_nodes();
        let text = tree.to_string();
        for (gi, group) in spec::TOKEN_GROUPS.iter().enumerate() {
            for (fi, field) in group.fields.iter().enumerate() {
                let key = field_key(gi, fi);
                assert!(text.contains(&format!("\"{key}_row\"")), "{}", field.path);
                assert_eq!(field_of(&key).map(|f| f.path.as_str()), Some(field.path.as_str()));
            }
        }
        assert!(field_of("f99_0").is_none());
    }
}
