//! The KeePassXC adapter (#EDE-316 slice 3) against a scripted KeePassXC:
//! the exact bytes of one exchange (`fixtures/keepassxc-exchange.json`,
//! sealed by PyNaCl), and every flow and failure answer against a fake
//! KeePassXC that speaks the protocol with its own keys. Fake values only.
#![cfg(feature = "keepassxc")]

use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use crypto_box::{aead::Aead, Nonce, PublicKey, SalsaBox, SecretKey};
use ede_secrets::{adapter::*, keepassxc::*};
use ede_secrets::policy::{testing, ClearedAction, Destination, ItemRef};
use serde_json::{json, Value};

/// #EDE-316 (#237): an adapter call needs a `Handover`; these tests drive
/// the adapter below the policy and the registry, through the crate's test
/// seam.
fn use_on<A: Adapter + ?Sized>(adapter: &A, item: &ItemId, op: &UseOp, sink: &mut dyn Sink) -> Result<(), AdapterError> {
    let handover = testing::handover(testing::person(), ItemRef { backend: adapter.info().backend, id: item.clone() }, ClearedAction::Use(op.clone()), Destination::Pipe);
    adapter.use_item(handover, sink)
}

fn sign_on<A: Adapter + ?Sized>(adapter: &A, item: &ItemId, data: &[u8]) -> Result<Signature, AdapterError> {
    adapter.sign(testing::handover(testing::person(), ItemRef { backend: adapter.info().backend, id: item.clone() }, ClearedAction::Sign(data.to_vec()), Destination::Pipe))
}

// ---- the fixture: every byte ----------------------------------------------

/// A fixed random stream.
struct Fixed(Vec<u8>);

impl Entropy for Fixed {
    fn fill(&mut self, out: &mut [u8]) {
        assert!(self.0.len() >= out.len(), "the fixture's entropy ran out");
        out.copy_from_slice(&self.0[..out.len()]);
        self.0.drain(..out.len());
    }
}

/// Replays the fixture: each message sent must be the step's exact bytes.
struct Scripted {
    steps: VecDeque<(String, Vec<String>)>,
    out: VecDeque<Vec<u8>>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl Transport for Scripted {
    fn send(&mut self, message: &[u8]) -> io::Result<()> {
        let (expected, receive) = self.steps.pop_front().expect("a message the fixture does not have");
        let message = String::from_utf8(message.to_vec()).unwrap();
        assert_eq!(message, expected, "sent bytes differ from the fixture");
        self.sent.lock().unwrap().push(message);
        self.out.extend(receive.into_iter().map(String::into_bytes));
        Ok(())
    }
    fn receive(&mut self, _: Duration) -> io::Result<Vec<u8>> {
        self.out.pop_front().ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }
    fn reset(&mut self) {
        self.out.clear();
    }
}

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/keepassxc-exchange.json")).unwrap()
}

struct Collect(Vec<(Field, Secret)>);

impl Sink for Collect {
    fn destination(&self) -> Destination {
        Destination::Pipe
    }
    fn accept(&mut self, field: Field, value: Secret) -> Result<(), SinkError> {
        self.0.push((field, value));
        Ok(())
    }
}

#[test]
fn the_fixture_pins_every_byte() {
    let f = fixture();
    let steps = f["steps"].as_array().unwrap().iter().map(|s| (s["send"].as_str().unwrap().to_owned(), s["receive"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_owned()).collect())).collect::<VecDeque<_>>();
    let count = steps.len();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let transport = Scripted { steps, out: VecDeque::new(), sent: sent.clone() };
    let store = MemoryStore::new();
    let a = &f["association"];
    store.insert(BackendId("work".into()), Association { id: a["id"].as_str().unwrap().into(), key: Secret::new(a["key"].as_str().unwrap().as_bytes().to_vec()), hash: a["hash"].as_str().unwrap().into() });
    let entropy = Fixed(hex(f["entropy"].as_str().unwrap()));
    let connection = Connection::with(Box::new(transport), Box::new(store), Box::new(entropy), Timeouts::default());
    let adapter = connection.adapter(BackendId("work".into()), "Work");

    let items = adapter.list().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].id.0.as_str(), items[0].name.as_str(), items[0].hosts.clone()), (f["login"].as_str().unwrap(), "Forge", vec!["forge.example".to_owned()]));
    assert_eq!(items[1].hosts, Vec::<String>::new());

    let login = ItemId(f["login"].as_str().unwrap().into());
    let mut sink = Collect(Vec::new());
    use_on(&adapter, &login, &UseOp::Login, &mut sink).unwrap();
    use_on(&adapter, &login, &UseOp::Totp, &mut sink).unwrap();
    assert_eq!(sink.0.len(), 2);
    assert_eq!((sink.0[0].0, sink.0[0].1.expose()), (Field::Password, &b"fake-1"[..]));
    assert_eq!((sink.0[1].0, sink.0[1].1.expose()), (Field::TotpCode, &b"fake-2"[..]));
    assert_eq!(sent.lock().unwrap().len(), count, "every step of the fixture was sent");
}

#[test]
fn nonces_increment_little_endian() {
    for pair in fixture()["nonceIncrements"].as_array().unwrap() {
        let n: [u8; NONCE_LEN] = B64.decode(pair[0].as_str().unwrap()).unwrap().try_into().unwrap();
        assert_eq!(B64.encode(increment_nonce(&n)), pair[1].as_str().unwrap());
    }
    assert_eq!(increment_nonce(&[0xff; NONCE_LEN]), [0; NONCE_LEN]);
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

// ---- framing ---------------------------------------------------------------

#[test]
fn messages_are_bare_json_one_after_another() {
    let two = br#" {"action":"a","x":"}"}{"action":"b"}"#;
    let n = first_message(two).unwrap().unwrap();
    assert_eq!(&two[..n], br#" {"action":"a","x":"}"}"#);
    assert_eq!(first_message(&two[n..]).unwrap(), Some(two.len() - n));
    assert_eq!(first_message(br#"{"action":"#).unwrap(), None);
    assert_eq!(first_message(b"  ").unwrap(), None);
    assert!(first_message(b"\x00\x00\x00\x10{}").is_err(), "a length prefix is not KeePassXC's framing");
}

#[cfg(unix)]
#[test]
fn the_unix_socket_reads_split_and_joined_messages() {
    use std::{io::Write, os::unix::net::UnixListener};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("BrowserServer");
    let listener = UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 64];
        let _ = io::Read::read(&mut s, &mut buf).unwrap();
        s.write_all(br#"{"action":"database-locked"}{"act"#).unwrap();
        s.flush().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        s.write_all(br#"ion":"x"}"#).unwrap();
    });
    let mut socket = UnixSocket::new(&path);
    socket.send(br#"{"action":"x"}"#).unwrap();
    assert_eq!(socket.receive(Duration::from_secs(5)).unwrap(), br#"{"action":"database-locked"}"#);
    assert_eq!(socket.receive(Duration::from_secs(5)).unwrap(), br#"{"action":"x"}"#);
    server.join().unwrap();
    assert_eq!(socket.receive(Duration::from_secs(5)).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
}

#[cfg(unix)]
#[test]
fn no_socket_is_not_running() {
    let dir = tempfile::tempdir().unwrap();
    let connection = Connection::new(Box::new(UnixSocket::new(dir.path().join("none"))), Box::new(MemoryStore::new()));
    let adapter = connection.adapter(BackendId("work".into()), "Work");
    assert_eq!(adapter.state(), BackendState::NotRunning);
    assert_eq!(adapter.list(), Err(AdapterError::Unavailable(BackendState::NotRunning)));
}

// ---- a fake KeePassXC ------------------------------------------------------

struct Entry {
    uuid: &'static str,
    title: &'static str,
    url: &'static str,
    password: &'static str,
    totp: &'static str,
}

struct Db {
    hash: String,
    /// (id, key) as KeePassXC keeps it in the database's custom data.
    association: Option<(String, String)>,
    entries: Vec<Entry>,
}

struct State {
    running: bool,
    locked: bool,
    entries_setting: bool,
    version_28: bool,
    search_all: bool,
    notify: bool,
    tamper: Option<&'static str>,
    /// An error KeePassXC puts inside a `passkeys-get` answer (15, 22).
    passkey_error: Option<u32>,
    /// The name the person gives in the association dialog; `None` = denied.
    associate_as: Option<&'static str>,
    dbs: Vec<Db>,
    active: usize,
    /// The client's public key from the exchange; KeePassXC's secret is [7; 32].
    sbox: Option<[u8; 32]>,
    confirmed: bool,
    out: VecDeque<Vec<u8>>,
    last: Option<Vec<u8>>,
    actions: Vec<String>,
    exchanges: usize,
    keys_sent: Vec<usize>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<State>>);

fn store_key(n: u8) -> String {
    B64.encode([n; 32])
}

fn db(name: &str, n: u8, entries: Vec<Entry>) -> Db {
    Db { hash: format!("hash-{name}"), association: Some((format!("ede-{name}"), store_key(n))), entries }
}

impl Fake {
    /// Two databases: `work` (active) and `home`, both associated.
    fn new() -> Self {
        let work = db("work", 1, vec![
            Entry { uuid: "w1", title: "Forge", url: "https://forge.example/login", password: "fake-1", totp: "fake-2" },
            Entry { uuid: "w2", title: "Forge (old)", url: "forge.example", password: "fake-other", totp: "" },
            Entry { uuid: "w3", title: "Wifi", url: "", password: "fake-wifi", totp: "" },
        ]);
        let home = db("home", 2, vec![Entry { uuid: "h1", title: "Bank", url: "https://bank.example", password: "fake-home", totp: "fake-home-totp" }]);
        Self(Arc::new(Mutex::new(State {
            running: true,
            locked: false,
            entries_setting: true,
            version_28: true,
            search_all: true,
            notify: false,
            tamper: None,
            passkey_error: None,
            associate_as: Some("ede-new"),
            dbs: vec![work, home],
            active: 0,
            sbox: None,
            confirmed: false,
            out: VecDeque::new(),
            last: None,
            actions: Vec::new(),
            exchanges: 0,
            keys_sent: Vec::new(),
        })))
    }

    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.0.lock().unwrap())
    }

    fn get<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.0.lock().unwrap())
    }

    /// A connection with both associations in the store.
    fn connect(&self) -> (Arc<Connection>, MemoryStore) {
        let store = MemoryStore::new();
        self.get(|s| {
            for (name, d) in [("work", &s.dbs[0]), ("home", &s.dbs[1])] {
                let (id, key) = d.association.clone().unwrap();
                store.insert(BackendId(name.into()), Association { id, key: Secret::new(key.into_bytes()), hash: d.hash.clone() });
            }
        });
        (Connection::with(Box::new(self.clone()), Box::new(store.clone()), Box::new(OsEntropy), Timeouts::default()), store)
    }
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap()
}

fn error(action: &str, code: u32) -> Value {
    json!({ "action": action, "errorCode": code.to_string(), "error": "an error" })
}

impl State {
    fn answer(&mut self, action: &str, inner: &Value) -> Result<Value, u32> {
        if self.locked {
            return Err(1);
        }
        let active = self.active;
        match action {
            "get-databasehash" => Ok(json!({ "hash": self.dbs[active].hash })),
            "test-associate" => {
                let pair = (inner["id"].as_str().unwrap().to_owned(), inner["key"].as_str().unwrap().to_owned());
                if self.dbs[active].association.as_ref() == Some(&pair) {
                    self.confirmed = true;
                    Ok(json!({ "hash": self.dbs[active].hash, "id": pair.0 }))
                } else {
                    Err(8)
                }
            }
            "associate" => {
                let name = self.associate_as.ok_or(11u32)?;
                self.dbs[active].association = Some((name.into(), inner["idKey"].as_str().unwrap().into()));
                Ok(json!({ "hash": self.dbs[active].hash, "id": name }))
            }
            _ if !self.confirmed => Err(8),
            "get-database-entries" => {
                if !self.version_28 {
                    return Err(12);
                }
                if !self.entries_setting {
                    return Err(19);
                }
                Ok(json!({ "entries": self.dbs[active].entries.iter().map(|e| json!({ "title": e.title, "url": e.url, "uuid": e.uuid })).collect::<Vec<_>>() }))
            }
            "get-logins" => {
                let keys: Vec<(String, String)> = inner["keys"].as_array().unwrap().iter().map(|k| (k["id"].as_str().unwrap().into(), k["key"].as_str().unwrap().into())).collect();
                self.keys_sent.push(keys.len());
                let wanted = host(inner["url"].as_str().unwrap()).to_owned();
                let entries: Vec<Value> = self
                    .dbs
                    .iter()
                    .enumerate()
                    .filter(|(i, d)| (self.search_all || *i == active) && d.association.as_ref().is_some_and(|a| keys.contains(a)))
                    .flat_map(|(_, d)| d.entries.iter())
                    .filter(|e| !e.url.is_empty() && host(e.url) == wanted)
                    .map(|e| json!({ "group": "Root", "login": "dev", "name": e.title, "password": e.password, "stringFields": [], "totp": "", "uuid": e.uuid }))
                    .collect();
                if entries.is_empty() {
                    return Err(15);
                }
                Ok(json!({ "count": entries.len(), "entries": entries, "hash": self.dbs[active].hash, "id": "" }))
            }
            "get-totp" => {
                let uuid = inner["uuid"].as_str().unwrap();
                // Not tied to any key; a database not in front only with
                // "search in all opened databases" on, else empty as for an
                // unknown UUID (measured on 2.8.0).
                let search_all = self.search_all;
                let totp = self.dbs.iter().enumerate().filter(|(i, _)| search_all || *i == active).flat_map(|(_, d)| d.entries.iter()).find(|e| e.uuid == uuid).map_or("", |e| e.totp);
                Ok(json!({ "totp": totp }))
            }
            "passkeys-get" => {
                assert!(inner["publicKey"].is_object() && inner["origin"].is_string());
                if let Some(code) = self.passkey_error {
                    return Ok(json!({ "response": { "errorCode": code } }));
                }
                Ok(json!({ "response": { "id": "cred-1", "type": "public-key", "response": { "signature": "fake-3" } } }))
            }
            other => panic!("the adapter sent {other}, which it must never send"),
        }
    }
}

impl Transport for Fake {
    fn send(&mut self, message: &[u8]) -> io::Result<()> {
        let mut s = self.0.lock().unwrap();
        if !s.running {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let outer: Value = serde_json::from_slice(message).unwrap();
        let action = outer["action"].as_str().unwrap().to_owned();
        s.actions.push(action.clone());
        let nonce: [u8; 24] = B64.decode(outer["nonce"].as_str().unwrap()).unwrap().try_into().unwrap();
        let next = increment_nonce(&nonce);
        if s.notify {
            s.out.push_back(br#"{"action":"database-locked"}"#.to_vec());
        }
        if action == "change-public-keys" {
            s.exchanges += 1;
            let server = SecretKey::from([7u8; 32]);
            let client: [u8; 32] = B64.decode(outer["publicKey"].as_str().unwrap()).unwrap().try_into().unwrap();
            s.sbox = Some(client);
            let reply = json!({ "action": action, "nonce": B64.encode(next), "publicKey": B64.encode(server.public_key().as_bytes()), "success": "true", "version": "2.8.0" });
            s.out.push_back(serde_json::to_vec(&reply).unwrap());
            return Ok(());
        }
        let sbox = SalsaBox::new(&PublicKey::from(s.sbox.expect("a sealed message before the key exchange")), &SecretKey::from([7u8; 32]));
        let plain = sbox.decrypt(Nonce::from_slice(&nonce), &B64.decode(outer["message"].as_str().unwrap()).unwrap()[..]).expect("the client sealed with the session key");
        let inner: Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(inner["action"], outer["action"]);
        let reply = match s.answer(&action, &inner) {
            Err(code) => serde_json::to_vec(&error(&action, code)).unwrap(),
            Ok(mut body) => {
                let tamper = s.tamper;
                let (outer_nonce, inner_nonce) = match tamper {
                    Some("nonce") => (nonce, nonce),
                    Some("inner") => (next, nonce),
                    _ => (next, next),
                };
                body["nonce"] = json!(B64.encode(inner_nonce));
                body["success"] = json!("true");
                body["version"] = json!("2.8.0");
                let mut sealed = sbox.encrypt(Nonce::from_slice(&outer_nonce), &serde_json::to_vec(&body).unwrap()[..]).unwrap();
                if tamper == Some("garbage") {
                    sealed[20] ^= 1;
                }
                let reply_action = if tamper == Some("foreign") { "get-logins" } else { action.as_str() };
                let reply = serde_json::to_vec(&json!({ "action": reply_action, "message": B64.encode(sealed), "nonce": B64.encode(outer_nonce) })).unwrap();
                if tamper == Some("replay") {
                    s.last.clone().unwrap_or(reply)
                } else {
                    s.last = Some(reply.clone());
                    reply
                }
            }
        };
        s.out.push_back(reply);
        Ok(())
    }
    fn receive(&mut self, _: Duration) -> io::Result<Vec<u8>> {
        self.0.lock().unwrap().out.pop_front().ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }
    fn reset(&mut self) {
        let mut s = self.0.lock().unwrap();
        s.sbox = None;
        s.confirmed = false;
        s.out.clear();
    }
}

/// The closed [`Attention`] each display hint stands for (#237).
fn attention(reason: &str) -> BackendState {
    let reason = match reason {
        REASON_NOT_ASSOCIATED | REASON_REFUSED => Attention::Association,
        REASON_LIST_SETTING => Attention::Setting,
        REASON_LIST_VERSION => Attention::Version,
        _ => Attention::Other,
    };
    BackendState::NeedsAttention { reason }
}

fn id(s: &str) -> ItemId {
    ItemId(s.into())
}

/// Uses `op` on `item` and returns the one value delivered, as text.
fn take(adapter: &dyn Adapter, item: &str, op: &UseOp) -> Result<(Field, String), AdapterError> {
    let mut sink = Collect(Vec::new());
    use_on(adapter, &id(item), op, &mut sink)?;
    assert_eq!(sink.0.len(), 1, "one value per use");
    let (field, value) = sink.0.pop().unwrap();
    Ok((field, String::from_utf8(value.expose().to_vec()).unwrap()))
}

// ---- flows -----------------------------------------------------------------

#[test]
fn the_active_database_is_open_listed_and_used() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");

    assert_eq!(work.info().kind, BackendKind::Keepass);
    assert_eq!(work.value_channel(), ValueChannel::Sealed);
    assert_eq!(work.state(), BackendState::Open);
    let caps: Vec<Capability> = work.capabilities().into_iter().collect();
    assert_eq!(caps, [Capability::List, Capability::UseLogin, Capability::UseTotp, Capability::UsePasskey]);

    let items = work.list().unwrap();
    let names: Vec<(&str, &str, Vec<String>)> = items.iter().map(|i| (i.id.0.as_str(), i.name.as_str(), i.hosts.clone())).collect();
    assert_eq!(names, [("w1", "Forge", vec!["forge.example".to_owned()]), ("w2", "Forge (old)", vec!["forge.example".to_owned()]), ("w3", "Wifi", vec![])]);

    // Two entries share the host: the one asked for is picked by UUID, and
    // only this database's key went along.
    assert_eq!(take(&work, "w1", &UseOp::Login).unwrap(), (Field::Password, "fake-1".into()));
    assert_eq!(take(&work, "w2", &UseOp::Login).unwrap(), (Field::Password, "fake-other".into()));
    assert!(fake.get(|s| s.keys_sent.iter().all(|&k| k == 1)));
    assert_eq!(take(&work, "w1", &UseOp::Totp).unwrap(), (Field::TotpCode, "fake-2".into()));
    assert_eq!(sign_on(&work, &id("w1"), b"x"), Err(AdapterError::Unsupported(Capability::Sign)));

    // One key exchange for all of it; no write was ever sent.
    assert_eq!(fake.get(|s| s.exchanges), 1);
    let writes = ["set-login", "delete-entry", "create-new-group", "passkeys-register", "lock-database"];
    assert!(fake.get(|s| s.actions.iter().all(|a| !writes.contains(&a.as_str()))));
}

#[test]
fn a_login_is_found_by_url_and_refused_without_one() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    // Not listed yet: refused, nothing sent.
    assert_eq!(take(&work, "w1", &UseOp::Login), Err(AdapterError::Backend(BackendFailure::Refused)));
    assert!(fake.get(|s| s.actions.is_empty()));
    work.list().unwrap();
    assert_eq!(take(&work, "w1", &UseOp::Login).unwrap().1, "fake-1");
    assert_eq!(take(&work, "w3", &UseOp::Login), Err(AdapterError::Backend(BackendFailure::Refused)));
    assert_eq!(take(&work, "nope", &UseOp::Login), Err(AdapterError::Backend(BackendFailure::Refused)));

    // The entry moved to another site since the list: not found again, refused.
    fake.set(|s| {
        s.dbs[0].entries[0].url = "https://elsewhere.example";
        s.dbs[0].entries[1].url = "https://elsewhere.example";
    });
    assert_eq!(take(&work, "w1", &UseOp::Login), Err(AdapterError::NotFound(id("w1"))), "error 15");
    fake.set(|s| {
        s.dbs[0].entries[0].url = "https://forge.example";
        s.dbs[0].entries[0].uuid = "w9";
        s.dbs[0].entries[1].url = "forge.example";
    });
    assert_eq!(take(&work, "w1", &UseOp::Login), Err(AdapterError::NotFound(id("w1"))), "the URL answers, the UUID is gone");
}

#[test]
fn an_inactive_database_says_so_and_still_answers_its_uses() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    let home = connection.adapter(BackendId("home".into()), "Home");

    assert_eq!(home.state(), attention(REASON_INACTIVE));
    assert!(!home.capabilities().contains(&Capability::List));
    assert_eq!(home.list(), Err(AdapterError::Unavailable(attention(REASON_INACTIVE))));
    assert_eq!(take(&home, "h1", &UseOp::Totp), Err(AdapterError::Backend(BackendFailure::Refused)), "never listed as home's");
    assert_eq!(take(&home, "h1", &UseOp::Login), Err(AdapterError::Backend(BackendFailure::Refused)));

    // Brought to the front once, listed, sent back: its logins are reachable.
    fake.set(|s| s.active = 1);
    assert_eq!(home.list().map(|l| l.len()), Ok(1), "confirmed again with home's own association");
    fake.set(|s| s.active = 0);
    assert_eq!(work.state(), BackendState::Open);
    assert_eq!(take(&home, "h1", &UseOp::Login).unwrap().1, "fake-home");
    assert_eq!(take(&home, "h1", &UseOp::Totp).unwrap(), (Field::TotpCode, "fake-home-totp".into()));
    // Without "search in all opened databases" KeePassXC only looks in the
    // one in front: 15 for the login, an empty code for the TOTP.
    fake.set(|s| s.search_all = false);
    assert_eq!(take(&home, "h1", &UseOp::Login), Err(AdapterError::Backend(BackendFailure::Failed)));
    assert_eq!(take(&home, "h1", &UseOp::Totp), Err(AdapterError::Backend(BackendFailure::Failed)));
}

#[test]
fn a_tab_switch_during_a_list_fails_it() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    assert_eq!(work.state(), BackendState::Open);
    // KeePassXC switched tabs since the connection was confirmed.
    fake.set(|s| s.active = 1);
    assert_eq!(work.list(), Err(AdapterError::Unavailable(attention(REASON_INACTIVE))));
    assert_eq!(work.state(), attention(REASON_INACTIVE));
}

#[test]
fn without_the_setting_there_is_no_list() {
    let fake = Fake::new();
    fake.set(|s| s.entries_setting = false);
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    assert_eq!(work.state(), attention(REASON_LIST_SETTING));
    assert!(REASON_LIST_SETTING.contains(LIST_SETTING));
    assert!(!work.capabilities().contains(&Capability::List));
    assert_eq!(work.list(), Err(AdapterError::Unsupported(Capability::List)));
    assert_eq!(take(&work, "w1", &UseOp::Totp), Err(AdapterError::Backend(BackendFailure::Refused)), "a use needs the entry listed as this database's");

    fake.set(|s| {
        s.entries_setting = true;
        s.version_28 = false;
    });
    assert_eq!(work.state(), attention(REASON_LIST_VERSION));
}

#[test]
fn locked_unassociated_and_unknown_databases() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    let home = connection.adapter(BackendId("home".into()), "Home");
    fake.set(|s| s.active = 1);
    home.list().unwrap();
    fake.set(|s| s.active = 0);
    work.list().unwrap();
    // A lock hides which tab is in front: home was last seen in front, then
    // the person clicked the locked work tab. With two associations nobody
    // is called Locked, both are told the front one is.
    fake.set(|s| s.active = 1);
    assert_eq!(home.state(), BackendState::Open);
    fake.set(|s| {
        s.active = 0;
        s.locked = true;
    });
    for backend in [&work, &home] {
        assert_eq!(backend.state(), attention(REASON_FRONT_LOCKED));
        assert_eq!(backend.list(), Err(AdapterError::Unavailable(attention(REASON_FRONT_LOCKED))));
    }
    assert_eq!(take(&work, "w1", &UseOp::Totp), Err(AdapterError::Unavailable(attention(REASON_FRONT_LOCKED))));
    assert_eq!(take(&home, "h1", &UseOp::Totp), Err(AdapterError::Unavailable(attention(REASON_FRONT_LOCKED))));
    // One association: then the lock is its own.
    let single = MemoryStore::new();
    single.insert(BackendId("work".into()), Association { id: "ede-work".into(), key: Secret::new(store_key(1).into_bytes()), hash: "hash-work".into() });
    let alone = Connection::with(Box::new(fake.clone()), Box::new(single), Box::new(OsEntropy), Timeouts::default()).adapter(BackendId("work".into()), "Work");
    assert_eq!(alone.state(), BackendState::Locked);
    assert_eq!(alone.list(), Err(AdapterError::Unavailable(BackendState::Locked)));
    fake.set(|s| s.locked = false);

    let other = connection.adapter(BackendId("other".into()), "Other");
    assert_eq!(other.state(), attention(REASON_NOT_ASSOCIATED));
    assert_eq!(take(&other, "w1", &UseOp::Totp), Err(AdapterError::Unavailable(attention(REASON_NOT_ASSOCIATED))));

    // The active tab is a third database nobody associated.
    fake.set(|s| {
        s.dbs.push(Db { hash: "hash-third".into(), association: None, entries: Vec::new() });
        s.active = 2;
    });
    assert_eq!(work.state(), attention(REASON_ACTIVE_UNKNOWN));
    assert_eq!(take(&work, "w1", &UseOp::Totp), Err(AdapterError::Unavailable(attention(REASON_ACTIVE_UNKNOWN))));

    // The association was removed in KeePassXC: error 8.
    fake.set(|s| {
        s.active = 0;
        s.dbs[0].association = Some(("ede-work".into(), store_key(9)));
    });
    assert_eq!(work.state(), attention(REASON_REFUSED));
}

#[test]
fn associate_stores_the_key_and_refuses_a_second_name_for_a_database() {
    let fake = Fake::new();
    fake.set(|s| s.dbs.push(Db { hash: "hash-new".into(), association: None, entries: vec![Entry { uuid: "n1", title: "New", url: "https://new.example", password: "fake-new", totp: "" }] }));
    let (connection, store) = fake.connect();
    let new = connection.adapter(BackendId("new".into()), "New");
    fake.set(|s| s.active = 2);
    assert_eq!(new.state(), attention(REASON_NOT_ASSOCIATED));

    fake.set(|s| s.associate_as = None);
    assert_eq!(connection.associate(&BackendId("new".into())), Err(AdapterError::Backend(BackendFailure::Failed)));
    assert_eq!(store.len(), 2);

    fake.set(|s| s.associate_as = Some("ede-new"));
    connection.associate(&BackendId("new".into())).unwrap();
    let saved = store.get(&BackendId("new".into())).unwrap();
    assert_eq!((saved.id.as_str(), saved.hash.as_str()), ("ede-new", "hash-new"));
    let kept = fake.get(|s| s.dbs[2].association.clone().unwrap().1);
    assert_eq!(saved.key.expose(), kept.as_bytes(), "KeePassXC keeps the key the store got");
    assert_eq!(B64.decode(saved.key.expose()).unwrap().len(), 32);
    assert_eq!(new.state(), BackendState::Open);
    new.list().unwrap();
    assert_eq!(take(&new, "n1", &UseOp::Login).unwrap().1, "fake-new");

    // The same database again under another name: refused, nothing stored.
    assert_eq!(connection.associate(&BackendId("again".into())), Err(AdapterError::Backend(BackendFailure::Refused)));
    assert!(store.get(&BackendId("again".into())).is_none());
}

#[test]
fn a_passkey_assertion_goes_to_the_sink() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    let request = br#"{"publicKey":{"challenge":"AAAA","rpId":"forge.example","allowCredentials":[]},"origin":"https://forge.example"}"#.to_vec();
    let (field, value) = take(&work, "w1", &UseOp::Passkey { request }).unwrap();
    assert_eq!(field, Field::PasskeyAssertion);
    let assertion: Value = serde_json::from_str(&value).unwrap();
    assert_eq!(assertion["response"]["signature"], "fake-3");
    assert!(matches!(take(&work, "w1", &UseOp::Passkey { request: b"{}".to_vec() }), Err(AdapterError::Backend(_))));
}

#[test]
fn a_passkey_error_inside_the_answer_never_reaches_the_sink() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    let home = connection.adapter(BackendId("home".into()), "Home");
    let request = br#"{"publicKey":{"challenge":"AAAA","rpId":"forge.example"},"origin":"https://forge.example"}"#.to_vec();
    let passkey = UseOp::Passkey { request };
    let mut sink = Collect(Vec::new());
    // KeePassXC answers `{"response":{"errorCode":…}}` with success.
    fake.set(|s| s.passkey_error = Some(22));
    assert_eq!(use_on(&work, &id("w1"), &passkey, &mut sink), Err(AdapterError::Backend(BackendFailure::Refused)));
    fake.set(|s| s.passkey_error = Some(15));
    assert_eq!(use_on(&work, &id("w1"), &passkey, &mut sink), Err(AdapterError::NotFound(id("w1"))));
    assert_eq!(use_on(&home, &id("h1"), &passkey, &mut sink), Err(AdapterError::Backend(BackendFailure::Failed)));
    fake.set(|s| s.passkey_error = Some(4));
    assert_eq!(use_on(&work, &id("w1"), &passkey, &mut sink), Err(AdapterError::Backend(BackendFailure::Failed)));
    assert!(sink.0.is_empty(), "nothing reached the sink");
    fake.set(|s| s.passkey_error = None);
    use_on(&work, &id("w1"), &passkey, &mut sink).unwrap();
    assert_eq!(sink.0.len(), 1);
}

#[test]
fn notifications_before_an_answer_are_skipped() {
    let fake = Fake::new();
    fake.set(|s| s.notify = true);
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    assert_eq!(work.state(), BackendState::Open);
    work.list().unwrap();
    assert_eq!(take(&work, "w1", &UseOp::Login).unwrap().1, "fake-1");
}

#[test]
fn a_bad_answer_is_refused_and_the_next_call_starts_anew() {
    for tamper in ["nonce", "inner", "replay", "garbage", "foreign"] {
        let fake = Fake::new();
        let (connection, _) = fake.connect();
        let work = connection.adapter(BackendId("work".into()), "Work");
        work.list().unwrap();
        assert_eq!(take(&work, "w1", &UseOp::Totp).unwrap().1, "fake-2");
        fake.set(|s| s.tamper = Some(tamper));
        let refused = take(&work, "w1", &UseOp::Totp);
        assert!(matches!(refused, Err(AdapterError::Backend(_))), "{tamper}: {refused:?}");
        fake.set(|s| s.tamper = None);
        assert_eq!(take(&work, "w1", &UseOp::Totp).unwrap().1, "fake-2", "{tamper}");
        assert_eq!(fake.get(|s| s.exchanges), 2, "{tamper}: a new key exchange after the refusal");
    }
}

#[test]
fn an_entry_without_a_code_and_a_refusing_sink() {
    struct Refuse;
    impl Sink for Refuse {
        fn destination(&self) -> Destination {
            Destination::Pipe
        }
        fn accept(&mut self, _: Field, _: Secret) -> Result<(), SinkError> {
            Err(SinkError::Closed)
        }
    }
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    work.list().unwrap();
    assert_eq!(take(&work, "w2", &UseOp::Totp), Err(AdapterError::Backend(BackendFailure::Failed)));
    assert_eq!(use_on(&work, &id("w1"), &UseOp::Totp, &mut Refuse), Err(AdapterError::Sink(SinkError::Closed)));
}

#[test]
fn not_running_when_the_socket_is_gone() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    assert_eq!(work.state(), BackendState::Open);
    fake.set(|s| {
        s.running = false;
        s.sbox = None;
    });
    work.list().unwrap_err();
    assert_eq!(work.state(), BackendState::NotRunning);
}

#[test]
fn a_backend_never_uses_another_databases_entry() {
    let fake = Fake::new();
    let (connection, _) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    let home = connection.adapter(BackendId("home".into()), "Home");
    work.list().unwrap();
    let sent = fake.get(|s| s.actions.len());

    // `get-totp` is tied to no key: home asking for work's UUID would get
    // work's code. Refused before anything is sent, listed or not.
    for op in [UseOp::Totp, UseOp::Login] {
        assert_eq!(take(&home, "w1", &op), Err(AdapterError::Backend(BackendFailure::Refused)));
    }
    fake.set(|s| s.active = 1);
    home.list().unwrap();
    fake.set(|s| s.active = 0);
    let sent = fake.get(|s| s.actions.len()).max(sent);
    for op in [UseOp::Totp, UseOp::Login] {
        assert_eq!(take(&home, "w1", &op), Err(AdapterError::Backend(BackendFailure::Refused)));
    }
    assert_eq!(fake.get(|s| s.actions.len()), sent, "nothing sent for a foreign UUID");

    // A copied database: the same UUID in both, which `get-totp` cannot tell apart.
    fake.set(|s| s.dbs[1].entries.push(Entry { uuid: "w1", title: "Forge (copy)", url: "https://forge.example", password: "fake-copy", totp: "fake-copy-totp" }));
    fake.set(|s| s.active = 1);
    home.list().unwrap();
    fake.set(|s| s.active = 0);
    assert_eq!(take(&home, "w1", &UseOp::Totp), Err(AdapterError::Backend(BackendFailure::Refused)));
    assert_eq!(take(&work, "w1", &UseOp::Totp), Err(AdapterError::Backend(BackendFailure::Refused)));
    // `get-logins` is scoped by key: each gets its own.
    assert_eq!(take(&home, "w1", &UseOp::Login).unwrap().1, "fake-copy");
    assert_eq!(take(&work, "w1", &UseOp::Login).unwrap().1, "fake-1");
}

// ---- no value in any text ---------------------------------------------------

#[test]
fn no_text_of_any_type_carries_a_value() {
    let fake = Fake::new();
    let (connection, store) = fake.connect();
    let work = connection.adapter(BackendId("work".into()), "Work");
    let home = connection.adapter(BackendId("home".into()), "Home");
    let mut texts: Vec<String> = Vec::new();
    let mut sink = Collect(Vec::new());

    texts.push(format!("{:?}", work.state()));
    texts.push(format!("{:?}", work.list()));
    let mut record = |r: Result<(), AdapterError>| {
        texts.push(format!("{r:?}"));
        if let Err(e) = r {
            texts.push(e.to_string());
        }
    };
    record(use_on(&work, &id("w1"), &UseOp::Login, &mut sink));
    record(use_on(&work, &id("w1"), &UseOp::Totp, &mut sink));
    record(use_on(&work, &id("w1"), &UseOp::Passkey { request: br#"{"publicKey":{},"origin":"https://forge.example"}"#.to_vec() }, &mut sink));
    record(use_on(&work, &id("w3"), &UseOp::Login, &mut sink));
    record(use_on(&home, &id("h1"), &UseOp::Login, &mut sink));
    for tamper in ["nonce", "inner", "replay", "garbage", "foreign"] {
        fake.set(|s| s.tamper = Some(tamper));
        record(use_on(&work, &id("w1"), &UseOp::Login, &mut sink));
        record(use_on(&work, &id("w1"), &UseOp::Totp, &mut sink));
    }
    fake.set(|s| {
        s.tamper = None;
        s.locked = true;
    });
    record(use_on(&work, &id("w1"), &UseOp::Login, &mut sink));
    texts.push(format!("{:?}", home.state()));
    texts.push(format!("{work:?} {home:?} {connection:?} {store:?} {:?}", sink.0));
    texts.push(format!("{:?}", store.get(&BackendId("work".into()))));
    texts.push(format!("{:?}", work.info()));
    texts.push(format!("{:?}", fake.get(|s| s.actions.clone())));

    assert_eq!(sink.0.len(), 3, "a login, a code and an assertion reached the sink");
    let values = ["fake-1", "fake-2", "fake-3", "fake-other", "fake-home", "fake-wifi", &store_key(1), &store_key(2)];
    for text in &texts {
        for value in values {
            assert!(!text.contains(value), "{value} leaked into {text}");
        }
    }
    assert!(texts.iter().any(|t| t.contains("Secret")), "the sink's values print as their type");
}

// ---- a real KeePassXC (Linux, by hand) --------------------------------------

/// Against a real, isolated KeePassXC. Never Danny's: the architecture
/// session runs it on Linux in a throwaway setup:
///
/// 1. Own dirs: `export HOME=$T/home XDG_CONFIG_HOME=$T/config
///    XDG_DATA_HOME=$T/data XDG_CACHE_HOME=$T/cache XDG_RUNTIME_DIR=$T/run`
///    (`chmod 700 $T/run`) and a private session bus
///    (`dbus-run-session --`).
/// 2. A throwaway database with a throwaway key file, made from an XML import
///    (`keepassxc-cli import`) whose `<Meta><CustomData>` holds the
///    association as KeePassXC keeps it: key `KPXC_BROWSER_ede-test`, value
///    = a base64 32-byte key; one entry with a URL, password `fake-1` and a
///    TOTP; `$T/config/keepassxc/keepassxc.ini` with `[Browser] Enabled=true,
///    AlwaysAllowAccess=true, SearchInAllDatabases=true,
///    AllowGetDatabaseEntriesRequest=true`.
/// 3. `QT_QPA_PLATFORM=offscreen keepassxc --minimized --keyfile key.keyx
///    --pw-stdin db.kdbx` (the throwaway password on stdin).
/// 4. `KEEPASSXC_SOCKET=$T/run/app/org.keepassxc.KeePassXC/org.keepassxc.KeePassXC.BrowserServer
///    KEEPASSXC_ASSOCIATION_ID=ede-test KEEPASSXC_ASSOCIATION_KEY=<base64>
///    KEEPASSXC_ENTRY_UUID=<hex uuid> cargo test -p ede-secrets --test
///    keepassxc -- --ignored real_keepassxc`
///
/// Precondition: the database holding the association is the one in FRONT
/// (with two open, bring it to the front first); the test checks this and
/// says so. With a second database open, `KEEPASSXC_OTHER_ASSOCIATION_ID`
/// and `_KEY` name its association; without them a placeholder stands in
/// (the cross-database refusal happens before anything is sent either way).
#[cfg(unix)]
#[test]
#[ignore = "needs an isolated KeePassXC; see the comment"]
fn real_keepassxc() {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
    let socket = var("KEEPASSXC_SOCKET");
    let (assoc_id, assoc_key, uuid) = (var("KEEPASSXC_ASSOCIATION_ID"), var("KEEPASSXC_ASSOCIATION_KEY"), var("KEEPASSXC_ENTRY_UUID"));

    // The association's database hash, from the instance itself.
    let hash = Connection::new(Box::new(UnixSocket::new(&socket)), Box::new(MemoryStore::new())).active_database().unwrap();

    let store = MemoryStore::new();
    store.insert(BackendId("work".into()), Association { id: assoc_id.clone(), key: Secret::new(assoc_key.into_bytes()), hash });
    let other_id = std::env::var("KEEPASSXC_OTHER_ASSOCIATION_ID").unwrap_or_else(|_| "ede-placeholder".into());
    let other_key = std::env::var("KEEPASSXC_OTHER_ASSOCIATION_KEY").unwrap_or_else(|_| store_key(9));
    store.insert(BackendId("other".into()), Association { id: other_id, key: Secret::new(other_key.into_bytes()), hash: "not-in-front".into() });
    let connection = Connection::new(Box::new(UnixSocket::new(&socket)), Box::new(store));
    let work = connection.adapter(BackendId("work".into()), "Work");
    let other = connection.adapter(BackendId("other".into()), "Other");
    let state = work.state();
    assert_eq!(state, BackendState::Open, "precondition: the database holding the association {assoc_id} must be in front in KeePassXC (with two open, bring it to the front), with \"Allow limited access to all entries\" on; it says {state:?}");
    let items = work.list().unwrap();
    assert!(items.iter().any(|i| i.id.0 == uuid));
    assert_eq!(take(&work, &uuid, &UseOp::Login).unwrap(), (Field::Password, "fake-1".into()));
    let (field, code) = take(&work, &uuid, &UseOp::Totp).unwrap();
    assert_eq!((field, code.len()), (Field::TotpCode, 6));

    // Fix 1 of the first Linux run: another backend asking for this
    // database's UUID is refused, for the code and the login alike.
    for op in [UseOp::Totp, UseOp::Login] {
        assert_eq!(take(&other, &uuid, &op), Err(AdapterError::Backend(BackendFailure::Refused)));
    }
}
