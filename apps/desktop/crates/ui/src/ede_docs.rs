//! #EDE-359: the holder's pages the shell draws itself ([`api::bus::Request::Doc`]
//! / [`api::bus::Request::DocEvent`]). In eDE the shell's windows show the
//! app's pages with no window of the app: the page runs HEADLESS here (its
//! state, its projection, its writes, the same code the app's window runs)
//! and the shell draws its document.
//!
//! A few pages are shown at once ([`api::bus::DocBoard`], [`PAGES`]): a
//! `doc` for a key not shown opens that page here ([`show`]) and publishes its
//! document `{root, data, go, toast}` ~[`DEBOUNCE`] after each change of the
//! page; `doc-event` hands the shown page an event of its surface.
//!
//! - `root`: the page's genUI tree (the app's own builder, built once);
//! - `data`: its data model now (`{<binding path>: projection}`);
//! - `go`: `{key, seq}`, a page the shell opens next (a row's press, a new
//!   agent; a new `seq` each time);
//! - `toast`: `{title, detail, seq}`, the page's last failed write (the
//!   app's "Couldn't …" toast: the shell shows it);
//! - `dialog`: `{title, message, ok, danger, seq}` or `null`, the page's
//!   open confirm (the app's alert: Delete agent); the shell's AlertDialog
//!   answers it with the action `ede-dialog {seq, ok}`.
//!
//! Keys: `settings:<page>` ([`crate::settings::ede`]); #EDE-360 adds the
//! Assistant's chat (`assistant`, `chat:<root>`) in [`open`]; #EDE-361 the
//! New composer (`new`, [`crate::ede_composer`]); #EDE-363 an issue
//! (`issue:<identifier>`, [`crate::ede_issue`]) and a board (`board:<id>`,
//! [`crate::ede_board`]); #EDE-362 the Chats list (`chats`,
//! [`crate::ede_chats`]) and Needs you (`needs-you`, [`crate::ede_needs_you`]).

use std::{
    rc::Rc,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use api::bus::{DocBoard, DocEvent};
use gpui::{App, AppContext as _, Context, Entity, Global};
use serde_json::{json, Value};

/// How long a change waits for the next before the document is rebuilt.
const DEBOUNCE: Duration = Duration::from_millis(50);

/// How long after the shell's last event a failed write is the page's
/// (its toast goes to the shell, not an app window).
const TOAST_WINDOW: Duration = Duration::from_secs(30);

/// The shown page as the bus hands it out.
pub fn doc_board() -> Arc<DocBoard> {
    static BOARD: OnceLock<Arc<DocBoard>> = OnceLock::new();
    BOARD.get_or_init(Default::default).clone()
}

/// A page asks the shell to open another (`go`).
pub(crate) type Go = Rc<dyn Fn(String, &mut App)>;

/// Something of a page changed: publish again.
pub(crate) type Changed = Rc<dyn Fn(&mut App)>;

/// One page, headless.
pub(crate) trait DocPage {
    /// Its document now: `{root, data}` (the publisher adds `go`, `toast`).
    fn doc(&self, cx: &mut App) -> Value;
    /// An event of its surface; `Err` = why not taken.
    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String>;
}

/// The page of `key`, opened headless (`None` = no such page).
fn open(key: &str, go: Go, changed: Changed, cx: &mut App) -> Option<Box<dyn DocPage>> {
    if let Some(page) = key.strip_prefix("settings:") {
        return crate::settings::ede::open(page, go, changed, cx);
    }
    if crate::ede_chat::is_chat_page(key) {
        return crate::ede_chat::open(key, changed, cx);
    }
    // #EDE-363: an issue and a board (the shell's own windows).
    if crate::ede_issue::is_issue_page(key) {
        return crate::ede_issue::open(key, go, changed, cx);
    }
    if crate::ede_board::is_board_page(key) {
        return crate::ede_board::open(key, go, changed, cx);
    }
    if key == crate::ede_composer::PAGE {
        return crate::ede_composer::open(key, go, changed, cx);
    }
    if key == crate::ede_chats::PAGE {
        return crate::ede_chats::open(key, go, changed, cx);
    }
    if key == crate::ede_needs_you::PAGE {
        return crate::ede_needs_you::open(key, go, changed, cx);
    }
    None
}

/// How many pages the holder keeps at once (the Settings window, a chat or
/// two, the composer, #EDE-363 the issue and board windows open, #EDE-362
/// the Chats list and Needs you); the least recently asked goes first.
const PAGES: usize = 18;

/// One shown page.
struct Shown {
    key: String,
    /// `None` while it takes an event.
    page: Option<Box<dyn DocPage>>,
    go: Value,
    toast: Value,
    /// The open confirm and what its OK runs.
    dialog: Option<(u64, Value, Box<dyn FnOnce(&mut App)>)>,
    /// When the shell last handed the page an event.
    last_event: Option<Instant>,
    asked: Instant,
    pending: bool,
}

pub(crate) struct Publisher {
    board: Arc<DocBoard>,
    pages: Vec<Shown>,
    seq: u64,
}

struct Docs(Entity<Publisher>);

impl Global for Docs {}

fn publisher(cx: &mut App) -> Entity<Publisher> {
    if let Some(docs) = cx.try_global::<Docs>() {
        return docs.0.clone();
    }
    let publisher = cx.new(|_| Publisher { board: doc_board(), pages: Vec::new(), seq: 0 });
    cx.set_global(Docs(publisher.clone()));
    publisher
}

/// The bus's `doc {key}` for a key not on the board: show it now (the
/// least recently asked page goes past [`PAGES`]).
pub(crate) fn show(key: &str, cx: &mut App) {
    let publisher = publisher(cx);
    if let Some(shown) = publisher.read(cx).pages.iter().position(|p| p.key == key) {
        publisher.update(cx, |this, cx| {
            this.pages[shown].asked = Instant::now();
            this.schedule(key, cx);
        });
        return;
    }
    let weak = publisher.downgrade();
    let go: Go = {
        let (weak, key) = (weak.clone(), key.to_string());
        Rc::new(move |to: String, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.seq += 1;
                let seq = this.seq;
                if let Some(shown) = this.pages.iter_mut().find(|p| p.key == key) {
                    shown.go = json!({"key": to, "seq": seq});
                }
                this.schedule(&key, cx);
            });
        })
    };
    let changed: Changed = {
        let key = key.to_string();
        Rc::new(move |cx: &mut App| {
            let _ = weak.update(cx, |this, cx| this.schedule(&key, cx));
        })
    };
    let Some(page) = open(key, go, changed, cx) else {
        // Unknown key (the daemon's pages too): `null`, the wait answers at
        // once; a device page with no `devices` row: `{noDevice: true}`
        // (#AOS-1), never an endless skeleton.
        publisher.read(cx).board.set(key, crate::settings::ede::unopened(key));
        return;
    };
    publisher.update(cx, |this, cx| {
        this.pages.push(Shown { key: key.to_string(), page: Some(page), go: Value::Null, toast: Value::Null, dialog: None, last_event: None, asked: Instant::now(), pending: false });
        while this.pages.len() > PAGES {
            let oldest = this.pages.iter().enumerate().min_by_key(|(_, p)| p.asked).map(|(i, _)| i).unwrap_or(0);
            let gone = this.pages.remove(oldest);
            this.board.remove(&gone.key);
        }
        this.publish(key, cx);
    });
}

/// The page `key` built again (what it was built from changed under it):
/// a shown page, or one the board answered `null` for, is dropped and
/// shown afresh, so the shell's wait takes the new document (or `null`).
pub(crate) fn reopen(key: &str, cx: &mut App) {
    let Some(publisher) = cx.try_global::<Docs>().map(|docs| docs.0.clone()) else { return };
    let boarded = publisher.update(cx, |this, _| {
        this.pages.retain(|p| p.key != key);
        !this.board.wants(key)
    });
    if boarded {
        show(key, cx);
    }
}

/// The bus's `doc-event`: the shown page `key` takes it.
pub(crate) fn event(key: &str, event: DocEvent, cx: &mut App) -> Result<(), String> {
    let publisher = publisher(cx);
    // The page's confirm answered (the shell's AlertDialog).
    if let DocEvent::Action { name, payload, .. } = &event {
        if name == "ede-dialog" {
            let seq = payload.as_ref().and_then(|p| p["seq"].as_u64());
            let ok = payload.as_ref().and_then(|p| p["ok"].as_bool()) == Some(true);
            let run = publisher.update(cx, |this, cx| {
                let shown = this.pages.iter_mut().find(|p| p.key == key)?;
                if shown.dialog.as_ref().is_none_or(|(at, _, _)| Some(*at) != seq) {
                    return None;
                }
                let (_, _, run) = shown.dialog.take()?;
                this.schedule(key, cx);
                ok.then_some(run)
            });
            if let Some(run) = run {
                run(cx);
            }
            return Ok(());
        }
    }
    // The page runs outside the publisher's update (it may publish).
    let page = publisher.update(cx, |this, _| {
        let shown = this.pages.iter_mut().find(|p| p.key == key)?;
        shown.last_event = Some(Instant::now());
        shown.asked = Instant::now();
        shown.page.take()
    });
    let Some(page) = page else { return Err(format!("{key} is not shown")) };
    let taken = page.event(event, cx);
    publisher.update(cx, |this, cx| {
        if let Some(shown) = this.pages.iter_mut().find(|p| p.key == key) {
            shown.page = Some(page);
        }
        this.schedule(key, cx);
    });
    taken
}

/// A failed write's toast: the page's that the shell handed an event most
/// lately, within [`TOAST_WINDOW`] (`true` = taken; else the app's window
/// shows it).
pub(crate) fn toast(title: &str, detail: Option<&str>, cx: &mut App) -> bool {
    let Some(publisher) = cx.try_global::<Docs>().map(|docs| docs.0.clone()) else { return false };
    publisher.update(cx, |this, cx| {
        this.seq += 1;
        let seq = this.seq;
        let Some(shown) = this.pages.iter_mut().filter(|p| p.last_event.is_some_and(|at| at.elapsed() <= TOAST_WINDOW)).max_by_key(|p| p.last_event) else {
            return false;
        };
        shown.toast = json!({"title": title, "detail": detail.unwrap_or_default(), "seq": seq});
        let key = shown.key.clone();
        this.schedule(&key, cx);
        true
    })
}

/// The page `key` was left for the one it was opened from: a write that
/// fails from now on is that one's to say.
pub(crate) fn left(key: &str, cx: &mut App) {
    let Some(publisher) = cx.try_global::<Docs>().map(|docs| docs.0.clone()) else { return };
    publisher.update(cx, |this, _| {
        if let Some(shown) = this.pages.iter_mut().find(|p| p.key == key) {
            shown.last_event = None;
        }
    });
}

/// A page's confirm (the app's alert, headless): the shell asks it; `ok`
/// runs on its OK. The page the shell handed an event most lately asks it
/// (`false`: no such page, the caller's window shows it).
pub(crate) fn confirm(title: &str, message: &str, ok_label: &str, danger: bool, ok: Box<dyn FnOnce(&mut App)>, cx: &mut App) -> bool {
    let Some(publisher) = cx.try_global::<Docs>().map(|docs| docs.0.clone()) else { return false };
    publisher.update(cx, move |this, cx| {
        this.seq += 1;
        let seq = this.seq;
        let Some(shown) = this.pages.iter_mut().filter(|p| p.last_event.is_some_and(|at| at.elapsed() <= TOAST_WINDOW)).max_by_key(|p| p.last_event) else {
            return false;
        };
        let spec = json!({"seq": seq, "title": title, "message": message, "ok": ok_label, "danger": danger});
        shown.dialog = Some((seq, spec, ok));
        let key = shown.key.clone();
        this.schedule(&key, cx);
        true
    })
}

impl Publisher {
    fn schedule(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(shown) = self.pages.iter_mut().find(|p| p.key == key) else { return };
        if std::mem::replace(&mut shown.pending, true) {
            return;
        }
        let key = key.to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(shown) = this.pages.iter_mut().find(|p| p.key == key) {
                    shown.pending = false;
                }
                this.publish(&key, cx);
            });
        })
        .detach();
    }

    fn publish(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(i) = self.pages.iter().position(|p| p.key == key) else { return };
        let Some(page) = self.pages[i].page.take() else { return };
        let mut doc = page.doc(cx);
        // The page may have gone meanwhile (it cannot: `doc` only reads).
        let shown = &mut self.pages[i];
        shown.page = Some(page);
        if let Some(doc) = doc.as_object_mut() {
            doc.insert("go".into(), shown.go.clone());
            doc.insert("toast".into(), shown.toast.clone());
            doc.insert("dialog".into(), shown.dialog.as_ref().map(|(_, spec, _)| spec.clone()).unwrap_or(Value::Null));
        }
        self.board.set(key, doc);
    }
}

/// eDE mode: a page of the app drawn by the shell. The pages of the app's
/// settings ([`crate::settings::ede`]) are panes on an
/// [`eui_gpui::binding::Binding`]; this turns the bus's event into the
/// binding's.
pub(crate) fn action_event(surface_id: &str, event: DocEvent) -> Result<eui_gpui::host::ActionEvent, eui_gpui::host::InputEvent> {
    match event {
        DocEvent::Action { name, event, component_id, context, payload } => Ok(eui_gpui::host::ActionEvent { surface_id: surface_id.to_string(), event, name, component_id, context, payload, user_message: None }),
        DocEvent::Input { name, component_id, path, value, revision, commit } => Err(eui_gpui::host::InputEvent {
            surface_id: surface_id.to_string(),
            component_id,
            name,
            path,
            value,
            revision,
            kind: if commit { eui_gpui::host::InputKind::Commit } else { eui_gpui::host::InputKind::Change },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_event_is_the_bindings() {
        let action = DocEvent::Action { name: "lead".into(), event: "change".into(), component_id: "lead".into(), context: json!({"key": "a"}), payload: Some(json!({"value": "u1"})) };
        let event = action_event("settings-agents-index", action).unwrap();
        assert_eq!((event.name.as_str(), event.payload, event.context), ("lead", Some(json!({"value": "u1"})), json!({"key": "a"})));
        let input = DocEvent::Input { name: "path".into(), component_id: "p".into(), path: None, value: json!("x"), revision: 3, commit: true };
        let event = action_event("s", input).unwrap_err();
        assert_eq!((event.kind, event.revision), (eui_gpui::host::InputKind::Commit, 3));
    }
}
