//! #EXP-1725: a shell document mounted in place inside a host's own window
//! (the IDE's regions), beside [`crate::Surfaces`]' one-window-per-document
//! hosts. The surface header says nothing here: the host's layout gives the
//! region its box. The ground is the host's too, so the root's own background
//! goes (eDE's layer surfaces need it, #EDE-60).

use std::{rc::Rc, sync::Arc};

pub use ede_ui::Document;

use ede_ui::Body;
use eui_core::{
    surface::SurfaceSettings,
    theme::{Mode, ModeSetting, ResolvedTheme},
};
use eui_gpui::{
    host::HostPlugin,
    view::{SurfaceView, SurfaceViewOptions},
};
use gpui::{canvas, div, prelude::*, App, Entity, Window};
use uicore_data::Feed;

/// A factory document as a host window draws it: parsed, without the root
/// background.
pub fn document(doc: &uicore_docs::Doc) -> Document {
    let mut parsed = ede_ui::validate_document(doc.name, &doc.json()).expect("a factory document validates");
    if let Body::Nested(tree) = &mut parsed.body {
        if let Some(style) = tree.style.as_mut() {
            style.remove("backgroundColor");
        }
    }
    parsed
}

/// A popup document as a host window draws it: on its own ground.
pub fn popup(doc: &uicore_docs::Doc) -> Document {
    ede_ui::validate_document(doc.name, &doc.json()).expect("a factory document validates")
}

/// #EDE-65: what eDE does not draw of the sidebar the IDE shares
/// (#EXP-1725): the IDE's header (the brand, search, new and the
/// rail toggle) and its menu, the IDE's nav, its Getting started row
/// (#EXP-2124) and its corners (eDE's start,
/// chat and new-issue buttons live on the taskbar).
pub const EDE_SIDEBAR_PRUNED: &[&str] = &["header", "ide_nav", "ide_getting_started", "corner"];

/// Drops the nodes a host draws itself or has no use for.
pub fn without(doc: &mut Document, ids: &[&str]) {
    fn prune(node: &mut eui_core::types::NestedNode, ids: &[&str]) {
        if let Some(children) = &mut node.children {
            children.retain(|c| !ids.contains(&c.id.as_str()));
            children.iter_mut().for_each(|c| prune(c, ids));
        }
        if let Some(slots) = &mut node.slots {
            slots.values_mut().for_each(|c| prune(c, ids));
        }
    }
    if let Body::Nested(tree) = &mut doc.body {
        prune(tree, ids);
    }
}

/// #EDE-65 lane O: the document narrowed to node `id`'s subtree, which
/// becomes its root (a host draws one region of a shared document on its
/// own: the IDE's composer is the chat's `chat_footer`). `false` = no such
/// node (the document is left alone).
pub fn only(doc: &mut Document, id: &str) -> bool {
    fn find(node: &eui_core::types::NestedNode, id: &str) -> Option<eui_core::types::NestedNode> {
        if node.id == id {
            return Some(node.clone());
        }
        node.children.iter().flatten().chain(node.slots.iter().flat_map(|slots| slots.values())).find_map(|c| find(c, id))
    }
    let Body::Nested(tree) = &mut doc.body else { return false };
    match find(tree, id) {
        Some(node) => {
            *tree = node;
            true
        }
        None => false,
    }
}

/// The document's tree as JSON (a styleguide entry draws it as a surface).
pub fn root_json(doc: &Document) -> Option<serde_json::Value> {
    match &doc.body {
        Body::Nested(tree) => serde_json::to_value(tree).ok(),
        _ => None,
    }
}

/// Sets a literal prop of the node `id` (a prop the catalog does not let
/// bind).
pub fn set_prop(doc: &mut Document, id: &str, prop: &str, value: serde_json::Value) {
    fn walk(node: &mut eui_core::types::NestedNode, id: &str, prop: &str, value: &serde_json::Value) {
        if node.id == id {
            node.props.get_or_insert_with(Default::default).insert(prop.to_string(), value.clone());
        }
        node.children.iter_mut().flatten().for_each(|c| walk(c, id, prop, value));
        // #EDE-65 lane O: a slot's node too (the Composer's "+" Menu).
        node.slots.iter_mut().flat_map(|slots| slots.values_mut()).for_each(|c| walk(c, id, prop, value));
    }
    if let Body::Nested(tree) = &mut doc.body {
        walk(tree, id, prop, &value);
    }
}

/// #EDE-65 lane O: sets (or, with `Null`, removes) one key of the node
/// `id`'s own `style` (the author's, which wins over a `style` prop): a
/// host that draws a region of a document inside its own frame drops the
/// document's (the chat's border and radius in the IDE's Chat tab).
pub fn set_style(doc: &mut Document, id: &str, key: &str, value: serde_json::Value) {
    fn walk(node: &mut eui_core::types::NestedNode, id: &str, key: &str, value: &serde_json::Value) {
        if node.id == id {
            let style = node.style.get_or_insert_with(Default::default);
            if value.is_null() {
                style.remove(key);
            } else {
                style.insert(key.to_string(), value.clone());
            }
        }
        node.children.iter_mut().flatten().for_each(|c| walk(c, id, key, value));
        node.slots.iter_mut().flat_map(|slots| slots.values_mut()).for_each(|c| walk(c, id, key, value));
    }
    if let Body::Nested(tree) = &mut doc.body {
        walk(tree, id, key, &value);
    }
}

/// #EXP-2249: node `id`'s slot `slot` becomes what `wrap` makes of it (a host
/// that puts a node of its own beside a slot's).
pub fn wrap_slot(doc: &mut Document, id: &str, slot: &str, wrap: impl FnOnce(serde_json::Value) -> serde_json::Value) {
    fn find<'a>(node: &'a mut eui_core::types::NestedNode, id: &str, slot: &str) -> Option<&'a mut eui_core::types::NestedNode> {
        if node.id == id {
            return node.slots.as_mut()?.get_mut(slot);
        }
        node.children.iter_mut().flatten().chain(node.slots.iter_mut().flat_map(|slots| slots.values_mut())).find_map(|c| find(c, id, slot))
    }
    let Body::Nested(tree) = &mut doc.body else { return };
    let Some(node) = find(tree, id, slot) else { return };
    let Ok(value) = serde_json::to_value(&*node) else { return };
    if let Ok(wrapped) = serde_json::from_value(wrap(value)) {
        *node = wrapped;
    }
}

/// #EXP-2696: `node` (JSON) goes in right after the node `id`, as its next
/// sibling (a host's row under a document's node: the reply composer's
/// values under its box). `false` = no such node, or `node` does not parse.
pub fn insert_after(doc: &mut Document, id: &str, node: serde_json::Value) -> bool {
    fn walk(parent: &mut eui_core::types::NestedNode, id: &str, node: &mut Option<eui_core::types::NestedNode>) -> bool {
        if let Some(children) = &mut parent.children {
            if let Some(at) = children.iter().position(|c| c.id == id) {
                if let Some(node) = node.take() {
                    children.insert(at + 1, node);
                }
                return true;
            }
            if children.iter_mut().any(|c| walk(c, id, node)) {
                return true;
            }
        }
        parent.slots.iter_mut().flat_map(|slots| slots.values_mut()).any(|c| walk(c, id, node))
    }
    let Body::Nested(tree) = &mut doc.body else { return false };
    let Ok(parsed) = serde_json::from_value(node) else { return false };
    walk(tree, id, &mut Some(parsed))
}

/// The theme a host window draws its regions in: the regions sit on the
/// host's one ground, so the Sidebar paints no fill of its own.
pub fn theme(base: &ResolvedTheme) -> Arc<ResolvedTheme> {
    let mut theme = base.clone();
    theme.recipes.shift_remove("Sidebar");
    Arc::new(theme)
}

/// The document's view for one region of the host's window.
pub fn mount(doc: &Document, feed: &Feed, theme: Arc<ResolvedTheme>, host: Rc<dyn HostPlugin>, mode: Mode, window: &mut Window, cx: &mut App) -> Entity<SurfaceView> {
    mount_with(doc, feed, theme, host, mode, false, window, cx)
}

/// [`mount`] for a region thinner than its popups (a 44px tab band): its
/// layers are placed, flipped and clamped against the WINDOW
/// (`lift_layers`), not the region's own box.
pub fn mount_lifted(doc: &Document, feed: &Feed, theme: Arc<ResolvedTheme>, host: Rc<dyn HostPlugin>, mode: Mode, window: &mut Window, cx: &mut App) -> Entity<SurfaceView> {
    mount_with(doc, feed, theme, host, mode, true, window, cx)
}

#[allow(clippy::too_many_arguments)]
fn mount_with(doc: &Document, feed: &Feed, theme: Arc<ResolvedTheme>, host: Rc<dyn HostPlugin>, mode: Mode, lift_layers: bool, window: &mut Window, cx: &mut App) -> Entity<SurfaceView> {
    let (doc, feed) = (doc.clone(), feed.clone());
    cx.new(|cx| {
        let settings = SurfaceSettings { locale: "en-US".into(), mode: match mode { Mode::Light => ModeSetting::Light, Mode::Dark => ModeSetting::Dark }, reduced_motion: cx.reduce_motion(), ..SurfaceSettings::default() };
        let mut view = SurfaceView::new(SurfaceViewOptions { surface_id: doc.name.clone(), theme: Some(theme), mode, host, settings: Some(settings), lift_layers, ..Default::default() }, window, cx);
        view.record_bounds(true);
        crate::load(&mut view, &doc, &feed, cx);
        view
    })
}

/// Redraws a mounted view from its edited document.
pub fn reload(view: &Entity<SurfaceView>, doc: &Document, cx: &mut App) {
    if let Body::Nested(tree) = &doc.body {
        view.update(cx, |view, cx| {
            view.set_nested(tree.clone(), cx);
        });
    }
}

/// #EDE-65 lane O: a row the host paints itself (an Embed it claims by its
/// painted id through `HostPlugin::host_leaf_height` / `host_leaf`, the way
/// `icon_element` claims an icon) changed height: the document lays out
/// around it again.
pub fn host_leaf_resized(view: &Entity<SurfaceView>, id: &str, cx: &mut App) {
    view.update(cx, |view, cx| view.host_leaf_resized(id, cx));
}

/// The document's view filling the box the host's layout gives it.
pub fn region(view: &Entity<SurfaceView>) -> impl IntoElement {
    let surface = view.clone();
    div().relative().size_full().child(view.clone()).child(
        canvas(
            move |bounds, _, cx| {
                let surface = surface.clone();
                let height = f32::from(bounds.size.height);
                cx.defer(move |cx| {
                    surface.update(cx, |view, cx| {
                        view.set_viewport_height(height, cx);
                        view.set_fill_height(true, cx);
                    })
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_window_draws_the_factory_sidebar_on_its_own_ground() {
        let doc = document(uicore_docs::doc("sidebar").expect("the sidebar"));
        let Body::Nested(root) = &doc.body else { panic!("a nested document") };
        assert!(root.style.as_ref().is_some_and(|s| !s.contains_key("backgroundColor")));
        let base = eui_core::themes::builtin_theme("exponential").expect("the theme");
        assert!(base.recipes.contains_key("Sidebar"));
        assert!(!theme(&base).recipes.contains_key("Sidebar"));
    }

    /// #EDE-65 lane O: a host drops a node's own style keys or sets one.
    #[test]
    fn a_host_restyles_a_node_of_the_document() {
        let mut doc = document(uicore_docs::doc("chat").expect("the chat"));
        set_style(&mut doc, "root", "borderWidth", serde_json::Value::Null);
        set_style(&mut doc, "root", "borderRadius", serde_json::json!(0));
        let Body::Nested(root) = &doc.body else { panic!("a nested document") };
        let style = root.style.as_ref().expect("the root's style");
        assert!(!style.contains_key("borderWidth"));
        assert_eq!(style.get("borderRadius"), Some(&serde_json::json!(0)));
        assert_eq!(style.get("display"), Some(&serde_json::json!("flex")), "the rest stays");
    }
}
