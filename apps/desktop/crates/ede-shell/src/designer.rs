//! #AOS-3: the desktop designer (`apps/ede/ui/designer.express`): a picture
//! of the desktop with the widgets a person placed, every widget there is
//! (Add widget), and one press on the picture for where one goes. ONE
//! designer in two windows, the first-run wizard's Desktop step and System
//! Settings' Desktop ([`graft`] puts its tree into theirs). It writes
//! `shell.json` `slots` and nothing else.
//!
//! On a new setup the wizard shows the recommended set as a draft; only its
//! Continue places it ([`commit`]).

use ede_ui::{Body, Document};
use eui_core::host::package_widgets;
use eui_core::types::NestedNode;
use gpui::App;
use serde_json::{json, Map, Value};

use crate::slots::{Slots, DESKTOP, DOCK_LEFT, DOCK_RIGHT, START_MENU};
use crate::widgets::{self, Widgets};
use crate::{first_run, system_settings, SharedShell};

pub const DOCUMENT: &str = "designer";
/// The empty Box of a window's document the designer's tree goes into.
const LEAF: &str = "designer";
/// The Settings module it is.
const MODULE: &str = "desktop";
/// The places, by their key in `/designer`.
const PLACES: [(&str, &str); 4] = [("startMenu", START_MENU), ("left", DOCK_LEFT), ("right", DOCK_RIGHT), ("desktop", DESKTOP)];

#[derive(Debug, Clone, Default, PartialEq)]
enum View {
    #[default]
    Preview,
    Add,
    /// Where the widget goes; `id` = one already placed, moved.
    Place { key: String, id: Option<String> },
}

impl View {
    fn name(&self) -> &'static str {
        match self {
            View::Preview => "preview",
            View::Add => "add",
            View::Place { .. } => "place",
        }
    }
}

#[derive(Default)]
pub struct Designer {
    view: View,
    pub query: String,
    /// The wizard's, until its Continue.
    draft: Option<Slots>,
}

/// A widget a person can place: an app's widget screens of one title (the
/// weather's chip and its desktop tile are one widget).
struct Entry {
    key: String,
    app: String,
    app_name: String,
    title: String,
    icon: Option<String>,
    /// Each screen with the slots it takes.
    screens: Vec<(String, Vec<String>)>,
}

impl Entry {
    fn screen_for(&self, slot: &str) -> Option<&str> {
        self.screens.iter().find(|(_, slots)| slots.iter().any(|s| s == slot)).map(|(screen, _)| screen.as_str())
    }

    fn has(&self, app: &str, screen: &str) -> bool {
        self.app == app && self.screens.iter().any(|(s, _)| s == screen)
    }
}

/// Every widget of the running apps.
fn entries(shell: &SharedShell) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for engine in widgets::engines(shell) {
        for r in &engine.borrow().running {
            let app = r.app.key();
            for w in package_widgets(&r.package()) {
                let Some(screen) = r.screen(&w.screen, &Map::new()) else { continue };
                let (title, icon) = widgets::named(shell, app, screen.title, screen.icon);
                match entries.iter_mut().find(|e| e.app == app && e.title == title) {
                    Some(entry) => entry.screens.push((w.screen, w.slots)),
                    None => entries.push(Entry { key: format!("{app}/{}", w.screen), app: app.to_string(), app_name: r.app.name.clone(), title, icon, screens: vec![(w.screen, w.slots)] }),
                }
            }
        }
    }
    entries
}

impl Widgets {
    /// What the designer shows: the wizard's draft, else what is placed.
    fn design(&self) -> &Slots {
        self.designer.draft.as_ref().unwrap_or(&self.slots)
    }
}

/// `/designer`.
pub fn feed(shell: &SharedShell) {
    let feed = {
        let widgets = shell.borrow().widgets.clone();
        let w = widgets.borrow();
        let (design, view, query) = (w.design(), &w.designer.view, w.designer.query.trim().to_lowercase());
        let entries = entries(shell);
        let placed = |slot: &str| -> Vec<Value> { design.of(slot).iter().filter_map(|p| widgets::label(shell, p).map(|(label, icon)| json!({"id": p.id, "label": label, "icon": icon}))).collect() };
        let added = |e: &Entry| PLACES.iter().any(|(_, slot)| design.of(slot).iter().any(|p| e.has(&p.app, &p.screen)));
        let matches = |e: &&Entry| e.title.to_lowercase().contains(&query) || e.app_name.to_lowercase().contains(&query);
        let items: Vec<Value> = entries.iter().filter(matches).map(|e| json!({"key": e.key, "title": e.title, "app": e.app_name, "icon": e.icon, "added": added(e)})).collect();
        let to = match view {
            View::Place { key, .. } => entries.iter().find(|e| e.key == *key),
            _ => None,
        };
        let mut feed = json!({
            "view": if to.is_none() && matches!(view, View::Place { .. }) { "preview" } else { view.name() },
            "recommended": design.same_as(&Slots::recommended()),
            "query": w.designer.query,
            "empty": items.is_empty(),
            "items": items,
            "place": {"title": to.map(|e| format!("Where should {} go?", e.title)).unwrap_or_default(), "icon": to.and_then(|e| e.icon.clone()).unwrap_or_default()},
        });
        for (key, slot) in PLACES {
            feed[key] = Value::Array(placed(slot));
            feed["place"][key] = json!(to.is_some_and(|e| e.screen_for(slot).is_some()));
        }
        feed
    };
    shell.borrow_mut().feed.set("/designer", feed);
}

/// Is the designer on screen (its names follow the agent)?
pub fn shown(shell: &SharedShell) -> bool {
    let s = shell.borrow();
    (s.surfaces.is_open(system_settings::DOCUMENT) && s.settings_nav.state.module == MODULE) || (s.surfaces.is_open(first_run::DOCUMENT) && s.first_run.step == first_run::Step::Desktop)
}

/// The designer starts on its picture; `draft`: the wizard's step, which
/// offers a new setup the recommended set.
pub fn open(shell: &SharedShell, draft: bool, cx: &mut App) {
    {
        let widgets = shell.borrow().widgets.clone();
        let mut w = widgets.borrow_mut();
        w.designer.view = View::Preview;
        w.designer.query.clear();
        if draft && w.slots.untouched() && w.designer.draft.is_none() {
            w.designer.draft = Some(Slots::recommended());
        }
    }
    show(shell, cx);
}

/// The wizard's Continue: what its step shows is placed.
pub fn commit(shell: &SharedShell, cx: &mut App) {
    let widgets = shell.borrow().widgets.clone();
    let draft = widgets.borrow_mut().designer.draft.take();
    // A widget placed elsewhere meanwhile (the panel's menu) wins.
    if let Some(draft) = draft.filter(|_| widgets.borrow().slots.untouched()) {
        let mut w = widgets.borrow_mut();
        w.slots = draft;
        w.save();
    }
    widgets::follow(shell, cx);
}

/// The wizard closed (or starts over): its draft goes.
pub fn discard(widgets: &mut Widgets) {
    widgets.designer.draft = None;
}

fn show(shell: &SharedShell, cx: &mut App) {
    feed(shell);
    crate::refresh(shell, cx);
    crate::wake_loop();
}

/// The panel's Add widget: Settings' Desktop on the list.
pub fn add_widget(shell: &SharedShell, cx: &mut App) {
    crate::settings_open_page(shell, MODULE, cx);
    press(shell, &json!({"action": "add"}), cx);
    shell.borrow().surfaces.focus_component(system_settings::DOCUMENT, "dg_find", cx);
}

pub fn search(shell: &SharedShell, query: String, cx: &mut App) {
    shell.borrow().widgets.borrow_mut().designer.query = query;
    show(shell, cx);
}

/// Back inside the designer; false = it is on its picture already.
pub fn back(shell: &SharedShell, cx: &mut App) -> bool {
    {
        let widgets = shell.borrow().widgets.clone();
        let mut w = widgets.borrow_mut();
        w.designer.view = match &w.designer.view {
            View::Preview => return false,
            View::Place { id: None, .. } => View::Add,
            View::Add | View::Place { .. } => View::Preview,
        };
    }
    show(shell, cx);
    true
}

/// `ede_designer {action, …}` (a Menu's pick names its action in `value`).
pub fn press(shell: &SharedShell, args: &Value, cx: &mut App) {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    let widgets = shell.borrow().widgets.clone();
    let action = args.get("action").and_then(Value::as_str).unwrap_or(text("value"));
    let view = match action {
        "back" => {
            back(shell, cx);
            return;
        }
        "add" => View::Add,
        "preview" => View::Preview,
        "pick" => View::Place { key: text("key").to_string(), id: None },
        "move" => {
            let placed = widgets.borrow().design().get(text("id")).map(|(_, p)| p.clone());
            let Some(key) = placed.and_then(|p| entries(shell).into_iter().find(|e| e.has(&p.app, &p.screen))).map(|e| e.key) else { return };
            View::Place { key, id: Some(text("id").to_string()) }
        }
        "remove" => {
            edit(shell, cx, |slots| slots.remove(text("id")));
            return;
        }
        "place" => {
            let View::Place { key, id } = widgets.borrow().designer.view.clone() else { return };
            let Some((_, slot)) = PLACES.iter().find(|(name, _)| *name == text("slot")) else { return };
            let Some(entry) = entries(shell).into_iter().find(|e| e.key == key) else { return };
            let Some(screen) = entry.screen_for(slot) else { return };
            widgets.borrow_mut().designer.view = View::Preview;
            edit(shell, cx, |slots| {
                slots.put(id.as_deref(), slot, &entry.app, screen);
                true
            });
            return;
        }
        other => return tracing::warn!(action = other, "unknown designer action"),
    };
    {
        let mut w = widgets.borrow_mut();
        if action == "add" {
            w.designer.query.clear();
        }
        w.designer.view = view;
    }
    show(shell, cx);
}

/// A change of the draft, or of what is placed.
fn edit(shell: &SharedShell, cx: &mut App, change: impl FnOnce(&mut Slots) -> bool) {
    let widgets = shell.borrow().widgets.clone();
    {
        let mut w = widgets.borrow_mut();
        if let Some(draft) = &mut w.designer.draft {
            change(draft);
        } else if change(&mut w.slots) {
            w.save();
        }
    }
    // The open details of a removed widget go with it.
    widgets::follow(shell, cx);
}

/// The designer's tree in a window's document, where that has its empty
/// `designer` Box.
pub fn graft(doc: &mut Document, designer: &Document) {
    fn put(node: &mut NestedNode, tree: &NestedNode) -> bool {
        if node.id == LEAF {
            // Both trees call their root `root`; ids are one namespace.
            node.children = Some(vec![NestedNode { id: format!("{LEAF}_view"), ..tree.clone() }]);
            return true;
        }
        node.children.iter_mut().flatten().any(|c| put(c, tree))
    }
    if let (Body::Nested(root), Body::Nested(tree)) = (&mut doc.body, &designer.body) {
        put(root, tree);
    }
}

/// The goldens: `EDE_SHELL_DESIGNER=add|place`.
pub fn demo(shell: &SharedShell, cx: &mut App) {
    match std::env::var("EDE_SHELL_DESIGNER").as_deref() {
        Ok("add") => press(shell, &json!({"action": "add"}), cx),
        Ok("place") => press(shell, &json!({"action": "pick", "key": "at-exponential-weather/weather"}), cx),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both windows have the leaf, and no id twice once the tree is in.
    #[test]
    fn the_designer_goes_into_its_windows() {
        fn ids(node: &NestedNode, out: &mut Vec<String>) {
            out.push(node.id.clone());
            node.children.iter().flatten().for_each(|c| ids(c, out));
        }
        let document = |name: &str| {
            let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../../ede/ui/{name}.express"))).unwrap();
            ede_ui::validate_document(name, &ede_ui::compile_document(name, &source).unwrap()).unwrap()
        };
        let designer = document(DOCUMENT);
        for name in [first_run::DOCUMENT, system_settings::DOCUMENT] {
            let mut doc = document(name);
            graft(&mut doc, &designer);
            let Body::Nested(root) = &doc.body else { panic!("{name} is a tree") };
            let mut all = Vec::new();
            ids(root, &mut all);
            assert!(all.iter().any(|id| id == "dg_find"), "{name}");
            let count = all.len();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), count, "{name}: an id twice");
        }
    }
}
