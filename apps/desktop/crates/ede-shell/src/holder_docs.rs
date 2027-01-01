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
/// #AOS-1: how long a page may stay unanswered (no daemon or holder on its
/// socket, or one too old to serve it) before the window says it is not
/// available instead of a skeleton; the poll keeps going, a later answer
/// replaces it.
const UNAVAILABLE_AFTER: Duration = Duration::from_secs(5);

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
    /// #EDE-361: the seq of each seeded data key (`seeds`) the view took.
    seeded: HashMap<String, u64>,
    /// EXP-2939: mints the token a window needs to come to the front.
    pub token: Option<Rc<dyn Fn() -> Option<String>>>,
    /// Says why the file chooser did not open.
    pub no_chooser: Option<Rc<dyn Fn(&str, &mut App)>>,
}

/// EXP-2939: the pages' actions whose window the holder opens.
const OPENS: &[&str] = &["arc:logs"];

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
                self.doc = demo_doc(&key);
                self.dirty = true;
            }
            Some(key) => {
                let path = api::bus::socket_for(&api::default_data_dir(), &key);
                poll(path, key, self.generation.clone(), generation, tx.clone(), UNAVAILABLE_AFTER);
            }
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
            if last.is_none_or(|last| seq > last) && self.doc["root"].is_object() {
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
        let no_device = self.doc["noDevice"].as_bool().unwrap_or_default();
        let unavailable = self.doc["unavailable"].as_bool().unwrap_or_default();
        json!({
            "dialog": {
                "open": dialog.is_object(),
                "seq": dialog["seq"].as_u64().unwrap_or_default(),
                "title": dialog["title"].as_str().unwrap_or_default(),
                "message": dialog["message"].as_str().unwrap_or_default(),
                "ok": dialog["ok"].as_str().unwrap_or("OK"),
                "danger": dialog["danger"].as_bool().unwrap_or_default(),
            },
            "key": self.key.clone().unwrap_or_default(),
            // #AOS-1: a device page on a machine with no `devices` row, or
            // a page nobody answers, is a state of the window, never a page
            // or its skeleton.
            "ready": self.doc.is_object() && !no_device && !unavailable,
            "noDevice": no_device,
            "unavailable": unavailable,
            "teams": teams,
            "team": self.doc["team"].as_str().unwrap_or_default(),
            "multiTeam": teams.len() > 1,
        })
    }

    /// #EDE-361: drops from `data` the seeded keys whose seq the view took.
    fn take_seeds(&mut self, data: &mut serde_json::Map<String, Value>) {
        let Some(seeds) = self.doc["seeds"].as_object() else { return };
        for (key, seq) in seeds {
            let seq = seq.as_u64().unwrap_or_default();
            if self.seeded.get(key) == Some(&seq) {
                data.remove(key);
            } else {
                self.seeded.insert(key.clone(), seq);
            }
        }
    }

    /// The page's view, built (or brought up to date) from the document.
    fn view(&mut self, shared: &Shared, window: &mut Window, cx: &mut App) -> Option<Entity<SurfaceView>> {
        let key = self.key.clone()?;
        if !self.doc["root"].is_object() {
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
                self.seeded.clear();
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
        let mut data = self.doc["data"].as_object().cloned().unwrap_or_default();
        // #EDE-361: a seeded key (the composer's text, typed in this view)
        // is taken only when its seq moves: an echo of what the person
        // typed never writes over what they type now.
        self.take_seeds(&mut data);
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

    /// #EDE-361: files for the page, as their paths (the holder runs as the
    /// same person and reads them itself; the bus carries no bytes).
    fn send_files(&self, paths: Vec<std::path::PathBuf>) {
        let paths: Vec<String> = paths.iter().filter_map(|p| p.to_str().map(String::from)).collect();
        if paths.is_empty() {
            return;
        }
        self.send(DocEvent::Action { name: "ede-files".into(), event: "attach".into(), component_id: String::new(), context: json!({}), payload: Some(json!({"paths": paths})) });
    }

    fn send(&self, event: DocEvent) {
        let key = self.key.clone();
        std::thread::spawn(move || {
            // #AOS-1: the daemon's pages on its socket, the rest on the app's.
            let path = api::bus::socket_for(&api::default_data_dir(), &key);
            match hand_over(&path, &key, event) {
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

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        if !self.followed() {
            return;
        }
        // #EDE-361: a Composer's attach control: the shell's file chooser;
        // the picks go to the page as their paths. A paste or a drop came
        // with its files already (`on_upload`).
        if event.name == "attach" {
            if event.payload.as_ref().is_none_or(|p| p.get("files").is_none()) {
                let picked = crate::choose::files(true, cx.active_window(), cx);
                let host = PageHost { key: self.key.clone(), state: self.state.clone() };
                cx.spawn(async move |cx| {
                    match picked.await {
                        Ok(paths) => host.send_files(paths),
                        Err(e) => {
                            let say = host.state.upgrade().and_then(|state| state.borrow().no_chooser.clone());
                            if let Some(say) = say {
                                cx.update(|cx| say(&e, cx));
                            }
                        }
                    }
                })
                .detach();
            }
            return;
        }
        let mut event = event.clone();
        if OPENS.contains(&event.name.as_str()) {
            let mint = self.state.upgrade().and_then(|state| state.try_borrow().ok()?.token.clone());
            with_token(&mut event.context, mint.and_then(|mint| mint()));
        }
        self.send(doc_event_of_action(&event));
    }

    /// #EDE-361: a paste or a drop on the page's Composer.
    fn on_upload(&self, event: &eui_gpui::host::UploadEvent, _cx: &mut App) {
        if !self.followed() {
            return;
        }
        self.send_files(event.paths.clone());
    }

    fn on_input(&self, event: &InputEvent, _cx: &mut App) {
        if !self.followed() {
            return;
        }
        self.send(doc_event_of_input(event));
    }
}

/// The press carries the token to whoever opens the window.
fn with_token(context: &mut Value, token: Option<String>) {
    let Some(token) = token else { return };
    if !context.is_object() {
        *context = json!({});
    }
    context["activationToken"] = token.into();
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

/// The demo page `key` (`null`: none).
pub fn demo_doc(key: &str) -> Value {
    // #AOS-1: `EDE_SHELL_NO_DEVICE=1` (the goldens): a machine with no
    // `devices` row, its device pages the holder's Connect answer.
    if std::env::var_os("EDE_SHELL_NO_DEVICE").is_some() && matches!(key, "settings:this-device" | "settings:ci-runner") {
        return json!({"noDevice": true});
    }
    // `EDE_SHELL_NO_DAEMON=1` (the goldens): no daemon answers its pages.
    if std::env::var_os("EDE_SHELL_NO_DAEMON").is_some() && api::bus::DAEMON_PAGES.contains(&key) {
        return json!({"unavailable": true});
    }
    serde_json::from_str::<Value>(DEMO_DOCS).ok().map(|docs| docs[key].clone()).unwrap_or(Value::Null)
}

/// #EXP-2939: the page a service from before `key` has in its place. After an
/// update it runs on until nobody works on it.
fn older(key: &str) -> Option<&'static str> {
    matches!(key, "settings:clis" | "settings:arc").then_some("settings:coding-clis")
}

/// An event of page `key`, or of the [`older`] one drawn for it.
fn hand_over(path: &std::path::Path, key: &str, event: DocEvent) -> std::io::Result<Result<(), String>> {
    let handed = api::bus::doc_event(path, key, event.clone())?;
    match older(key) {
        Some(older) if handed.is_err() => api::bus::doc_event(path, older, event),
        _ => Ok(handed),
    }
}

/// Long-polls `key` on `path` on a thread of its own until `generation`
/// moves on. Nothing answered after `unavailable_after` (a `null` page
/// counts as none; an answer that it is not served at once) lands
/// `{unavailable: true}`. A service that only has the [`older`] page draws
/// that; the next connection (its new build) is asked for `key` again.
fn poll(path: std::path::PathBuf, key: String, current: Arc<AtomicU64>, generation: u64, tx: mpsc::Sender<Landed>, unavailable_after: Duration) {
    let spawned = std::thread::Builder::new().name("ede-shell-holder-doc".into()).spawn(move || {
        let live = || current.load(Ordering::SeqCst) == generation;
        let started = std::time::Instant::now();
        let mut last = Value::Null;
        let mut answered = false;
        while live() {
            let pause = match Client::connect(&path, api::bus::DOC_TIMEOUT) {
                Ok(mut client) => {
                    let mut after = None;
                    let mut asked = key.as_str();
                    loop {
                        if !live() {
                            return;
                        }
                        match client.doc(asked, after) {
                            // `null` = no such page there (an app too old
                            // for it): asked again, as no answer.
                            Ok(Some((_, doc))) if doc.is_null() => break RETRY,
                            Ok(Some((generation, doc))) => {
                                after = Some(generation);
                                answered = true;
                                if doc != last {
                                    last = doc.clone();
                                    if !live() || tx.send((key.clone(), doc)).is_err() {
                                        return;
                                    }
                                }
                            }
                            Ok(None) => match older(asked) {
                                Some(older) => asked = older,
                                None => break RETRY_UNSUPPORTED,
                            },
                            Err(_) => break RETRY,
                        }
                    }
                }
                Err(_) => RETRY,
            };
            let gone = json!({"unavailable": true});
            if !answered && (pause == RETRY_UNSUPPORTED || started.elapsed() >= unavailable_after) && last != gone {
                last = gone.clone();
                if !live() || tx.send((key.clone(), gone)).is_err() {
                    return;
                }
            }
            std::thread::sleep(pause);
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("holder page: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_press_that_opens_a_window_carries_its_token() {
        let mut context = Value::Null;
        with_token(&mut context, None);
        assert!(context.is_null(), "no compositor: the press as it was");
        with_token(&mut context, Some("t1".into()));
        assert_eq!(context, json!({"activationToken": "t1"}));
        let mut context = json!({"id": "a"});
        with_token(&mut context, Some("t2".into()));
        assert_eq!(context, json!({"id": "a", "activationToken": "t2"}));
    }

    /// #AOS-1: a device page with no `devices` row, and a page nobody
    /// answers, are states of the window, no page.
    #[test]
    fn a_no_device_or_unavailable_answer_is_no_page() {
        let mut state = State { key: Some("settings:this-device".into()), ..State::default() };
        state.doc = json!({"noDevice": true});
        assert_eq!((state.feed()["ready"].as_bool(), state.feed()["noDevice"].as_bool()), (Some(false), Some(true)));
        state.doc = json!({"unavailable": true});
        assert_eq!((state.feed()["ready"].as_bool(), state.feed()["unavailable"].as_bool()), (Some(false), Some(true)));
        state.doc = json!({"root": {}, "data": {}});
        assert_eq!((state.feed()["ready"].as_bool(), state.feed()["noDevice"].as_bool(), state.feed()["unavailable"].as_bool()), (Some(true), Some(false), Some(false)));
    }

    /// #AOS-1: no daemon on the page's socket: the poll lands
    /// `{unavailable: true}` once, never an endless skeleton.
    #[test]
    fn a_missing_daemon_is_unavailable() {
        let dir = std::env::temp_dir().join(format!("ede-shell-no-daemon-{}", std::process::id()));
        let (tx, rx) = mpsc::channel();
        let current = Arc::new(AtomicU64::new(1));
        let key = "settings:coding-clis".to_string();
        poll(api::bus::socket_for(&dir, &key), key.clone(), current.clone(), 1, tx, Duration::ZERO);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), (key, json!({"unavailable": true})));
        assert!(rx.recv_timeout(RETRY * 2).is_err(), "once");
        current.store(2, Ordering::SeqCst);
    }

    /// #AOS-1: a holder that answers `null` for a page (an app too old for
    /// it, the daemon's keys) is no answer either.
    #[test]
    fn a_null_page_is_unavailable() {
        let dir = std::env::temp_dir().join(format!("ede-shell-null-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("null.bus");
        api::bus::serve(&path, |_, request| match request {
            api::bus::Request::Doc { key, .. } => api::bus::Reply::Doc { generation: 1, key, doc: Value::Null },
            _ => api::bus::Reply::Unsupported,
        })
        .unwrap();
        let (tx, rx) = mpsc::channel();
        let current = Arc::new(AtomicU64::new(1));
        poll(path, "settings:this-device".into(), current.clone(), 1, tx, Duration::ZERO);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap().1, json!({"unavailable": true}));
        current.store(2, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-2939: a service from before the ARC's entry draws its one page
    /// under both new keys and takes its events; its new build is asked for
    /// the new page.
    #[test]
    fn an_older_service_shows_its_page_until_it_is_replaced() {
        use api::bus::{Reply, Request};
        let dir = std::env::temp_dir().join(format!("ede-shell-older-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for key in ["settings:clis", "settings:arc"] {
            let path = dir.join("daemon.bus");
            let new = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (events, heard) = mpsc::channel();
            let (is_new, events) = (new.clone(), std::sync::Mutex::new(events));
            api::bus::serve(&path, move |_, request| {
                let is_new = is_new.load(Ordering::SeqCst);
                match request {
                    // The old build's end closes its connections.
                    Request::Doc { key, .. } if is_new && key == "settings:coding-clis" => panic!("the old build ended"),
                    Request::Doc { key, after } if is_new || key == "settings:coding-clis" => {
                        if after.is_some() {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Reply::Doc { generation: 1, doc: json!({"root": {}, "page": key.clone()}), key }
                    }
                    Request::DocEvent { key, .. } if is_new || key == "settings:coding-clis" => {
                        let _ = events.lock().unwrap().send(key);
                        Reply::Done
                    }
                    Request::DocEvent { key, .. } => Reply::Refused { message: format!("no page {key}") },
                    _ => Reply::Unsupported,
                }
            })
            .unwrap();
            let press = || DocEvent::Action { name: "open".into(), event: "press".into(), component_id: String::new(), context: json!({}), payload: None };
            let (tx, rx) = mpsc::channel();
            let current = Arc::new(AtomicU64::new(1));
            poll(path.clone(), key.into(), current.clone(), 1, tx, Duration::ZERO);
            let (landed, doc) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!((landed.as_str(), doc["page"].as_str()), (key, Some("settings:coding-clis")), "never unavailable first");
            assert_eq!(hand_over(&path, key, press()).unwrap(), Ok(()));
            assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), "settings:coding-clis");
            new.store(true, Ordering::SeqCst);
            let (landed, doc) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!((landed.as_str(), doc["page"].as_str()), (key, Some(key)), "its own page by itself");
            assert_eq!(hand_over(&path, key, press()).unwrap(), Ok(()));
            assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), key);
            current.store(2, Ordering::SeqCst);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_seeded_key_lands_once_per_seq() {
        let mut state = State { key: Some("new".into()), ..State::default() };
        let take = |state: &mut State, doc: Value| -> Vec<String> {
            state.doc = doc;
            let mut data = state.doc["data"].as_object().cloned().unwrap_or_default();
            state.take_seeds(&mut data);
            data.keys().cloned().collect()
        };
        let doc = |seq: u64| json!({"data": {"draft": {"text": "a"}, "other": 1}, "seeds": {"draft": seq}});
        assert_eq!(take(&mut state, doc(1)), ["draft", "other"]);
        assert_eq!(take(&mut state, doc(1)), ["other"], "the echo is dropped");
        assert_eq!(take(&mut state, doc(2)), ["draft", "other"], "a new seed lands");
    }

    #[test]
    fn the_demo_pages_are_the_apps_documents() {
        for key in ["settings:agents", "settings:coding-clis", "settings:clis", "settings:arc", "settings:agent:a1", "settings:account", "settings:voice", "settings:this-device", "settings:ci-runner", "settings:computer-use", "settings:models", "settings:local-ai"] {
            let doc = demo_doc(key);
            assert!(doc["root"]["component"].is_string(), "{key}: a genUI root");
            // #AOS-1: the daemon's pages carry their own data, no pane projection.
            let daemon = api::bus::DAEMON_PAGES.contains(&key);
            assert!(daemon || doc["data"]["pane"].is_object(), "{key}: its projection");
            assert!(doc["data"].is_object(), "{key}: its data");
            assert!(serde_json::from_value::<NestedNode>(doc["root"].clone()).is_ok(), "{key}: a tree the view takes");
        }
        // #EDE-361: the New composer, built from the catalogue by the holder.
        let doc = demo_doc("new");
        assert!(serde_json::from_value::<NestedNode>(doc["root"].clone()).is_ok(), "new: a tree the view takes");
        assert!(doc["data"]["draft"].is_object() && doc["seeds"]["draft"].is_u64(), "new: its draft, seeded");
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
