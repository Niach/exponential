//! #AOS-1: the daemon's own Settings pages. The shell asks for
//! [`api::bus::DAEMON_PAGES`] on the daemon's socket
//! ([`api::bus::daemon_socket_path`]) with the protocol it asks the app for
//! its pages ([`api::bus::Request::Doc`] / [`api::bus::Request::DocEvent`]),
//! so they work with no app and no Exponential account: the agents found on
//! this computer ([`clis`]), Computer use ([`computer_use`]), Models
//! ([`models`]) and Local AI ([`local_ai`]).
//!
//! A document is `{surfaceId, root, data, go, toast, dialog}` like the app's
//! (`ui::ede_docs`): `root` = a genUI tree of catalogue components, `data` =
//! what it binds, `go` = the page it opens, `toast` = the last failed write. Gpui-free: each page
//! reads its files when built and writes them on an event.

pub mod clis;
pub mod computer_use;
pub mod local_ai;
pub mod models;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use api::bus::{DocBoard, DocEvent, Peer, Reply, Request};
use runner_core::backends::Kinds;
use serde_json::{json, Value};

/// One page of the daemon.
pub trait Page: Send {
    /// Its surface id (the document's `surfaceId`).
    fn surface(&self) -> &'static str;
    /// Its document now: `(root, data)`.
    fn build(&mut self, shared: &Shared) -> (Value, Value);
    /// An event of its surface; `Err` = the write that failed, as a toast's
    /// detail.
    fn event(&mut self, event: DocEvent, shared: &Shared) -> Result<(), String>;
    /// #AOS-2: an action that failed off the host loop (a sign-in, a
    /// pairing), raised once as a toast `(title, detail)`.
    fn toast(&mut self) -> Option<(String, String)> {
        None
    }
    /// The page this one opens (`settings:…`), raised once.
    fn go(&mut self) -> Option<String> {
        None
    }
    /// The confirm the page asks for (`{seq, title, message, ok, danger}`,
    /// the window's AlertDialog; answered by [`DIALOG_EVENT`]).
    fn dialog(&self) -> Value {
        Value::Null
    }
    /// Nobody looks at the page.
    fn unseen(&mut self) {}
}

/// The answer to [`Page::dialog`]: `{ok, seq}`.
pub const DIALOG_EVENT: &str = "ede-dialog";

/// #AOS-2: an ARC's pairing, as the page shows it.
pub enum ArcStep {
    /// The code to show (a link the ARC scans).
    Code(String),
    /// A phone scanned it; its grant follows.
    Scanned(String),
    /// Ask whether the ARC shows the same `code`; `answer` sends the reply.
    Compare { code: String, answer: Box<dyn FnOnce(bool) + Send> },
}

/// #ARC-44: the phone that scanned signs this computer in to Exponential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneSignIn {
    /// It doesn't (or did).
    None,
    /// The person confirms it there.
    Confirm,
}

/// #AOS-2: pairing an ARC, which the cli brings (the runner has no ARC
/// backend): the Agent page pairs through it, and the tray on arcOS opens
/// that page instead of pairing itself.
pub trait ArcPairing: Send + Sync {
    /// The paired ARC's name, if one is.
    fn paired(&self, dir: &Path) -> Option<String>;
    /// Pairs a new one (blocking) until it is paired or `stop` says so;
    /// `Ok` = its name.
    fn pair(&self, dir: &Path, stop: std::sync::mpsc::Receiver<()>, on_step: &mut dyn FnMut(ArcStep)) -> Result<String, String>;
    /// A paired ARC's page (nested genUI nodes; none = nothing to show); their
    /// events are named `arc:…` and go to [`Self::press`].
    fn page(&self, _dir: &Path) -> Vec<Value> {
        Vec::new()
    }
    /// `Some` = the press leads on: `pair`, or a view of the page (`""` = the
    /// list).
    fn press(&self, _dir: &Path, _name: &str, _context: &Value) -> Option<String> {
        None
    }
    /// Nobody looks at it any more.
    fn leave(&self) {}
    /// Whether the phone signs this computer in right now.
    fn phone_sign_in(&self, _dir: &Path) -> PhoneSignIn {
        PhoneSignIn::None
    }
}

static ARC_PAIRING: std::sync::OnceLock<Arc<dyn ArcPairing>> = std::sync::OnceLock::new();

/// Set once by the cli before the daemon starts.
pub fn set_arc_pairing(pairing: Arc<dyn ArcPairing>) {
    let _ = ARC_PAIRING.set(pairing);
}

pub(crate) fn arc_pairing() -> Option<Arc<dyn ArcPairing>> {
    ARC_PAIRING.get().cloned()
}

/// What the host knows that a page reads: the machine's last device doctor
/// (its displays and agent space), refreshed by the host's usage pass.
#[derive(Default)]
pub struct Shared {
    pub doctor: Mutex<Option<coding::device_doctor::DeviceDoctor>>,
}

/// The first `seq`: above every one an earlier daemon gave out, so a shell
/// that outlived it takes the next toast and `go`.
fn started() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The shell asks again right after each answer: silent this long, the page
/// is closed.
const GONE: std::time::Duration = std::time::Duration::from_secs(api::bus::DOC_WAIT.as_secs() + 5);

struct Shown {
    page: Box<dyn Page>,
    asked: std::time::Instant,
    go: Value,
    toast: Value,
}

/// The daemon's pages and the board the shell long-polls.
pub struct Pages {
    dir: PathBuf,
    kinds: Kinds,
    board: DocBoard,
    shown: Mutex<HashMap<String, Shown>>,
    seq: Mutex<u64>,
    pub shared: Arc<Shared>,
}

impl Pages {
    /// `kinds` = the host's: a sign-in registers its backend under them.
    pub fn new(dir: &Path, kinds: Kinds) -> Arc<Pages> {
        Arc::new(Pages { dir: dir.to_path_buf(), kinds, board: DocBoard::default(), shown: Mutex::default(), seq: Mutex::new(started()), shared: Arc::default() })
    }

    /// Answers the daemon's socket (unix; the shell is Linux-only).
    pub fn serve(self: &Arc<Self>) -> std::io::Result<()> {
        let pages = Arc::clone(self);
        api::bus::serve(&api::bus::daemon_socket_path(&self.dir), move |peer, request| pages.handle(peer, request))
    }

    fn open(&self, key: &str) -> Option<Box<dyn Page>> {
        match key {
            clis::KEY | clis::SETTINGS_KEY | clis::ARC_KEY => Some(Box::new(clis::Clis::new(&self.dir).showing(key).with_kinds(self.kinds.clone()))),
            computer_use::KEY => Some(Box::new(computer_use::ComputerUse::new(&self.dir))),
            local_ai::KEY => Some(Box::new(local_ai::LocalAi::new(&self.dir))),
            models::KEY => Some(Box::new(models::Models::new(&self.dir))),
            _ => None,
        }
    }

    fn publish(&self, key: &str, shown: &mut Shown) {
        if let Some((title, detail)) = shown.page.toast() {
            shown.toast = json!({"title": title, "detail": detail, "seq": self.next_seq()});
        }
        if let Some(go) = shown.page.go() {
            shown.go = json!({"key": go, "seq": self.next_seq()});
        }
        let (root, data) = shown.page.build(&self.shared);
        let doc = json!({"surfaceId": shown.page.surface(), "root": root, "data": data, "go": shown.go, "toast": shown.toast, "dialog": shown.page.dialog()});
        self.board.set(key, doc);
    }

    fn next_seq(&self) -> u64 {
        let mut seq = self.seq.lock().expect("seq");
        *seq += 1;
        *seq
    }

    /// The pages shown, built again (their files may have moved): the
    /// board only wakes the shell when a document changed.
    pub fn refresh(&self) {
        let Ok(mut shown) = self.shown.lock() else { return };
        for (key, page) in shown.iter_mut() {
            if page.asked.elapsed() > GONE {
                page.page.unseen();
                continue;
            }
            self.publish(key, page);
        }
    }

    /// One request of the socket.
    pub fn handle(&self, _peer: &Peer, request: Request) -> Reply {
        match request {
            Request::Doc { key, after } => {
                if !self.show(&key) {
                    return Reply::Unsupported;
                }
                let (generation, doc) = self.board.wait(&key, after, api::bus::DOC_WAIT);
                Reply::Doc { generation, key, doc }
            }
            Request::DocEvent { key, event } => match self.event(&key, event) {
                true => Reply::Done,
                false => Reply::Refused { message: format!("no page {key}") },
            },
            _ => Reply::Unsupported,
        }
    }

    /// `key` on the board (opened when it was not); `false` = no such page.
    fn show(&self, key: &str) -> bool {
        let Ok(mut shown) = self.shown.lock() else { return false };
        if let Some(page) = shown.get_mut(key) {
            // Opened again: not what it was when it closed.
            if page.asked.elapsed() > GONE {
                self.publish(key, page);
            }
            page.asked = std::time::Instant::now();
            return true;
        }
        let Some(page) = self.open(key) else { return false };
        let mut page = Shown { page, asked: std::time::Instant::now(), go: Value::Null, toast: Value::Null };
        self.publish(key, &mut page);
        shown.insert(key.to_string(), page);
        true
    }

    fn event(&self, key: &str, event: DocEvent) -> bool {
        if !self.show(key) {
            return false;
        }
        let Ok(mut shown) = self.shown.lock() else { return false };
        let Some(page) = shown.get_mut(key) else { return false };
        if let Err(detail) = page.page.event(event, &self.shared) {
            log::warn!("pages: {key}: {detail}");
            page.toast = json!({"title": "Couldn't save the change", "detail": detail, "seq": self.next_seq()});
        }
        self.publish(key, page);
        true
    }
}

/// The demo page `key` for the shell's goldens (`ede-shell/src/demo/
/// holder-docs.json`): a machine with Claude Code signed in (its own login,
/// linked) and Codex installed with none, Computer use on.
pub fn demo_doc(key: &str) -> Value {
    let dir = std::env::temp_dir().join(format!("runner-pages-demo-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    eagent::accounts::profiles::set_test_cli_homes(Some(&dir.join("cli")));
    let store = coding::agent_profiles::store(&dir);
    let _ = eagent::accounts::profiles::link_found(store.dir(), coding::CodingAgent::Claude, Some("alex@example.com"), "now");
    let _ = edit_settings(&dir, |settings| {
        settings.computer_use = true;
    });
    let shared = Shared::default();
    let mut page: Box<dyn Page> = match key {
        clis::KEY | clis::SETTINGS_KEY | clis::ARC_KEY => Box::new(clis::Clis::new(&dir).showing(key).with_installed(vec![true, true]).with_pairing(Arc::new(DemoArc))),
        computer_use::KEY => Box::new(computer_use::ComputerUse::new(&dir)),
        local_ai::KEY => Box::new(local_ai::LocalAi::demo(&dir)),
        models::KEY => {
            let jobs = models::demo_jobs();
            for job in domain::model_jobs::ModelJob::ALL {
                if let Some(pick) = jobs.get(job) {
                    let _ = coding::model_jobs::set(&dir, job, pick.clone());
                }
            }
            Box::new(models::Models::demo(&dir))
        }
        _ => return Value::Null,
    };
    let (root, data) = page.build(&shared);
    eagent::accounts::profiles::set_test_cli_homes(None);
    let _ = std::fs::remove_dir_all(&dir);
    json!({"surfaceId": page.surface(), "root": root, "data": data, "go": null, "toast": null, "dialog": null})
}

/// The demo's ARC: none paired yet.
struct DemoArc;

impl ArcPairing for DemoArc {
    fn paired(&self, _dir: &Path) -> Option<String> {
        None
    }

    fn pair(&self, _dir: &Path, _stop: std::sync::mpsc::Receiver<()>, _on_step: &mut dyn FnMut(ArcStep)) -> Result<String, String> {
        Err("demo".into())
    }
}

/// A Select's or a Switch's picked value in an action's payload.
pub(crate) fn picked(event: &DocEvent) -> Option<(&str, &Value, &Value)> {
    match event {
        DocEvent::Action { name, context, payload, .. } => {
            let value = payload.as_ref().and_then(|payload| payload.get("value").or_else(|| payload.get("checked")))?;
            Some((name.as_str(), context, value))
        }
        DocEvent::Input { .. } => None,
    }
}

/// `[{label, value}]` of a choice list.
pub(crate) fn options(choices: &[(&str, &str)]) -> Value {
    Value::Array(choices.iter().map(|(label, value)| json!({"label": label, "value": value})).collect())
}

/// The machine's coding settings: read, changed, saved.
pub(crate) fn edit_settings(dir: &Path, change: impl FnOnce(&mut coding::Settings)) -> Result<(), String> {
    let path = coding::Settings::default_path(dir);
    let base = coding::Settings::load(&path);
    let mut settings = base.clone();
    change(&mut settings);
    // Only the field changed: the app's or the CLI's write in between stays.
    settings.save_changes(&base, &path).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-pages-{tag}-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn doc(pages: &Pages, key: &str) -> Value {
        match pages.handle(&Peer { pid: 0, uid: 0 }, Request::Doc { key: key.into(), after: None }) {
            Reply::Doc { doc, .. } => doc,
            other => panic!("{other:?}"),
        }
    }

    fn act(pages: &Pages, key: &str, name: &str, context: Value, value: Value) {
        let event = DocEvent::Action { name: name.into(), event: "change".into(), component_id: String::new(), context, payload: Some(json!({"value": value})) };
        assert_eq!(pages.handle(&Peer { pid: 0, uid: 0 }, Request::DocEvent { key: key.into(), event }), Reply::Done);
    }

    #[test]
    fn only_the_daemons_pages_are_answered() {
        let dir = temp("keys");
        let pages = Pages::new(&dir, Kinds::default());
        assert_eq!(pages.handle(&Peer { pid: 0, uid: 0 }, Request::Doc { key: "settings:agents".into(), after: None }), Reply::Unsupported);
        for key in api::bus::DAEMON_PAGES {
            assert!(doc(&pages, key)["root"].is_object(), "{key}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pick is written to the machine's settings.json and the page shows it.
    #[test]
    fn a_pick_is_saved_and_shown() {
        let dir = temp("pick");
        let pages = Pages::new(&dir, Kinds::default());
        act(&pages, clis::KEY, "pick", json!({"field": "codexEffort"}), json!("high"));
        assert_eq!(coding::Settings::load(&coding::Settings::default_path(&dir)).codex_effort, "high");
        assert_eq!(doc(&pages, clis::KEY)["data"]["codex"]["effort"], "high");
        act(&pages, computer_use::KEY, "computerUse", json!({}), json!(true));
        assert!(coding::Settings::load(&coding::Settings::default_path(&dir)).computer_use);
        assert_eq!(doc(&pages, computer_use::KEY)["data"]["on"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only a Work screen the page offers is saved: with no screen known,
    /// Auto alone.
    #[test]
    fn a_work_screen_not_offered_is_dropped() {
        let dir = temp("screen");
        let pages = Pages::new(&dir, Kinds::default());
        let offered = doc(&pages, computer_use::KEY)["data"]["screens"].clone();
        assert_eq!(offered.as_array().map(Vec::len), Some(1), "Auto alone: {offered}");
        act(&pages, computer_use::KEY, "workScreen", json!({}), json!("id:forged"));
        assert_eq!(coding::Settings::load(&coding::Settings::default_path(&dir)).computer_use_display_id, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
