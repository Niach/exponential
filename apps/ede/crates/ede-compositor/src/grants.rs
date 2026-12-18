//! #EDE-327 piece B: the compositor's side of the grants service
//! (`exponential-grants`, root's, socket-activated). The person's answers
//! are kept per app identity for the app's lifetime; a Stop is a hold on one
//! chat's root for this login. The compositor only ever asks the service and
//! keeps what it answered ([`Cache`]); it never reads the store itself (the
//! files are root's alone).
//!
//! Nothing on the start path waits for the service: requests go to a
//! worker thread ([`Client`]), answers come back to the event loop, and
//! until both the first `entries` and the first `holds` answer arrived
//! every check refuses ([`Cache::loaded`]): nothing is granted, and no
//! Stop is forgotten, on a read that failed. The eager `entries` call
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

/// #EDE-327 (piece B, M5): the CLI on one server and account, as its
/// daemon reported them in its hello: the app id the person's answer is
/// kept for, and the host the prompt and Settings name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct On {
    pub app: App,
    pub host: String,
    /// The address the server answered for the daemon's token at its
    /// start, as the daemon reports it (its own word; never part of the
    /// identity). None = the server did not answer.
    pub email: Option<String>,
}

/// The default server: its grant is named "Exponential" alone.
pub const DEFAULT_HOST: &str = "app.exponential.at";

/// What [`On`] the daemon's report binds it to. `None` = a CLI that does
/// not say (older than M5): it needs an update.
pub fn bound(said: &ede_protocol::RunsOn) -> Result<On, crate::signed::CliRefused> {
    use crate::signed::{CliRefused, Refusal};
    use sha2::{Digest, Sha256};
    let (Some(server), Some(account)) = (said.server.as_deref(), said.account.as_deref()) else {
        return Err(CliRefused::new(Refusal::NeedsUpdate, "it did not say which server and account it uses"));
    };
    // The host as the person reads it: with `http://` when the daemon
    // talks to it without TLS (never the default's bare name then).
    let trimmed = server.strip_suffix('/').unwrap_or(server);
    let host = match (trimmed.strip_prefix("https://"), trimmed.strip_prefix("http://")) {
        (Some(host), _) => host.to_string(),
        (None, Some(host)) => format!("http://{host}"),
        (None, None) => String::new(),
    };
    if !ede_grants::valid_host(&host) || account.is_empty() || account.len() > 512 {
        return Err(CliRefused::new(Refusal::NotDefaults, "it runs on a server that is no host's"));
    }
    // The server as it said it but for a trailing slash (the scheme too:
    // plain http is another server) and the account, each ended by a NUL.
    let digest = Sha256::new().chain_update(b"exponential-cli\0").chain_update(trimmed.as_bytes()).chain_update(b"\0").chain_update(account.as_bytes()).finalize();
    let binding: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    let app = App::cli(&binding).map_err(|e| CliRefused::new(Refusal::NotDefaults, e))?;
    let email = said.email.clone().filter(|e| ede_grants::valid_email(e));
    Ok(On { app, host, email })
}

/// `screen-permissions.json`'s `prompt.<key>`.
pub fn prompt_line(key: &str) -> String {
    static PROMPT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let prompt = PROMPT.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/ede/fixtures/screen-permissions.json")).expect("screen-permissions.json");
        v["prompt"].clone()
    });
    prompt[key].as_str().unwrap_or_default().to_string()
}

/// The app's name where the prompt or a Settings row names it: the
/// default server's is "Exponential"; another's names its host
/// (`screen-permissions.json` `prompt.appWithHost`).
pub fn app_name(host: Option<&str>) -> String {
    match host {
        Some(host) if host != DEFAULT_HOST => {
            static WITH_HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            let with_host = WITH_HOST.get_or_init(|| {
                let v: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/ede/fixtures/screen-permissions.json")).expect("screen-permissions.json");
                v["prompt"]["appWithHost"].as_str().unwrap_or("Exponential, connected to {host}").to_string()
            });
            with_host.replace("{host}", host)
        }
        _ => "Exponential".to_string(),
    }
}

/// The app identity of a process the compositor examined, as the grants
/// service keeps it: the signed CLI's daemon, on the server and account it
/// reported ([`On`], M5). The desktop app is let in by
/// its examination alone and holds no grant on eDE (M6). A program
/// not signed by Exponential (developer builds) has none: its Allow stays
/// its service's or its process's for this login (route D: the same file
/// started by hand, preloaded or traced is asked again), so nothing of it is
/// kept for a lifetime. An injected process is nobody.
pub fn app_of(examined: &Examined, on: Option<&On>) -> Option<App> {
    match examined {
        Examined::SignedDaemon(_) => on.map(|on| on.app.clone()),
        Examined::SignedApp | Examined::Clean { .. } | Examined::Injected(_) | Examined::Unproven(_) => None,
    }
}

/// What the service last answered: every entry of the person's, and the
/// holds of this login.
#[derive(Debug, Default)]
pub struct Cache {
    entries: HashMap<(App, ede_grants::Permission), State>,
    /// Per app, the host and address it was asked under (Settings' rows).
    labels: HashMap<App, (Option<String>, Option<String>)>,
    holds: HashSet<(Root, ede_grants::Permission)>,
    /// Both an `entries` and a `holds` answer came this login (the
    /// reader: a failed `holds` read must not forget this login's Stops).
    pub loaded: bool,
    entries_in: bool,
    holds_in: bool,
    /// Changes kept here that the service has not confirmed yet: a read it
    /// answers is taken with these on top, so neither a read asked before
    /// a change nor one after a failed write brings an old answer back.
    /// With the state right before it, and whether that one was still
    /// unconfirmed too (a grant the service refused goes back to it).
    pending_entries: HashMap<(App, ede_grants::Permission), (State, Option<State>, bool)>,
    pending_holds: HashMap<(Root, ede_grants::Permission), (bool, bool, bool)>,
    /// A real seat's compositor talks to the grants service; a nested or
    /// headless one has none (its gate decides by examination alone).
    pub service: bool,
}

/// Whether the person should be asked, before anything is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Granted for the app's lifetime: no prompt.
    No,
    /// Never asked: ask.
    Yes,
    /// The person said no when asked, or withdrew it in Settings: refused
    /// without a prompt until they switch it on in Settings (which raises
    /// the sealed prompt, never grants by itself).
    Refused,
}

impl Cache {
    /// The service's `entries` answer.
    pub fn entries(&mut self, entries: Vec<Entry>) {
        self.labels = entries.iter().filter(|e| e.host.is_some() || e.email.is_some()).map(|e| (e.app.clone(), (e.host.clone(), e.email.clone()))).collect();
        self.entries = entries.into_iter().map(|e| ((e.app, e.permission), e.state)).collect();
        for (key, (state, _, _)) in &self.pending_entries {
            self.entries.insert(key.clone(), *state);
        }
        self.entries_in = true;
        self.loaded = self.entries_in && self.holds_in;
    }

    /// The service's `holds` answer.
    pub fn holds(&mut self, holds: Vec<Hold>) {
        self.holds = holds.into_iter().map(|h| match h.scope {
            Scope::Root(root) => (root, h.permission),
        }).collect();
        for (key, (held, _, _)) in &self.pending_holds {
            if *held {
                self.holds.insert(key.clone());
            } else {
                self.holds.remove(key);
            }
        }
        self.holds_in = true;
        self.loaded = self.entries_in && self.holds_in;
    }

    /// The service kept `request`: its change no longer needs laying over
    /// what the service answers.
    pub fn kept(&mut self, request: &Request) {
        match request {
            Request::Grant { app, permission, .. } => self.settled(app, *permission, State::Granted),
            Request::Deny { app, permission, .. } => self.settled(app, *permission, State::Denied),
            Request::Withdraw { app, permission } => self.settled(app, *permission, State::Withdrawn),
            Request::Hold { scope: Scope::Root(root), permission } => self.settled_hold(root, *permission, true),
            Request::ReleaseHold { scope: Scope::Root(root), permission } => self.settled_hold(root, *permission, false),
            _ => {}
        }
    }

    /// Whether `request` (a write sent again until kept) is still what is
    /// in force here: a later change makes its retry stale (the reader).
    pub fn still_pending(&self, request: &Request) -> bool {
        match request {
            Request::Withdraw { app, permission } => self.pending_entries.get(&(app.clone(), *permission)).is_some_and(|(s, _, _)| *s == State::Withdrawn),
            Request::Hold { scope: Scope::Root(root), permission } => self.pending_holds.get(&(root.clone(), *permission)).is_some_and(|(held, _, _)| *held),
            _ => false,
        }
    }

    /// The service refused or never answered `request`, which will not be
    /// sent again (a grant, a no, a release). A grant or a release is not
    /// in force here either (the architect, the reader): it goes back to
    /// what it was before (fail closed). A grant returns its app, so what
    /// the app holds by it can end. A no stays (it only takes away).
    pub fn dropped(&mut self, request: &Request) -> Option<App> {
        if let Request::ReleaseHold { scope: Scope::Root(root), permission } = request {
            let key = (root.clone(), *permission);
            if self.pending_holds.get(&key).is_some_and(|(held, _, _)| !*held) {
                let (_, before, unconfirmed) = self.pending_holds.remove(&key).expect("just seen");
                if before {
                    self.holds.insert(key.clone());
                } else {
                    self.holds.remove(&key);
                }
                if unconfirmed {
                    self.pending_holds.insert(key, (before, before, false));
                }
            }
            return None;
        }
        if let Request::Grant { app, permission, .. } = request {
            let key = (app.clone(), *permission);
            // Only the grant that was refused: a later change is not undone.
            if self.pending_entries.get(&key).is_some_and(|(state, _, _)| *state == State::Granted) {
                let (_, before, unconfirmed) = self.pending_entries.remove(&key).expect("just seen");
                // Granted before it as well: nothing it gave to end (the
                // reader's nit).
                let ends = before != Some(State::Granted);
                match before {
                    Some(before) => {
                        self.entries.insert(key.clone(), before);
                        if unconfirmed {
                            self.pending_entries.insert(key, (before, None, false));
                        }
                    }
                    None => {
                        self.entries.remove(&key);
                    }
                }
                return ends.then(|| app.clone());
            }
            return None;
        }
        self.kept(request);
        None
    }

    fn settled(&mut self, app: &App, permission: ede_grants::Permission, state: State) {
        let key = (app.clone(), permission);
        if self.pending_entries.get(&key).map(|(s, _, _)| *s) == Some(state) {
            self.pending_entries.remove(&key);
        }
    }

    fn settled_hold(&mut self, root: &Root, permission: ede_grants::Permission, held: bool) {
        let key = (root.clone(), permission);
        if self.pending_holds.get(&key).map(|(h, _, _)| *h) == Some(held) {
            self.pending_holds.remove(&key);
        }
    }

    /// A change the service accepted, kept at once (the next `entries`
    /// answer says the same).
    pub fn set(&mut self, app: &App, permission: Permission, state: State) {
        let key = (app.clone(), to_grants(permission));
        let before = self.entries.get(&key).copied();
        let unconfirmed = self.pending_entries.contains_key(&key);
        self.entries.insert(key.clone(), state);
        self.pending_entries.insert(key, (state, before, unconfirmed));
    }

    pub fn hold(&mut self, root: &Root, permission: Permission, held: bool) {
        let key = (root.clone(), to_grants(permission));
        let before = self.holds.contains(&key);
        let unconfirmed = self.pending_holds.contains_key(&key);
        self.pending_holds.insert(key.clone(), (held, before, unconfirmed));
        if held {
            self.holds.insert(key);
        } else {
            self.holds.remove(&key);
        }
    }

    /// Another CLI identity than `app` holds `permission` (the prompt then
    /// says this is a different account, when the server named none).
    pub fn other_cli_granted(&self, app: &App, permission: Permission) -> bool {
        self.entries.iter().any(|((a, p), s)| a != app && a.signed() && *p == to_grants(permission) && *s == State::Granted)
    }

    /// The host and address `app` was last asked under.
    pub fn label(&self, app: &App) -> (Option<String>, Option<String>) {
        self.labels.get(app).cloned().unwrap_or_default()
    }

    /// Kept with an answer the person gave.
    pub fn set_label(&mut self, app: &App, host: Option<String>, email: Option<String>) {
        self.labels.insert(app.clone(), (host, email));
    }

    /// Every answer, Settings' rows (sorted: app, then permission).
    pub fn rows(&self) -> Vec<ede_protocol::ScreenGrant> {
        let mut rows: Vec<ede_protocol::ScreenGrant> = self
            .entries
            .iter()
            .map(|((app, permission), state)| {
                let (host, email) = self.label(app);
                let permission = match permission {
                    ede_grants::Permission::ComputerUse => Permission::ComputerUse,
                    ede_grants::Permission::ScreenMemoryRead => Permission::ScreenMemoryRead,
                    ede_grants::Permission::VoiceScreenRead => Permission::VoiceScreenRead,
                };
                let state = match state {
                    State::Granted => "granted",
                    State::Denied => "denied",
                    State::Withdrawn => "withdrawn",
                };
                ede_protocol::ScreenGrant { app: app.as_str().to_string(), permission, state: state.into(), host, email }
            })
            .collect();
        rows.sort_by(|a, b| (&a.app, a.permission as u8).cmp(&(&b.app, b.permission as u8)));
        rows
    }

    /// Everything kept, in a stable order (tests compare it).
    pub fn snapshot(&self) -> String {
        let mut entries: Vec<String> = self.entries.iter().map(|((a, p), s)| format!("{}/{p:?}={s:?}", a.as_str())).collect();
        entries.sort();
        let mut holds: Vec<String> = self.holds.iter().map(|(r, p)| format!("{}/{p:?}", r.as_str())).collect();
        holds.sort();
        format!("{entries:?} {holds:?} {:?}", self.rows())
    }

    pub fn state(&self, app: &App, permission: Permission) -> Option<State> {
        self.entries.get(&(app.clone(), to_grants(permission))).copied()
    }

    /// Any chat of this login is held for `permission` (an app's own
    /// capturer is no chat: it stops while any is, failing closed).
    pub fn any_held(&self, permission: Permission) -> bool {
        self.holds.iter().any(|(_, p)| *p == to_grants(permission))
    }

    /// #EDE-340: every chat held for any permission (the tray's stopped
    /// rows), by id.
    pub fn held_roots(&self) -> Vec<Root> {
        let mut roots: Vec<Root> = self.holds.iter().map(|(r, _)| r.clone()).collect();
        roots.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        roots.dedup();
        roots
    }

    pub fn held(&self, root: &Root, permission: Permission) -> bool {
        self.holds.contains(&(root.clone(), to_grants(permission)))
    }

    /// Whether to ask the person for `permission` for `app`.
    pub fn ask(&self, app: &App, permission: Permission) -> Ask {
        match self.state(app, permission) {
            Some(State::Granted) => Ask::No,
            Some(State::Denied) | Some(State::Withdrawn) => Ask::Refused,
            None => Ask::Yes,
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

/// A minisign public key's id (`RW…` base64: 2 bytes of algorithm, then
/// the 8-byte key id, little-endian), as 16 hex digits the way minisign
/// prints it.
pub fn key_id(public_key: &str) -> Option<String> {
    let bytes = base64(public_key.trim())?;
    if bytes.len() != 42 || &bytes[..2] != b"Ed" {
        return None;
    }
    let id = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
    Some(format!("{id:016X}"))
}

/// Standard base64 with padding; `None` for anything else.
fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let text = text.as_bytes();
    if text.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.chunks(4) {
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pad] {
            n = n << 6 | u32::from(value(c)?);
        }
        n <<= 6 * pad as u32;
        out.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    Some(out)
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
#[derive(Debug)]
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

    const CLI: &str = "exponential-cli:0123456789abcdef0123456789abcdef";

    fn app(id: &str) -> App {
        App::new(id).unwrap()
    }

    fn entry(id: &str, permission: ede_grants::Permission, state: State) -> Entry {
        Entry { app: app(id), permission, state, key: None, floor: None, host: None, email: None, at: 1 }
    }

    #[test]
    fn an_app_is_who_the_compositor_examined_never_who_it_says() {
        let on = On { app: app(CLI), host: DEFAULT_HOST.into(), email: None };
        assert_eq!(app_of(&Examined::SignedApp, Some(&on)), None, "M6: the app holds no grant");
        assert_eq!(app_of(&Examined::SignedDaemon(crate::signed::CLI_FLOOR), Some(&on)), Some(app(CLI)));
        assert_eq!(app_of(&Examined::SignedDaemon(crate::signed::CLI_FLOOR), None), None, "M5: on no server, no app");
        assert_eq!(app_of(&Examined::Clean { unit: Some("exponential-daemon.service".into()) }, Some(&on)), None, "a developer build's Allow is its service's, this login");
        assert_eq!(app_of(&Examined::Injected("LD_PRELOAD".into()), Some(&on)), None, "an injected process is nobody");
    }

    fn said(server: Option<&str>, account: Option<&str>) -> ede_protocol::RunsOn {
        ede_protocol::RunsOn { data_dir: "/home/p/.local/share/exponential".into(), exp_env: Vec::new(), dirs: Vec::new(), server: server.map(str::to_string), account: account.map(str::to_string), email: None }
    }

    /// #EDE-327 (M5): the server and the account are the CLI's identity:
    /// another of either is another app, asked once; the prompt names a
    /// server that is not the default.
    #[test]
    fn the_cli_is_one_app_per_server_and_account() {
        let home = bound(&said(Some("https://app.exponential.at"), Some("app.exponential.at-u1"))).unwrap();
        assert_eq!(home, bound(&said(Some("https://app.exponential.at"), Some("app.exponential.at-u1"))).unwrap(), "the same, again");
        assert!(home.app.signed() && home.app.as_str().starts_with("exponential-cli:"));
        assert_eq!(home.host, "app.exponential.at");
        let other_account = bound(&said(Some("https://app.exponential.at"), Some("app.exponential.at-u2"))).unwrap();
        let other_server = bound(&said(Some("https://exp.example.org:8443/"), Some("app.exponential.at-u1"))).unwrap();
        let plain = bound(&said(Some("http://app.exponential.at"), Some("app.exponential.at-u1"))).unwrap();
        for other in [&other_account, &other_server, &plain] {
            assert_ne!(other.app, home.app, "{other:?}");
        }
        assert_eq!(other_server.host, "exp.example.org:8443");
        assert_eq!(app_name(Some(&home.host)), "Exponential");
        assert_eq!(app_name(Some(&other_server.host)), "Exponential, connected to exp.example.org:8443");
        assert_eq!(app_name(None), "Exponential");
        // The reader: bare "Exponential" for exactly https://app.exponential.at.
        assert_eq!(bound(&said(Some("https://app.exponential.at/"), Some("app.exponential.at-u1"))).unwrap(), home, "a trailing slash is the same server");
        assert_eq!(plain.host, "http://app.exponential.at");
        assert_eq!(app_name(Some(&plain.host)), "Exponential, connected to http://app.exponential.at");
        assert_eq!(home.app.as_str().len(), "exponential-cli:".len() + 32, "128 bits");
        for bad in ["ftp://x", "app.exponential.at", "https://a/b", "https://", "https://a b"] {
            assert!(bound(&said(Some(bad), Some("a"))).is_err(), "{bad}");
        }
        use crate::signed::Refusal;
        assert_eq!(bound(&said(None, None)).unwrap_err().class, Refusal::NeedsUpdate, "a CLI older than M5");
        assert_eq!(bound(&said(Some("https://app.exponential.at"), None)).unwrap_err().class, Refusal::NeedsUpdate);
        assert_eq!(bound(&said(Some("https://evil host/"), Some("a"))).unwrap_err().class, Refusal::NotDefaults);
    }

    #[test]
    fn granted_once_is_never_asked_again_and_a_stop_holds_one_chat() {
        let mut cache = Cache::default();
        let cli = app(CLI);
        let (a, b) = (Root::new("chat-a").unwrap(), Root::new("chat-b").unwrap());
        assert_eq!(cache.ask(&cli, Permission::ComputerUse), Ask::Yes, "never asked");
        assert_eq!(cache.verdict(Some(&cli), &a, Permission::ComputerUse), HoldReason::NotAllowed);
        cache.entries(vec![entry(CLI, ede_grants::Permission::ComputerUse, State::Granted), entry(CLI, ede_grants::Permission::VoiceScreenRead, State::Denied)]);
        assert!(!cache.loaded, "the reader: entries without this login's holds is not loaded");
        cache.holds(vec![]);
        assert!(cache.loaded);
        assert_eq!(cache.ask(&cli, Permission::ComputerUse), Ask::No, "#EDE-327: once per app");
        assert_eq!(cache.ask(&cli, Permission::VoiceScreenRead), Ask::Refused);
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
        assert_eq!(cache.ask(&cli, Permission::ComputerUse), Ask::Refused, "withdrawn = not asked until Settings");
        assert_eq!(cache.verdict(None, &a, Permission::ComputerUse), HoldReason::NotAllowed);
        cache.holds(vec![Hold { scope: Scope::Root(b.clone()), permission: ede_grants::Permission::VoiceScreenRead, at: 1 }]);
        assert!(cache.held(&b, Permission::VoiceScreenRead) && !cache.held(&a, Permission::ComputerUse));
        // The reader: a read answered before the service kept a change (or
        // after it failed to) brings nothing old back.
        cache.hold(&a, Permission::ComputerUse, true);
        cache.holds(vec![]);
        cache.entries(vec![entry(CLI, ede_grants::Permission::ComputerUse, State::Granted)]);
        assert!(cache.held(&a, Permission::ComputerUse), "a Stop not yet kept stays");
        assert_eq!(cache.state(&cli, Permission::ComputerUse), Some(State::Withdrawn), "a withdraw not yet kept stays");
        cache.kept(&Request::Withdraw { app: cli.clone(), permission: ede_grants::Permission::ComputerUse });
        cache.kept(&Request::Hold { scope: Scope::Root(a.clone()), permission: ede_grants::Permission::ComputerUse });
        cache.holds(vec![]);
        cache.entries(vec![entry(CLI, ede_grants::Permission::ComputerUse, State::Granted)]);
        assert!(!cache.held(&a, Permission::ComputerUse) && cache.state(&cli, Permission::ComputerUse) == Some(State::Granted), "kept: the service's word again");
        // The architect: a grant the service refused is not in force here.
        cache.set(&cli, Permission::ComputerUse, State::Withdrawn);
        cache.kept(&Request::Withdraw { app: cli.clone(), permission: ede_grants::Permission::ComputerUse });
        cache.set(&cli, Permission::ComputerUse, State::Granted);
        let grant = Request::Grant { app: cli.clone(), permission: ede_grants::Permission::ComputerUse, key: None, floor: None, host: None, email: None };
        assert_eq!(cache.dropped(&grant), Some(cli.clone()));
        assert_eq!(cache.state(&cli, Permission::ComputerUse), Some(State::Withdrawn), "back to what it was");
        let new = app("exponential-cli:fedcba9876543210fedcba9876543210");
        cache.set(&new, Permission::ComputerUse, State::Granted);
        cache.dropped(&Request::Grant { app: new.clone(), permission: ede_grants::Permission::ComputerUse, key: None, floor: None, host: None, email: None });
        assert_eq!(cache.state(&new, Permission::ComputerUse), None, "never asked, as before");
        // A withdraw not kept yet, then a refused grant: withdrawn, and the
        // withdraw still laid over the service's (old) answer.
        cache.set(&cli, Permission::ComputerUse, State::Granted);
        cache.kept(&Request::Grant { app: cli.clone(), permission: ede_grants::Permission::ComputerUse, key: None, floor: None, host: None, email: None });
        cache.set(&cli, Permission::ComputerUse, State::Withdrawn);
        cache.set(&cli, Permission::ComputerUse, State::Granted);
        cache.dropped(&grant);
        cache.entries(vec![entry(CLI, ede_grants::Permission::ComputerUse, State::Granted)]);
        assert_eq!(cache.state(&cli, Permission::ComputerUse), Some(State::Withdrawn));
        let withdraw = Request::Withdraw { app: cli.clone(), permission: ede_grants::Permission::ComputerUse };
        assert!(cache.still_pending(&withdraw));
        cache.set(&cli, Permission::ComputerUse, State::Granted);
        assert!(!cache.still_pending(&withdraw), "a later Allow: the withdraw's retry is stale");
        // The reader: a release the service refused leaves the Stop held.
        let c = Root::new("chat-c").unwrap();
        cache.hold(&c, Permission::ComputerUse, true);
        cache.kept(&Request::Hold { scope: Scope::Root(c.clone()), permission: ede_grants::Permission::ComputerUse });
        cache.hold(&c, Permission::ComputerUse, false);
        assert!(!cache.held(&c, Permission::ComputerUse));
        cache.dropped(&Request::ReleaseHold { scope: Scope::Root(c.clone()), permission: ede_grants::Permission::ComputerUse });
        assert!(cache.held(&c, Permission::ComputerUse), "held again");
        let hold = Request::Hold { scope: Scope::Root(c.clone()), permission: ede_grants::Permission::ComputerUse };
        assert!(!cache.still_pending(&hold), "kept before: nothing to send again");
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
    fn a_key_id_is_minisigns() {
        assert_eq!(key_id("RWTvzauJZ0UjAQABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f").as_deref(), Some("0123456789ABCDEF"));
        assert!(ede_grants::store::valid_key(&key_id("RWTvzauJZ0UjAQABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f").unwrap()));
        assert_eq!(key_id("not a key"), None);
        assert_eq!(key_id("RWTvzauJZ0Uj"), None, "too short");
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
