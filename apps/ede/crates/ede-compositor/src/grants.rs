//! #EDE-327 piece B: the compositor's side of the grants service
//! (`exponential-grants`, root's, socket-activated). The person's answers
//! are kept per app identity for the app's lifetime; a Stop is a hold on one
//! chat's root for this login. The compositor only ever asks the service and
//! keeps what it answered ([`Cache`]); it never reads the store itself (the
//! files are root's alone).
//!
//! Nothing on the start path waits for the service: requests go to a
//! worker thread ([`Client`]), answers come back to the event loop, and
//! until the first `entries` answer arrives every check answers as if the
//! app had never been asked ([`Cache::loaded`]). The eager `entries` call
//! waits for DRM master and an active login and is made again at every
//! activation until one answer came ([`Loader`]).

use std::collections::{HashMap, HashSet};

use ede_grants::{
    holds::{Hold, Scope},
    store::Entry,
    wire::{Reply, Request},
    App, Root, State,
};
use ede_protocol::{HoldReason, Permission};

use crate::consent::Examined;

/// The service's name for `permission` (the same wire names).
pub fn to_grants(permission: Permission) -> ede_grants::Permission {
    match permission {
        Permission::ComputerUse => ede_grants::Permission::ComputerUse,
        Permission::ScreenMemoryRead => ede_grants::Permission::ScreenMemoryRead,
        Permission::VoiceScreenRead => ede_grants::Permission::VoiceScreenRead,
    }
}

/// The app identity of a process the compositor examined: the signed app,
/// the signed CLI's daemon, or an unsigned program by its executable's
/// SHA-256. An injected process has none: it is never granted anything.
pub fn app_of(examined: &Examined, hash: &[u8; 32]) -> Option<App> {
    match examined {
        Examined::SignedApp => App::new(App::APP).ok(),
        Examined::SignedDaemon(_) => App::new(App::CLI).ok(),
        Examined::Clean { .. } => {
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            App::new(&format!("sha256:{hex}")).ok()
        }
        Examined::Injected(_) => None,
    }
}

/// What the service last answered: every entry of the person's, and the
/// holds of this login.
#[derive(Debug, Default)]
pub struct Cache {
    entries: HashMap<(App, ede_grants::Permission), State>,
    holds: HashSet<(Root, ede_grants::Permission)>,
    /// An `entries` answer came this login.
    pub loaded: bool,
}

/// Whether the person should be asked, before anything is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Granted for the app's lifetime: no prompt.
    No,
    /// Never asked, or withdrawn in Settings: ask.
    Yes,
    /// The person said no when asked: refused without a prompt until they
    /// switch it on in Settings.
    Refused,
}

impl Cache {
    /// The service's `entries` answer.
    pub fn entries(&mut self, entries: Vec<Entry>) {
        self.entries = entries.into_iter().map(|e| ((e.app, e.permission), e.state)).collect();
        self.loaded = true;
    }

    /// The service's `holds` answer.
    pub fn holds(&mut self, holds: Vec<Hold>) {
        self.holds = holds.into_iter().map(|h| match h.scope {
            Scope::Root(root) => (root, h.permission),
        }).collect();
    }

    /// A change the service accepted, kept at once (the next `entries`
    /// answer says the same).
    pub fn set(&mut self, app: &App, permission: Permission, state: State) {
        self.entries.insert((app.clone(), to_grants(permission)), state);
    }

    pub fn hold(&mut self, root: &Root, permission: Permission, held: bool) {
        let key = (root.clone(), to_grants(permission));
        if held {
            self.holds.insert(key);
        } else {
            self.holds.remove(&key);
        }
    }

    pub fn state(&self, app: &App, permission: Permission) -> Option<State> {
        self.entries.get(&(app.clone(), to_grants(permission))).copied()
    }

    pub fn held(&self, root: &Root, permission: Permission) -> bool {
        self.holds.contains(&(root.clone(), to_grants(permission)))
    }

    /// Whether to ask the person for `permission` for `app`.
    pub fn ask(&self, app: &App, permission: Permission) -> Ask {
        match self.state(app, permission) {
            Some(State::Granted) => Ask::No,
            Some(State::Denied) => Ask::Refused,
            Some(State::Withdrawn) | None => Ask::Yes,
        }
    }

    /// Whether `app` may use `permission` for the chat with root `root`
    /// now: the person's answer for the app, then this login's Stop on that
    /// root. (Locked, space-only and an unpinned root are the caller's,
    /// before this.)
    pub fn verdict(&self, app: Option<&App>, root: &Root, permission: Permission) -> HoldReason {
        let Some(app) = app else { return HoldReason::NotAllowed };
        match self.state(app, permission) {
            Some(State::Granted) if self.held(root, permission) => HoldReason::TakenBack,
            Some(State::Granted) => HoldReason::Allowed,
            Some(State::Withdrawn) => HoldReason::Withdrawn,
            Some(State::Denied) | None => HoldReason::NotAllowed,
        }
    }
}

/// When the eager `entries` call is made: once the compositor holds DRM
/// master and logind calls the login active, and again at every activation
/// (a VT switch back included) until one answer came.
#[derive(Debug, Default)]
pub struct Loader {
    asked: bool,
}

impl Loader {
    /// Called at the start and at every activation: true = ask now.
    pub fn activated(&mut self, master: bool, active: bool, loaded: bool) -> bool {
        if loaded || !master || !active || self.asked {
            return false;
        }
        self.asked = true;
        true
    }

    /// The call failed (the service is not there yet, or refused): the next
    /// activation asks again.
    pub fn failed(&mut self) {
        self.asked = false;
    }
}

/// One request's line.
pub fn line(request: &Request) -> String {
    let mut line = serde_json::to_string(request).unwrap_or_default();
    line.push('\n');
    line
}

/// The service's reply line.
pub fn reply(line: &str) -> Result<Reply, String> {
    let reply: Reply = serde_json::from_str(line.trim_end()).map_err(|_| "the grants service answered something else".to_string())?;
    if reply.ok {
        Ok(reply)
    } else {
        Err(reply.error.unwrap_or_else(|| "the grants service refused".into()))
    }
}

/// One request to the service, one connection: connect, write the line,
/// read the one reply. Blocking: only ever on [`Client`]'s thread.
#[cfg(target_os = "linux")]
pub fn ask_service(path: &str, request: &Request) -> Result<Reply, String> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::UnixStream;
    let timeout = Some(std::time::Duration::from_secs(5));
    let mut stream = UnixStream::connect(path).map_err(|e| format!("the grants service: {e}"))?;
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    stream.write_all(line(request).as_bytes()).map_err(|e| format!("the grants service: {e}"))?;
    // A reply is never longer than every entry and hold at their caps.
    let mut answer = String::new();
    BufReader::new(stream.take(1 << 20)).read_line(&mut answer).map_err(|e| format!("the grants service: {e}"))?;
    reply(&answer)
}

/// The worker that talks to the service: requests in order, each answer
/// handed to `done` (which posts it to the event loop). Never blocks the
/// caller.
pub struct Client {
    tx: std::sync::mpsc::Sender<Request>,
}

impl Client {
    pub fn spawn(ask: impl Fn(&Request) -> Result<Reply, String> + Send + 'static, done: impl Fn(Request, Result<Reply, String>) + Send + 'static) -> std::io::Result<Client> {
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        std::thread::Builder::new().name("grants".into()).spawn(move || {
            for request in rx {
                let answer = ask(&request);
                done(request, answer);
            }
        })?;
        Ok(Client { tx })
    }

    pub fn send(&self, request: Request) {
        if self.tx.send(request).is_err() {
            tracing::warn!("the grants worker is gone");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> App {
        App::new(id).unwrap()
    }

    fn entry(id: &str, permission: ede_grants::Permission, state: State) -> Entry {
        Entry { app: app(id), permission, state, key: None, floor: None, at: 1 }
    }

    #[test]
    fn an_app_is_who_the_compositor_examined_never_who_it_says() {
        let hash = [0xab; 32];
        assert_eq!(app_of(&Examined::SignedApp, &hash), Some(app(App::APP)));
        assert_eq!(app_of(&Examined::Clean { unit: None }, &hash).unwrap().as_str(), format!("sha256:{}", "ab".repeat(32)));
        assert_eq!(app_of(&Examined::Injected("LD_PRELOAD".into()), &hash), None, "an injected process is nobody");
    }

    #[test]
    fn granted_once_is_never_asked_again_and_a_stop_holds_one_chat() {
        let mut cache = Cache::default();
        let cli = app(App::CLI);
        let (a, b) = (Root::new("chat-a").unwrap(), Root::new("chat-b").unwrap());
        assert_eq!(cache.ask(&cli, Permission::ComputerUse), Ask::Yes, "never asked");
        assert_eq!(cache.verdict(Some(&cli), &a, Permission::ComputerUse), HoldReason::NotAllowed);
        cache.entries(vec![entry(App::CLI, ede_grants::Permission::ComputerUse, State::Granted), entry(App::APP, ede_grants::Permission::ComputerUse, State::Denied)]);
        assert!(cache.loaded);
        assert_eq!(cache.ask(&cli, Permission::ComputerUse), Ask::No, "#EDE-327: once per app");
        assert_eq!(cache.ask(&app(App::APP), Permission::ComputerUse), Ask::Refused);
        assert_eq!(cache.ask(&cli, Permission::ScreenMemoryRead), Ask::Yes, "per permission");
        assert_eq!(cache.verdict(Some(&cli), &a, Permission::ComputerUse), HoldReason::Allowed);
        // Stop on chat a: chat b still has the screen (Danny's option b).
        cache.hold(&a, Permission::ComputerUse, true);
        assert_eq!(cache.verdict(Some(&cli), &a, Permission::ComputerUse), HoldReason::TakenBack);
        assert_eq!(cache.verdict(Some(&cli), &b, Permission::ComputerUse), HoldReason::Allowed);
        cache.hold(&a, Permission::ComputerUse, false);
        assert_eq!(cache.verdict(Some(&cli), &a, Permission::ComputerUse), HoldReason::Allowed);
        cache.set(&cli, Permission::ComputerUse, State::Withdrawn);
        assert_eq!(cache.verdict(Some(&cli), &a, Permission::ComputerUse), HoldReason::Withdrawn);
        assert_eq!(cache.ask(&cli, Permission::ComputerUse), Ask::Yes, "withdrawn = asked again");
        assert_eq!(cache.verdict(None, &a, Permission::ComputerUse), HoldReason::NotAllowed);
        cache.holds(vec![Hold { scope: Scope::Root(b.clone()), permission: ede_grants::Permission::VoiceScreenRead, at: 1 }]);
        assert!(cache.held(&b, Permission::VoiceScreenRead) && !cache.held(&a, Permission::ComputerUse));
    }

    #[test]
    fn the_eager_entries_call_waits_for_master_and_an_active_login() {
        let mut loader = Loader::default();
        assert!(!loader.activated(false, true, false), "no DRM master yet");
        assert!(!loader.activated(true, false, false), "not the active login");
        assert!(loader.activated(true, true, false));
        assert!(!loader.activated(true, true, false), "asked once while it runs");
        loader.failed();
        assert!(loader.activated(true, true, false), "the next activation asks again");
        assert!(!loader.activated(true, true, true), "never again once loaded");
    }

    #[test]
    fn requests_and_replies_are_the_services_lines() {
        let request = Request::Hold { scope: Scope::Root(Root::new("chat-a").unwrap()), permission: ede_grants::Permission::ComputerUse };
        assert_eq!(line(&request), "{\"op\":\"hold\",\"scope\":{\"root\":\"chat-a\"},\"permission\":\"computerUse\"}\n");
        assert!(reply("{\"ok\":true}\n").is_ok());
        assert_eq!(reply("{\"ok\":false,\"error\":\"not your compositor\"}").unwrap_err(), "not your compositor");
        assert!(reply("garbage").is_err());
    }

    #[test]
    fn the_client_never_blocks_its_caller() {
        let (tx, rx) = std::sync::mpsc::channel();
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let held = gate.clone();
        let client = Client::spawn(
            move |_| {
                held.wait();
                Ok(Reply { ok: true, error: None, holds: None, entries: Some(vec![]) })
            },
            move |request, answer| tx.send((request, answer.is_ok())).unwrap(),
        )
        .unwrap();
        client.send(Request::Entries {});
        assert!(rx.try_recv().is_err(), "send returned before the service answered");
        gate.wait();
        assert_eq!(rx.recv().unwrap(), (Request::Entries {}, true));
    }
}
