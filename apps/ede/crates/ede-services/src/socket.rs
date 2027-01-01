//! The data source, ede-protocol framing (a `u32` length then JSON).
//! Calls: `{"id", "op": "list" | "get" {domain} | "call" {domain, action,
//! args} | "subscribe"}`; replies `{"id", "result"}` or `{"id", "error"}`;
//! after `subscribe`, `{"event": "services.changed", "domain", "snapshot"}`
//! whenever a domain's snapshot moves (a subscriber subscribes, then gets:
//! the events heard during its gets wait for it, #EDE-135).
//!
//! Its connections come one of two ways:
//! - **#EDE-172 (P13), the compositor's intake** ([`serve_intake`],
//!   `[session] helpers = "compositor"`): the compositor hands each over
//!   with the capabilities of the principal that asked for it
//!   ([`ede_protocol::Request::OpenServices`]), and its `call` holds
//!   exactly those. No socket path exists.
//! - **`$XDG_RUNTIME_DIR/exponential-desktop/services.sock`** ([`serve`];
//!   the directory is 0700, the compositor's): any process of the person,
//!   and `call` holds every capability (the shell's own buttons). Only
//!   with `[session] helpers = "units"` (as before eDE's flip, P14; in a
//!   real session only from root's policy file).
//!
//! #EDE-172: `grant` (an MCP bearer over the socket) is gone; the MCP face
//! ([`crate::mcp`]) serves nothing until agents reach it through a relay.
//!
//! #EDE-316: a connection is the person's when the compositor handed it
//! over marked so ([`ede_protocol::intake::Handed::person`]): asked by the
//! shell the compositor started itself, known by its connection, never by
//! a session name (a `control.toml`
//! binary holds the root grant too, and is not the person here). This
//! daemon trusts every message its intake delivers because only the
//! compositor holds the intake's other end. Nothing on `services.sock` is
//! the person's (any process of the person reaches it). A
//! person-only domain ([`crate::Service::person_only`]) answers, lists and
//! broadcasts to the person's connections alone; anyone else's `get` or
//! `call` of it is refused and logged (the domain and action, never the
//! arguments).

use std::{
    collections::VecDeque,
    io::Read,
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use ede_protocol::{read_frame, write_frame, Capability};
use serde_json::{json, Value};

use crate::Registry;

/// A connection's one way out (#AOS-9): its replies (its own thread) and
/// the broadcasts (the poll threads) each write a whole frame under its
/// lock; a frame is two writes, and two writers without it mix theirs.
#[derive(Clone)]
struct Writer(Arc<Mutex<UnixStream>>);

impl Writer {
    fn send(&self, frame: &[u8]) -> std::io::Result<()> {
        write_frame(&mut *self.0.lock().unwrap_or_else(|p| p.into_inner()), frame)
    }
}

/// Every subscriber's writer, and whether it is the person's (#EDE-316).
#[derive(Clone, Default)]
pub struct Subscribers(Arc<Mutex<Vec<(Writer, bool)>>>);

impl Subscribers {
    /// To every subscriber; with `person_only`, to the person's alone.
    pub fn broadcast(&self, event: &Value, person_only: bool) {
        let bytes = serde_json::to_vec(event).unwrap_or_default();
        let mut subs = self.0.lock().unwrap_or_else(|p| p.into_inner());
        subs.retain(|(s, person)| (person_only && !*person) || s.send(&bytes).is_ok());
    }

    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).is_empty()
    }

    /// Nobody who may hear a domain that is `person_only` or not.
    pub fn none_for(&self, person_only: bool) -> bool {
        !self.0.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|(_, person)| *person || !person_only)
    }
}

/// With nobody subscribed, how long a poll thread sleeps before it looks
/// again anyway (a subscriber wakes it at once).
const IDLE_WAIT: Duration = Duration::from_secs(60);

/// One domain's poll (#EDE-135): its own thread, so a slow or hung domain
/// holds up no other; it looks only while someone subscribes, every
/// [`crate::Service::interval`] or at once after an action. #EXP-2555: in
/// between it sleeps until the next look is due or something wakes it
/// ([`Registry::wake_polls`]), not on a 200 ms tick.
fn poll(name: &'static str, registry: &Registry, subscribers: &Subscribers) {
    let mut last: Option<Instant> = None;
    let mut seen = registry.poll_generation();
    let person_only = registry.person_only(name);
    loop {
        // #EDE-316: a person-only domain is looked at only for the person.
        if subscribers.none_for(person_only) {
            seen = registry.wait_poll(seen, IDLE_WAIT);
            continue;
        }
        // Watched or not can change while it runs (#EXP-2555).
        let interval = registry.interval(name).unwrap_or(Duration::from_secs(2));
        // A burst of signals (an access point's strength, a player's
        // position) looks at most every MIN_GAP.
        if let Some(wait) = last.map(|t| MIN_GAP.saturating_sub(t.elapsed())).filter(|w| !w.is_zero()) {
            thread::sleep(wait);
            continue;
        }
        let due = last.is_none_or(|t| t.elapsed() >= interval) | registry.take_nudge(name);
        if due {
            last = Some(Instant::now());
            if let Some(snapshot) = registry.refresh_one(name) {
                subscribers.broadcast(&json!({"event": "services.changed", "domain": name, "snapshot": snapshot}), person_only);
            }
        }
        let next = last.map_or(Duration::ZERO, |t| interval.saturating_sub(t.elapsed()));
        seen = registry.wait_poll(seen, next);
    }
}

/// The fewest milliseconds between two looks at one domain (#EXP-2555).
const MIN_GAP: Duration = Duration::from_millis(250);

/// How long a watch whose bus went away waits before it subscribes again.
const WATCH_RETRY: Duration = Duration::from_secs(10);

/// #EXP-2555: one domain's bus signals nudge its poll ([`crate::Service::watches`]).
/// While every rule is subscribed the domain counts as watched (its poll
/// waits [`crate::WATCHED_INTERVAL`]); a lost bus puts it back on its own
/// interval until the watch subscribes again.
fn watch(name: &'static str, watches: Vec<crate::Watch>, registry: &Arc<Registry>) {
    loop {
        let session = watches.iter().any(|w| w.session_bus);
        let conn = if session { zbus::blocking::Connection::session() } else { zbus::blocking::Connection::system() };
        let iters: Result<Vec<_>, _> = conn.and_then(|conn| watches.iter().map(|w| zbus::blocking::MessageIterator::for_match_rule(w.rule.as_str(), &conn, Some(64))).collect());
        match iters {
            Ok(iters) => {
                registry.set_watched(name, true);
                // A look now: whatever moved before the rules were in place.
                registry.nudge(name);
                // One reader per rule; the first to end (the bus went away) ends the watch.
                let (done_tx, done_rx) = mpsc::channel::<()>();
                for mut iter in iters {
                    let done_tx = done_tx.clone();
                    let registry = registry.clone();
                    let _ = thread::Builder::new().name(format!("ede-services-watch-{name}")).spawn(move || {
                        while let Some(Ok(_)) = iter.next() {
                            registry.nudge(name);
                        }
                        let _ = done_tx.send(());
                    });
                }
                drop(done_tx);
                let _ = done_rx.recv();
                tracing::info!(domain = name, "the bus watch ended; polling on the domain's interval");
            }
            Err(e) => tracing::info!(domain = name, "no bus watch ({e}); polling on the domain's interval"),
        }
        registry.set_watched(name, false);
        registry.wake_polls();
        thread::sleep(WATCH_RETRY);
    }
}

/// The poll: each domain's changed snapshots to every subscriber, and the
/// bus watches that nudge it.
fn start_polls(registry: &Arc<Registry>, subscribers: &Subscribers) -> std::io::Result<()> {
    for name in registry.names() {
        let registry = registry.clone();
        let subscribers = subscribers.clone();
        thread::Builder::new().name(format!("ede-services-poll-{name}")).spawn(move || poll(name, &registry, &subscribers))?;
    }
    for name in registry.names() {
        let nudged = registry.clone();
        if let Some(service) = registry.service(name) {
            service.start(Box::new(move || nudged.nudge(name)));
        }
    }
    for name in registry.names() {
        let watches = registry.service(name).map(|s| s.watches()).unwrap_or_default();
        if watches.is_empty() {
            continue;
        }
        let registry = registry.clone();
        thread::Builder::new().name(format!("ede-services-watch-{name}")).spawn(move || watch(name, watches, &registry))?;
    }
    Ok(())
}

/// One connection, served on its own thread with `held` for its calls;
/// `person` = it is the person's (#EDE-316).
fn spawn_client(stream: UnixStream, registry: &Arc<Registry>, subscribers: &Subscribers, held: Vec<Capability>, person: bool) -> std::io::Result<()> {
    let registry = registry.clone();
    let subscribers = subscribers.clone();
    thread::Builder::new().name("ede-services-client".into()).spawn(move || serve_client(stream, &registry, &subscribers, &held, person))?;
    Ok(())
}

/// Serves `services.sock` until the listener fails: every connection's
/// `call` holds every capability, and none is the person's (#EDE-316: any
/// process of the person reaches the path).
pub fn serve(path: &Path, registry: Arc<Registry>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    let subscribers = Subscribers::default();
    start_polls(&registry, &subscribers)?;
    tracing::info!(path = %path.display(), "services socket");
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        spawn_client(stream, &registry, &subscribers, Capability::ALL.to_vec(), false)?;
    }
    Ok(())
}

/// #EDE-172 (P13): serves the connections the compositor hands over
/// `intake` ([`ede_protocol::intake`]), each with the capabilities it
/// names, until the compositor closes it (`Ok`: it ended, or started
/// another daemon).
pub fn serve_intake(intake: OwnedFd, registry: Arc<Registry>) -> std::io::Result<()> {
    let subscribers = Subscribers::default();
    start_polls(&registry, &subscribers)?;
    tracing::info!("services served over the compositor's intake");
    while let Some((handed, connection)) = ede_protocol::intake::receive(&intake)? {
        tracing::info!(session = handed.session_id.as_str(), capabilities = ?handed.capabilities, person = handed.person, "a connection from the compositor");
        let person = handed.person;
        spawn_client(UnixStream::from(connection), &registry, &subscribers, handed.capabilities, person)?;
    }
    tracing::info!("the compositor closed the intake");
    Ok(())
}

fn serve_client(mut stream: UnixStream, registry: &Registry, subscribers: &Subscribers, held: &[Capability], person: bool) {
    let Ok(writer) = stream.try_clone().map(|s| Writer(Arc::new(Mutex::new(s)))) else { return };
    loop {
        let Ok(frame) = read_frame(&mut stream) else { return };
        let call: Value = match serde_json::from_slice(&frame) {
            Ok(v) => v,
            Err(e) => {
                let _ = writer.send(&serde_json::to_vec(&json!({"id": 0, "error": e.to_string()})).unwrap());
                continue;
            }
        };
        let id = call["id"].clone();
        let mut subscribed = false;
        let reply = match handle_as(&call, registry, held, person) {
            Ok(Some(result)) => json!({"id": id, "result": result}),
            Ok(None) => {
                // subscribe: this stream joins the broadcast.
                subscribers.0.lock().unwrap_or_else(|p| p.into_inner()).push((writer.clone(), person));
                subscribed = true;
                json!({"id": id, "result": null})
            }
            Err(e) => json!({"id": id, "error": e}),
        };
        if writer.send(&serde_json::to_vec(&reply).unwrap()).is_err() {
            return;
        }
        // The poll threads sleep while nobody listens (#EXP-2555).
        if subscribed {
            registry.wake_polls();
        }
    }
}

/// `Ok(None)` = subscribe. `held` = what this connection's `call` holds.
/// A connection that is not the person's (#EDE-316).
pub fn handle(call: &Value, registry: &Registry, held: &[Capability]) -> Result<Option<Value>, String> {
    handle_as(call, registry, held, false)
}

/// [`handle`] for a connection that is the person's (`person`) or not.
pub fn handle_as(call: &Value, registry: &Registry, held: &[Capability], person: bool) -> Result<Option<Value>, String> {
    match call["op"].as_str().unwrap_or_default() {
        "list" => Ok(Some(json!(registry.names_for(person)))),
        "get" => {
            let domain = call["domain"].as_str().ok_or("domain")?;
            registry.snapshot_as(domain, person).map(Some).map_err(|e| e.to_string())
        }
        "call" => {
            let domain = call["domain"].as_str().ok_or("domain")?;
            let action = call["action"].as_str().ok_or("action")?;
            let args = call.get("args").cloned().unwrap_or(json!({}));
            registry.call_as(domain, action, &args, held, person).map(Some).map_err(|e| e.to_string())
        }
        "subscribe" => Ok(None),
        // #EDE-172: no MCP bearer is minted over a connection any more.
        "grant" => Err("grant is gone: the services' MCP face mints no bearers over a socket (#EDE-172)".into()),
        other => Err(format!("unknown op {other:?}")),
    }
}

/// A client of the data source (the shell, the settings pages, tests).
pub struct Client {
    stream: UnixStream,
    next: u64,
    /// Events heard while a call waited for its reply.
    pending: VecDeque<Value>,
}

impl Client {
    pub fn connect(path: &Path) -> std::io::Result<Self> {
        Ok(Self { stream: UnixStream::connect(path)?, next: 1, pending: VecDeque::new() })
    }

    pub fn connect_default() -> std::io::Result<Self> {
        Self::connect(&crate::socket_path())
    }

    /// #EDE-172 (P13): a connection the compositor handed over
    /// ([`ede_protocol::Client::open_services`]).
    pub fn from_fd(fd: OwnedFd) -> Self {
        Self { stream: UnixStream::from(fd), next: 1, pending: VecDeque::new() }
    }

    pub fn call(&mut self, mut call: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        call["id"] = json!(id);
        write_frame(&mut self.stream, &serde_json::to_vec(&call).unwrap()).map_err(|e| e.to_string())?;
        loop {
            let frame = read_frame(&mut self.stream).map_err(|e| e.to_string())?;
            let reply: Value = serde_json::from_slice(&frame).map_err(|e| e.to_string())?;
            if reply.get("event").is_some() {
                self.pending.push_back(reply);
                continue;
            }
            if reply["id"] == json!(id) {
                return match reply.get("error") {
                    Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
                    None => Ok(reply["result"].clone()),
                };
            }
        }
    }

    /// A fresh snapshot of `domain`; the events of `domain` heard before it
    /// are older and dropped.
    pub fn get(&mut self, domain: &str) -> Result<Value, String> {
        let value = self.call(json!({"op": "get", "domain": domain}))?;
        self.pending.retain(|e| e["domain"] != domain);
        Ok(value)
    }

    pub fn subscribe(&mut self) -> Result<(), String> {
        self.call(json!({"op": "subscribe"})).map(|_| ())
    }

    /// The next `services.changed` event (blocks).
    pub fn next_event(&mut self) -> Result<Value, String> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(event);
        }
        loop {
            let frame = read_frame(&mut self.stream).map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_slice(&frame).map_err(|e| e.to_string())?;
            if v.get("event").is_some() {
                return Ok(v);
            }
        }
    }

    pub fn set_read_timeout(&self, t: Option<Duration>) -> std::io::Result<()> {
        self.stream.set_read_timeout(t)
    }
}

/// A sink for `Read` so unused imports stay honest in tests.
#[allow(dead_code)]
fn _read(_: &mut dyn Read) {}

/// A one-shot channel-free helper for tests: the first event within `t`.
pub fn wait_event(client: &mut Client, t: Duration) -> Option<Value> {
    let (tx, rx) = mpsc::channel();
    let _ = client.set_read_timeout(Some(t));
    let _ = tx.send(client.next_event().ok());
    rx.recv().ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Big;

    impl crate::Service for Big {
        fn name(&self) -> &'static str {
            "big"
        }
        fn description(&self) -> &'static str {
            "a test"
        }
        fn snapshot(&self) -> Value {
            json!({"text": "x".repeat(4096)})
        }
        fn actions(&self) -> Vec<crate::ActionSpec> {
            Vec::new()
        }
        fn call(&self, _: &str, _: &Value) -> Result<Value, String> {
            Ok(Value::Null)
        }
    }

    /// #AOS-9: a subscribed connection's replies and the broadcasts to it,
    /// from several threads at once, each arrive as whole frames.
    #[test]
    fn replies_and_broadcasts_never_mix_on_one_connection() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (ours, theirs) = UnixStream::pair().unwrap();
        let registry = Arc::new(Registry::new(vec![Box::new(Big)]));
        let subscribers = Subscribers::default();
        spawn_client(theirs, &registry, &subscribers, Vec::new(), false).unwrap();
        let mut client = Client::from_fd(ours.into());
        client.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let casters: Vec<_> = (0..3)
            .map(|_| {
                let (subscribers, stop) = (subscribers.clone(), stop.clone());
                thread::spawn(move || {
                    let event = json!({"event": "services.changed", "domain": "other", "snapshot": "y".repeat(1024)});
                    while !stop.load(Ordering::Relaxed) {
                        subscribers.broadcast(&event, false);
                    }
                })
            })
            .collect();
        let mut run = || -> Result<(), String> {
            client.subscribe()?;
            for _ in 0..500 {
                let got = client.get("big")?;
                if got["text"].as_str().map(str::len) != Some(4096) {
                    return Err(format!("{got}"));
                }
                client.pending.clear();
            }
            Ok(())
        };
        let outcome = run();
        stop.store(true, Ordering::Relaxed);
        // Closed: a broadcast that waits for the reader ends.
        drop(client);
        for caster in casters {
            caster.join().unwrap();
        }
        outcome.unwrap();
    }
}
