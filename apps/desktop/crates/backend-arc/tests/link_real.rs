//! One scan signs a computer in, against a real Exponential and the real
//! `exponential` (#ARC-44): its tray half pairs and starts the service, a
//! scripted phone scans, asks and approves with its own account, and the
//! server then lists the computer once, under its one device key. Ignored;
//! run it by hand against a LOCAL server, on a network without the internet:
//! `LINK_REAL_BIN=<exponential> LINK_REAL_SERVER=http://… LINK_REAL_DIR=<empty
//! dir> LINK_REAL_ROUNDS=10 cargo test -p backend-arc --test link_real --
//! --ignored --nocapture`. It prints counts and states, never a secret.
//!
//! `LINK_REAL_SERVER=stand-in` takes the small server in `rig` instead of a
//! real one: `.github/workflows/smoke-arc-windows.yml` runs it so on Windows.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api::accounts::AuthStore;
use api::login::AuthClient;
use arc_proto::sealed::Command;
use enet_core::EndpointId;
use serde_json::{json, Value};

use phone::{Info, Phone};
use rig::service_at;

mod phone;
mod rig;
mod stops;

/// One call to the server, as the phone's account and from an address of its
/// own: the server takes 5 codes in 10 minutes from one.
fn call(server: &str, token: Option<&str>, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let host = server.strip_prefix("http://").expect("a local http server");
    let mut stream = TcpStream::connect(host).expect("the server");
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    let bearer = token.map(|token| format!("Authorization: Bearer {token}\r\n")).unwrap_or_default();
    let mut from = [0u8; 3];
    getrandom::fill(&mut from).unwrap();
    // 1.0: the answer comes in one piece.
    write!(stream, "{method} {path} HTTP/1.0\r\nHost: {host}\r\nOrigin: {server}\r\nX-Forwarded-For: 10.{}.{}.{}\r\n{bearer}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", from[0], from[1], from[2], body.len()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").expect("an answer");
    let status = head.split_whitespace().nth(1).and_then(|status| status.parse().ok()).expect("a status");
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

/// The person: an account and what their phone does with it.
struct Person {
    server: String,
    token: String,
}

impl Person {
    fn new(server: &str, who: &str) -> Person {
        let mut password = [0u8; 16];
        getrandom::fill(&mut password).unwrap();
        let sign_up = json!({"email": format!("{who}@example.test"), "password": hex::encode(password), "name": who});
        let (status, said) = call(server, None, "POST", "/api/auth/sign-up/email", Some(sign_up));
        assert_eq!(status, 200, "sign up");
        Person { server: server.into(), token: said["token"].as_str().expect("a session").into() }
    }

    /// Claims the code, then answers it.
    fn answer(&self, code: &str, how: &str) {
        let body = json!({"userCode": code});
        let steps = [("GET", format!("/api/auth/device?user_code={code}"), None), ("POST", format!("/api/auth/device/{how}"), Some(body))];
        for (method, path, body) in steps {
            let (status, said) = call(&self.server, Some(&self.token), method, &path, body);
            assert_eq!((status, said["error"].as_str()), (200, None), "{method} to {how}");
        }
    }

    fn approve(&self, code: &str) {
        self.answer(code, "approve");
    }

    fn decline(&self, code: &str) {
        self.answer(code, "deny");
    }

    /// The keys of the computers in the account.
    fn computers(&self) -> Vec<String> {
        let (status, said) = call(&self.server, Some(&self.token), "GET", "/api/trpc/devices.mine", None);
        assert_eq!(status, 200, "devices.mine");
        let rows = said["result"]["data"].as_array().expect("devices").clone();
        rows.iter().map(|row| row["publicKey"].as_str().unwrap_or("no key").to_string()).collect()
    }

    /// The ids of the account's keys.
    fn keys(&self) -> Vec<String> {
        let (status, said) = call(&self.server, Some(&self.token), "GET", "/api/trpc/users.listPersonalApiKeys", None);
        assert_eq!(status, 200, "users.listPersonalApiKeys");
        let rows = said["result"]["data"]["keys"].as_array().expect("keys").clone();
        rows.iter().map(|row| row["id"].as_str().expect("an id").to_string()).collect()
    }

    /// How often the server lists the computer of `dir`, once it does; the
    /// service registers it a moment after the sign-in.
    fn lists(&self, dir: &Path) -> usize {
        until("the computer in the account", || {
            let key = api::device_identity::machine_public_key(dir, dir)?;
            let times = self.computers().iter().filter(|listed| **listed == key).count();
            (times > 0).then_some(times)
        })
    }
}

/// The ids of the keys this computer keeps.
fn kept_keys(dir: &Path) -> Vec<String> {
    let store = api::token_store::TokenStore::new(dir.into());
    let accounts = std::fs::read_dir(dir.join("accounts")).into_iter().flatten().flatten();
    accounts.flat_map(|account| store.key_ids(&account.file_name().to_string_lossy())).map(|id| id.expect("its id")).collect()
}

/// Every log below `dir`: how many, and those that name `who`.
fn logs(dir: &Path, who: &str) -> (usize, Vec<PathBuf>) {
    let (mut count, mut named, mut dirs) = (0, Vec::new(), vec![dir.to_path_buf()]);
    while let Some(dir) = dirs.pop() {
        for file in std::fs::read_dir(dir).unwrap().flatten() {
            let path = file.path();
            if file.file_type().unwrap().is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().contains(".log") {
                count += 1;
                if String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(who) {
                    named.push(path);
                }
            }
        }
    }
    (count, named)
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(seen) = look() {
            return seen;
        }
        assert!(start.elapsed() < Duration::from_secs(90), "{what}: not within 90 s");
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// `exponential __tray` with a data dir of its own; it runs the service too.
struct Tray {
    child: Child,
    stdin: ChildStdin,
    state: Arc<Mutex<Value>>,
    dir: PathBuf,
}

impl Tray {
    fn start(bin: &str, server: &str, dir: &Path) -> Tray {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{\"cliAutoUpdate\": false}\n").unwrap();
        let log = std::fs::File::options().create(true).append(true).open(dir.join("tray.log")).unwrap();
        let mut child = Process::new(bin)
            .arg("__tray")
            .env("EXP_DATA_DIR", dir)
            .env("EXP_INSTANCE", server)
            .env("EXP_RUN_SCOPE", "off")
            .env("EXP_DIAGNOSTICS", "0")
            .env("RUST_LOG", "info")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .expect("the tray's program");
        let state = Arc::new(Mutex::new(Value::Null));
        let (stdin, stdout, told) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), state.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(state) = serde_json::from_str::<Value>(&line).ok().filter(|line| line.get("tray").is_some()) {
                    *told.lock().unwrap() = state;
                }
            }
        });
        Tray { child, stdin, state, dir: dir.into() }
    }

    fn press(&mut self, press: Value) {
        writeln!(self.stdin, "{press}").unwrap();
    }

    fn shows(&self, what: &str, look: impl Fn(&Value) -> Option<String>) -> String {
        until(what, || look(&self.state.lock().unwrap()))
    }

    /// The setup window says this somewhere.
    fn says(&self, words: &str) {
        self.shows(words, |state| state["setup"].to_string().contains(words).then(String::new));
    }

    fn account(&self) -> Option<String> {
        let accounts = AuthStore::load(self.dir.clone()).signed_in_accounts();
        assert!(accounts.len() <= 1);
        accounts.into_iter().next().map(|account| account.email)
    }
}

/// How many of the ARC's workers outlived their service.
static LEFT_OVER: AtomicUsize = AtomicUsize::new(0);

impl Drop for Tray {
    fn drop(&mut self) {
        // The service is the tray's own child here, by its pidfile.
        let service = runner_core::host::daemon_pid(&self.dir);
        let _ = writeln!(self.stdin, "{}", json!({"do": "quit"}));
        let _ = self.child.wait();
        if let Some(pid) = service {
            rig::stop(pid);
            until("the service ended", || runner_core::host::daemon_pid(&self.dir).is_none().then_some(()));
            LEFT_OVER.fetch_add(usize::from(rig::left_over(&self.dir).is_some()), Ordering::SeqCst);
        }
    }
}

/// Scans what the tray shows and pairs, until the phone may ask.
async fn scan(tray: &Tray, phone: &mut Phone, other: &Phone) -> EndpointId {
    let link = tokio::task::block_in_place(|| tray.shows("the code to scan", |state| state["setup"]["data"]["link"].as_str().map(str::to_string)));
    let computer = phone.pair(&link, other).await;
    for addr in tokio::task::block_in_place(|| until("the service's ports", || service_at(&tray.dir))) {
        phone.meet(computer, addr);
        other.meet(computer, addr);
    }
    computer
}

/// "Disconnect" beside the phone, in Settings: nobody is there for it any
/// more, and the account stays.
async fn disconnects(tray: &mut Tray, phone: &Phone, computer: EndpointId) {
    let id = tokio::task::block_in_place(|| {
        tray.shows("the phone and the account", |state| {
            let rows = state["settings"]["connected"].as_array()?;
            let first = rows.first().filter(|row| row["title"] == "Anna's iPhone" && row["button"] == "Disconnect")?;
            let last = rows.last().filter(|row| row["detail"].as_str().is_some_and(|email| email.contains('@')) && row["button"] == "Sign out");
            last.and(first["id"].as_str()).map(str::to_string)
        })
    });
    let stores = std::fs::read_dir(tray.dir.join("arc")).map_or(0, Iterator::count);
    tray.press(json!({"do": "connected", "what": "phone", "id": id}));
    tokio::task::block_in_place(|| tray.says("Disconnect Anna's iPhone?"));
    assert!(phone.say(computer, Command::AgentLink).await, "only asked so far");
    let from = Instant::now();
    tokio::task::block_in_place(|| {
        tray.shows("the account's part", |state| {
            let data = &state["setup"]["data"];
            (data["button"] == "Disconnect" && data["signOut"] == false && data["account"].as_str()?.contains('@')).then(String::new)
        })
    });
    // Ticked and unticked again: the account stays.
    for (on, button) in [(true, "Disconnect and sign out"), (false, "Disconnect")] {
        tray.press(json!({"do": "leave", "value": on}));
        tokio::task::block_in_place(|| tray.shows(button, |state| (state["setup"]["data"]["button"] == button).then(String::new)));
    }
    tray.press(json!({"do": "disconnect"}));
    tokio::task::block_in_place(|| tray.shows("no ARC", |state| (state["tray"]["noArc"] == true && state["setup"].is_null()).then(String::new)));
    let took = from.elapsed();
    assert!(!phone.say(computer, Command::AgentLink).await, "nobody is there");
    let left = std::fs::read_dir(tray.dir.join("arc")).map_or(0, Iterator::count);
    assert!(tray.account().is_some() && runner_core::host::daemon_pid(&tray.dir).is_some());
    println!("disconnected in {took:?}: the phone reaches nothing, {stores} pairings kept before, {left} after, the account stays");
}

fn code(info: &Info, server: &str) -> String {
    let (state, from, code) = info;
    assert_eq!((state.as_str(), from.as_deref()), ("confirm", Some(server)));
    code.clone().expect("a code")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn one_scan_against_a_real_server() {
    let set = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let (bin, server, root) = (set("LINK_REAL_BIN"), set("LINK_REAL_SERVER"), PathBuf::from(set("LINK_REAL_DIR")));
    let (server, stand_in) = match server.as_str() {
        "stand-in" => {
            let (base, stand_in) = rig::serve();
            (base, Some(stand_in))
        }
        _ => (server, None),
    };
    println!("the server is {}", if stand_in.is_some() { "the stand-in" } else { "a real one" });
    let rounds: usize = set("LINK_REAL_ROUNDS").parse().unwrap();
    let mut seed = [0u8; 2];
    getrandom::fill(&mut seed).unwrap();
    let who = format!("anna-{}", hex::encode(seed));
    let anna = Person::new(&server, &who);
    let secrets = [anna.token.as_str(), "@example.test"];
    let wait = |what: Duration| tokio::time::sleep(what);

    // New computers, one after the other.
    let (mut signed_in, mut slowest) = (0, Duration::ZERO);
    for round in 0..rounds {
        let mut phone = Phone::new(seed[0], seed[1], rig::net(), &secrets).await;
        let other = Phone::new(seed[0].wrapping_add(1), seed[1], rig::net(), &[]).await;
        let mut tray = Tray::start(&bin, &server, &root.join(format!("new-{round}")));
        let from = Instant::now();
        let computer = scan(&tray, &mut phone, &other).await;
        let asked = phone.asks(computer).await;
        anna.approve(&code(&asked, &server));
        assert_eq!(phone.ends().await, "done");
        slowest = slowest.max(from.elapsed());
        let times = tokio::task::block_in_place(|| anna.lists(&tray.dir));
        assert_eq!((times, anna.computers().len()), (1, round + 1), "one computer, one device");
        assert!(tray.account().is_some());
        assert_eq!(phone.asks(computer).await.0, "already");
        tray.press(json!({"do": "later"}));
        if round == 0 {
            disconnects(&mut tray, &phone, computer).await;
        }
        signed_in += 1;
        println!("round {}: signed in, listed {times}x", round + 1);
    }
    println!("new computers: {rounds} attempts, {signed_in} signed in, {} failed; slowest scan to done {slowest:?}", rounds - signed_in);

    // One computer: another phone, cancelled, declined, signed in, signed
    // out, started again.
    let mut phone = Phone::new(seed[0], seed[1], rig::net(), &secrets).await;
    let mut other = Phone::new(seed[0].wrapping_add(1), seed[1], rig::net(), &[]).await;
    let dir = root.join("same");
    let mut tray = Tray::start(&bin, &server, &dir);
    let computer = scan(&tray, &mut phone, &other).await;
    let first = code(&phone.asks(computer).await, &server);
    tokio::task::block_in_place(|| tray.says("Confirm on your phone"));
    println!("another phone: {}", other.asks(computer).await.0);
    assert!(phone.say(computer, Command::AgentLinkCancel).await);
    assert_eq!(phone.ends().await, "failed");
    tokio::task::block_in_place(|| tray.says("Sign in to Exponential"));
    let second = code(&phone.asks(computer).await, &server);
    assert_ne!(first, second);
    anna.decline(&second);
    assert_eq!(phone.ends().await, "failed");
    assert_eq!(tray.account(), None);
    println!("cancelled, declined: signed out");
    anna.approve(&code(&phone.asks(computer).await, &server));
    assert_eq!(phone.ends().await, "done");
    let times = tokio::task::block_in_place(|| anna.lists(&dir));
    assert_eq!((times, anna.computers().len()), (1, rounds + 1));
    println!("signed in after both: listed {times}x");

    let keys = kept_keys(&dir);
    assert!(!keys.is_empty() && keys.iter().all(|key| anna.keys().contains(key)), "the computer's keys");
    let before = anna.keys().len();
    tray.press(json!({"do": "connected", "what": "account", "id": "exponential"}));
    tokio::task::block_in_place(|| until("signed out", || tray.account().is_none().then_some(())));
    wait(Duration::from_secs(3)).await;
    assert!(runner_core::host::daemon_pid(&dir).is_some(), "the service goes on");
    assert_eq!(phone.asks(computer).await.0, "local");
    println!("signed out: the service runs, the phone gets `local`");
    let left = anna.keys();
    assert!(keys.iter().all(|key| !left.contains(key)) && kept_keys(&dir).is_empty());
    assert_eq!(left.len(), before - keys.len(), "the other computers keep theirs");
    println!("signed out: its {} keys are revoked, the other computers' {} stay", keys.len(), left.len());

    // The person signs in at the computer: still the same one device.
    drop(tray);
    let grant = tokio::task::block_in_place(|| AuthClient::new().request_device_code(&server).expect("a code"));
    anna.approve(&grant.user_code);
    let signed = tokio::task::block_in_place(|| {
        let client = AuthClient::new();
        let token = client.wait_for_device(&server, &grant, &|| false)?;
        client.sign_in_computer(&dir, &server, &token, &|| false)
    });
    assert_eq!(signed, Ok(()));
    let tray = Tray::start(&bin, &server, &dir);
    let mut service = Process::new(&bin)
        .arg("daemon")
        .env("EXP_DATA_DIR", &dir)
        .env("EXP_INSTANCE", &server)
        .env("EXP_RUN_SCOPE", "off")
        .env("EXP_DIAGNOSTICS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    tokio::task::block_in_place(|| until("the service", || runner_core::host::daemon_pid(&dir)));
    wait(Duration::from_secs(10)).await;
    let times = tokio::task::block_in_place(|| anna.lists(&dir));
    assert_eq!((times, anna.computers().len()), (1, rounds + 1));
    println!("signed in again after a restart: listed {times}x, {} computers in all", anna.computers().len());
    drop(tray);
    let _ = service.wait();
    let (count, named) = logs(&root, &who);
    assert!(count > 0 && named.is_empty(), "the address is in {named:?}");
    println!("{count} logs, none names the account");
    if let Some(stand_in) = stand_in {
        println!("asked for and not there: {:?}", stand_in.lock().unwrap().unknown);
    }
    assert_eq!(LEFT_OVER.load(Ordering::SeqCst), 0, "all of the above passed, but workers ran on without their service");
}

/// "Disconnect and sign out": the phone reaches nothing, and the computer's
/// session and key are gone from the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn disconnect_and_sign_out() {
    let set = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let (bin, server, root) = (set("LINK_REAL_BIN"), set("LINK_REAL_SERVER"), PathBuf::from(set("LINK_REAL_DIR")));
    let server = if server == "stand-in" { rig::serve().0 } else { server };
    let mut seed = [0u8; 2];
    getrandom::fill(&mut seed).unwrap();
    let who = format!("berta-{}", hex::encode(seed));
    let berta = Person::new(&server, &who);
    let sessions = || {
        let (status, said) = call(&server, Some(&berta.token), "GET", "/api/auth/list-sessions", None);
        // Only the stand-in counts them: a real server lists no sign-ins.
        if status == 404 {
            return 0;
        }
        assert_eq!(status, 200, "list-sessions");
        said.as_array().expect("sessions").len()
    };
    let (sessions_before, keys_before) = (sessions(), berta.keys().len());
    let secrets = [berta.token.as_str(), "@example.test"];
    let mut phone = Phone::new(seed[0], seed[1], rig::net(), &secrets).await;
    let other = Phone::new(seed[0].wrapping_add(1), seed[1], rig::net(), &[]).await;
    let mut tray = Tray::start(&bin, &server, &root.join("out"));
    let computer = scan(&tray, &mut phone, &other).await;
    berta.approve(&code(&phone.asks(computer).await, &server));
    assert_eq!(phone.ends().await, "done");
    tokio::task::block_in_place(|| berta.lists(&tray.dir));
    let keys = kept_keys(&tray.dir);
    let (sessions_in, keys_in) = (sessions(), berta.keys());
    assert!(!keys.is_empty() && keys.iter().all(|key| keys_in.contains(key)));
    println!("signed in: sessions {sessions_before} -> {sessions_in}, keys {keys_before} -> {}", keys_in.len());
    tray.press(json!({"do": "later"}));
    let id = tokio::task::block_in_place(|| {
        tray.shows("the phone", |state| {
            let row = state["settings"]["connected"].as_array()?.iter().find(|row| row["title"] == "Anna's iPhone")?.clone();
            row["id"].as_str().map(str::to_string)
        })
    });
    tray.press(json!({"do": "connected", "what": "phone", "id": id}));
    tokio::task::block_in_place(|| tray.shows("nothing ticked", |state| (state["setup"]["data"]["signOut"] == false).then(String::new)));
    let from = Instant::now();
    // In one go: the tick counts, also before the button says so.
    tray.press(json!({"do": "leave", "value": true}));
    tray.press(json!({"do": "disconnect"}));
    tokio::task::block_in_place(|| tray.shows("no ARC", |state| (state["tray"]["noArc"] == true && state["setup"].is_null()).then(String::new)));
    let took = from.elapsed();
    assert!(!phone.say(computer, Command::AgentLink).await, "nobody is there");
    assert_eq!(tray.account(), None);
    let (sessions_after, keys_after) = (sessions(), berta.keys());
    println!("disconnected and signed out in {took:?}: sessions {sessions_after}, keys {}, kept here {}", keys_after.len(), kept_keys(&tray.dir).len());
    assert!(keys.iter().all(|key| !keys_after.contains(key)) && kept_keys(&tray.dir).is_empty());
    assert_eq!((sessions_after, keys_after.len()), (sessions_before, keys_before));
    let connected = tray.state.lock().unwrap()["settings"]["connected"].clone();
    println!("still in Settings: {connected}");
    drop(tray);
    let (count, named) = logs(&root.join("out"), &who);
    assert!(count > 0 && named.is_empty(), "the address is in {named:?}");
    println!("{count} logs, none names the account");
}
