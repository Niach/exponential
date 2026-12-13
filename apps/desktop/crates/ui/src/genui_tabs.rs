//! #EXP-2696 follow-up: THE genUI Tabs hosted on the desktop, for every tab
//! bar the app draws over its own content (the session screen's tabs, the
//! board's All · Mine, the repo page, the app editor's preview frame, the
//! trigger card's mode, the agent strips, the subagent strip). One genUI
//! surface per bar, kept across frames; header-only (no children: the
//! panels stay the app's own content), `value` bound to `/tab` so the
//! indicator slides; its events land on one host callback.
//!
//! [`tabs_tree`] is the pure tree; [`GenuiTabs`] hosts it, hugging its
//! headers ([`TabsSizing::Hug`]) or filling its slot ([`TabsSizing::Fill`]).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, SharedString, Window};
use serde_json::{json, Value};

/// Which genUI look (`tabsVariant`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum TabsVariant {
    /// The segmented capsule.
    #[default]
    Pill,
    /// Flat work tabs: `+N` overflow, drag reorder.
    #[allow(dead_code)] // the work-tab strip is its own document (tabbar.json)
    Strip,
    /// No track, a soft fill on the selected tab.
    #[allow(dead_code)] // the composer's row hosts its own (new_composer.rs)
    Quiet,
}

impl TabsVariant {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pill => "pill",
            Self::Strip => "strip",
            Self::Quiet => "quiet",
        }
    }
}

/// One header.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct TabHeader {
    pub label: String,
    pub value: String,
    /// A concept icon name (`ui-loading`, `brand-claude`).
    pub icon: Option<String>,
    /// Tints the icon only (`#rrggbb` or a `$color` token).
    pub icon_color: Option<String>,
    /// The count badge after the label.
    pub count: Option<u64>,
    pub separator_before: bool,
    /// Host-only: a press on it never selects it nor calls back.
    pub disabled: bool,
}

impl TabHeader {
    pub(crate) fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), ..Self::default() }
    }

    pub(crate) fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub(crate) fn count(mut self, count: Option<u64>) -> Self {
        self.count = count;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The Tabs' optional props.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct TabsOpts {
    /// Headers span the width (equal shares).
    pub fill: bool,
    /// `closable`: `None` = no close glyphs, else `hover` / `always`.
    pub closable: Option<&'static str>,
    pub addable: bool,
}

/// What a Tabs fired.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TabsEvent {
    Change(String),
    Close(String),
    New,
    Reorder { from: usize, to: usize, value: String },
    More(Vec<String>),
}

/// The host's callback.
pub(crate) type OnTabsEvent = Rc<dyn Fn(TabsEvent, &mut Window, &mut App)>;

/// The bound value's path.
const VALUE_PATH: &str = "/tab";
/// The action names, one per event.
const EVENTS: [&str; 5] = ["change", "close", "new", "reorder", "more"];
const ACTION_PREFIX: &str = "genui-tabs-";

/// THE genUI Tabs tree: header only, `value` bound to `/tab`, every event
/// routed to the host. Pure.
pub(crate) fn tabs_tree(id: &str, headers: &[TabHeader], variant: TabsVariant, opts: TabsOpts) -> Value {
    let tabs: Vec<Value> = headers
        .iter()
        .map(|tab| {
            let mut header = json!({"label": tab.label, "value": tab.value});
            if let Some(icon) = &tab.icon {
                header["icon"] = json!(icon);
            }
            if let Some(color) = &tab.icon_color {
                header["iconColor"] = json!(color);
            }
            if let Some(count) = tab.count {
                header["count"] = json!(count);
            }
            if tab.separator_before {
                header["separatorBefore"] = json!(true);
            }
            if tab.disabled {
                header["disabled"] = json!(true);
            }
            header
        })
        .collect();
    let mut props = json!({"tabs": tabs, "value": {"@path": VALUE_PATH}, "variant": variant.as_str()});
    if opts.fill {
        props["fill"] = json!(true);
    }
    if let Some(closable) = opts.closable {
        props["closable"] = json!(closable);
    }
    if opts.addable {
        props["addable"] = json!(true);
    }
    let on: serde_json::Map<String, Value> = EVENTS.iter().map(|event| (event.to_string(), json!({"event": {"name": format!("{ACTION_PREFIX}{event}")}}))).collect();
    let mut style = json!({"minWidth": 0});
    if !opts.fill {
        style["flexShrink"] = json!(1);
    }
    json!({"id": id, "component": "Tabs", "props": props, "on": on, "style": style})
}

/// An action back into a [`TabsEvent`]. Pure.
fn tabs_event(name: &str, payload: Option<&Value>) -> Option<TabsEvent> {
    let kind = name.strip_prefix(ACTION_PREFIX)?;
    let str_of = |key: &str| payload.and_then(|p| p.get(key)).and_then(Value::as_str).map(str::to_string);
    match kind {
        "change" => str_of("value").map(TabsEvent::Change),
        "close" => str_of("value").map(TabsEvent::Close),
        "new" => Some(TabsEvent::New),
        "reorder" => {
            let index = |key: &str| payload.and_then(|p| p.get(key)).and_then(Value::as_u64).map(|n| n as usize);
            Some(TabsEvent::Reorder { from: index("from")?, to: index("to")?, value: str_of("value").unwrap_or_default() })
        }
        "more" => {
            let values = payload.and_then(|p| p.get("values")).and_then(Value::as_array)?;
            Some(TabsEvent::More(values.iter().filter_map(Value::as_str).map(str::to_string).collect()))
        }
        _ => None,
    }
}

/// How the host's box sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum TabsSizing {
    /// As wide as the headers (laid out wide, the box clipped to them).
    #[default]
    Hug,
    /// The slot's whole width.
    Fill,
}

/// One Tabs on screen.
pub(crate) struct GenuiTabs {
    /// Namespaces the kept surface (unique per bar on screen).
    pub key: SharedString,
    /// The Tabs node's id = the host box's element id + debug selector.
    pub id: String,
    pub headers: Vec<TabHeader>,
    pub value: String,
    pub variant: TabsVariant,
    pub opts: TabsOpts,
    pub sizing: TabsSizing,
    pub on_event: OnTabsEvent,
}

impl GenuiTabs {
    pub(crate) fn new(key: impl Into<SharedString>, id: impl Into<String>, headers: Vec<TabHeader>, value: impl Into<String>, on_event: OnTabsEvent) -> Self {
        Self { key: key.into(), id: id.into(), headers, value: value.into(), variant: TabsVariant::Pill, opts: TabsOpts::default(), sizing: TabsSizing::Hug, on_event }
    }

    /// Only the `change` events, as the picked value.
    pub(crate) fn on_change(on_change: impl Fn(String, &mut Window, &mut App) + 'static) -> OnTabsEvent {
        Rc::new(move |event, window, cx| {
            if let TabsEvent::Change(value) = event {
                on_change(value, window, cx);
            }
        })
    }

    #[allow(dead_code)] // every bar today is the default pill
    pub(crate) fn variant(mut self, variant: TabsVariant) -> Self {
        self.variant = variant;
        self
    }

    pub(crate) fn opts(mut self, opts: TabsOpts) -> Self {
        self.opts = opts;
        self
    }

    pub(crate) fn sizing(mut self, sizing: TabsSizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// The element, built at layout (a builder runs on `&App`).
    pub(crate) fn render(self) -> AnyElement {
        crate::picker::deferred(move |window, cx| self.build(window, cx)).into_any_element()
    }

    fn build(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let tree = tabs_tree(&self.id, &self.headers, self.variant, self.opts);
        let disabled: HashSet<String> = self.headers.iter().filter(|tab| tab.disabled).map(|tab| tab.value.clone()).collect();
        let hug = self.sizing == TabsSizing::Hug;
        let key = self.key.clone();
        let slot = window.use_keyed_state(SharedString::from(format!("{key}-genui-tabs")), cx, |window, cx| {
            let calls: Rc<RefCell<Option<TabsCalls>>> = Rc::new(RefCell::new(None));
            let plugin = Rc::new(TabsPlugin { inner: Rc::new(crate::exponential_ui_host::IdePlugin { media_origin: String::new(), uploads: None }), calls: calls.clone() });
            let view = cx.new(|cx| {
                let options = eui_gpui::view::SurfaceViewOptions {
                    surface_id: "genui-tabs".into(),
                    theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID),
                    mode: eui_core::theme::Mode::Dark,
                    host: plugin,
                    width: hug.then_some(crate::select_host::HUG_LAYOUT_WIDTH),
                    ..Default::default()
                };
                eui_gpui::view::SurfaceView::new(options, window, cx)
            });
            TabsSlot { view, calls, shown: Value::Null, selected: None }
        });
        let view = slot.update(cx, |slot, cx| {
            *slot.calls.borrow_mut() = Some(TabsCalls { on_event: self.on_event.clone(), disabled, selected: self.value.clone(), view: slot.view.downgrade(), window: window.window_handle() });
            if slot.shown != tree {
                slot.shown = tree.clone();
                // Hugging: a row around the Tabs so they keep their own
                // width (a root node fills the surface's).
                let root = if hug { json!({"id": format!("{}-row", self.id), "component": "Box", "style": {"display": "flex", "flexDirection": "row"}, "children": [tree.clone()]}) } else { tree.clone() };
                if let Ok(nested) = serde_json::from_value::<eui_core::types::NestedNode>(root) {
                    slot.view.update(cx, |view, cx| {
                        view.set_nested(nested, cx);
                    });
                }
            }
            if slot.selected.as_deref() != Some(self.value.as_str()) {
                slot.selected = Some(self.value.clone());
                let value = self.value.clone();
                slot.view.update(cx, |view, cx| {
                    let _ = view.set_data(VALUE_PATH, Some(json!(value)), cx);
                });
            }
            slot.view.clone()
        });
        let id = self.id.clone();
        let element = div().id(SharedString::from(self.id.clone())).debug_selector(move || id.clone()).min_w_0();
        match self.sizing {
            TabsSizing::Hug => {
                let width = crate::select_host::hug_width(&view, &self.id, &key, window, cx);
                element.flex_shrink(1.).w(px(width)).overflow_hidden().child(view).into_any_element()
            }
            TabsSizing::Fill => element.w_full().child(view).into_any_element(),
        }
    }
}

/// The Tabs' surface, kept across frames.
struct TabsSlot {
    view: gpui::Entity<eui_gpui::view::SurfaceView>,
    calls: Rc<RefCell<Option<TabsCalls>>>,
    shown: Value,
    /// The value last written to `/tab`.
    selected: Option<String>,
}

/// What an event lands on (the latest frame's).
struct TabsCalls {
    on_event: OnTabsEvent,
    disabled: HashSet<String>,
    selected: String,
    view: gpui::WeakEntity<eui_gpui::view::SurfaceView>,
    window: gpui::AnyWindowHandle,
}

struct TabsPlugin {
    inner: Rc<dyn eui_gpui::host::HostPlugin>,
    calls: Rc<RefCell<Option<TabsCalls>>>,
}

impl eui_gpui::host::HostPlugin for TabsPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_action(&self, event: &eui_gpui::host::ActionEvent, cx: &mut App) {
        let Some(tabs_event) = tabs_event(&event.name, event.payload.as_ref()) else { return };
        let calls = self.calls.borrow();
        let Some(calls) = calls.as_ref() else { return };
        // A disabled tab: the selection stays (the press wrote `/tab`).
        if let TabsEvent::Change(value) = &tabs_event {
            if calls.disabled.contains(value) {
                let (view, selected) = (calls.view.clone(), calls.selected.clone());
                cx.defer(move |cx| {
                    let _ = view.update(cx, |view, cx| view.set_data(VALUE_PATH, Some(json!(selected)), cx));
                });
                return;
            }
        }
        let (on_event, window) = (calls.on_event.clone(), calls.window);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| on_event(tabs_event, window, cx));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_is_a_header_only_tabs_bound_to_the_value() {
        let headers = vec![TabHeader::new("chat", "Chat"), TabHeader::new("issues", "Issues").count(Some(3)).icon("nav-issues")];
        let tree = tabs_tree("t", &headers, TabsVariant::Pill, TabsOpts { fill: true, ..TabsOpts::default() });
        assert_eq!(tree["component"], "Tabs");
        assert!(tree.get("children").is_none(), "header only");
        assert_eq!(tree["props"]["value"], json!({"@path": "/tab"}));
        assert_eq!(tree["props"]["variant"], "pill");
        assert_eq!(tree["props"]["fill"], true);
        assert_eq!(tree["props"]["tabs"][1], json!({"label": "Issues", "value": "issues", "icon": "nav-issues", "count": 3}));
        let mut surface = eui_core::surface::Surface::new("genui-tabs", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
        assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    }

    #[test]
    fn every_event_maps_back() {
        let at = |kind: &str, payload: Value| tabs_event(&format!("{ACTION_PREFIX}{kind}"), Some(&payload));
        assert_eq!(at("change", json!({"value": "a"})), Some(TabsEvent::Change("a".into())));
        assert_eq!(at("close", json!({"value": "b"})), Some(TabsEvent::Close("b".into())));
        assert_eq!(tabs_event(&format!("{ACTION_PREFIX}new"), None), Some(TabsEvent::New));
        assert_eq!(at("reorder", json!({"from": 0, "to": 2, "value": "a"})), Some(TabsEvent::Reorder { from: 0, to: 2, value: "a".into() }));
        assert_eq!(at("more", json!({"values": ["c", "d"]})), Some(TabsEvent::More(vec!["c".into(), "d".into()])));
        assert_eq!(tabs_event("other", None), None);
    }
}
