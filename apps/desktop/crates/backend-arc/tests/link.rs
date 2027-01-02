//! One scan pairs and signs the computer in (#ARC-44, amendments 26): a phone
//! pairs over real eNet nodes on localhost, asks the real worker with
//! `agent.link`, approves the code it gets at a stand-in server, and the
//! computer has that account. Which phone may, and when it ends, is
//! `src/link.rs`'s own tests.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::accounts::AuthStore;
use api::login::{DeviceCodeGrant, DeviceSignInError};
use arc_proto::sealed::Command;
use backend_arc::here::Here;
use backend_arc::kind::{disconnected, pair_new, AddArgs, ArcKind, Settings};
use backend_arc::link::{ComputerSignIn, SignIn, FILE};
use backend_arc::pair::Progress;
use backend_arc::sign_in::{AgentSignIn, Attempt, Why};
use backend_arc::worker::{self, Disconnected, WorkerConfig};
use device_registry::Answer;
use enet_core::{EndpointId, NetConfig};
use runner_core::backends::{Entry, Kind as _, Registry, Worker, WorkerMode};
use serde_json::{json, Value};

use phone::{Phone, WAIT};

mod phone;

const EMAIL: &str = "anna@example.test";
const TOKEN: &str = "session-token-of-this-test";
const DEVICE_CODE: &str = "polling-code-of-this-test";

/// Exponential, as far as a device sign-in goes.
#[derive(Default)]
struct Server {
    codes: usize,
    approved: bool,
    declined: bool,
    signed_out: usize,
    /// Who signed in is asked, and the answer waits while `hold`.
    asked: bool,
    hold: bool,
}

fn serve() -> (String, Arc<Mutex<Server>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = Arc::new(Mutex::new(Server::default()));
    let state = server.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some((_, n)) = line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")) {
                    length = n.trim().parse().unwrap_or(0);
                }
                head += &line;
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            if head.contains(" /api/auth/get-session ") {
                state.lock().unwrap().asked = true;
                while state.lock().unwrap().hold {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            let (status, answer) = answer(&mut state.lock().unwrap(), &head);
            let answer = answer.to_string();
            let _ = write!(
                reader.get_mut(),
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (base, server)
}

fn answer(server: &mut Server, head: &str) -> (u16, Value) {
    let path = head.split_whitespace().nth(1).unwrap_or_default();
    match path {
        "/api/auth/device/code" => {
            server.codes += 1;
            server.approved = false;
            server.declined = false;
            let code = json!({"device_code": DEVICE_CODE, "user_code": format!("CODE234{}", server.codes), "verification_uri": "/auth/device", "expires_in": 600, "interval": 1});
            (200, code)
        }
        "/api/auth/device/token" if server.approved => (200, json!({"access_token": TOKEN})),
        "/api/auth/device/token" if server.declined => (400, json!({"error": "access_denied"})),
        "/api/auth/device/token" => (400, json!({"error": "authorization_pending"})),
        "/api/auth/get-session" => (200, json!({"user": {"id": "user-a", "email": EMAIL}})),
        "/api/auth/sign-out" => {
            server.signed_out += 1;
            (200, json!({"success": true}))
        }
        _ => (404, json!({})),
    }
}

fn state(state: &str) -> phone::Info {
    (state.into(), None, None)
}

/// The real worker under `dir`, until it is dropped.
struct Computer {
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    addr: SocketAddr,
}

impl Computer {
    fn start(dir: &Path, settings: &Settings, instance: &str, runs: &Arc<Mutex<Vec<PathBuf>>>) -> Computer {
        let runs = runs.clone();
        let sign_in = ComputerSignIn {
            machine_dir: dir.to_path_buf(),
            instance: instance.into(),
            signed_in: Some(Arc::new(move |dir| runs.lock().unwrap().push(dir.to_path_buf()))),
        };
        Self::signing_in(dir, settings, Arc::new(sign_in))
    }

    fn signing_in(dir: &Path, settings: &Settings, sign_in: Arc<dyn SignIn>) -> Computer {
        Self::with_agents(dir, settings, sign_in, None)
    }

    fn with_agents(dir: &Path, settings: &Settings, sign_in: Arc<dyn SignIn>, agent_sign_in: Option<Arc<dyn AgentSignIn>>) -> Computer {
        // A port that is free now: the phone must know where to call.
        let addr = UdpSocket::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap();
        let cfg = WorkerConfig {
            machine_dir: dir.to_path_buf(),
            store: settings.store.clone(),
            agent: settings.agent,
            cwd: dir.to_path_buf(),
            language: "en".into(),
            speech_exe: None,
            net: NetConfig { bind_addr: Some(addr), ..NetConfig::local_only() },
            genui: None,
            sign_in,
            agent_sign_in,
            disconnected: {
                let (dir, device) = (dir.to_path_buf(), settings.device.clone());
                Disconnected(Arc::new(move || disconnected(&dir, &device)))
            },
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let worker = std::thread::spawn(move || {
            worker::run(cfg, &|| stopping.load(Ordering::SeqCst), &|| false, &|_| ()).expect("the worker runs");
        });
        Computer { stop, worker: Some(worker), addr }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn emails(dir: &Path) -> Vec<String> {
    AuthStore::load(dir.to_path_buf()).signed_in_accounts().into_iter().map(|account| account.email).collect()
}

/// The pairing, as `arcd pair`, the tray app and the Agent page do it, kept
/// in the computer's backends.
async fn scan(dir: &Path, phone: &mut Phone, other: &Phone) -> (EndpointId, Entry, Settings) {
    let (show, shown) = tokio::sync::oneshot::channel();
    let pairing = {
        let (dir, mut show) = (dir.to_path_buf(), Some(show));
        let args = AddArgs {
            name: "MacBook Pro".into(),
            cwd: dir.clone(),
            speech: false,
            local: true,
            timeout: WAIT,
            ..AddArgs::parse(&[]).unwrap()
        };
        tokio::task::spawn_blocking(move || {
            pair_new(&dir, &args, std::future::pending(), |progress| {
                if let Progress::Waiting(waiting) = progress {
                    let _ = show.take().map(|show| show.send(waiting.link));
                }
            })
        })
    };
    let computer = phone.pair(&shown.await.unwrap(), other).await;
    let (config, answer) = pairing.await.unwrap().unwrap();
    assert_eq!(answer, Answer::Exponential);
    let entry: Entry = serde_json::from_value(json!({"id": "arc", "kind": "arc", "config": config})).unwrap();
    Registry { backends: vec![entry.clone()], ..Registry::default() }.save(dir).unwrap();
    let settings = Settings::of(&entry, dir).unwrap();
    assert!(settings.store.file(FILE).exists());
    (computer, entry, settings)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_scan_pairs_and_signs_in() {
    let dir = std::env::temp_dir().join(format!("arc-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (instance, server) = serve();
    let mut phone = Phone::new(0x41, 0x5a, NetConfig::local_only(), &[TOKEN, DEVICE_CODE, EMAIL]).await;
    let mut other = Phone::new(0x43, 0x5a, NetConfig::local_only(), &[]).await;

    let (computer, _, settings) = scan(&dir, &mut phone, &other).await;

    // The service starts and the phone comes back.
    let runs = Arc::default();
    let up = Computer::start(&dir, &settings, &instance, &runs);
    phone.meet(computer, up.addr);
    other.meet(computer, up.addr);
    assert_eq!(other.asks(computer).await, state("local"), "only the phone that scanned");
    assert!(!settings.store.file(FILE).exists());

    // Declined, then cancelled: signed out and usable.
    let confirm = |n: usize| ("confirm".to_string(), Some(instance.clone()), Some(format!("CODE234{n}")));
    assert_eq!(phone.asks(computer).await, confirm(1));
    assert_eq!(Here::load(settings.store.dir()).link, Some(backend_arc::here::Link::Confirm));
    server.lock().unwrap().declined = true;
    assert_eq!(phone.ends().await, "failed");
    assert_eq!(phone.asks(computer).await, confirm(2));
    assert!(phone.say(computer, Command::AgentLinkCancel).await);
    assert_eq!(phone.ends().await, "failed");
    assert!(emails(&dir).is_empty() && runs.lock().unwrap().is_empty());

    // Approved, then cancelled before it is kept: that session is ended.
    assert_eq!(phone.asks(computer).await, confirm(3));
    {
        let mut server = server.lock().unwrap();
        (server.approved, server.hold, server.asked) = (true, true, false);
    }
    while !server.lock().unwrap().asked {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(phone.say(computer, Command::AgentLinkCancel).await);
    tokio::time::sleep(Duration::from_secs(1)).await;
    server.lock().unwrap().hold = false;
    assert_eq!(phone.ends().await, "failed");
    assert_eq!(server.lock().unwrap().signed_out, 1);
    assert!(emails(&dir).is_empty() && runs.lock().unwrap().is_empty());

    // Approved: this computer has the account and the host runs it.
    assert_eq!(phone.asks(computer).await, confirm(4));
    server.lock().unwrap().approved = true;
    assert_eq!(phone.ends().await, "done");
    assert_eq!(emails(&dir), [EMAIL]);
    assert_eq!(*runs.lock().unwrap(), std::slice::from_ref(&dir));
    assert_eq!(phone.asks(computer).await, state("already"));
    assert_eq!(server.lock().unwrap().codes, 4);

    // Signed out and started again: that scan is used up.
    drop(up);
    let auth = AuthStore::load(dir.clone());
    for account in auth.signed_in_accounts() {
        auth.sign_out(&account.id);
    }
    let up = Computer::start(&dir, &settings, &instance, &runs);
    phone.meet(computer, up.addr);
    assert_eq!(phone.asks(computer).await, state("local"));
    assert!(emails(&dir).is_empty());
    let server = server.lock().unwrap();
    assert_eq!((server.codes, server.signed_out), (4, 1));
    drop(server);
    drop(up);
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Disconnect" on the computer: the attempt that runs keeps no account, the
/// worker ends by itself, the phone reaches nothing and nothing stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_ends_everything_the_phone_could_do() {
    let dir = std::env::temp_dir().join(format!("arc-disconnect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (instance, server) = serve();
    let mut phone = Phone::new(0x45, 0x5b, NetConfig::local_only(), &[TOKEN, DEVICE_CODE, EMAIL]).await;
    let other = Phone::new(0x47, 0x5b, NetConfig::local_only(), &[]).await;
    let (computer, entry, settings) = scan(&dir, &mut phone, &other).await;

    // The computer shows the phone that scanned first.
    let names: Vec<String> = settings.phones().into_iter().map(|phone| phone.name).collect();
    assert_eq!(names, ["Anna's iPhone", "A phone with a very long name 32"]);
    assert_eq!(settings.scanned.as_deref(), Some(settings.phones()[0].id.as_str()));

    let runs = Arc::default();
    let mut up = Computer::start(&dir, &settings, &instance, &runs);
    phone.meet(computer, up.addr);
    assert_eq!(phone.asks(computer).await.0, "confirm");
    // The phone approved, and the computer is about to keep the account.
    {
        let mut server = server.lock().unwrap();
        (server.approved, server.hold, server.asked) = (true, true, false);
    }
    while !server.lock().unwrap().asked {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // An unreadable list says nothing: the worker goes on.
    let list = dir.join("backends.json");
    let kept = std::fs::read(&list).unwrap();
    std::fs::write(&list, "{").unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!up.worker.as_ref().unwrap().is_finished());
    std::fs::write(&list, kept).unwrap();

    let mut backends = Registry::load(&dir).unwrap().unwrap();
    backends.remove("arc").unwrap();
    backends.save(&dir).unwrap();
    server.lock().unwrap().hold = false;
    let ended = std::time::Instant::now();
    while !up.worker.as_ref().unwrap().is_finished() {
        assert!(ended.elapsed() < WAIT, "the worker ends by itself");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    up.worker.take().unwrap().join().unwrap();
    ArcKind::default().removed(&entry, &dir);
    while server.lock().unwrap().signed_out == 0 {
        assert!(ended.elapsed() < WAIT, "the approved session is ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(emails(&dir).is_empty() && runs.lock().unwrap().is_empty());
    assert!(!settings.store.dir().exists(), "no identity, no device list, no scan");
    assert!(!phone.say(computer, Command::AgentLink).await, "nobody is there");
    // A pairing that shows nothing any more still has its row.
    assert_eq!(settings.phones().len(), 1);
    drop(up);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Breaks off a second after it was told to.
struct Slow {
    real: ComputerSignIn,
    ended: Arc<AtomicBool>,
}

impl SignIn for Slow {
    fn server(&self) -> String {
        self.real.server()
    }

    fn signed_in(&self) -> bool {
        self.real.signed_in()
    }

    fn start(&self) -> Result<DeviceCodeGrant, DeviceSignInError> {
        self.real.start()
    }

    fn finish(&self, grant: &DeviceCodeGrant, stopped: &dyn Fn() -> bool) -> Result<(), DeviceSignInError> {
        let result = self.real.finish(grant, stopped);
        std::thread::sleep(Duration::from_secs(1));
        self.ended.store(true, Ordering::SeqCst);
        result
    }
}

/// A stop while the phone signs this computer in: the worker ends after the
/// attempt, which may still have to end its session on the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_waits_for_the_sign_in_to_break_off() {
    let dir = std::env::temp_dir().join(format!("arc-stop-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (instance, _server) = serve();
    let mut phone = Phone::new(0x49, 0x5c, NetConfig::local_only(), &[TOKEN, DEVICE_CODE, EMAIL]).await;
    let other = Phone::new(0x4b, 0x5c, NetConfig::local_only(), &[]).await;
    let (computer, _, settings) = scan(&dir, &mut phone, &other).await;

    let ended = Arc::new(AtomicBool::new(false));
    let real = ComputerSignIn { machine_dir: dir.clone(), instance, signed_in: None };
    let up = Computer::signing_in(&dir, &settings, Arc::new(Slow { real, ended: ended.clone() }));
    phone.meet(computer, up.addr);
    assert_eq!(phone.asks(computer).await.0, "confirm");
    assert!(!ended.load(Ordering::SeqCst));
    tokio::task::block_in_place(|| drop(up));
    assert!(ended.load(Ordering::SeqCst), "the worker ended before the sign-in did");
    assert!(emails(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Claude's sign-in, played: its page wants the code "right".
struct Claude;

impl AgentSignIn for Claude {
    fn has(&self, _machine_dir: &Path, _agent: coding::CodingAgent, _account: &str) -> bool {
        false
    }

    fn run(&self, attempt: Attempt<'_>) -> Result<(), Why> {
        assert_eq!(attempt.agent, coding::CodingAgent::Claude);
        (attempt.page)("https://claude.ai/oauth/authorize?state=x".into(), None);
        let code = attempt.codes.recv_timeout(WAIT).map_err(|_| Why::Failed)?;
        match code == "right" && (attempt.may)() {
            true => Ok(()),
            false => Err(Why::Refused),
        }
    }
}

/// A phone signs Claude in over the link (amendments 40); the other phone's
/// code for the same id is nobody's. The rest is `src/sign_in.rs`'s tests.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_signs_claude_in_over_the_link() {
    let dir = std::env::temp_dir().join(format!("arc-agent-sign-in-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (instance, _server) = serve();
    let mut phone = Phone::new(0x51, 0x5e, NetConfig::local_only(), &[]).await;
    let mut other = Phone::new(0x53, 0x5e, NetConfig::local_only(), &[]).await;
    let (computer, _, settings) = scan(&dir, &mut phone, &other).await;
    let sign_in = ComputerSignIn { machine_dir: dir.clone(), instance, signed_in: None };
    let up = Computer::with_agents(&dir, &settings, Arc::new(sign_in), Some(Arc::new(Claude)));
    phone.meet(computer, up.addr);
    other.meet(computer, up.addr);

    let info = |state: &str, url: Option<&str>, reason: Option<&str>| ("a1".to_string(), state.to_string(), url.map(String::from), None, reason.map(String::from));
    let page = info("page", Some("https://claude.ai/oauth/authorize?state=x"), None);
    let start = || Command::AgentSignIn { id: "a1".into(), who: "claude".into(), account: None };
    while !phone.say(computer, start()).await {}
    while phone.told_of_an_agent().await != page {}

    let code = |code: &str| Command::AgentSignInCode { id: "a1".into(), code: code.into() };
    while !other.say(computer, code("right")).await {}
    assert_eq!(other.told_of_an_agent().await, info("failed", None, Some("unknown")));

    assert!(phone.say(computer, start()).await, "back from the browser");
    assert_eq!(phone.told_of_an_agent().await, page);
    assert!(phone.say(computer, code("right")).await);
    assert_eq!(phone.told_of_an_agent().await, info("checking", None, None));
    assert_eq!(phone.told_of_an_agent().await, info("done", None, None));
    tokio::task::block_in_place(|| drop(up));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another worker of this ARC lives (a process named like the runner): a
/// second one refuses and leaves its pidfile alone.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_worker_refuses_to_start() {
    let dir = std::env::temp_dir().join(format!("arc-second-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut phone = Phone::new(0x4d, 0x5d, NetConfig::local_only(), &[]).await;
    let other = Phone::new(0x4f, 0x5d, NetConfig::local_only(), &[]).await;
    let (_, entry, _) = scan(&dir, &mut phone, &other).await;

    let program = dir.join("exponential");
    std::fs::copy("/bin/sleep", &program).unwrap();
    let mut first = std::process::Command::new(&program).arg("60").spawn().unwrap();
    let worker = Worker::new(entry, WorkerMode::Managed, dir.clone(), None);
    let pidfile = worker.pidfile();
    std::fs::create_dir_all(pidfile.parent().unwrap()).unwrap();
    std::fs::write(&pidfile, first.id().to_string()).unwrap();
    let kind = ArcKind { stop: Some(Arc::new(|| true)), ..ArcKind::default() };
    let refused = tokio::task::block_in_place(|| kind.run(worker));
    let kept = std::fs::read_to_string(&pidfile);
    let _ = (first.kill(), first.wait());
    assert_eq!(refused, Err(format!("A worker for this ARC is already running (pid {}).", first.id())));
    assert_eq!(kept.unwrap(), first.id().to_string());
    let _ = std::fs::remove_dir_all(&dir);
}
