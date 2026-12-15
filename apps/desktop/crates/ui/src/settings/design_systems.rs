//! #EXP-2329 (phase 2 of #EXP-2323): Settings › Design systems — the
//! desktop twin of the web `settings/design-systems` pages. The spec is
//! `packages/domain-contract/fixtures/design-system-pages.json` (its
//! `$comment`), its copy and rules through `domain::design_systems`.
//!
//! - THE LIST ([`DesignSystemsPane`]): ONE band `Design systems` whose
//!   trailing `New` pill opens THE New menu (New design system, the four
//!   imports, a screenshot), over one row per system (palette glyph, name,
//!   description caption, the `Default` pill, the version meta); a row
//!   opens THE SPECIMEN PAGE. The import sheet is a Dialog of the list.
//! - THE SPECIMEN PAGE ([`DesignSystemPage`], section
//!   `design-system:<id>`): the name band (Back, Edit, the `…`), the
//!   toolbar (version Select, mode Tabs), the component specimen and
//!   the screens in the system's theme (THE THEMED RENDER,
//!   [`crate::themed_surface`]), its sources and extensions.
//! - THE EDITOR lives in [`super::design_system_editor`].
//!
//! Every page is an eUI document on the native binding (the Skills pages'
//! pattern); the specimen surfaces are the documents' host leaves (Embed
//! nodes the host paints itself), each its own themed `SurfaceView`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{div, AnyElement, App, AppContext as _, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window};
use gpui_component::ActiveTheme as _;
use serde_json::{json, Value};

use domain::design_systems::{self as spec, Mode, VersionPick};
use domain::rows::DesignSystemRow;
use eui_gpui::binding::Binding;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::SurfaceView;

use crate::native_dialog::{self, AlertSpec};
use crate::navigation::{navigate, settings_team_id, Navigation, Screen};
use crate::queries;
use crate::sidebar::select_settings_section;
use crate::themed_surface::{themed_frame, themed_surface_view, ThemedLook};

use super::doc::{hex, mount_with, not, path, IdeToasts, Ink};
use super::SettingsSection;

/// The data-model path the panes' projections are written at.
pub(super) const PATH: &str = "/pane";
/// The palette concept every row and the nav wear.
pub(crate) const ICON: &str = "settings-design-systems";
/// The concept's Lucide glyph (icons.json), the name eUI documents take.
pub(crate) const GLYPH: &str = "palette";

// ---------------------------------------------------------------------------
// Shared
// ---------------------------------------------------------------------------

/// Open a page of Settings › Design systems.
pub(crate) fn open_section(window: &mut Window, cx: &mut App, section: SettingsSection) {
    select_settings_section(window, cx, section);
    navigate(window, cx, Screen::Settings);
}

/// A team's systems off the synced shape (by name, then id) and whether
/// the shape is ready.
pub(crate) fn team_systems(cx: &App, team_id: &str) -> (Vec<DesignSystemRow>, bool) {
    let Some(store) = sync::Store::try_global(cx) else {
        return (Vec::new(), false);
    };
    let collection = store.collections().design_systems.read(cx);
    let mut rows: Vec<DesignSystemRow> = collection.iter().filter(|row| row.team_id.as_deref() == Some(team_id)).cloned().collect();
    rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    (rows, collection.is_ready())
}

/// #EXP-2773 THE New list's Design system (a team's New ›, the new-tab
/// menu): NEW (`create {teamId}`, no name) and its EDITOR at once, like
/// the list's own New.
pub(crate) fn create_in_team(team_id: String, window: &mut Window, cx: &mut App) {
    let Some(trpc) = queries::trpc_client(cx) else {
        crate::action_error::failed_action("create", "the design system", None, cx);
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::design_systems::create(&trpc, &api::design_systems::Create { team_id, name: None }) })
                .await;
            let _ = cx.update(|window, cx| match result {
                Ok(made) => open_section(window, cx, SettingsSection::DesignSystemEditor(made.id)),
                Err(err) => crate::action_error::failed_action_err("create", "the design system", &err, cx),
            });
        })
        .detach();
}

/// One synced system.
pub(crate) fn system_row(cx: &App, id: &str) -> Option<DesignSystemRow> {
    sync::Store::try_global(cx)?.collections().design_systems.read(cx).get(id).cloned()
}

/// The team's default system (the `design_system_defaults` row without a
/// repository).
pub(crate) fn team_default(cx: &App, team_id: &str) -> Option<String> {
    let store = sync::Store::try_global(cx)?;
    let defaults = store.collections().design_system_defaults.read(cx);
    defaults
        .iter()
        .find(|row| row.team_id.as_deref() == Some(team_id) && row.repository_id.is_none() && row.state.as_deref() != Some("none"))
        .and_then(|row| row.design_system_id.clone())
}

/// A pane's handler of a document action: its name, context and payload.
pub(super) type Act<P> = fn(&mut P, &str, &Value, &Value, &mut Window, &mut gpui::Context<P>);

/// Routes the document actions `names` to the pane, deferred (the binding
/// is mid-update and the pane writes it).
pub(super) fn route<P: 'static>(binding: &mut Binding<Value>, names: &[&'static str], pane: gpui::WeakEntity<P>, handle: gpui::AnyWindowHandle, act: Act<P>) {
    for &name in names {
        let pane = pane.clone();
        binding.on_action(name, move |_, event, cx| {
            let context = event.context.clone();
            let payload = event.payload.clone().unwrap_or(Value::Null);
            let pane = pane.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = pane.update(cx, |pane, cx| act(pane, name, &context, &payload, window, cx));
                });
            });
            None
        });
    }
}

/// A document binding over the pane state at [`PATH`], its actions routed.
pub(super) fn binding_for<P: 'static>(names: &[&'static str], window: &mut Window, cx: &mut gpui::Context<P>, act: Act<P>) -> Entity<Binding<Value>> {
    let pane = cx.weak_entity();
    let handle = window.window_handle();
    cx.new(|_| {
        let mut binding = Binding::new(PATH, Value::Null, |state: &Value, _| state.clone());
        binding.set_toasts(Rc::new(IdeToasts));
        route(&mut binding, names, pane, handle, act);
        binding
    })
}

/// A change payload's string value.
pub(super) fn value_str(payload: &Value) -> Option<String> {
    match payload.get("value") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// A Menu's `items` for `menu` (`separator` = a separator entry).
pub(super) fn menu_items(menu: &[spec::MenuItem]) -> Value {
    Value::Array(
        menu.iter()
            .map(|item| match item {
                spec::MenuItem::Separator => json!({"kind": "separator"}),
                spec::MenuItem::Delete => json!({"label": item.label(), "value": item.id(), "icon": item.icon(), "destructive": true}),
                other => json!({"label": other.label(), "value": other.id(), "icon": other.icon()}),
            })
            .collect(),
    )
}

/// The mode Tabs' headers (`modes`, `copy.modes.*`).
pub(super) fn mode_items() -> Value {
    Value::Array(spec::modes().into_iter().map(|mode| json!({"label": mode.label(), "value": mode.id()})).collect())
}

/// `setDefault` / `clearDefault` over tRPC; a failure toasts.
pub(super) fn spawn_set_default(cx: &mut App, team_id: String, system_id: Option<String>) {
    let Some(trpc) = queries::trpc_client(cx) else { return };
    cx.spawn(async move |cx| {
        let result = cx.background_executor().spawn(async move { api::design_systems::set_team_default(&trpc, &team_id, system_id.as_deref()) }).await;
        let _ = cx.update(|cx| {
            if let Err(err) = result {
                crate::action_error::failed_action_err("update", "the team default", &err, cx);
            }
        });
    })
    .detach();
}

/// Delete behind THE confirm prompt, then back to the list.
pub(super) fn confirm_delete(system_id: String, name: &str, window: &mut Window, cx: &mut App) {
    let prompt = spec::delete_confirm(name);
    let alert = AlertSpec::from_prompt(spec::MenuItem::Delete.label(), &prompt).on_ok(move |window, cx| {
        let Some(trpc) = queries::trpc_client(cx) else { return true };
        let id = system_id.clone();
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            let result = cx.background_executor().spawn(async move { api::design_systems::delete(&trpc, &id) }).await;
            let _ = cx.update(|cx| match result {
                Ok(()) => {
                    let _ = handle.update(cx, |_, window, cx| select_settings_section(window, cx, SettingsSection::DesignSystems));
                }
                Err(err) => crate::action_error::failed_action_err("delete", "the design system", &err, cx),
            });
        })
        .detach();
        true
    });
    native_dialog::open_alert(window, cx, alert);
}

/// Publish over tRPC → `Published v{n}`; a failure toasts (a CONFLICT with
/// the model's `revisionConflict`).
pub(super) fn spawn_publish(cx: &mut App, system_id: String, revision: i64) {
    let Some(trpc) = queries::trpc_client(cx) else { return };
    cx.spawn(async move |cx| {
        let result = cx.background_executor().spawn(async move { api::design_systems::publish(&trpc, &system_id, revision) }).await;
        let _ = cx.update(|cx| match result {
            Ok(number) => crate::toast::show_in_active_window(crate::toast::Toast::success(spec::published_toast(number)), cx),
            Err(err) => write_failed("publish", &err, cx),
        });
    })
    .detach();
}

/// A failed write's toast: a CONFLICT reads `errors.revisionConflict`, a
/// BAD_REQUEST the server's message.
pub(super) fn write_failed(verb: &str, err: &api::ApiError, cx: &mut App) {
    if crate::action_error::is_name_conflict(err) {
        crate::action_error::failed_action(verb, "the design system", Some(spec::model_error("revisionConflict").to_string()), cx);
    } else {
        crate::action_error::failed_action_err(verb, "the design system", err, cx);
    }
}

// ---------------------------------------------------------------------------
// The specimen (host leaves)
// ---------------------------------------------------------------------------

/// The leaf ids of the specimen: the components and each screen.
pub(super) fn leaf_components(prefix: &str) -> String {
    format!("{prefix}leaf_components")
}
pub(super) fn leaf_screen(prefix: &str, id: &str) -> String {
    format!("{prefix}leaf_screen_{id}")
}

/// The specimen's themed views and the look they paint in: the components
/// surface and each screen, rebuilt when the document's look moves.
#[derive(Default)]
pub(super) struct Specimen {
    /// (stamped theme, mode, density) the views were last styled for.
    key: RefCell<Option<(Value, Mode, String)>>,
    look: RefCell<Option<ThemedLook>>,
    views: RefCell<HashMap<String, Entity<SurfaceView>>>,
    heights: RefCell<HashMap<String, f32>>,
    prefix: String,
}

impl Specimen {
    pub(super) fn new(prefix: &str) -> Rc<Self> {
        Rc::new(Self { prefix: prefix.to_string(), ..Default::default() })
    }

    /// Paint `document` (a system's version) in `mode`: builds the views
    /// once, restyles them whenever the stamped theme, mode or density moves.
    pub(super) fn sync(&self, document: &Value, system_id: &str, name: &str, version: VersionPick, mode: Mode, window: &mut Window, cx: &mut App) {
        let stamped = spec::stamp_theme(document, system_id, name, version);
        let density = spec::document_density(document);
        let key = (stamped.clone(), mode, density.clone());
        if self.key.borrow().as_ref() == Some(&key) {
            return;
        }
        let look = ThemedLook::stamped(&stamped, eui_mode(mode), &density);
        if self.views.borrow().is_empty() {
            let mut views = HashMap::new();
            let components = leaf_components(&self.prefix);
            if let Some(view) = themed_surface_view(&components, spec::specimen_components(), &look, window, cx) {
                views.insert(components, view);
            }
            for screen in spec::specimen_screens() {
                let id = leaf_screen(&self.prefix, screen.id);
                if let Some(view) = themed_surface_view(&id, screen.surface, &look, window, cx) {
                    views.insert(id, view);
                }
            }
            *self.views.borrow_mut() = views;
        } else {
            for view in self.views.borrow().values() {
                crate::themed_surface::restyle(view, &look, window, cx);
            }
        }
        *self.look.borrow_mut() = Some(look);
        *self.key.borrow_mut() = Some(key);
    }

    /// The leaf `component_id` (an Embed's placed id ends with it).
    fn leaf(&self, component_id: &str) -> Option<(String, Option<f32>)> {
        let components = leaf_components(&self.prefix);
        if component_id.ends_with(&components) {
            return Some((components, None));
        }
        spec::specimen_screens()
            .into_iter()
            .map(|screen| leaf_screen(&self.prefix, screen.id))
            .find(|id| component_id.ends_with(id.as_str()))
            .map(|id| (id, Some(spec::specimen_screen_height())))
    }

    fn element(&self, id: &str, height: Option<f32>) -> Option<AnyElement> {
        let look = self.look.borrow().clone()?;
        let view = self.views.borrow().get(id).cloned();
        let padding = if height.is_some() { 0. } else { 16. };
        Some(themed_frame(SharedString::from(format!("ds-frame-{id}")), view.as_ref(), &look, height, padding))
    }
}

/// The domain mode as eUI's.
pub(super) fn eui_mode(mode: Mode) -> eui_core::theme::Mode {
    match mode {
        Mode::Light => eui_core::theme::Mode::Light,
        Mode::Dark => eui_core::theme::Mode::Dark,
    }
}

/// The IDE's plugin plus the specimen's leaves.
pub(super) struct SpecimenPlugin {
    inner: crate::exponential_ui_host::IdePlugin,
    specimen: Rc<Specimen>,
    height: Cell<f32>,
}

impl SpecimenPlugin {
    pub(super) fn new(specimen: Rc<Specimen>) -> Rc<Self> {
        Rc::new(Self { inner: super::doc::ide_plugin(), specimen, height: Cell::new(0.) })
    }
}

impl HostPlugin for SpecimenPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn host_leaf_height(&self, component_id: &str, _width: f32, _window: &mut Window, _cx: &mut App) -> Option<f32> {
        let (id, fixed) = self.specimen.leaf(component_id)?;
        let _ = &self.height;
        Some(fixed.unwrap_or_else(|| self.specimen.heights.borrow().get(&id).copied().unwrap_or(120.)))
    }

    fn host_leaf_prepaint(&self, component_id: &str, width: f32, window: &mut Window, cx: &mut App) -> bool {
        let Some((id, None)) = self.specimen.leaf(component_id) else { return false };
        let Some(element) = self.specimen.element(&id, None) else { return false };
        let height = crate::chat_tab_transcript::measure(element, width, window, cx);
        let old = self.specimen.heights.borrow_mut().insert(id, height).unwrap_or(0.);
        (old - height).abs() > 0.5
    }

    fn host_leaf(&self, component_id: &str, _window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        let (id, fixed) = self.specimen.leaf(component_id)?;
        self.specimen.element(&id, fixed)
    }
}

/// The specimen's nodes: the Components section (its leaf) and the Screens
/// section (one Card per screen around its leaf), `visible` while shown.
pub(super) fn specimen_nodes(prefix: &str, visible: Value) -> Value {
    let embed = |id: String| json!({"id": id, "component": "Embed", "props": {"surface": {}}, "style": {"width": "100%"}});
    let components = json!({"id": format!("{prefix}components"), "component": "Section", "props": {"title": spec::copy("/sections/components")}, "children": [embed(leaf_components(prefix))]});
    let cards: Vec<Value> = spec::specimen_screens()
        .into_iter()
        .map(|screen| json!({"id": format!("{prefix}card_{}", screen.id), "component": "Card", "props": {"title": screen.title}, "children": [embed(leaf_screen(prefix, screen.id))]}))
        .collect();
    let screens = json!({"id": format!("{prefix}screens"), "component": "Section", "props": {"title": spec::copy("/sections/screens")}, "children": cards});
    json!({"id": format!("{prefix}{}", spec::test_id("specimen")), "component": "Stack", "visible": visible, "props": {"gap": "lg"}, "children": [components, screens]})
}

/// The sources and extensions sections (bound at `/pane/sources`,
/// `/pane/extensions`); `unlink` = a linked source's row carries Unlink
/// (the editor's Details).
pub(super) fn sources_nodes(prefix: &str, unlink: bool) -> Value {
    let mut source = json!({"id": format!("{prefix}source_row"), "component": "Row", "visible": path("isSource"),
        "props": {"title": path("title"), "subtitle": path("subtitle"), "meta": path("meta"), "icon": "ui-file"},
        "slots": {"trailing": {"id": format!("{prefix}source_trailing"), "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"},
            "children": [{"id": format!("{prefix}source_linked"), "component": "Badge", "visible": path("linked"), "props": {"text": spec::copy("/linked"), "variant": "secondary"}}]}}});
    if unlink {
        source["slots"]["trailing"]["children"].as_array_mut().expect("the trailing stack").push(json!({"id": format!("{prefix}source_unlink"), "component": "Button", "visible": path("linked"),
            "props": {"label": spec::copy("/unlink"), "variant": "ghost", "size": "sm"}, "on": {"press": {"event": {"name": "unlink", "context": {"ref": path("ref")}}}}}));
    }
    let warning = json!({"id": format!("{prefix}source_warning"), "component": "Row", "visible": not(path("isSource")),
        "props": {"title": path("title"), "subtitle": path("subtitle"), "icon": "ui-warning", "density": "compact", "depth": 1}});
    let sources = json!({"id": format!("{prefix}sources"), "component": "Section", "visible": path("/pane/hasSources"), "props": {"title": spec::copy("/sections/sources")},
        "children": [{"id": format!("{prefix}sources_list"), "component": "List", "props": {"gap": "none"},
            "template": {"component": format!("{prefix}source_item"), "path": "/pane/sources", "key": "key"},
            "children": [{"id": format!("{prefix}source_item"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [source, warning]}]}]});
    let extension = json!({"id": format!("{prefix}extension_row"), "component": "Row", "props": {"title": path("title"), "subtitle": path("subtitle"), "meta": path("meta"), "icon": "ui-widget"}});
    let extension_warning = json!({"id": format!("{prefix}extension_warning"), "component": "Row", "visible": path("hasWarning"),
        "props": {"title": path("warning"), "icon": "ui-warning", "density": "compact", "depth": 1}});
    let extensions = json!({"id": format!("{prefix}extensions"), "component": "Section", "visible": path("/pane/hasExtensions"), "props": {"title": spec::copy("/sections/extensions")},
        "children": [{"id": format!("{prefix}extensions_list"), "component": "List", "props": {"gap": "none"},
            "template": {"component": format!("{prefix}extension_item"), "path": "/pane/extensions", "key": "key"},
            "children": [{"id": format!("{prefix}extension_item"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [extension, extension_warning]}]}]});
    json!({"id": format!("{prefix}sources_extensions"), "component": "Stack", "props": {"gap": "lg"}, "children": [sources, extensions]})
}

/// The projection of `document`'s sources and extensions (the rows the
/// [`sources_nodes`] templates read).
pub(super) fn sources_state(document: &Value) -> (Value, Value) {
    let mut sources = Vec::new();
    for (ix, source) in spec::sources(document).into_iter().enumerate() {
        sources.push(json!({"key": format!("s{ix}"), "isSource": true, "title": source.reference, "ref": source.reference, "subtitle": spec::source_kind_label(&source.kind),
            "meta": spec::warning_count(source.warnings.len() as i64).unwrap_or_default(), "linked": source.linked}));
        for (wx, (path, message)) in source.warnings.into_iter().enumerate() {
            sources.push(json!({"key": format!("s{ix}w{wx}"), "isSource": false, "title": message, "subtitle": path, "ref": "", "meta": "", "linked": false}));
        }
    }
    let extensions: Vec<Value> = spec::extension_rows(document)
        .into_iter()
        .enumerate()
        .map(|(ix, row)| json!({"key": format!("e{ix}"), "title": row.title, "subtitle": row.subtitle, "meta": row.meta, "hasWarning": row.warning.is_some(), "warning": row.warning.unwrap_or_default()}))
        .collect();
    (Value::Array(sources), Value::Array(extensions))
}

// ---------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------

/// The open import sheet.
#[derive(Clone, Debug, Default, PartialEq)]
struct ImportSheet {
    kind: Option<spec::ImportKind>,
    content: String,
    name: String,
    app_id: String,
    submitting: bool,
}

/// THE LIST: the band (New) over the rows, and THE IMPORT SHEET.
pub struct DesignSystemsPane {
    nav: Entity<Navigation>,
    import: ImportSheet,
    creating: bool,
    binding: Entity<Binding<Value>>,
    view: Entity<SurfaceView>,
    _subscriptions: Vec<Subscription>,
}

impl DesignSystemsPane {
    pub fn new(nav: Entity<Navigation>, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut subscriptions = vec![cx.observe(&nav, |_, _, cx| cx.notify())];
        let watched = sync::Store::try_global(cx).map(|store| {
            let collections = store.collections();
            (collections.design_systems.clone(), collections.design_system_defaults.clone(), collections.apps.clone())
        });
        if let Some((design_systems, design_system_defaults, apps)) = watched {
            subscriptions.push(cx.observe(&design_systems, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&design_system_defaults, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&apps, |_, _, cx| cx.notify()));
        }
        let binding = binding_for(&["open", "new", "importOpen", "importEdit", "importSubmit"], window, cx, |pane: &mut Self, name, context, payload, window, cx| pane.action(name, context, payload, window, cx));
        let ink = Ink::of(cx);
        let skeleton = hex(cx.theme().muted_foreground.opacity(0.18));
        let plugin: Rc<dyn HostPlugin> = Rc::new(super::doc::ide_plugin());
        // The import sheet is a Dialog: its layer hangs from the window.
        let view = mount_with("settings-design-systems", list_document(&ink, &skeleton), &binding, plugin, true, window, cx);
        Self { nav, import: ImportSheet::default(), creating: false, binding, view, _subscriptions: subscriptions }
    }

    fn team_id(&self, cx: &App) -> Option<String> {
        settings_team_id(&self.nav, cx)
    }

    fn action(&mut self, name: &str, context: &Value, payload: &Value, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let key = context.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
        let kind = context.get("kind").and_then(Value::as_str).and_then(spec::ImportKind::parse);
        match name {
            "open" if !key.is_empty() => open_section(window, cx, SettingsSection::DesignSystem(key)),
            "new" => match value_str(payload).as_deref() {
                Some("new") => self.create(window, cx),
                Some("screenshot") => self.pick_screenshot(window, cx),
                Some(other) => {
                    if let Some(kind) = spec::ImportKind::parse(other) {
                        self.import = ImportSheet { kind: Some(kind), ..ImportSheet::default() };
                        cx.notify();
                    }
                }
                None => {}
            },
            "importOpen" => {
                if payload.get("open").and_then(Value::as_bool) == Some(false) && !self.import.submitting {
                    self.import = ImportSheet::default();
                    cx.notify();
                }
            }
            "importEdit" => {
                let text = value_str(payload).unwrap_or_default();
                match context.get("field").and_then(Value::as_str) {
                    Some("content") => self.import.content = text,
                    Some("name") => self.import.name = text,
                    Some("app") => self.import.app_id = text,
                    _ => return,
                }
                cx.notify();
            }
            "importSubmit" => {
                if let Some(kind) = kind.or(self.import.kind) {
                    self.submit_import(kind, window, cx);
                }
            }
            _ => {}
        }
    }

    /// NEW: `create {teamId}` (no name: the server names it) and its
    /// EDITOR at once.
    fn create(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let (Some(team_id), Some(trpc)) = (self.team_id(cx), queries::trpc_client(cx)) else { return };
        if self.creating {
            return;
        }
        self.creating = true;
        cx.spawn_in(window, async move |this, window| {
            let result = window.background_executor().spawn(async move { api::design_systems::create(&trpc, &api::design_systems::Create { team_id, name: None }) }).await;
            let _ = this.update_in(window, |this, window, cx| {
                this.creating = false;
                match result {
                    Ok(made) => open_section(window, cx, SettingsSection::DesignSystemEditor(made.id)),
                    Err(err) => crate::action_error::failed_action_err("create", "the design system", &err, cx),
                }
            });
        })
        .detach();
    }

    /// THE IMPORT SHEET's submit: `designSystems.import` → the toast and
    /// the new system's EDITOR on Details.
    fn submit_import(&mut self, kind: spec::ImportKind, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let (Some(team_id), Some(trpc)) = (self.team_id(cx), queries::trpc_client(cx)) else { return };
        if self.import.submitting {
            return;
        }
        let sheet = self.import.clone();
        if kind.pastes() && sheet.content.trim().is_empty() {
            crate::action_error::failed_action("import", "the design system", Some(spec::pages("/imports/errors/empty").as_str().unwrap_or_default().to_string()), cx);
            return;
        }
        let input = api::design_systems::Import {
            team_id,
            kind: kind.id().to_string(),
            name: Some(sheet.name.trim().to_string()).filter(|name| kind.named() && !name.is_empty()),
            content: kind.pastes().then(|| sheet.content.clone()),
            app_id: (kind == spec::ImportKind::App).then(|| sheet.app_id.clone()).filter(|id| !id.is_empty()),
            file_name: None,
        };
        self.import.submitting = true;
        cx.notify();
        cx.spawn_in(window, async move |this, window| {
            let result = window.background_executor().spawn(async move { api::design_systems::import(&trpc, &input) }).await;
            let _ = this.update_in(window, |this, window, cx| {
                this.import.submitting = false;
                match result {
                    Ok(imported) => {
                        this.import = ImportSheet::default();
                        crate::toast::show_in_active_window(crate::toast::Toast::success(spec::imported_toast(imported.warnings)), cx);
                        super::design_system_editor::request_tab(imported.design_system.id.clone(), spec::EditorTab::Details, None, cx);
                        open_section(window, cx, SettingsSection::DesignSystemEditor(imported.design_system.id));
                    }
                    Err(err) => crate::action_error::failed_action_err("import", "the design system", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `screenshot`: pick a picture, import it (an empty draft whose source
    /// names the file), then the editor opens on Chat and SENDS it with
    /// `imports.screenshotPrompt`.
    fn pick_screenshot(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(team_id) = self.team_id(cx) else { return };
        let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(spec::ImportKind::Screenshot.title().into()) });
        cx.spawn_in(window, async move |this, window| {
            let Ok(Ok(Some(paths))) = receiver.await else { return };
            let Some(file) = paths.first().and_then(|path| crate::composer_images::read_pick(path)) else { return };
            let _ = this.update_in(window, |_, window, cx| {
                let Some(trpc) = queries::trpc_client(cx) else { return };
                let input = api::design_systems::Import { team_id, kind: "screenshot".into(), file_name: Some(file.0.clone()), ..Default::default() };
                cx.spawn_in(window, async move |_, window| {
                    let result = window.background_executor().spawn(async move { api::design_systems::import(&trpc, &input) }).await;
                    let _ = window.update(|window, cx| match result {
                        Ok(imported) => {
                            let id = imported.design_system.id;
                            super::design_system_editor::request_tab(id.clone(), spec::EditorTab::Chat, Some((file, spec::screenshot_prompt().to_string())), cx);
                            open_section(window, cx, SettingsSection::DesignSystemEditor(id));
                        }
                        Err(err) => crate::action_error::failed_action_err("import", "the design system", &err, cx),
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    fn project(&self, cx: &App) -> Value {
        let Some(team_id) = self.team_id(cx) else {
            return json!({"loading": false, "empty": false, "ready": false, "rows": [], "import": import_state(&self.import), "apps": []});
        };
        let (rows, ready) = team_systems(cx, &team_id);
        let default = team_default(cx, &team_id);
        let inputs: Vec<spec::ListInput> = rows
            .iter()
            .map(|row| spec::ListInput { id: row.id.clone(), name: row.name.clone(), description: row.description.clone(), published_version: row.published(), has_draft: row.has_draft() })
            .collect();
        let list = spec::list_rows(&inputs, default.as_deref());
        let apps: Vec<Value> = crate::apps_view::app_entries(&team_id, cx).into_iter().map(|app| json!({"label": app.name, "value": app.id})).collect();
        json!({
            "loading": list.is_empty() && !ready,
            "empty": list.is_empty() && ready,
            "ready": !list.is_empty(),
            "rows": list.iter().map(|row| json!({
                "key": row.id,
                "title": row.title,
                "caption": row.caption.clone().unwrap_or_default(),
                "hasPill": row.pill.is_some(),
                "pill": row.pill.clone().unwrap_or_default(),
                "meta": row.meta,
            })).collect::<Vec<_>>(),
            "import": import_state(&self.import),
            "apps": apps,
        })
    }
}

fn import_state(sheet: &ImportSheet) -> Value {
    let open = |kind: spec::ImportKind| sheet.kind == Some(kind);
    json!({
        "css": open(spec::ImportKind::Css),
        "tailwind": open(spec::ImportKind::Tailwind),
        "package": open(spec::ImportKind::Package),
        "app": open(spec::ImportKind::App),
        "content": sheet.content,
        "name": sheet.name,
        "appId": sheet.app_id,
        "submitting": sheet.submitting,
    })
}

/// One import Dialog (`kind`'s title; its fields; Import in the footer).
fn import_dialog(kind: spec::ImportKind) -> Value {
    let id = format!("import_{}", kind.id());
    let mut children = Vec::new();
    if kind.pastes() {
        children.push(json!({"id": format!("{id}_content"), "component": "Textarea", "props": {"label": spec::copy("/importPaste"), "name": "content", "variant": "code", "rows": 10, "placeholder": spec::copy("/importPaste"), "value": path("/pane/import/content")},
            "on": {"change": {"event": {"name": "importEdit", "context": {"field": "content"}}}}}));
    }
    if kind.named() {
        children.push(json!({"id": format!("{id}_name"), "component": "Input", "props": {"label": spec::copy("/importName"), "name": "name", "value": path("/pane/import/name")},
            "on": {"change": {"event": {"name": "importEdit", "context": {"field": "name"}}}}}));
    }
    if kind == spec::ImportKind::App {
        children.push(json!({"id": format!("{id}_app"), "component": "Select", "props": {"label": spec::copy("/importApp"), "name": "app", "options": path("/pane/apps"), "value": path("/pane/import/appId")},
            "on": {"change": {"event": {"name": "importEdit", "context": {"field": "app"}}}}}));
    }
    let submit = json!({"id": format!("{id}_submit"), "component": "Button", "props": {"label": spec::copy("/importSubmit"), "loading": path("/pane/import/submitting")},
        "on": {"press": {"event": {"name": "importSubmit", "context": {"kind": kind.id()}}}}});
    json!({"id": id, "component": "Dialog", "props": {"title": kind.title(), "open": path(&format!("/pane/import/{}", kind.id()))},
        "on": {"change": {"event": {"name": "importOpen", "context": {"kind": kind.id()}}}},
        "slots": {"footer": submit},
        "children": [{"id": format!("{id}_body"), "component": "Stack", "props": {"gap": "md"}, "children": children}]})
}

/// THE LIST's tree: the band (THE New menu) over the rows, the skeleton or
/// the list-size empty state; the import dialogs.
fn list_document(ink: &Ink, skeleton_fill: &str) -> Value {
    let [mut pill, _] = ink.pill_button("new_pill", Some("ui-add"), json!(spec::copy("/new")), json!(false), Value::Null);
    pill.as_object_mut().expect("the pill").remove("on");
    let items: Vec<Value> = spec::new_menu()
        .into_iter()
        .map(|id| {
            let (label, icon) = spec::new_menu_entry(&id);
            json!({"label": label, "value": id, "icon": icon})
        })
        .collect();
    let new_menu = json!({"id": spec::test_id("new"), "component": "Menu", "props": {"items": items, "align": "end"}, "on": {"select": {"event": {"name": "new"}}}, "children": [pill]});
    let band = ink.band("band", spec::copy("/title"), Some(new_menu));
    let row = json!({"id": spec::test_id("row"), "component": "Row",
        "props": {"title": path("title"), "subtitle": path("caption"), "meta": path("meta"), "icon": GLYPH, "pressable": true},
        "on": {"press": {"event": {"name": "open", "context": {"key": path("key")}}}},
        "slots": {"trailing": {"id": "row_pill", "component": "Badge", "visible": path("hasPill"), "props": {"text": path("pill"), "variant": "secondary"}}}});
    let rows = json!({"id": "rows", "component": "List", "visible": path("/pane/ready"), "props": {"gap": "none"},
        "template": {"component": "row_wrap", "path": "/pane/rows", "key": "key"},
        "children": [{"id": "row_wrap", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0}, "children": [row]}]});
    let empty = json!({"id": "empty", "component": "EmptyState", "visible": path("/pane/empty"), "props": {"icon": GLYPH, "title": spec::copy("/empty"), "size": "list"}});
    let dialogs: Vec<Value> = [spec::ImportKind::Css, spec::ImportKind::Tailwind, spec::ImportKind::App, spec::ImportKind::Package].into_iter().map(import_dialog).collect();
    let mut children = vec![band, ink.skeleton_rows("skeleton", skeleton_fill, path("/pane/loading")), empty, rows];
    children.extend(dialogs);
    json!({"id": spec::test_id("list"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(0.5), "width": "100%", "minWidth": 0}, "children": children})
}

impl Render for DesignSystemsPane {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DesignSystemsPane").entered();
        let projection = self.project(cx);
        self.binding.update(cx, |binding, cx| binding.update_state(|state| *state = projection, cx));
        div().w_full().min_w_0().child(self.view.clone())
    }
}

// ---------------------------------------------------------------------------
// The specimen page
// ---------------------------------------------------------------------------

/// A version's document as the page holds it.
#[derive(Clone, Debug, PartialEq)]
enum Load {
    Loading,
    Ready(Value),
    Failed,
}

/// THE SPECIMEN PAGE of one system (`design-system:<id>`).
pub struct DesignSystemPage {
    system_id: String,
    team_id: String,
    /// The picked version (`None` = the first option).
    version: Option<VersionPick>,
    mode: Mode,
    /// Published documents read so far (`designSystems.get`).
    published: HashMap<i64, Load>,
    seen_synced: bool,
    specimen: Rc<Specimen>,
    binding: Entity<Binding<Value>>,
    view: Entity<SurfaceView>,
    _subscriptions: Vec<Subscription>,
}

impl DesignSystemPage {
    pub(crate) fn new(system_id: String, team_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let watched = sync::Store::try_global(cx).map(|store| {
            let collections = store.collections();
            (collections.design_systems.clone(), collections.design_system_defaults.clone())
        });
        if let Some((design_systems, design_system_defaults)) = watched {
            subscriptions.push(cx.observe(&design_systems, |this, _, cx| {
                // A publish lands: a version picked before stays.
                if system_row(cx, &this.system_id).is_some() {
                    this.seen_synced = true;
                }
                cx.notify();
            }));
            subscriptions.push(cx.observe(&design_system_defaults, |_, _, cx| cx.notify()));
        }
        let binding = binding_for(&["back", "edit", "menu", "version", "mode"], window, cx, |pane: &mut Self, name, context, payload, window, cx| pane.action(name, context, payload, window, cx));
        let specimen = Specimen::new("page_");
        let plugin: Rc<dyn HostPlugin> = SpecimenPlugin::new(specimen.clone());
        let view = mount_with("settings-design-system", page_document(&Ink::of(cx), &hex(cx.theme().muted_foreground.opacity(0.18))), &binding, plugin, false, window, cx);
        let seen_synced = system_row(cx, &system_id).is_some();
        Self { system_id, team_id, version: None, mode: spec::default_mode(), published: HashMap::new(), seen_synced, specimen, binding, view, _subscriptions: subscriptions }
    }

    pub(crate) fn system_id(&self) -> &str {
        &self.system_id
    }

    /// The page's system was deleted: its row was seen and a READY shape no
    /// longer has it.
    pub(crate) fn is_gone(&self, cx: &App) -> bool {
        let Some(store) = sync::Store::try_global(cx) else { return false };
        let systems = store.collections().design_systems.read(cx);
        self.seen_synced && systems.is_ready() && systems.get(&self.system_id).is_none()
    }

    fn action(&mut self, name: &str, _context: &Value, payload: &Value, window: &mut Window, cx: &mut gpui::Context<Self>) {
        match name {
            "back" => select_settings_section(window, cx, SettingsSection::DesignSystems),
            "edit" => select_settings_section(window, cx, SettingsSection::DesignSystemEditor(self.system_id.clone())),
            "version" => {
                if let Some(pick) = value_str(payload).as_deref().and_then(VersionPick::parse) {
                    self.version = Some(pick);
                    cx.notify();
                }
            }
            "mode" => {
                if let Some(mode) = value_str(payload).as_deref().and_then(Mode::parse) {
                    self.mode = mode;
                    cx.notify();
                }
            }
            "menu" => {
                let Some(row) = system_row(cx, &self.system_id) else { return };
                match value_str(payload).as_deref().and_then(spec::MenuItem::parse) {
                    Some(spec::MenuItem::Publish) => spawn_publish(cx, row.id.clone(), row.revision.unwrap_or(0)),
                    Some(spec::MenuItem::SetDefault) => spawn_set_default(cx, self.team_id.clone(), Some(row.id.clone())),
                    Some(spec::MenuItem::ClearDefault) => spawn_set_default(cx, self.team_id.clone(), None),
                    Some(spec::MenuItem::Delete) => confirm_delete(row.id.clone(), &row.name, window, cx),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// The picked version, clamped to the options (the first one by default).
    fn picked(&self, row: &DesignSystemRow) -> Option<VersionPick> {
        let options = spec::version_options(row.published(), row.has_draft());
        match self.version {
            Some(pick) if options.iter().any(|option| option.value == pick) => Some(pick),
            _ => options.first().map(|option| option.value),
        }
    }

    /// A published version's document, read once (`designSystems.get`).
    fn fetch(&mut self, number: i64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.published.contains_key(&number) {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else { return };
        self.published.insert(number, Load::Loading);
        let id = self.system_id.clone();
        cx.spawn_in(window, async move |this, window| {
            let result = window.background_executor().spawn(async move { api::design_systems::get(&trpc, &id, Some(Value::from(number))) }).await;
            let _ = this.update_in(window, |this, _, cx| {
                let load = match result {
                    Ok(read) => Load::Ready(read.document),
                    Err(err) => {
                        crate::action_error::failed_action_err("load", "the design system", &err, cx);
                        Load::Failed
                    }
                };
                this.published.insert(number, load);
                cx.notify();
            });
        })
        .detach();
    }

    fn project(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> Value {
        let Some(row) = system_row(cx, &self.system_id) else {
            return json!({"name": "", "loading": true, "ready": false, "failed": false, "versions": [], "version": "", "mode": self.mode.id(), "menu": [], "hasSources": false, "hasExtensions": false, "sources": [], "extensions": []});
        };
        let pick = self.picked(&row);
        let load = match pick {
            Some(VersionPick::Draft) => row.draft_document().cloned().map(Load::Ready).unwrap_or(Load::Failed),
            Some(VersionPick::Number(n)) => {
                self.fetch(n, window, cx);
                self.published.get(&n).cloned().unwrap_or(Load::Loading)
            }
            None => Load::Failed,
        };
        let document = match &load {
            Load::Ready(document) => Some(document.clone()),
            _ => None,
        };
        if let (Some(document), Some(pick)) = (&document, pick) {
            self.specimen.sync(document, &row.id, &row.name, pick, self.mode, window, cx);
        }
        let is_default = team_default(cx, &self.team_id).as_deref() == Some(row.id.as_str());
        let (sources, extensions) = document.as_ref().map(sources_state).unwrap_or((json!([]), json!([])));
        json!({
            "name": if row.name.is_empty() { spec::copy("/untitled").to_string() } else { row.name.clone() },
            "loading": load == Load::Loading,
            "ready": document.is_some(),
            "failed": load == Load::Failed,
            "versions": spec::version_options(row.published(), row.has_draft()).iter().map(|option| json!({"label": option.label, "value": option.value.value()})).collect::<Vec<_>>(),
            "version": pick.map(VersionPick::value).unwrap_or_default(),
            "mode": self.mode.id(),
            "menu": menu_items(&spec::detail_menu(row.has_draft(), is_default, false)),
            "hasSources": sources.as_array().is_some_and(|items| !items.is_empty()),
            "hasExtensions": extensions.as_array().is_some_and(|items| !items.is_empty()),
            "sources": sources,
            "extensions": extensions,
        })
    }
}

/// The page's tree: the name band (Back, Edit, the `…`), the toolbar, the
/// specimen (skeleton while it loads, the empty state on a failure), the
/// sources and extensions.
fn page_document(ink: &Ink, skeleton_fill: &str) -> Value {
    // a11y: named by the caller ("Back", the node's accessibility label).
    let back = ink.ghost_icon_button("back", "ui-back", json!("Back"), json!({"name": "back"}), &ink.fill_active);
    let edit = json!({"id": spec::test_id("edit"), "component": "Button", "props": {"label": spec::copy("/edit"), "icon": "ui-edit", "size": "sm"}, "on": {"press": {"event": {"name": "edit"}}}});
    // a11y: named by the caller ("More", the node's accessibility label).
    let more = ink.ghost_icon_button("more", "ui-more", json!("More"), Value::Null, &ink.fill_active);
    let mut more = more;
    more.as_object_mut().expect("the trigger").remove("on");
    let menu = json!({"id": "menu", "component": "Menu", "props": {"items": path("/pane/menu"), "align": "end"}, "on": {"select": {"event": {"name": "menu"}}}, "children": [more]});
    let trailing = json!({"id": "header_trailing", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.5), "flexShrink": 0}, "children": [edit, menu]});
    let header = ink.band_with("header", Some(back), path("/pane/name"), None, Some(trailing));
    let toolbar = toolbar_nodes("", true);
    let empty = json!({"id": "failed", "component": "EmptyState", "visible": path("/pane/failed"), "props": {"icon": GLYPH, "title": spec::copy("/empty"), "size": "list"}});
    json!({"id": spec::test_id("page"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(1.), "width": "100%", "minWidth": 0},
        "children": [header, toolbar, ink.skeleton_rows("skeleton", skeleton_fill, path("/pane/loading")), empty, specimen_nodes("page_", path("/pane/ready")), sources_nodes("page_", false)]})
}

/// THE TOOLBAR: the version Select (`with_version`) and the mode Tabs (pill).
pub(super) fn toolbar_nodes(prefix: &str, with_version: bool) -> Value {
    let mut children = Vec::new();
    if with_version {
        children.push(json!({"id": format!("{prefix}{}", spec::test_id("version")), "component": "Select", "props": {"name": "version", "options": path("/pane/versions"), "value": path("/pane/version"), "triggerVariant": "pill"},
            "on": {"change": {"event": {"name": "version"}}}}));
    }
    children.push(json!({"id": format!("{prefix}{}", spec::test_id("mode")), "component": "Tabs", "props": {"tabs": mode_items(), "value": path("/pane/mode"), "variant": "pill"},
        "on": {"change": {"event": {"name": "mode"}}}}));
    json!({"id": format!("{prefix}toolbar"), "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": children})
}

impl Render for DesignSystemPage {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DesignSystemPage").entered();
        let projection = self.project(window, cx);
        self.binding.update(cx, |binding, cx| binding.update_state(|state| *state = projection, cx));
        div().w_full().min_w_0().child(self.view.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(tree: Value) {
        let bound = super::super::doc::bound_values(&tree);
        let mut surface = eui_core::surface::Surface::new("design-systems", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
        let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
        assert!(issues.is_empty(), "{issues:?}");
    }

    /// The documents raise no issue a debug build's mount check refuses.
    #[test]
    fn the_documents_raise_no_unexpected_issue() {
        let ink = super::super::readiness::tests::test_ink();
        check(list_document(&ink, "#ffffff2e"));
        check(page_document(&ink, "#ffffff2e"));
    }

    /// The nav row is the fixture's (`navRow`): the label, the concept,
    /// right after Prompts.
    #[test]
    fn the_nav_row_is_the_fixtures() {
        assert_eq!(super::super::DESIGN_SYSTEMS_TITLE, spec::pages("/navRow/label").as_str().unwrap());
        assert_eq!(ICON, spec::pages("/navRow/icon").as_str().unwrap());
        assert_eq!(domain::settings_dialog::page("design-systems").map(|page| page.icon), Some(ICON));
        assert_eq!(super::super::section_for_link("design-systems"), Some(SettingsSection::DesignSystems));
    }

    #[test]
    fn the_menus_read_the_fixture() {
        let items = menu_items(&spec::detail_menu(true, false, false));
        assert_eq!(items[0]["label"], "Publish draft");
        assert_eq!(items[0]["icon"], "ui-submit");
        assert_eq!(items[2]["kind"], "separator");
        assert_eq!(items[3]["destructive"], true);
        assert_eq!(mode_items()[1]["label"], "Dark");
    }

    #[test]
    fn sources_flatten_their_warnings() {
        let document = json!({"sources": [{"kind": "css", "ref": "a.css", "linked": true, "warnings": [{"path": "--x", "message": "No token"}]}],
            "extensions": [{"name": "legacy", "version": "0.3.0", "requires": "^0", "components": ["A"]}]});
        let (sources, extensions) = sources_state(&document);
        assert_eq!(sources[0]["title"], "a.css");
        assert_eq!(sources[0]["subtitle"], "CSS variables");
        assert_eq!(sources[0]["meta"], "1 warning");
        assert_eq!(sources[1]["isSource"], false);
        assert_eq!(sources[1]["title"], "No token");
        assert_eq!(extensions[0]["warning"], "Written for catalogue ^0, this one is 1");
    }
}
