//! #EDE-359: the holder's pages the shell draws itself. A page of the app
//! (System Settings' Agents module) runs headless in the holder
//! (`ui::ede_docs`); the shell long-polls its document over the session bus
//! ([`api::bus::Request::Doc`]: `{root, data, go, toast}`), draws `root`
//! over `data` in a view of its own (the app's own genUI tree in the
//! Exponential theme: the IDE's look, no redraw) and hands the view's
//! events back ([`api::bus::Request::DocEvent`]): the holder runs them as
//! its window would, writes included.
//!
//! The view is a host leaf of the window's document (an `Embed` it claims
//! by id, `mod_holder` in settings.express): its height follows the page's.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

use api::bus::{Client, DocEvent};
use eui_core::NestedNode;
use eui_gpui::{
    host::{ActionEvent, HostPlugin, InputEvent, InputKind},
    view::{SurfaceView, SurfaceViewOptions},
};
use gpui::{div, prelude::*, AnyElement, App, Entity, Window};
use serde_json::{json, Value};

/// The settings document's node the page is drawn in.
pub const LEAF: &str = "mod_holder";

/// The app's theme (`ui::exponential_ui_host::THEME_ID`): the page looks
/// as in the app.
const THEME_ID: &str = "exponential";

const RETRY: Duration = Duration::from_secs(2);
const RETRY_UNSUPPORTED: Duration = Duration::from_secs(60);
/// #EDE-375: a refusal is asked again at this pace (the app restarted).
const RETRY_REFUSED: Duration = Duration::from_secs(10);

/// #EDE-375: the document a refused page lands as (the app refused the
/// shell, or no pair with it): the module says it cannot reach the app;
/// #EDE-375 (i) `yama` = the compositor pairs no app under Yama 0.
pub fn unreachable_doc() -> Value {
    json!({"unreachable": true, "yama": crate::holder_pair::yama_refused()})
}

/// #EDE-375 (i): this many dials in a row found no pair: the page lands
/// refused (a pair is made within a second of the app's start).
const UNPAIRED_TRIES: u32 = 3;

/// A page's document as it landed.
pub type Landed = (String, Value);

/// What the window shows of the holder's page.
#[derive(Default)]
pub struct State {
    /// The page followed (`None`: no holder page is open).
    pub key: Option<String>,
    /// Bumped per key: an older follow thread stops.
    generation: Arc<AtomicU64>,
    /// The page's last document.
    pub doc: Value,
    /// The view drawing it and the root it was built from.
    view: Option<Entity<SurfaceView>>,
    root: Value,
    /// A document landed the view has not taken yet.
    dirty: bool,
    /// The last `go` / `toast` seq taken, per page.
    gone: HashMap<String, u64>,
    toasted: HashMap<String, u64>,
}

pub type Shared = Rc<RefCell<State>>;

/// What a landed document asks of the window.
#[derive(Debug, Default, PartialEq)]
pub struct Asks {
    /// A page to open inside the module.
    pub go: Option<String>,
    /// A failed write to toast: (title, detail).
    pub toast: Option<(String, String)>,
}

impl State {
    /// Follow `key` (`None` = nothing): a new key starts a long poll of its
    /// own and drops the old page's view.
    pub fn follow(&mut self, key: Option<String>, tx: &mpsc::Sender<Landed>) {
        if self.key == key {
            return;
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.key = key.clone();
        self.doc = Value::Null;
        self.view = None;
        self.root = Value::Null;
        self.dirty = false;
        match key {
            // The goldens: the app's documents as its benches built them.
            Some(key) if demo() => {
                self.doc = demo_unreachable().unwrap_or_else(|| demo_doc(&key));
                self.dirty = true;
            }
            Some(key) => poll(key, self.generation.clone(), generation, tx.clone()),
            None => {}
        }
    }

    /// A document landed: kept when it is the followed page's; what it asks.
    pub fn landed(&mut self, key: &str, doc: Value) -> Asks {
        if self.key.as_deref() != Some(key) {
            return Asks::default();
        }
        let mut asks = Asks::default();
        if let Some(seq) = doc["go"]["seq"].as_u64() {
            // The first document's `go` is history: only a newer one opens.
            let last = self.gone.insert(key.to_string(), seq);
            if last.is_some_and(|last| seq > last) {
                asks.go = doc["go"]["key"].as_str().map(String::from);
            }
        } else {
            self.gone.entry(key.to_string()).or_insert(0);
        }
        if let Some(seq) = doc["toast"]["seq"].as_u64() {
            let last = self.toasted.insert(key.to_string(), seq);
            if last.is_none_or(|last| seq > last) && !self.doc.is_null() {
                asks.toast = Some((doc["toast"]["title"].as_str().unwrap_or_default().to_string(), doc["toast"]["detail"].as_str().unwrap_or_default().to_string()));
            }
        }
        self.doc = doc;
        self.dirty = true;
        asks
    }

    /// `/holderDoc`: whether the page is in, the team Select's options and
    /// pick (a team page with two or more teams shows it), the page's
    /// confirm (`dialog`, the window's AlertDialog).
    pub fn feed(&self) -> Value {
        let teams = self.doc["teams"].as_array().cloned().unwrap_or_default();
        let dialog = &self.doc["dialog"];
        let unreachable = self.unreachable();
        let words = uicore_model::settings::holder_unreachable();
        json!({
            "unreachable": unreachable,
            "unreachableTitle": words.title,
            // #EDE-375 (i): the shell's reason for no pair: Yama names itself.
            "unreachableLine": if self.doc["yama"] == true || crate::holder_pair::yama_refused() { &words.yama } else { &words.line },
            "dialog": {
                "open": dialog.is_object(),
                "seq": dialog["seq"].as_u64().unwrap_or_default(),
                "title": dialog["title"].as_str().unwrap_or_default(),
                "message": dialog["message"].as_str().unwrap_or_default(),
                "ok": dialog["ok"].as_str().unwrap_or("OK"),
                "danger": dialog["danger"].as_bool().unwrap_or_default(),
            },
            "key": self.key.clone().unwrap_or_default(),
            "ready": self.doc.is_object() && !unreachable,
            "teams": teams,
            "team": self.doc["team"].as_str().unwrap_or_default(),
            "multiTeam": teams.len() > 1,
        })
    }

    /// #EDE-375: the page was refused (no document to draw).
    pub fn unreachable(&self) -> bool {
        self.doc["unreachable"] == true
    }

    /// The page's view, built (or brought up to date) from the document.
    fn view(&mut self, shared: &Shared, window: &mut Window, cx: &mut App) -> Option<Entity<SurfaceView>> {
        let key = self.key.clone()?;
        if !self.doc.is_object() || self.unreachable() {
            return None;
        }
        let view = match &self.view {
            Some(view) => view.clone(),
            None => {
                let host: Rc<dyn HostPlugin> = Rc::new(PageHost { key, state: Rc::downgrade(shared) });
                let options = SurfaceViewOptions {
                    surface_id: self.doc["surfaceId"].as_str().unwrap_or("holder-page").to_string(),
                    theme: eui_core::themes::builtin_theme(THEME_ID),
                    mode: eui_core::theme::Mode::Dark,
                    host,
                    settings: Some(eui_core::surface::SurfaceSettings { mode: eui_core::theme::ModeSetting::Dark, ..Default::default() }),
                    ..Default::default()
                };
                let view = cx.new(|cx| SurfaceView::new(options, window, cx));
                self.view = Some(view.clone());
                self.root = Value::Null;
                self.dirty = true;
                view
            }
        };
        if !std::mem::replace(&mut self.dirty, false) {
            return Some(view);
        }
        let root = self.doc["root"].clone();
        if root != self.root {
            match serde_json::from_value::<NestedNode>(root.clone()) {
                Ok(tree) => {
                    view.update(cx, |v, cx| {
                        v.set_nested(tree, cx);
                    });
                }
                Err(e) => tracing::warn!(key = ?self.key, "holder page root: {e}"),
            }
            self.root = root;
        }
        let data = self.doc["data"].as_object().cloned().unwrap_or_default();
        view.update(cx, |v, cx| {
            for (k, value) in data {
                let _ = v.set_data(&format!("/{k}"), Some(value), cx);
            }
        });
        Some(view)
    }
}

/// The leaf's height at `width` (`None`: no page to draw, the leaf is the
/// window's own empty Embed).
pub fn leaf_height(shared: &Shared, width: f32, window: &mut Window, cx: &mut App) -> Option<f32> {
    let view = shared.borrow_mut().view(shared, window, cx)?;
    Some(f32::from(view.update(cx, |v, cx| v.measure_at(Some(width), window, cx)).height))
}

/// The leaf: the page's view filling it.
pub fn leaf(shared: &Shared, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let view = shared.borrow_mut().view(shared, window, cx)?;
    Some(div().size_full().child(view).into_any_element())
}

/// The page's events go to the holder; its icons are the shell's.
struct PageHost {
    key: String,
    state: std::rc::Weak<RefCell<State>>,
}

impl PageHost {
    /// Only the followed page's view speaks (a state mid-update is its own).
    fn followed(&self) -> bool {
        let Some(state) = self.state.upgrade() else { return false };
        state.try_borrow().map(|s| s.key.as_deref() == Some(self.key.as_str())).unwrap_or(true)
    }

    fn send(&self, event: DocEvent) {
        let key = self.key.clone();
        std::thread::spawn(move || {
            let path = api::bus::socket_path(&api::default_data_dir());
            match api::bus::doc_event(&path, &key, event) {
                Ok(Ok(())) => {}
                Ok(Err(why)) => tracing::warn!(%key, "holder page event refused: {why}"),
                Err(e) => tracing::warn!(%key, "holder page event: {e}"),
            }
        });
    }
}

impl HostPlugin for PageHost {
    fn icon(&self, name: &str) -> Option<gpui::SharedString> {
        crate::assets::icon_path(name)
    }

    fn icon_element(&self, name: &str, size: f32, color: gpui::Hsla, cx: &App) -> Option<AnyElement> {
        uicore_gpui::glyphs::paint(name, size, color, &crate::assets::icon_path, cx)
    }

    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        if !self.followed() {
            return;
        }
        self.send(doc_event_of_action(event));
    }

    fn on_input(&self, event: &InputEvent, _cx: &mut App) {
        if !self.followed() {
            return;
        }
        self.send(doc_event_of_input(event));
    }

    /// #EDE-375: a settings page opens no links and no media: the default
    /// hands a URL (and a `data:` media press) to the system's opener.
    fn open_url(&self, url: &str, _cx: &mut App) {
        tracing::warn!(key = %self.key, len = url.len(), "holder page: a link refused");
    }

    fn open_media_file(&self, path: &std::path::Path, _cx: &mut App) {
        tracing::warn!(key = %self.key, path = %path.display(), "holder page: a media file refused");
    }
}

pub fn doc_event_of_action(event: &ActionEvent) -> DocEvent {
    DocEvent::Action { name: event.name.clone(), event: event.event.clone(), component_id: event.component_id.clone(), context: event.context.clone(), payload: event.payload.clone() }
}

pub fn doc_event_of_input(event: &InputEvent) -> DocEvent {
    DocEvent::Input { name: event.name.clone(), component_id: event.component_id.clone(), path: event.path.clone(), value: event.value.clone(), revision: event.revision, commit: event.kind == InputKind::Commit }
}

/// The window's own control for the page (its header's team Select):
/// an action of the page.
pub fn send_action(key: String, name: &str, payload: Value) {
    PageHost { key, state: std::rc::Weak::new() }.send(DocEvent::Action { name: name.to_string(), event: "change".into(), component_id: String::new(), context: json!({}), payload: Some(payload) });
}

fn demo() -> bool {
    std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0")
}

/// #EDE-359: the holder's pages for the goldens (`EDE_SHELL_DEMO`): the
/// app's own documents in its settings benches' states, written by the ui
/// crate (`cargo test -p ui ede_demo_docs -- --ignored`).
const DEMO_DOCS: &str = include_str!("demo/holder-docs.json");

/// #EDE-375 (i), the goldens: `EDE_SHELL_HOLDER=unreachable|yama` lands
/// every page refused (no holder answers: the app stuck, or Yama 0).
fn demo_unreachable() -> Option<Value> {
    match std::env::var("EDE_SHELL_HOLDER").ok()?.as_str() {
        "unreachable" => Some(json!({"unreachable": true, "yama": false})),
        "yama" => Some(json!({"unreachable": true, "yama": true})),
        _ => None,
    }
}

/// The demo page `key` (`null`: none).
pub fn demo_doc(key: &str) -> Value {
    serde_json::from_str::<Value>(DEMO_DOCS).ok().map(|docs| docs[key].clone()).unwrap_or(Value::Null)
}

/// Lands the refused page once; `false` = stop (not followed any more).
fn refused(key: &str, last: &mut Value, live: &dyn Fn() -> bool, tx: &mpsc::Sender<Landed>) -> bool {
    let doc = unreachable_doc();
    if *last != doc {
        *last = doc.clone();
        return live() && tx.send((key.to_string(), doc)).is_ok();
    }
    true
}

/// Long-polls `key` on a thread of its own until `generation` moves on.
fn poll(key: String, current: Arc<AtomicU64>, generation: u64, tx: mpsc::Sender<Landed>) {
    let spawned = std::thread::Builder::new().name("ede-shell-holder-doc".into()).spawn(move || {
        let path = api::bus::socket_path(&api::default_data_dir());
        let live = || current.load(Ordering::SeqCst) == generation;
        let mut last = Value::Null;
        let mut unpaired = 0;
        while live() {
            let pause = match Client::connect(&path, api::bus::DOC_TIMEOUT) {
                Ok(mut client) => {
                    unpaired = 0;
                    let mut after = None;
                    loop {
                        if !live() {
                            return;
                        }
                        match client.doc(&key, after) {
                            Ok(Some((generation, doc))) => {
                                after = Some(generation);
                                if doc != last {
                                    last = doc.clone();
                                    if !live() || tx.send((key.clone(), doc)).is_err() {
                                        return;
                                    }
                                }
                            }
                            // #EDE-375: refused (or a holder without pages).
                            Ok(None) => {
                                if !refused(&key, &mut last, &live, &tx) {
                                    return;
                                }
                                break RETRY_REFUSED;
                            }
                            Err(_) => break RETRY,
                        }
                    }
                }
                // #EDE-375 (i): no pair with the app (none runs, or Yama 0),
                // or a dial it did not answer (stuck): a few in a row = the
                // page cannot reach the app.
                Err(_) => {
                    unpaired += 1;
                    if unpaired < UNPAIRED_TRIES {
                        RETRY / 2
                    } else {
                        if !refused(&key, &mut last, &live, &tx) {
                            return;
                        }
                        RETRY
                    }
                }
            };
            std::thread::sleep(pause);
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("holder page: {e}");
    }
}

/// The one document that draws the holder's pages: the factory System Settings.
pub const DOCUMENT: &str = "settings";

/// #EDE-375: whether the document `document` (loaded as `source`, `None` =
/// not loaded) may call `ede_doc` (the holder page's team switch and its
/// confirm, which answers the app's destructive dialogs: sign out, delete
/// an agent, change the email): only the factory System Settings, its
/// loaded source equal to `factory`'s compiled copy; a refusal is logged.
pub fn may_answer(document: &str, source: Option<&Value>, factory: impl Fn(&str) -> Option<Value>) -> bool {
    let ok = document == DOCUMENT && source.is_some_and(|s| factory(document).is_some_and(|f| &f == s));
    if !ok {
        tracing::warn!(document, "refused: ede_doc is called only from the factory System Settings");
    }
    ok
}

/// [`may_answer`] against the documents compiled into this binary.
pub fn may_answer_factory(document: &str, source: Option<&Value>) -> bool {
    may_answer(document, source, |n| uicore_docs::doc(n).map(|d| d.json()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn factory(name: &str) -> Option<Value> {
        uicore_docs::doc(name).map(|d| d.json())
    }

    /// #EDE-375: the factory System Settings answers the holder's confirm.
    #[test]
    fn the_factory_settings_document_answers_the_holder() {
        let source = factory(DOCUMENT).unwrap();
        assert!(source["surface"]["functions"].as_array().unwrap().iter().any(|f| f == "ede_doc"));
        assert!(may_answer(DOCUMENT, Some(&source), factory));
        assert!(may_answer_factory(DOCUMENT, Some(&source)));
    }

    /// #EDE-375: an overridden settings.express, another document listing
    /// `ede_doc`, the settings source under another name and an unloaded
    /// one never confirm the app's dialogs.
    #[test]
    fn an_overridden_settings_document_cannot_answer_the_holder() {
        let mut overridden = factory(DOCUMENT).unwrap();
        overridden["root"]["children"] = json!([{"id": "b", "component": "Button", "props": {"label": "OK"}}]);
        assert!(!may_answer(DOCUMENT, Some(&overridden), factory), "an overridden copy");
        let mut other = factory("taskbar").unwrap();
        other["surface"]["functions"].as_array_mut().unwrap().push(json!("ede_doc"));
        assert!(!may_answer("taskbar", Some(&other), factory), "another document listing it");
        let settings = factory(DOCUMENT).unwrap();
        assert!(!may_answer("taskbar", Some(&settings), factory), "the settings source under another name");
        assert!(!may_answer(DOCUMENT, None, factory), "not loaded");
        assert!(!may_answer(DOCUMENT, Some(&settings), |_| None), "no factory copy");
    }

    /// #EDE-375: a refused page shows the module's words, not a page or
    /// the loading rows.
    #[test]
    fn a_refused_page_says_it_cannot_reach_the_app() {
        let (tx, _rx) = mpsc::channel();
        let mut state = State::default();
        state.follow(Some("settings:account".into()), &tx);
        state.landed("settings:account", unreachable_doc());
        let feed = state.feed();
        assert_eq!((feed["unreachable"].as_bool(), feed["ready"].as_bool()), (Some(true), Some(false)));
        assert_eq!(feed["unreachableTitle"], "Can't reach Exponential");
        assert_eq!(feed["unreachableLine"], "Log out and back in to show these settings.");
        let (tx2, rx2) = mpsc::channel();
        let mut last = Value::Null;
        assert!(refused("settings:account", &mut last, &|| true, &tx2));
        assert!(refused("settings:account", &mut last, &|| true, &tx2));
        assert_eq!(rx2.try_iter().count(), 1, "landed once");
    }

    /// #EDE-375 (i): under Yama 0 the module names the cause.
    #[test]
    fn a_page_refused_under_yama_0_says_why() {
        let (tx, _rx) = mpsc::channel();
        let mut state = State::default();
        state.follow(Some("settings:account".into()), &tx);
        state.landed("settings:account", json!({"unreachable": true, "yama": true}));
        let feed = state.feed();
        assert_eq!(feed["unreachableTitle"], "Can't reach Exponential");
        assert!(feed["unreachableLine"].as_str().unwrap().contains("ptrace_scope"), "{feed}");
    }

    /// #EDE-375 (i), after #EDE-359 made them all holder modules: Agents,
    /// Account and Computer Use alike say they cannot reach the app (a
    /// stuck app: the plain line; Yama 0: the Yama line), never Connect.
    #[test]
    fn every_exponential_module_says_it_cannot_reach_the_app() {
        for key in ["settings:agents", "settings:account", "settings:computer-use"] {
            for (doc, yama) in [(json!({"unreachable": true, "yama": false}), false), (json!({"unreachable": true, "yama": true}), true)] {
                let (tx, _rx) = mpsc::channel();
                let mut state = State::default();
                state.follow(Some(key.into()), &tx);
                state.landed(key, doc);
                let feed = state.feed();
                assert_eq!((feed["unreachable"].as_bool(), feed["ready"].as_bool(), feed["unreachableTitle"].as_str()), (Some(true), Some(false), Some("Can't reach Exponential")), "{key}");
                assert_eq!(feed["unreachableLine"].as_str().unwrap().contains("ptrace_scope"), yama, "{key}: {feed}");
            }
        }
    }

    /// #EDE-375 (i): the refused state is the catalogue's warning Alert
    /// (its title a literal: an Alert's title is not bindable), worded as
    /// uicore system-settings.json `holderUnreachable`.
    #[test]
    fn the_refused_state_is_an_alert_in_the_fixtures_words() {
        fn node<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
            match v {
                Value::Object(m) if m.get("id").and_then(Value::as_str) == Some(id) => Some(v),
                Value::Object(m) => m.values().find_map(|c| node(c, id)),
                Value::Array(a) => a.iter().find_map(|c| node(c, id)),
                _ => None,
            }
        }
        let doc = factory(DOCUMENT).unwrap();
        let alert = node(&doc, "mod_holder_unreachable").expect("the refused state");
        assert_eq!(alert["component"], "Alert", "{alert}");
        assert_eq!(alert["props"]["title"].as_str(), Some(uicore_model::settings::holder_unreachable().title.as_str()), "{alert}");
        assert!(alert["props"]["message"].to_string().contains("/holderDoc/unreachableLine"), "{alert}");
    }

    /// #EDE-375: the page's links and media go nowhere.
    #[gpui::test]
    fn a_page_opens_no_link_and_no_media(cx: &mut gpui::TestAppContext) {
        let host = PageHost { key: "settings:account".into(), state: std::rc::Weak::new() };
        cx.update(|cx| {
            host.open_url("https://example.com/sign-in", cx);
            host.open_media_file(std::path::Path::new("/tmp/x.png"), cx);
        });
        assert_eq!(cx.opened_url(), None, "no link reached the system opener");
    }

    #[test]
    fn a_landed_page_asks_only_for_new_gos_and_toasts() {
        let (tx, _rx) = mpsc::channel();
        let mut state = State::default();
        state.follow(Some("settings:agents".into()), &tx);
        assert_eq!(state.landed("settings:other", json!({"root": {}})), Asks::default(), "another page's document is dropped");
        assert!(state.doc.is_null());
        let first = json!({"root": {}, "data": {}, "go": {"key": "settings:agent:a", "seq": 3}, "toast": {"title": "Couldn't save", "detail": "", "seq": 1}});
        assert_eq!(state.landed("settings:agents", first), Asks::default(), "the first document's go and toast are history");
        let next = json!({"root": {}, "data": {}, "go": {"key": "settings:agent:b", "seq": 4}, "toast": {"title": "Couldn't save the lead Assistant", "detail": "No", "seq": 2}});
        assert_eq!(state.landed("settings:agents", next.clone()), Asks { go: Some("settings:agent:b".into()), toast: Some(("Couldn't save the lead Assistant".into(), "No".into())) });
        assert_eq!(state.landed("settings:agents", next), Asks::default(), "seen once");
        assert_eq!(state.feed()["ready"], true);
        state.follow(None, &tx);
        assert_eq!(state.feed()["ready"], false);
    }

    #[test]
    fn the_demo_pages_are_the_apps_documents() {
        for key in ["settings:agents", "settings:coding-clis", "settings:agent:a1", "settings:account", "settings:voice", "settings:this-device", "settings:ci-runner", "settings:computer-use"] {
            let doc = demo_doc(key);
            assert!(doc["root"]["component"].is_string(), "{key}: a genUI root");
            assert!(doc["data"]["pane"].is_object(), "{key}: its projection");
            assert!(serde_json::from_value::<NestedNode>(doc["root"].clone()).is_ok(), "{key}: a tree the view takes");
        }
    }

    #[test]
    fn the_team_select_shows_with_two_teams() {
        let mut state = State { key: Some("settings:agents".into()), ..State::default() };
        state.doc = json!({"teams": [{"label": "A", "value": "a"}], "team": "a"});
        assert_eq!(state.feed()["multiTeam"], false);
        state.doc = json!({"teams": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}], "team": "b"});
        assert_eq!((state.feed()["multiTeam"].as_bool(), state.feed()["team"].as_str()), (Some(true), Some("b")));
    }
}
