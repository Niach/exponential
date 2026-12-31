//! #EXP-1629: the settings SHELL as an eUI document: the detail column (the
//! web settings route's own chrome) inside the Settings dialog's pane
//! (#EXP-2549: the dialog draws the nav, `dialog.rs`).
//!
//! The detail column: "Settings" (EXP-1550: no explanatory subtitle), a
//! hairline, then the selected pane, all in one centered `max-w-4xl` column
//! (EXP-771). The pane is the host's own view in the column's Embed slot
//! (`host_leaf`): measured at the column's width before it paints. The
//! SCROLL REGION stays full width with the scrollbar at the viewport edge —
//! only the content column is capped and centered, the page-scaffold recipe
//! every other full-page screen uses (`scroll_pane::page_scaffold_with`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{div, px, AnyElement, App, AppContext as _, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window};
use serde_json::{json, Value};

use eui_gpui::binding::Binding;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::SurfaceView;

use domain::settings_dialog::Head;

use super::doc::path;

/// The selected pane, built for the frame that draws it.
pub(crate) type PaneBuild = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// A pane entity as the column's [`PaneBuild`].
pub(crate) fn pane_of<V: Render>(pane: &Entity<V>) -> PaneBuild {
    let view: gpui::AnyView = pane.clone().into();
    Rc::new(move |_, _| view.clone().into_any_element())
}

/// No pane (a hand-over in flight).
pub(crate) fn empty_pane() -> PaneBuild {
    Rc::new(|_, _| div().into_any_element())
}

// ---------------------------------------------------------------------------
// The detail column
// ---------------------------------------------------------------------------

/// The column's Embed: the selected pane.
const PANE_SLOT: &str = "settings_pane";

/// What the column's host paints in [`PANE_SLOT`].
#[derive(Default)]
struct PaneSlot {
    pane: RefCell<Option<PaneBuild>>,
    height: Cell<f32>,
}

impl PaneSlot {
    fn build(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let pane = self.pane.borrow().clone()?;
        Some(pane(window, cx))
    }
}

/// The IDE's plugin plus the pane slot.
struct ShellPlugin {
    inner: crate::exponential_ui_host::IdePlugin,
    slot: Rc<PaneSlot>,
}

impl HostPlugin for ShellPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn host_leaf_height(&self, component_id: &str, _width: f32, _window: &mut Window, _cx: &mut App) -> Option<f32> {
        component_id.ends_with(PANE_SLOT).then(|| self.slot.height.get())
    }

    fn host_leaf_prepaint(&self, component_id: &str, width: f32, window: &mut Window, cx: &mut App) -> bool {
        if !component_id.ends_with(PANE_SLOT) {
            return false;
        }
        let Some(pane) = self.slot.build(window, cx) else { return false };
        let height = crate::chat_tab_transcript::measure(pane, width, window, cx);
        let old = self.slot.height.replace(height);
        (old - height).abs() > 0.01
    }

    fn host_leaf(&self, component_id: &str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        if !component_id.ends_with(PANE_SLOT) {
            return None;
        }
        self.slot.build(window, cx)
    }
}

/// #EXP-2998 (settings-nav.json `dialog` HEAD): the page's head, pinned
/// above the scroller: the icon and name of the team or device the page
/// changes (plain text), then the page's label (genUI Heading h3).
fn head_document() -> Value {
    json!({"id": "head_shell", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "justifyContent": "center", "width": "100%"},
        "children": [{"id": "head", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "width": "100%", "minWidth": 0, "gap": 8, "paddingTop": 28, "paddingBottom": 16, "paddingLeft": 32, "paddingRight": 56},
            "children": [
                {"id": "head_icon", "component": "Icon", "visible": path("/shell/hasIcon"), "props": {"name": path("/shell/icon")}},
                {"id": "head_scope", "component": "Text", "visible": path("/shell/hasScope"), "props": {"text": path("/shell/scope"), "variant": "title", "lines": 1}, "style": {"minWidth": 0, "flexShrink": 1}},
                {"id": "head_separator", "component": "Icon", "visible": path("/shell/hasScope"), "props": {"name": "ui-chevron-right", "size": "sm", "tone": "neutral"}},
                {"id": "head_title", "component": "Heading", "props": {"text": path("/shell/title"), "level": "h3"}, "@accessibility": {"label": path("/shell/label")}},
            ]}]})
}

/// #EXP-2549 (settings-nav.json `dialog`): the column's tree inside the
/// Settings dialog's pane, under the head: a personal page's muted
/// description over the pane slot, padded like the panel's page (28 / 32,
/// 24 between).
fn detail_document() -> Value {
    let description = json!({"id": "head_description", "component": "Text", "visible": path("/shell/hasDescription"), "props": {"text": path("/shell/description"), "variant": "muted"}});
    let pane = json!({"id": PANE_SLOT, "component": "Embed", "props": {"surface": {}}, "style": {"width": "100%"}});
    json!({"id": "shell", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "justifyContent": "center", "width": "100%"},
        "children": [{"id": "column", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0, "paddingTop": 8, "paddingBottom": 28, "paddingHorizontal": 32, "gap": 24},
            "children": [description, pane]}]})
}

/// A page's head as the documents read it (`icon` = the drawn concept: a
/// remote device's own).
fn head_state(head: &Head, icon: Option<&str>) -> Value {
    let icon = icon.or(head.icon);
    json!({
        "title": head.title,
        "description": head.description,
        "hasDescription": !head.description.is_empty(),
        "scope": head.scope.clone().unwrap_or_default(),
        "hasScope": head.scope.is_some(),
        "icon": icon.unwrap_or(domain::settings_dialog_tables::head::TEAM_ICON),
        "hasIcon": icon.is_some(),
        "label": match &head.scope {
            Some(scope) => format!("{scope} {} {}", domain::settings_dialog_tables::head::SEPARATOR, head.title),
            None => head.title.clone(),
        },
    })
}

/// #EXP-2549: a page's head and the icon it draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageHead {
    pub(crate) head: Head,
    /// A remote device's own icon; None = the head's.
    pub(crate) icon: Option<String>,
}

impl PageHead {
    fn state(&self) -> Value {
        head_state(&self.head, self.icon.as_deref())
    }
}

/// The detail column: the head, then the pane's document and its ONE scroll
/// offset (a section switch rewinds it — the web's route change lands at
/// the top of the page, never mid-list).
pub(crate) struct DetailShell {
    scroll: gpui::ScrollHandle,
    /// EXP-1558 (DEV-ONLY, `EXP_DEV_SCROLL_TO=end`): the column's max offset
    /// when it was last parked at its end ([`crate::screens::dev_park_at_end`]).
    dev_parked_end: Cell<gpui::Pixels>,
    slot: Rc<PaneSlot>,
    head: Entity<SurfaceView>,
    view: Entity<SurfaceView>,
    bindings: [Entity<Binding<Value>>; 2],
}

impl DetailShell {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        let slot = Rc::new(PaneSlot::default());
        // One binding per document: a binding writes into the ONE view it was
        // attached to last.
        let [head_binding, binding] = [(); 2].map(|()| cx.new(|_| Binding::new("/shell", PageHead::default().state(), |state: &Value, _| state.clone())));
        let tree = detail_document();
        let plugin: Rc<dyn HostPlugin> = Rc::new(ShellPlugin { inner: super::doc::ide_plugin(), slot: slot.clone() });
        let head = super::doc::mount_with("settings-head", head_document(), &head_binding, Rc::new(super::doc::ide_plugin()), false, window, cx);
        let view = super::doc::mount_with("settings-detail", tree, &binding, plugin, false, window, cx);
        Self { scroll: gpui::ScrollHandle::new(), dev_parked_end: Default::default(), slot, head, view, bindings: [head_binding, binding] }
    }

    /// The detail column's scroller (#EXP-2234: a page scrolls a deep
    /// link's line into view).
    pub(crate) fn scroll_handle(&self) -> gpui::ScrollHandle {
        self.scroll.clone()
    }

    /// Back to the top (a section switch).
    pub(crate) fn rewind(&self) {
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
    }

    /// Writes `head` into both documents.
    fn show(&self, head: &PageHead, cx: &mut App) {
        let head = head.state();
        for binding in &self.bindings {
            binding.update(cx, |binding, cx| {
                if *binding.state() != head {
                    binding.update_state(|state| *state = head.clone(), cx);
                }
            });
        }
    }

    /// The column showing `head` over `pane`; `key` names the scroll region
    /// (one per section).
    pub(crate) fn render(&mut self, key: SharedString, head: PageHead, pane: PaneBuild, window: &mut Window, cx: &mut App) -> AnyElement {
        *self.slot.pane.borrow_mut() = Some(pane);
        self.show(&head, cx);
        // EXP-1558 (DEV-ONLY): `settings-assistant-meeting` = the Assistant
        // pane at its end (the Meeting mode rows), web's `scrollToMeetingMode`.
        crate::screens::dev_park_at_end(&self.scroll, &self.dev_parked_end, window);
        gpui_component::v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .child(crate::controls::web_rem(div().w_full().min_w_0().flex_none().child(self.head.clone())))
            .child(crate::scroll_pane::v_scroll_pane(
                key,
                &self.scroll,
                // EXP-1557: the column lays out at the web's 16px rem, so the
                // panes' type, rows and controls match web's settings page
                // size for size (the IDE's 14px rem drew them ~12% small).
                div()
                    .w_full()
                    .min_w_0()
                    .child(crate::controls::web_rem(div().w_full().min_w_0().child(self.view.clone())))
                    // #EXP-1860: the last row scrolls clear of the Assistant FAB.
                    .child(crate::assistant_fab::page_end(window, cx)),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shell's document raises no issue a debug build's mount check
    /// refuses (#EXP-1767).
    #[test]
    fn the_documents_raise_no_unexpected_issue() {
        for (name, tree) in [("settings-head", head_document()), ("settings-detail", detail_document())] {
            let bound = super::super::doc::bound_values(&tree);
            let mut surface = eui_core::surface::Surface::new(name, Default::default());
            let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
            let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
            assert!(issues.is_empty(), "{name}: {issues:?}");
        }
    }

    /// #EXP-2998: the pinned head and the column under it both hold the
    /// page's head (two documents, one state).
    #[gpui::test]
    fn both_documents_get_the_head(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let cx = cx.add_empty_window();
        let shell = cx.update(|window, cx| DetailShell::new(window, cx));
        let head = PageHead { head: domain::settings_dialog::page_head("general", Some("Acme"), None, None), icon: None };
        cx.update(|_, cx| shell.show(&head, cx));
        cx.run_until_parked();
        for view in [&shell.head, &shell.view] {
            let shown = cx.update(|_, cx| view.read(cx).surface().get_data("/shell").cloned()).expect("the head's data");
            assert_eq!(shown["scope"], "Acme");
            assert_eq!(shown["title"], "General");
        }
    }
}
