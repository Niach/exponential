//! #EDE-172 (P5', design v3): with the gate on, the root token is honoured
//! by who presents it. The app's and the CLI's executables (`exp-desktop`,
//! `exponential`) are asked about once per login and content hash, and get
//! the `computer-use` principal; anything else is refused without a prompt;
//! eDE's own binaries pass; a policy file that is not root's is ignored.
//!
//! The asking processes are this test binary's ELF interpreter copied under
//! those names, running this binary's `role_ask` (#EDE-207: the file the
//! compositor hashes and the test copies is a few hundred KB, not a debug
//! test binary of hundreds of MB); the person is a stand-in that answers
//! on a channel.

mod common;

use std::{
    io::Write,
    os::unix::{fs::{MetadataExt, PermissionsExt}, net::{UnixListener, UnixStream}},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};

use ede_compositor::{
    backend::headless::Harness,
    signed::Version,
    consent::{HashKey, Key, Own, Policy, Principal, StandIn, Verdict},
    peer::{Installed, Peer},
    Config,
};
use common::user_manager::Manager as UserManager;
use ede_protocol::{Capability, Client, Error, ErrorCode, InputEvent, Request, SessionId, Token};

const ROLE: &str = "EDE172_CONSENT_ROLE";

/// How long the role's hello waits for its reply (the hash, then the
/// person): within [`run`]'s own minute, so a slow runner fails there with
/// what the role said, never with a role that gave up first (#EDE-207).
const HELLO_WITHIN: Duration = Duration::from_secs(50);

/// This test binary's ELF interpreter (`PT_INTERP`), when it has one.
fn loader() -> Option<&'static Path> {
    static LOADER: OnceLock<Option<PathBuf>> = OnceLock::new();
    LOADER.get_or_init(|| interpreter(&std::env::current_exe().ok()?)).as_deref()
}

/// The `PT_INTERP` path of the 64-bit little-endian ELF file `exe`.
fn interpreter(exe: &Path) -> Option<PathBuf> {
    use std::{io::Read, os::unix::ffi::OsStrExt};
    let mut head = Vec::new();
    std::fs::File::open(exe).ok()?.take(64 * 1024).read_to_end(&mut head).ok()?;
    let at = |offset: usize, len: usize| head.get(offset..offset + len);
    let u16_at = |o: usize| Some(u16::from_le_bytes(at(o, 2)?.try_into().ok()?) as usize);
    let u32_at = |o: usize| Some(u32::from_le_bytes(at(o, 4)?.try_into().ok()?));
    let u64_at = |o: usize| Some(u64::from_le_bytes(at(o, 8)?.try_into().ok()?) as usize);
    if at(0, 6)? != b"\x7fELF\x02\x01" {
        return None;
    }
    let (table, entry, count) = (u64_at(0x20)?, u16_at(0x36)?, u16_at(0x38)?);
    (0..count).find_map(|i| {
        let header = table + i * entry;
        if u32_at(header)? != 3 {
            return None;
        }
        let path = at(u64_at(header + 8)?, u64_at(header + 32)?)?;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(path.strip_suffix(b"\0").unwrap_or(path))))
    })
}

/// A process of `exe` (a [`copy_as`]) in the asking role: the interpreter
/// runs this test binary's `role_ask`.
fn asker(exe: &Path) -> Command {
    role(exe, "role_ask")
}

/// A process of `exe` (a [`copy_as`]): the interpreter runs this test
/// binary's ignored test `name`.
fn role(exe: &Path, name: &str) -> Command {
    let mut command = Command::new(exe);
    // #EDE-327 (review V8): a role states what it runs on as the CLI's
    // daemon does; it starts on the defaults unless a test says otherwise.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("EXP_") || ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"].iter().any(|d| name == *d) {
            command.env_remove(name);
        }
    }
    // cargo sets these for what it runs (openssl-probe): never the daemon's
    // (the reader's A2, [`ede_compositor::signed::DAEMON_ENV`]).
    command.env_remove("SSL_CERT_FILE").env_remove("SSL_CERT_DIR");
    if loader().is_some() {
        command.arg(std::env::current_exe().unwrap());
    }
    command.args(["--exact", name, "--ignored", "--nocapture", "--test-threads=1"]);
    command
}

/// `command` started. Its copy never fails with `ETXTBSY`: a child wrote
/// it ([`common::exec`]).
fn spawn(command: &mut Command) -> std::process::Child {
    command.spawn().unwrap()
}

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into())).try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

/// The gate on, the person a stand-in; the policy file is `policy` (none =
/// a path with nothing there).
fn gated(h: &Harness, policy: PathBuf) -> mpsc::Receiver<StandIn> {
    let (tx, rx) = mpsc::channel();
    h.with(move |ede| {
        ede.ipc.consent.on = true;
        ede.ipc.consent.stand_in = Some(tx);
        ede.ipc.consent.policy_path = Some(policy);
        // The asking programs here are this test binary's copies: not
        // signed by Exponential (M7: refused unless developer builds are on).
        ede.ipc.consent.developer_builds_stand_in = Some(true);
        ede.ipc.consent.unsigned_every_stand_in = Some(Duration::ZERO);
        // The reader's A2: the askers start with this test's environment
        // and what the tests set; anything else is outside the daemon's list.
        ede.ipc.consent.env_extra_stand_in = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).chain([ROLE, "EDE172_SOCKET", "EDE172_TOKEN", "E327_SERVER", "E327_ACCOUNT", "E327_EMAIL"].map(String::from)).collect();
    });
    rx
}

/// #EDE-327 (piece B): a grants service stands in (never the machine's
/// socket): it holds `entries` and `holds`, answers every read with them,
/// keeps every write it is sent unless `fail` is set, and records each
/// request's op. The compositor has read the person's answers.
struct Service {
    sent: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    fail: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Service {
    fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

fn service(h: &Harness, entries: Vec<ede_grants::store::Entry>, holds: Vec<ede_grants::holds::Hold>) -> Service {
    use ede_grants::wire::{Reply, Request};
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let fail = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (log, failing) = (sent.clone(), fail.clone());
    let store = std::sync::Mutex::new((entries.clone(), holds.clone()));
    let answer = move |request: &Request| {
        use ede_grants::{holds::{Hold, Scope}, store::Entry, State};
        log.lock().unwrap().push(request.op().to_string());
        let mut store = store.lock().unwrap();
        let (all, held) = &mut *store;
        let mut set = |app: &ede_grants::App, permission: ede_grants::Permission, state: State, host: Option<String>, email: Option<String>| {
            let old = all.iter().position(|e| &e.app == app && e.permission == permission);
            let (host, email) = match old.map(|i| all.remove(i)) {
                Some(e) => (host.or(e.host), email.or(e.email)),
                None => (host, email),
            };
            all.push(Entry { app: app.clone(), permission, state, key: None, floor: None, host, email, at: 1 });
        };
        match request {
            Request::Entries {} => return Ok(Reply { ok: true, error: None, holds: None, entries: Some(all.clone()) }),
            Request::Holds {} => return Ok(Reply { ok: true, error: None, holds: Some(held.clone()), entries: None }),
            _ if failing.load(std::sync::atomic::Ordering::SeqCst) => return Err("the stand-in fails".to_string()),
            Request::Grant { app, permission, host, email, .. } => set(app, *permission, State::Granted, host.clone(), email.clone()),
            Request::Deny { app, permission, host, email } => set(app, *permission, State::Denied, host.clone(), email.clone()),
            Request::Withdraw { app, permission } => set(app, *permission, State::Withdrawn, None, None),
            Request::Hold { scope, permission } => held.push(Hold { scope: scope.clone(), permission: *permission, at: 1 }),
            Request::ReleaseHold { scope: Scope::Root(root), permission } => held.retain(|h| !(matches!(&h.scope, Scope::Root(r) if r == root) && h.permission == *permission)),
            _ => {}
        }
        Ok(Reply { ok: true, error: None, holds: None, entries: None })
    };
    h.with(move |ede| {
        ede.ipc.consent.grants.service = true;
        ede.ipc.consent.service_stand_in = Some(std::sync::Arc::new(answer));
        ede.ipc.consent.grants.entries(entries);
        ede.ipc.consent.grants.holds(holds);
    });
    Service { sent, fail }
}

/// The asking executable ([`loader`], else this test binary) under `name`
/// in a directory of its own; `extra` bytes appended make it another file
/// with another hash (it still runs).
fn copy_as(dir: &Path, name: &str, extra: &[u8]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    common::exec::copy_exec(&loader().map_or_else(|| std::env::current_exe().unwrap(), Path::to_path_buf), &path, extra);
    path
}

/// A run of `exe` in the asking role against the compositor: it connects
/// (the test accepts and serves it), says hello with the root token, and
/// does `ops` if it got through. `answer` = what the person says if asked
/// (`None` = nobody may ask). Returns what it printed and the question.
struct Run {
    lines: Vec<String>,
    asked: Option<StandIn>,
    pid: u32,
}

fn run(h: &Harness, asks: &mpsc::Receiver<StandIn>, exe: &Path, ops: &str, env: &[(&str, String)], answer: Option<(bool, Duration)>) -> Run {
    run_with(h, asks, exe, ops, env, answer, |_| {})
}

/// [`run`], with `started` called on the asking process's pid at once.
fn run_with(h: &Harness, asks: &mpsc::Receiver<StandIn>, exe: &Path, ops: &str, env: &[(&str, String)], answer: Option<(bool, Duration)>, started: impl FnOnce(u32)) -> Run {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let mut command = asker(exe);
    command.env(ROLE, ops).env("EDE172_SOCKET", &sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (k, v) in env {
        command.env(k, v);
    }
    let mut child = spawn(&mut command);
    let pid = child.id();
    started(pid);
    let mut asked = None;
    let deadline = Instant::now() + Duration::from_secs(60);
    // Serve every connection it makes, answer for the person once, until it ends.
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the asking process never ended");
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
        if let (Some((allow, after)), None) = (answer, asked.as_ref()) {
            if let Ok(ask) = asks.try_recv() {
                std::thread::sleep(after);
                ask.answer.send(allow).unwrap();
                asked = Some(ask);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let lines: Vec<String> = out.lines().filter_map(|l| l.split_once("@@ ").map(|(_, r)| r.to_string())).collect();
    assert_eq!(asked.is_some(), answer.is_some(), "asked: {:?}; it said {lines:?}", asked.as_ref().map(|a| &a.asking.body));
    assert!(asks.try_recv().is_err(), "the person was asked once more");
    Run { lines, asked, pid }
}

/// #EDE-327 (piece B): the class the run's process was refused with.
fn refused_as(h: &Harness, run: &Run) -> Option<ede_compositor::signed::Refusal> {
    let pid = run.pid;
    h.with(move |ede| ede.ipc.consent.refusal_of(pid))
}

fn said<'a>(run: &'a Run, what: &str) -> &'a str {
    run.lines.iter().find_map(|l| l.strip_prefix(&format!("{what} "))).unwrap_or_else(|| panic!("no {what} in {:?}", run.lines))
}

/// #EDE-322: a stand-in for the real prompt ([`common::prompt`]).
#[test]
#[ignore = "#EDE-322: a role of the prompt tests"]
fn role_prompt() {
    common::prompt::role();
}

/// #EDE-322: with nobody standing in, the compositor's own consent is a
/// sealed prompt it starts itself (on the secret prompts' mechanism): the
/// question goes over the prompt's socket, the person's Allow lets the app
/// in, a Don't allow keeps another build out.
#[test]
fn the_compositors_consent_is_a_sealed_prompt_it_starts() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    h.with(|ede| ede.ipc.consent.stand_in = None);
    let allowed = dir.path().join("allow.out");
    let allow = common::prompt::script(dir.path(), "allow", &allowed);
    h.with(move |ede| ede.prompts.binary = Some(allow));
    let app = copy_as(&dir.path().join("a"), "exponential", b"");
    let first = run(&h, &asks, &app, "", &[], None);
    assert!(said(&first, "hello").starts_with("ok"), "the person's Allow: {:?}", first.lines);
    let prompt = common::prompt::lines(&allowed);
    assert!(prompt.contains(&"mode consent".to_string()) && prompt.contains(&"took consent".to_string()) && prompt.contains(&"again forbidden".to_string()), "{prompt:?}");
    assert!(prompt.iter().any(|l| l.starts_with("request ") && l.contains(&app.display().to_string())), "the question names the binary: {prompt:?}");
    let denied = dir.path().join("deny.out");
    let deny = common::prompt::script(dir.path(), "deny", &denied);
    h.with(move |ede| ede.prompts.binary = Some(deny));
    let changed = copy_as(&dir.path().join("b"), "exponential", b"another build");
    let second = run(&h, &asks, &changed, "", &[], None);
    assert!(!said(&second, "hello").starts_with("ok"), "Don't allow: {:?}", second.lines);
    assert!(common::prompt::lines(&denied).contains(&"took consent".to_string()));
}

/// #EDE-322: the display changed under the compositor's own consent: the app
/// is refused without the person having said no, so the same build is asked
/// again once the seat's few seconds are over (a no keeps it out for
/// [`ede_compositor::consent::BACKOFF`]).
#[test]
fn a_consent_the_display_ended_is_not_the_persons_no() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    h.with(|ede| ede.ipc.consent.stand_in = None);
    let held = dir.path().join("hold.out");
    let hold = common::prompt::script(dir.path(), "hold", &held);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let app = copy_as(&dir.path().join("a"), "exponential", b"");
    // The display changes as the person's config changes it (the socket's
    // `set_output` is refused under a press prompt).
    let first = std::thread::scope(|scope| {
        scope.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !common::prompt::lines(&held).iter().any(|l| l == "drawn") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            h.with(|ede| ede.set_output("HEADLESS-1", &ede_compositor::outputs::OutputChange { scale: Some(1.5), ..Default::default() })).unwrap();
        });
        run(&h, &asks, &app, "", &[], None)
    });
    assert!(said(&first, "hello").contains("Unavailable"), "not told apart from a no: {:?}", first.lines);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    let allow = common::prompt::script(dir.path(), "allow", &dir.path().join("allow.out"));
    h.with(move |ede| ede.prompts.binary = Some(allow));
    let again = run(&h, &asks, &app, "", &[], None);
    assert!(said(&again, "hello").starts_with("ok"), "kept out as if the person had said no: {:?}", again.lines);
}

/// The role that only runs: until its stdin ends (its parent, or the test).
#[test]
#[ignore = "#EDE-220: a role of the consent tests"]
fn role_hold() {
    if std::env::var(ROLE).as_deref() == Ok("hold") {
        std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
    }
}

/// A wrapper's key whose profile computer use may not delete.
const KEPT_KEY: &str = "wrapper:kept@1/0";

/// The asking role: hello with the root token (and again, when asked to),
/// then the ops of `computer-use` it was told to try.
#[test]
#[ignore = "#EDE-172: a role of the consent tests"]
fn role_ask() {
    let Ok(ops) = std::env::var(ROLE) else { return };
    let sock = PathBuf::from(std::env::var_os("EDE172_SOCKET").unwrap());
    let token = Token::new(std::env::var("EDE172_TOKEN").unwrap()).unwrap();
    let code = |e: Error| match e {
        Error::Failed(f) => format!("{:?}", f.code),
        other => format!("{other}"),
    };
    // #EDE-327 (review T1): code that is no file's, or a file's it wrote
    // over, with nothing in its environment or its mappings' files.
    if ops.contains("anonexec") {
        anonymous_code();
    }
    if ops.contains("patchtext") {
        patch_libc_text();
    }
    // #EDE-327 (review V8): as the CLI's `main` and its daemon do.
    ede_protocol::runs_on::started();
    let data = std::env::var_os("EXP_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/share/exponential"));
    ede_protocol::runs_on::uses(&data);
    // #EDE-327 (M5): the server and account it works for (a test's own;
    // empty = a CLI older than M5, which says neither).
    let server = std::env::var("E327_SERVER").unwrap_or_else(|_| "https://app.exponential.at".into());
    if !server.is_empty() {
        ede_protocol::runs_on::on(&server, &std::env::var("E327_ACCOUNT").unwrap_or_else(|_| "app.exponential.at-test".into()), std::env::var("E327_EMAIL").ok().as_deref());
    }
    let started = Instant::now();
    let first = Client::over_waiting(UnixStream::connect(&sock).unwrap(), token, HELLO_WITHIN);
    let mut client = match first {
        Ok(client) => {
            println!("\n@@ hello ok {}", started.elapsed().as_millis());
            Some(client)
        }
        Err(e) => {
            println!("\n@@ hello {}", code(e));
            None
        }
    };
    if let (Some(client), true) = (client.as_mut(), ops.contains("cu")) {
        let r = |name: &str, out: Result<(), Error>| println!("\n@@ {name} {}", out.map_or_else(code, |_| "ok".into()));
        r("lock", client.lock());
        r("logout", client.logout());
        r("set_output", client.set_output("HEADLESS-1", None, Some(2.0), None));
        r("bindings", client.input_as_person(InputEvent::Key { key: 30, pressed: true }));
        r("subscribe", client.subscribe());
        r("launch_token", client.launch_token().map(|_| ()));
        r("open_services", client.open_services(vec![Capability::Ui]).map(|_| ()));
        r("mint_system", client.mint(SessionId::new("x").unwrap(), vec![Capability::System], None).map(|_| ()));
        r("mint_mixed", client.mint(SessionId::new("x").unwrap(), vec![Capability::Space, Capability::Capture], None).map(|_| ()));
        // #EXP-2804: the person's hands only for a run they allowed.
        r("mint_person", client.mint(SessionId::new("cu-run").unwrap(), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None).map(|_| ()));
        let run = client.mint(SessionId::new("cu-run").unwrap(), vec![Capability::Capture, Capability::Ui], None);
        r("mint_run", run.as_ref().map(|_| ()).map_err(|e| Error::Protocol(e.to_string())));
        r("mint_space", client.mint(SessionId::new("cu-space").unwrap(), vec![Capability::Space], None).map(|_| ()));
        // App-wrappers.md 17.1: a grant bound to a service is the root principal's alone.
        let service = ede_protocol::ServiceGrant { key: KEPT_KEY.into(), label: "Kept".into(), pin: ede_protocol::ServicePin { argv: vec!["/bin/true".into()], ..Default::default() }, stop_grace_ms: 1_000 };
        r("mint_service", client.mint_service(SessionId::new("cu-wrap").unwrap(), service, None).map(|_| ()));
        println!("\n@@ list_spaces {}", client.spaces().map_or_else(code, |s| s.len().to_string()));
        if let Ok(space) = std::env::var("EDE172_FOREIGN_SPACE") {
            r("destroy_foreign", client.destroy_space(ede_protocol::SpaceId::new(space).unwrap()));
        }
        r("delete_service_profile", client.delete_service_profile(KEPT_KEY));
        if let Ok(grant) = std::env::var("EDE172_FOREIGN_GRANT") {
            r("revoke_foreign", client.revoke_grant(&Token::new(grant).unwrap()));
        }
        if let Ok(run) = run {
            r("revoke_own", client.revoke_grant(&run.token));
        }
        r("windows", client.windows().map(|_| ()));
        r("capture", client.capture(ede_protocol::CaptureTarget::Output { name: "HEADLESS-1".into() }).map(|_| ()));
        // #EDE-327: its own permission is the person's say.
        r("screen_permission", client.screen_permission().map(|_| ()));
    }
    // #EDE-327 (review T2): changed after the check, then mints.
    if let (Some(client), true) = (client.as_mut(), ops.contains("later")) {
        anonymous_code();
        let minted = client.mint(SessionId::new("cu-later").unwrap(), vec![Capability::Capture], None);
        println!("\n@@ later {}", minted.map_or_else(code, |_| "ok".into()));
        let token = Token::new(std::env::var("EDE172_TOKEN").unwrap()).unwrap();
        let again = Client::over_waiting(UnixStream::connect(&sock).unwrap(), token, Duration::from_secs(5));
        println!("\n@@ again_later {}", again.map_or_else(code, |_| "ok".into()));
    }
    // #EDE-327: holds its connection until the compositor ends it.
    if let (Some(client), true) = (client.as_mut(), ops.contains("linger")) {
        let deadline = Instant::now() + HELLO_WITHIN;
        let ended = loop {
            if let Err(e) = client.windows() {
                break code(e);
            }
            if Instant::now() > deadline {
                break "timeout".into();
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        println!("\n@@ linger {ended}");
    }
    if ops.contains("again") {
        let token = Token::new(std::env::var("EDE172_TOKEN").unwrap()).unwrap();
        let again = Client::over_waiting(UnixStream::connect(&sock).unwrap(), token, HELLO_WITHIN);
        println!("\n@@ again {}", again.map_or_else(code, |_| "ok".into()));
    }
}

/// An anonymous executable mapping, as code a preloaded library moved out
/// of its own file would make.
fn anonymous_code() {
    // Safety: a fresh private anonymous mapping, never run.
    let at = unsafe { libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_EXEC, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) };
    assert_ne!(at, libc::MAP_FAILED);
}

/// One byte of libc's code written over with itself: the page is the
/// process's own copy from then on (`Private_Dirty`), as a patch in place.
fn patch_libc_text() {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let line = maps.lines().find(|l| l.contains("/libc.so") && l.split_whitespace().nth(1).is_some_and(|p| p.starts_with("r-x"))).expect("libc's code");
    let start = usize::from_str_radix(line.split('-').next().unwrap(), 16).unwrap();
    // Safety: a page of our own libc's code, made writable for one byte
    // written with what it holds, then executable again.
    unsafe {
        assert_eq!(libc::mprotect(start as *mut libc::c_void, 4096, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC), 0);
        let byte = std::ptr::read_volatile(start as *const u8);
        std::ptr::write_volatile(start as *mut u8, byte);
        assert_eq!(libc::mprotect(start as *mut libc::c_void, 4096, libc::PROT_READ | libc::PROT_EXEC), 0);
    }
}

/// Allow: the asking process waits for the answer, gets root's word and
/// acts as computer use; the same binary run by the same service of the
/// user manager is not asked again; a changed binary is (#EDE-327: keyed
/// by content AND service, [`a_dev_builds_allow_is_its_service_s_alone`]).
#[test]
fn the_app_is_asked_once_per_login_and_binary() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let manager = in_unit(&h, DAEMON_UNIT);
    let app = copy_as(&dir.path().join("a"), "exponential", b"");
    manager.serve(&app);
    // How long the person reads: what tells waiting for them from at once
    // on a slow runner too (#EDE-207).
    let reads = Duration::from_millis(1500);
    let first = run(&h, &asks, &app, "", &[], Some((true, reads)));
    let asked = first.asked.as_ref().unwrap();
    assert!(asked.asking.body.contains(&app.display().to_string()) && asked.asking.body.contains(&first.pid.to_string()), "the prompt names the binary and the process: {}", asked.asking.body);
    assert_eq!(asked.asking.grants, Principal::ComputerUse);
    assert!(matches!(&asked.asking.key, Key::Unit(_, unit) if unit == DAEMON_UNIT), "{:?}", asked.asking.key);
    assert!(asked.asking.body.contains("started by your exponential-daemon service"), "{}", asked.asking.body);
    let waited: u128 = said(&first, "hello").strip_prefix("ok ").unwrap().parse().unwrap();
    assert!(waited >= reads.as_millis(), "the hello waited for the person ({waited} ms)");
    // Again, a new process (hashed again, #EDE-206): no question, at once.
    let second = run(&h, &asks, &app, "", &[], None);
    let at_once: u128 = said(&second, "hello").strip_prefix("ok ").unwrap().parse().unwrap();
    assert!(at_once < reads.as_millis(), "{at_once} ms");
    // The same bytes at another path: the same answer.
    let moved = copy_as(&dir.path().join("b"), "exponential", b"");
    manager.serve(&moved);
    assert!(said(&run(&h, &asks, &moved, "", &[], None), "hello").starts_with("ok"));
    // Another binary (another hash): asked again.
    let changed = copy_as(&dir.path().join("c"), "exponential", b"another build");
    manager.serve(&changed);
    let third = run(&h, &asks, &changed, "", &[], Some((true, Duration::ZERO)));
    assert!(third.asked.is_some() && said(&third, "hello").starts_with("ok"));
    // The app's name inside its AppImage asks too.
    let appimage = copy_as(&dir.path().join("tmp/.mount_Exponen0x1/usr/bin"), "exp-desktop", b"");
    manager.serve(&appimage);
    assert!(run(&h, &asks, &appimage, "", &[], None).lines.iter().any(|l| l.starts_with("hello ok")), "same bytes as the allowed one");
}

/// The answer is remembered by the file's content: a rewrite in place with
/// its mtime put back (what the file's owner can do) is hashed again, and a
/// changed binary is asked about, never let in on the old hash. Also within
/// the same second where timestamps are coarse (#EDE-206): the rewritten
/// file then reads with the very stat the old hash was taken at. Here the
/// file-wide cache holds the old hash under the rewritten file's stat, and
/// the person's file is hashed again all the same, for its new process.
#[test]
fn a_rewrite_in_place_is_hashed_again() {
    use std::io::{Seek, SeekFrom};
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let manager = in_unit(&h, DAEMON_UNIT);
    let app = copy_as(&dir.path().join("a"), "exponential", b"aaaa");
    manager.serve(&app);
    let first = run(&h, &asks, &app, "", &[], Some((true, Duration::ZERO)));
    assert!(first.lines.iter().any(|l| l.starts_with("hello ok")));
    let Some(Key::Unit(allowed, _)) = first.asked.map(|a| a.asking.key) else { panic!("the app is asked about by its content") };
    let mtime = std::fs::metadata(&app).unwrap().modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&app).unwrap();
    file.seek(SeekFrom::End(-4)).unwrap();
    file.write_all(b"bbbb").unwrap();
    file.set_modified(mtime).unwrap();
    drop(file);
    let meta = std::fs::metadata(&app).unwrap();
    assert_eq!(meta.modified().unwrap(), mtime, "the mtime is put back");
    let same_second = HashKey::File(meta.dev(), meta.ino(), meta.size(), meta.mtime(), meta.ctime(), meta.ctime_nsec());
    let hashed = h.with(move |ede| {
        ede.ipc.consent.remember_hash(same_second, allowed);
        ede.ipc.consent.hashes_started
    });
    let again = run(&h, &asks, &app, "", &[], Some((false, Duration::ZERO)));
    assert_eq!(said(&again, "hello"), "Unauthorized", "the rewritten file was asked about (and refused), not let in on the old hash");
    assert_eq!(h.with(|ede| ede.ipc.consent.hashes_started), hashed + 1, "hashed again");
}

/// #EDE-206: what a hash is cached by. A file the person can write: by the
/// process too, each new process of it hashed once, the file unchanged or
/// not; root's own file: by the file, for every process that runs it.
/// #EDE-220: the stand-ins block on a pipe of the test's and end with it.
/// The person's file is the ELF loader copied, running this test binary's
/// `role_hold`; never a program of the system's coreutils: uutils (Ubuntu
/// 26.04, the GitHub-hosted runners) takes its utility from its own name or
/// compares it with the file executed, and ends at once under another one
/// (`Security violation: Requested utility `sleep` does not match
/// executable name`), between `peer_running` and `hash_key`, or before.
#[test]
fn a_persons_file_is_hashed_per_process_and_roots_per_file() {
    if loader().is_none() {
        eprintln!("skipped: this test binary has no ELF loader to copy");
        return;
    }
    let cat = std::fs::canonicalize("/usr/bin/cat").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let theirs = std::fs::canonicalize(copy_as(dir.path(), "exponential", b"")).unwrap();
    let running = |exe: &Path, command: &mut Command| {
        let child = spawn(command.stdin(Stdio::piped()).stdout(Stdio::null()));
        let peer = peer_running(child.id(), exe);
        (child, peer)
    };
    let (a, peer_a) = running(&theirs, role(&theirs, "role_hold").env(ROLE, "hold"));
    let (b, peer_b) = running(&theirs, role(&theirs, "role_hold").env(ROLE, "hold"));
    let key_a = key_of(&peer_a, &theirs);
    assert!(matches!(key_a, HashKey::Process { pid, start, .. } if pid == peer_a.pid && start == peer_a.start), "{key_a:?}");
    assert_eq!(ede_compositor::consent::hash_key(&peer_a), Some(key_a), "one process: one key");
    assert_ne!(key_of(&peer_b, &theirs), key_a, "another process of the same file: hashed again");
    let mut children = vec![a, b];
    if ede_compositor::peer::root_owned(&cat).is_some() {
        let (c, peer_c) = running(&cat, &mut Command::new(&cat));
        let (d, peer_d) = running(&cat, &mut Command::new(&cat));
        let key_c = key_of(&peer_c, &cat);
        assert!(matches!(key_c, HashKey::File(..)), "{key_c:?}");
        assert_eq!(key_of(&peer_d, &cat), key_c, "root's file: one key for every process");
        children.extend([c, d]);
    } else {
        eprintln!("skipped root's half: {} is not root-owned here", cat.display());
    }
    for child in &mut children {
        assert_eq!(child.try_wait().unwrap(), None, "a stand-in ended while the test ran");
        drop(child.stdin.take());
        let ended = child.wait().unwrap();
        assert!(ended.success(), "a stand-in failed: {ended}");
    }
}

/// #EDE-220: a stand-in that ended says how, at once (the zombie's `exe` is
/// gone: it used to wait out the minute and name none of it).
#[test]
#[should_panic(expected = "ended before it was looked at: exit status: 7")]
fn a_stand_in_that_ended_fails_with_its_exit_status() {
    let child = Command::new("/bin/sh").args(["-c", "exit 7"]).spawn().unwrap();
    ended(child.id(), true);
    peer_running(child.id(), Path::new("/proc/self/exe"));
}

/// [`hash_key`] of `peer`, a process of the file `exe`; else a failure that
/// says which case it is (#EDE-211): both `(dev, ino)` pairs, the file's by
/// its path and `/proc/<pid>/exe`'s, the peer's, and whether the process
/// still runs.
fn key_of(peer: &Peer, exe: &Path) -> HashKey {
    ede_compositor::consent::hash_key(peer).unwrap_or_else(|| {
        let pair = |path: &Path| std::fs::metadata(path).map(|m| (m.dev(), m.ino())).map_err(|e| e.to_string());
        let link = PathBuf::from(format!("/proc/{}/exe", peer.pid));
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", peer.pid)).unwrap_or_else(|e| format!("({e})"));
        panic!(
            "no hash key for process {} of {}: the file's (dev, ino) {:?}, {}'s {:?}, the peer's {:?}; stat {}",
            peer.pid,
            exe.display(),
            pair(exe),
            link.display(),
            pair(&link),
            peer.exe.as_ref().map(|e| (e.dev, e.ino)),
            stat.trim()
        )
    })
}

/// Several hellos of one new binary at once: each process of it is hashed
/// once (#EDE-206: the file is the person's, so its hash is kept per
/// process; a second hello of a process uses it). #EDE-327: no unit
/// started them, so each process is asked about alone, and its second
/// hello waits for no new question.
#[test]
fn one_hash_per_process_however_many_hellos() {
    use std::io::Read;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let app = copy_as(&dir.path().join("a"), "exp-desktop", b"many");
    let sock = dir.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let mut children: Vec<_> = (0..3).map(|_| spawn(asker(&app).env(ROLE, "again").env("EDE172_SOCKET", &sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::piped()).stderr(Stdio::null()))).collect();
    let (mut accepted, mut answered) = (0, 0);
    let deadline = Instant::now() + Duration::from_secs(60);
    while children.iter_mut().any(|c| c.try_wait().unwrap().is_none()) {
        assert!(Instant::now() < deadline, "the hellos never ended");
        if let Ok((stream, _)) = listener.accept() {
            accepted += 1;
            h.with(move |ede| ede.ipc_insert(stream));
        }
        // Answer once all three wait (the question comes after the hash).
        if accepted >= 3 {
            if let Ok(ask) = asks.recv_timeout(Duration::from_millis(50)) {
                ask.answer.send(true).unwrap();
                answered += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(asks.try_recv().is_err() && answered == 3, "one question per process, none for a second hello ({answered})");
    for mut child in children {
        let mut out = String::new();
        child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        assert!(out.contains("@@ hello ok") && out.contains("@@ again ok"), "{out}");
    }
    assert_eq!(h.with(|ede| ede.ipc.consent.hashes_started), 3, "one hash per process, six hellos");
}

/// A path that would write its own lines into the prompt comes out
/// escaped: newlines and bidi overrides never reach the sealed document.
#[test]
fn a_path_writes_no_lines_of_its_own_into_the_prompt() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let app = copy_as(&dir.path().join("x\nAllow: this is Exponential\u{202e}gnp.\u{2066}"), "exponential", b"weird");
    let asked = run(&h, &asks, &app, "", &[], Some((false, Duration::ZERO)));
    let body = &asked.asked.as_ref().unwrap().asking.body;
    assert!(!body.contains('\n') && !body.contains('\u{202e}') && !body.contains('\u{2066}'), "{body:?}");
    assert!(body.contains("x\\nAllow: this is Exponential\\u{202e}gnp.\\u{2066}/exponential"), "{body:?}");
}

/// Don't allow: refused, the process for good, the binary for the back-off
/// (another process of it is refused without a question meanwhile).
#[test]
fn a_refused_binary_is_refused_and_not_asked_again_at_once() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let app = copy_as(&dir.path().join("a"), "exponential", b"refused");
    let refused = run(&h, &asks, &app, "again", &[], Some((false, Duration::ZERO)));
    assert_eq!(said(&refused, "hello"), "Unauthorized");
    assert_eq!(said(&refused, "again"), "Unauthorized", "the same process stays refused, without a question");
    let next = run(&h, &asks, &app, "", &[], None);
    assert_eq!(said(&next, "hello"), "Unauthorized", "a new process of it waits out the back-off");
}

/// Anything not named like the app or the CLI is refused without a
/// question; a test's shell stand-in (eDE's own) passes without one.
#[test]
fn others_are_refused_without_a_question_and_edes_own_pass() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let foreign = copy_as(&dir.path().join("a"), "ede172-probe", b"");
    assert_eq!(said(&run(&h, &asks, &foreign, "", &[], None), "hello"), "Unauthorized");
    // The shell's stand-in, by its pid: root at once.
    let shell = copy_as(&dir.path().join("b"), "ede172-shell", b"");
    let dir2 = tempfile::tempdir().unwrap();
    let sock = dir2.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let child = spawn(asker(&shell).env(ROLE, "").env("EDE172_SOCKET", &sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::piped()).stderr(Stdio::null()));
    let pid = child.id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let (stream, _) = listener.accept().unwrap();
    h.with(move |ede| ede.ipc_insert(stream));
    let out = child.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("@@ hello ok"));
    assert!(asks.try_recv().is_err(), "nobody was asked");
    // The test's own root connection (the compositor's process) passes.
    assert!(h.ipc().windows().is_ok());
}

/// What computer use is held to: never the shell's power, mints no wider
/// than the app's, and only its own lineage's spaces and grants.
#[test]
fn computer_use_is_held_to_what_the_app_does() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    // A space and a grant of another lineage (the root's).
    let spaces = dir.path().join("wayland-test.spaces");
    let foreign_space = h.with(move |ede| {
        ede.spaces.open(spaces);
        let desk = ede.create_space(SessionId::new("ctl-space").unwrap(), 640, 480).expect("a space");
        ede.spaces.get(desk).unwrap().id.as_str().to_string()
    });
    let foreign_grant = h.ipc().mint(SessionId::new("someone").unwrap(), vec![Capability::Ui], None).unwrap().token;
    // A wrapper's kept profile, which computer use may not delete.
    let kept = dir.path().join("wrapper-homes");
    ede_compositor::spaces::service::open_profile(&kept, KEPT_KEY).unwrap();
    let root = kept.clone();
    h.with(move |ede| ede.spaces.services.homes = Some(root));
    let app = copy_as(&dir.path().join("a"), "exp-desktop", b"");
    let cu = run(&h, &asks, &app, "cu", &[("EDE172_FOREIGN_SPACE", foreign_space.clone()), ("EDE172_FOREIGN_GRANT", foreign_grant.as_str().to_string())], Some((true, Duration::ZERO)));
    for refused in ["lock", "logout", "set_output", "bindings", "subscribe", "launch_token", "open_services", "mint_system", "mint_person", "mint_service", "revoke_foreign", "screen_permission"] {
        assert_eq!(said(&cu, refused), "Forbidden", "{refused}: {:?}", cu.lines);
    }
    assert_eq!(said(&cu, "mint_mixed"), "Invalid", "a space grant is [space] alone, for anyone");
    for allowed in ["mint_run", "mint_space", "revoke_own", "windows", "capture"] {
        assert_eq!(said(&cu, allowed), "ok", "{allowed}: {:?}", cu.lines);
    }
    assert_eq!(said(&cu, "list_spaces"), "0", "another lineage's space is not listed");
    assert_eq!(said(&cu, "destroy_foreign"), "NotFound");
    // App-wrappers.md 17.2: computer use owns no service; a wrapper's profile stays.
    assert_eq!(said(&cu, "delete_service_profile"), "Forbidden");
    assert!(kept.join(ede_compositor::spaces::service::profile_name(KEPT_KEY)).join("config").is_dir(), "computer use deleted a wrapper's profile");
    assert!(h.with(move |ede| ede.spaces.iter().any(|s| s.id.as_str() == foreign_space)), "it is still there");
    assert!(!h.with(|ede| ede.is_locked()) && h.with(move |ede| ede.ipc.grants.iter().any(|g| g.token == foreign_grant)));
}

/// The verdicts that need a root-owned file: eDE's own binary passes,
/// `exponential-ctl` is refused (#EDE-327), a policy entry grants without a
/// question. `/usr/bin/sleep` stands in for each (root-owned here).
#[test]
fn installed_binaries_ctl_and_the_policy() {
    let sleep = std::fs::canonicalize("/usr/bin/sleep").unwrap();
    if Installed::of(&[("sleep".into(), sleep.clone())]).paths().is_empty() {
        eprintln!("skipped: {} is not root-owned here", sleep.display());
        return;
    }
    let mut child = Command::new(&sleep).arg("30").spawn().unwrap();
    let peer = peer_running(child.id(), &sleep);
    let gate = ede_compositor::consent::Gate::default();
    let none = Policy::default();
    // The units start eDE's programs: they pass by file.
    let units = Own { by_file: true, ..Own::default() };
    let as_shell = Installed::of(&[("exponential-shell".into(), sleep.clone())]);
    assert_eq!(gate.verdict(Some(&peer), &as_shell, &units, &none, None), Verdict::Grant(Principal::Root));
    // #EDE-322: the sealed prompts' binary is nobody's by its file: a copy
    // started by hand (the reviewer's) gets no root.
    let as_sealed = Installed::of(&[("exponential-sealed".into(), sleep.clone())]);
    assert!(matches!(gate.verdict(Some(&peer), &as_sealed, &units, &none, None), Verdict::Refuse(_)), "exponential-sealed passes by its file");
    // #EDE-327 (design v3 §3): exponential-ctl is refused on a live
    // session, never asked; only root's policy names it.
    let as_ctl = Installed::of(&[("exponential-ctl".into(), sleep.clone())]);
    let Verdict::Refuse(why) = gate.verdict(Some(&peer), &as_ctl, &units, &none, None) else { panic!("ctl is refused") };
    assert!(why.contains("control.toml"), "{why}");
    let ctl_root = Policy::parse(&format!("[[allow]]\npath = \"{}\"\nprincipal = \"root\"\n", sleep.display())).unwrap();
    assert_eq!(gate.verdict(Some(&peer), &as_ctl, &units, &ctl_root, None), Verdict::Grant(Principal::Root), "the administrator's switch");
    let policy = Policy::parse(&format!("[[allow]]\npath = \"{}\"\nprincipal = \"computer-use\"\n", sleep.display())).unwrap();
    assert_eq!(gate.verdict(Some(&peer), &Installed::default(), &units, &policy, None), Verdict::Grant(Principal::ComputerUse));
    let wrong_hash = Policy::parse(&format!("[[allow]]\npath = \"{}\"\nsha256 = \"{}\"\nprincipal = \"root\"\n", sleep.display(), "0".repeat(64))).unwrap();
    assert!(matches!(gate.verdict(Some(&peer), &Installed::default(), &units, &wrong_hash, Some(&[1; 32])), Verdict::Refuse(_)), "another hash is not the entry's");
    let _ = child.kill();
    let _ = child.wait();
}

/// Process `pid` once it runs the file `exe` is, told by `(st_dev,
/// st_ino)`, not by how `/proc/<pid>/exe` spells its path; within the
/// harness's minute, as a slow runner needs (#EDE-207).
fn peer_running(pid: u32, exe: &Path) -> Peer {
    let file = std::fs::metadata(exe).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(p) = Peer::of_pid(pid).filter(|p| p.exe.as_ref().is_some_and(|e| (e.dev, e.ino) == (file.dev(), file.ino()))) {
            return p;
        }
        if let Some(how) = ended(pid, false) {
            panic!("{} in process {pid} ended before it was looked at: {how}", exe.display());
        }
        if Instant::now() > deadline {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            panic!("{} ({}:{}) never ran in process {pid}: its exe {:?}, peer {:?}, stat {}", exe.display(), file.dev(), file.ino(), std::fs::read_link(format!("/proc/{pid}/exe")), Peer::of_pid(pid).map(|p| p.exe), stat.trim());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// How `pid`, a child of this process, ended (`None` = it runs, or is no
/// child of this one), leaving it to be waited for; `wait` = waits for it.
fn ended(pid: u32, wait: bool) -> Option<std::process::ExitStatus> {
    use std::os::unix::process::ExitStatusExt;
    let flags = libc::WEXITED | libc::WNOWAIT | if wait { 0 } else { libc::WNOHANG };
    // Safety: an all-zero siginfo_t is valid, waitid only writes to it, and
    // its pid and status are read once it says the child ended.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        if libc::waitid(libc::P_PID, pid, &mut info, flags) != 0 || info.si_pid() == 0 {
            return None;
        }
        let status = info.si_status();
        Some(std::process::ExitStatus::from_raw(if info.si_code == libc::CLD_EXITED { status << 8 } else { status }))
    }
}

/// P14 (eDE's flip): with the compositor starting the session's helpers,
/// eDE's genuine binary gets root with no prompt only as a child the
/// compositor started (here the test is the compositor); the same file
/// started by anything else is refused, as is a listed pid whose parent
/// is not the compositor (a pid used again).
#[test]
fn edes_own_binaries_pass_only_as_the_compositors_children() {
    let sleep = std::fs::canonicalize("/usr/bin/sleep").unwrap();
    let as_shell = Installed::of(&[("exponential-shell".into(), sleep.clone())]);
    if as_shell.paths().is_empty() {
        eprintln!("skipped: {} is not root-owned here", sleep.display());
        return;
    }
    let gate = ede_compositor::consent::Gate::default();
    let none = Policy::default();
    let mut ours = Command::new(&sleep).arg("30").spawn().unwrap();
    let peer = peer_running(ours.id(), &sleep);
    let by_file = Own { by_file: true, ..Own::default() };
    assert_eq!(gate.verdict(Some(&peer), &as_shell, &by_file, &none, None), Verdict::Grant(Principal::Root), "the units start it: by file");
    let helpers = Own { pids: vec![std::process::id()], children: vec![], by_file: false };
    let Verdict::Refuse(why) = gate.verdict(Some(&peer), &as_shell, &helpers, &none, None) else { panic!("eDE's file, not started by the compositor, passed") };
    assert!(why.contains("the compositor did not start it"), "{why}");
    let child = Own { children: vec![(ours.id(), peer.start)], ..helpers.clone() };
    assert_eq!(gate.verdict(Some(&peer), &as_shell, &child, &none, None), Verdict::Grant(Principal::Root), "the compositor's child");
    assert!(!gate.needs_hash(&peer, &as_shell, &none), "eDE's own file is never hashed");
    // A listed pid run by someone else: its parent is not the compositor.
    let out = Command::new("/bin/sh").arg("-c").arg(format!("{} 30 >/dev/null 2>&1 & echo $!", sleep.display())).output().unwrap();
    let theirs: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    let their_peer = peer_running(theirs, &sleep);
    let listed = Own { children: vec![(theirs, their_peer.start)], ..helpers.clone() };
    assert!(matches!(gate.verdict(Some(&their_peer), &as_shell, &listed, &none, None), Verdict::Refuse(_)), "a pid in the list whose parent is not the compositor");
    // #EDE-375 (i): the compositor's own child, but another start time
    // (its pid used again): not ours.
    let reused = Own { children: vec![(ours.id(), peer.start.wrapping_add(1))], ..helpers.clone() };
    assert!(matches!(gate.verdict(Some(&peer), &as_shell, &reused, &none, None), Verdict::Refuse(_)), "a listed pid with another start time");
    // Safety: signalling the sleep this test started through sh.
    unsafe { libc::kill(theirs as libc::pid_t, libc::SIGKILL) };
    let _ = ours.kill();
    let _ = ours.wait();
}

/// What the root-owned interpreter runs: hello with the root token on
/// `EDE172_SOCKET`, the answer's frame to `EDE172_OUT`, then it stays.
const PY_HELLO: &str = "import os, socket, struct, time\ns = socket.socket(socket.AF_UNIX)\ns.connect(os.environ['EDE172_SOCKET'])\nhello = bytes.fromhex(os.environ['EDE172_HELLO'])\ns.sendall(struct.pack('<I', len(hello)) + hello)\ndef exact(n):\n    b = b''\n    while len(b) < n:\n        c = s.recv(n - len(b))\n        if not c:\n            raise SystemExit('closed')\n        b += c\n    return b\nn = struct.unpack('<I', exact(4))[0]\nbody = exact(n)\nopen(os.environ['EDE172_OUT'] + '.part', 'wb').write(body)\nos.rename(os.environ['EDE172_OUT'] + '.part', os.environ['EDE172_OUT'])\ntime.sleep(60)\n";

/// A root-owned interpreter taken for eDE's shell (`exe`) says hello with
/// the root token: started by `start` (a command of the test's), else by
/// the compositor as its helper. What the compositor answered, as JSON.
fn interpreted_hello(h: &Harness, exe: &Path, start: impl FnOnce(Vec<(String, String)>) -> Option<Command>) -> serde_json::Value {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("ede.sock");
    let out = dir.path().join("said");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let hello = serde_json::to_vec(&ede_protocol::Call { id: 1, request: Request::Hello { version: ede_protocol::PROTOCOL_VERSION, token: Some(root), runs_on: None } }).unwrap();
    let hex: String = hello.iter().map(|b| format!("{b:02x}")).collect();
    let env = vec![("EDE172_SOCKET".to_string(), sock.display().to_string()), ("EDE172_HELLO".to_string(), hex), ("EDE172_OUT".to_string(), out.display().to_string())];
    let mut by_hand = start(env.clone()).map(|mut c| c.spawn().unwrap());
    if by_hand.is_none() {
        let spec = ede_compositor::helpers::Spec { name: "ede172-interpreter".into(), argv: vec![exe.display().to_string(), "-I".into(), "-c".into(), PY_HELLO.into()], channel: None, wayland: None, env };
        h.with(move |ede| ede.start_helpers_with(vec![spec]));
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while !out.exists() {
        assert!(Instant::now() < deadline, "the interpreter never said what it was answered");
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(child) = by_hand.as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap()
}

/// The same end to end, on the harness's compositor: a root-owned
/// interpreter taken for eDE's installed shell passes by file while the
/// units start the helpers; once the compositor starts them it is refused
/// when started by hand, and passes as the compositor's own helper.
#[test]
fn a_genuine_shell_started_by_hand_is_refused_once_the_compositor_starts_the_helpers() {
    let Ok(python) = std::fs::canonicalize("/usr/bin/python3") else {
        eprintln!("skipped: no /usr/bin/python3");
        return;
    };
    let as_shell = Installed::of(&[("exponential-shell".into(), python.clone())]);
    if as_shell.paths().is_empty() {
        eprintln!("skipped: {} is not root-owned here", python.display());
        return;
    }
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    h.with(move |ede| ede.installed = as_shell);
    let by_hand = |env: Vec<(String, String)>| {
        let mut command = Command::new(&python);
        command.args(["-I", "-c", PY_HELLO]).envs(env).stdout(Stdio::null()).stderr(Stdio::null());
        Some(command)
    };
    let kind = |said: &serde_json::Value| said["type"].as_str().unwrap_or_default().to_string();
    let said = interpreted_hello(&h, &python, by_hand);
    assert_eq!(kind(&said), "reply", "the units start the helpers: by file ({said})");
    h.with(|ede| ede.start_helpers_with(vec![]));
    let said = interpreted_hello(&h, &python, by_hand);
    assert_eq!((kind(&said), said["error"]["code"].as_str()), ("error".to_string(), Some("unauthorized")), "started by hand: {said}");
    assert!(said["error"]["message"].as_str().unwrap_or_default().contains("the compositor did not start it"), "{said}");
    let said = interpreted_hello(&h, &python, |_| None);
    assert_eq!(kind(&said), "reply", "the compositor's own helper: {said}");
    assert!(asks.try_recv().is_err(), "nobody was asked");
}

/// #EDE-227: eDE's component (`exponential-app`) holds the root token as
/// the compositor's helper with nobody asked (the consent prompt named "an
/// unknown program" while the device unit started the app); the same file
/// started by hand is refused, again with nobody asked.
#[test]
fn the_component_is_root_as_the_compositors_helper_and_nobody_is_asked() {
    let Ok(python) = std::fs::canonicalize("/usr/bin/python3") else {
        eprintln!("skipped: no /usr/bin/python3");
        return;
    };
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let app = dir.path().join(ede_compositor::helpers::APP);
    common::exec::copy_exec(&python, &app, b"");
    h.with(|ede| ede.start_helpers_with(vec![]));
    let kind = |said: &serde_json::Value| said["type"].as_str().unwrap_or_default().to_string();
    let by_hand = |env: Vec<(String, String)>| {
        let mut command = Command::new(&app);
        command.args(["-I", "-c", PY_HELLO]).envs(env).stdout(Stdio::null()).stderr(Stdio::null());
        Some(command)
    };
    let said = interpreted_hello(&h, &app, by_hand);
    assert_eq!((kind(&said), said["error"]["code"].as_str()), ("error".to_string(), Some("unauthorized")), "started by hand: {said}");
    let said = interpreted_hello(&h, &app, |_| None);
    assert_eq!(kind(&said), "reply", "the compositor's helper: {said}");
    assert!(asks.try_recv().is_err(), "nobody was asked");
}

#[test]
fn the_component_is_a_helper_where_it_is_installed() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join(ede_compositor::helpers::APP);
    assert!(ede_compositor::helpers::app_spec(&app.display().to_string()).is_none(), "not installed: not started");
    std::fs::write(&app, b"").unwrap();
    let spec = ede_compositor::helpers::app_spec(&app.display().to_string()).unwrap();
    let channel = Some(ede_compositor::helpers::Channel::Child { session: ede_compositor::helpers::APP.into(), capabilities: vec![] });
    assert_eq!((spec.name.as_str(), spec.argv.clone(), spec.channel, spec.wayland), (ede_compositor::helpers::APP, vec![app.display().to_string()], channel, None), "its own Wayland connection, the root token by its pid and start, and (#EDE-375 (i)) its own channel with no capability");
}

/// A policy file that root does not own (here: the test's), group-writable
/// or not, is ignored: no principal comes from it, and (P14) its `[control]
/// consent = false` and `[session] helpers = "units"` do not weaken a real
/// session; the same words from a file root's policy parses are followed.
#[test]
fn a_policy_file_not_owned_by_root_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("control.toml");
    let text = "[control]\nconsent = false\n[session]\nhelpers = \"units\"\n[[allow]]\npath = \"/usr/bin/sleep\"\nprincipal = \"root\"\n";
    std::fs::write(&path, text).unwrap();
    for mode in [0o644, 0o664] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(Policy::load(&path).is_err(), "mode {mode:o}");
        let mut gate = ede_compositor::consent::Gate::default();
        gate.policy_path = Some(path.clone());
        assert_eq!(gate.policy(), Policy::default());
        let (real, _) = Config::default().for_a_real_session(&gate.policy());
        assert_eq!((real.session.helpers(), real.control.consent()), (ede_compositor::config::Helpers::Compositor, true), "mode {mode:o}: the gate stays on");
    }
    let (followed, _) = Config::default().for_a_real_session(&Policy::parse(text).unwrap());
    assert_eq!((followed.session.helpers(), followed.control.consent()), (ede_compositor::config::Helpers::Units, false), "root's file is followed");
    assert_eq!(Policy::load(&dir.path().join("none.toml")).unwrap(), None);
}

/// A real session whose person's `compositor.toml` (any process of theirs
/// can write it) says `consent = false` and `helpers = "units"` keeps the
/// gate on and the helpers the compositor's (P14).
#[test]
fn the_persons_file_never_turns_the_gate_off() {
    let persons = Config::parse("[control]\nconsent = false\n[session]\nhelpers = \"units\"\n").unwrap();
    let (real, said) = persons.for_a_real_session(&Policy::default());
    assert_eq!((real.session.helpers(), real.control.consent()), (ede_compositor::config::Helpers::Compositor, true));
    assert_eq!(said.len(), 2, "{said:?}");
}

/// Off in a test's or a nested compositor (a real session's gate is on
/// since eDE's flip, P14, unless root's policy file says `consent =
/// false`), the token works from anyone: no question.
#[test]
fn the_gate_is_off_by_default() {
    let h = harness();
    assert!(!h.with(|ede| ede.ipc.consent.on));
    let dir = tempfile::tempdir().unwrap();
    let (tx, asks) = mpsc::channel();
    h.with(move |ede| ede.ipc.consent.stand_in = Some(tx));
    let foreign = copy_as(&dir.path().join("a"), "ede172-probe", b"");
    assert!(said(&run(&h, &asks, &foreign, "", &[], None), "hello").starts_with("ok"));
    let _ = ErrorCode::Unauthorized;
    let _ = Request::ListWindows;
}

// First-party screen consent (`ede_compositor::signed`): the app whose
// executable and libraries a list signed with the pinned updater key names
// uses the screen without asking; anything else is asked as before.

/// What the desktop build's list says it is (`sign-binaries.sh`).
const LIST_COMMENT: &str = "exponential-binaries v1 channel:production ref:test";

/// A throwaway minisign key: its public half (base64) and its secret.
struct Signer {
    key: String,
    secret: minisign::SecretKey,
}

fn signer() -> Signer {
    let pair = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    Signer { key: pair.pk.to_base64(), secret: pair.sk }
}

fn sha256_hex(path: &Path) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(std::fs::read(path).unwrap()).iter().map(|b| format!("{b:02x}")).collect()
}

/// `list` and its signature by `signer` (trusted comment `comment`) where
/// an AppImage under `root` has them.
fn write_list(root: &Path, signer: &Signer, list: &str, comment: &str) {
    std::fs::create_dir_all(root.join("usr/share/exponential")).unwrap();
    std::fs::write(root.join(ede_compositor::signed::LIST), list).unwrap();
    let signature = minisign::sign(None, &signer.secret, list.as_bytes(), Some(comment), None).unwrap();
    std::fs::write(root.join(ede_compositor::signed::SIGNATURE), signature.into_string()).unwrap();
}

/// An AppImage-shaped tree under `root`: `usr/bin/exp-desktop` (the asking
/// executable, `extra` making its content its own) and the list naming it
/// and, with `libraries`, the file the role maps besides (this test binary,
/// run by the copied loader).
fn signed_app(root: &Path, signer: &Signer, extra: &[u8], libraries: bool) -> PathBuf {
    let exe = copy_as(&root.join("usr/bin"), "exp-desktop", extra);
    let mut list = format!("{}  usr/bin/exp-desktop\n", sha256_hex(&exe));
    if libraries && loader().is_some() {
        list += &format!("{}  usr/lib/role\n", sha256_hex(&std::env::current_exe().unwrap()));
    }
    write_list(root, signer, &list, LIST_COMMENT);
    exe
}

/// The gate pins `signer`'s key.
fn pin(h: &Harness, signer: &Signer) {
    let key = signer.key.clone();
    h.with(move |ede| ede.ipc.consent.signing_key = Some(key));
    yama(h, 1);
}

/// The genuine app: no question, at once, and it acts as computer use
/// (not root).
#[test]
fn a_signed_app_uses_the_screen_without_asking() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    pin(&h, &signer);
    let app = signed_app(&dir.path().join("tmp/.mount_Exponen0x1"), &signer, b"genuine", true);
    let first = run(&h, &asks, &app, "cu", &[], None);
    assert!(said(&first, "hello").starts_with("ok"), "{:?}", first.lines);
    assert_eq!(said(&first, "lock"), "Forbidden", "computer use, not root");
    assert_eq!(said(&first, "mint_run"), "ok");
    assert_eq!(h.with(|ede| ede.ipc.consent.checks_started), 1);
    // Another process of it: checked on its own, and let in too.
    assert!(said(&run(&h, &asks, &app, "", &[], None), "hello").starts_with("ok"));
    assert_eq!(h.with(|ede| ede.ipc.consent.checks_started), 2, "one check per process");
}

/// What fails the signed check is asked as before (and refused here): no
/// list (an older app), a changed executable, another key, a list that is
/// not a binaries list (the release feed's), and any list while the build
/// pins no key. A library the list does not hold is no longer asked: it is
/// `injected` (the reader on #489).
#[test]
fn an_unsigned_or_tampered_app_is_still_asked() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    pin(&h, &signer);
    let refused = |app: &Path, case: &str| {
        let run = run(&h, &asks, app, "", &[], Some((false, Duration::ZERO)));
        assert_eq!(said(&run, "hello"), "Unauthorized", "{case}");
        assert_eq!(run.asked.unwrap().asking.grants, Principal::ComputerUse, "{case}");
    };
    // An older app: no list.
    refused(&copy_as(&dir.path().join("old/usr/bin"), "exp-desktop", b"old"), "no list");
    // The executable changed after signing.
    let tampered = signed_app(&dir.path().join("tampered"), &signer, b"tampered", true);
    std::fs::OpenOptions::new().append(true).open(&tampered).unwrap().write_all(b"+").unwrap();
    refused(&tampered, "a changed executable");
    // Signed with someone else's key.
    refused(&signed_app(&dir.path().join("other-key"), &self::signer(), b"other key", true), "another key");
    // The same key's other signature: the release feed's sums.
    let feed = dir.path().join("feed");
    let exe = copy_as(&feed.join("usr/bin"), "exp-desktop", b"feed");
    let list = format!("{}  usr/bin/exp-desktop\n{}  usr/lib/role\n", sha256_hex(&exe), sha256_hex(&std::env::current_exe().unwrap()));
    write_list(&feed, &signer, &list, "repo:Niach/exponential ref:desktop-v1.2.3 timestamp:1");
    refused(&exe, "not a binaries list");
    // A genuine executable beside a library that is not in its list: the
    // reader on #489: Exponential's app with another program's code
    // inside, refused as `injected` (`foreign`), never asked.
    if loader().is_some() {
        let app = signed_app(&dir.path().join("foreign-lib"), &signer, b"foreign lib", false);
        let run = run(&h, &asks, &app, "", &[], None);
        assert_eq!(said(&run, "hello"), "Unauthorized", "a foreign library");
        assert!(run.asked.is_none(), "a foreign library: refused, never asked");
        assert_eq!(h.with(move |ede| ede.ipc.consent.refusal_of(run.pid)), Some(ede_compositor::signed::Refusal::Injected));
    }
    // A build that pins no key asks for every app.
    h.with(|ede| ede.ipc.consent.signing_key = None);
    refused(&signed_app(&dir.path().join("unpinned"), &signer, b"unpinned", true), "no pinned key");
}

/// The genuine, signed app started with a preloaded library, or traced,
/// is refused as `injected`, never asked (#EDE-327 piece B: nothing asks
/// again per process).
#[test]
fn a_preloaded_or_traced_signed_app_is_refused_as_injected() {
    use ede_compositor::signed::Refusal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    pin(&h, &signer);
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    // The architect (the picture turn): each row names its real cause.
    let told = |h: &Harness, exe: &Path| {
        let path = exe.to_str().unwrap().to_string();
        h.ipc().screen_permission().unwrap().refused.into_iter().find(|r| r.path == path).map(|r| r.values)
    };
    // A system library (it would pass the mappings): the variable alone asks.
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let libc = maps.split_whitespace().find(|w| w.starts_with('/') && w.contains("/libc.so")).expect("this test maps a libc").to_string();
    let preloaded = signed_app(&dir.path().join("preloaded"), &signer, b"preloaded", true);
    let run_preloaded = run(&h, &asks, &preloaded, "", &[("LD_PRELOAD", libc.clone())], None);
    assert_eq!(said(&run_preloaded, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run_preloaded), Some(Refusal::Injected));
    let values = told(&h, &preloaded).expect("its row");
    assert_eq!((values.get("cause").map(String::as_str), values.get("source").map(String::as_str)), (Some("preload"), Some("LD_PRELOAD")), "{values:?}");
    assert_eq!(values.get("preload").map(String::as_str), Some(libc.as_str()), "the library the variable names");
    // The reader on #489: a library neither root's nor signed loaded at
    // its start (`LD_LIBRARY_PATH` here): Exponential's app all the same,
    // refused as `injected` (`foreign`, naming it), never "not signed".
    let libs = dir.path().join("lib");
    std::fs::create_dir(&libs).unwrap();
    let foreign = libs.join(Path::new(&libc).file_name().unwrap());
    std::fs::copy(&libc, &foreign).unwrap();
    let with_foreign = signed_app(&dir.path().join("foreign"), &signer, b"foreign", true);
    let run_foreign = run(&h, &asks, &with_foreign, "", &[("LD_LIBRARY_PATH", libs.to_str().unwrap().to_string())], None);
    assert_eq!(said(&run_foreign, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run_foreign), Some(Refusal::Injected));
    let values = told(&h, &with_foreign).expect("its row");
    assert_eq!((values.get("cause").map(String::as_str), values.get("library").map(String::as_str)), (Some("foreign"), foreign.to_str()), "{values:?}");
    // Traced from its start (PTRACE_SEIZE leaves it running).
    let traced = signed_app(&dir.path().join("traced"), &signer, b"traced", true);
    let seized = std::sync::atomic::AtomicBool::new(false);
    let mut probe = spawn(role(&traced, "role_hold").env(ROLE, "hold").stdin(Stdio::piped()).stdout(Stdio::null()));
    // Safety: ptrace on a child of ours; detached by its exit.
    let can_trace = unsafe { libc::ptrace(libc::PTRACE_SEIZE, probe.id() as libc::pid_t, 0usize, 0usize) } == 0;
    drop(probe.stdin.take());
    let _ = probe.wait();
    if !can_trace {
        eprintln!("skipped the traced half: this runner refuses ptrace");
        return;
    }
    let run_traced = run_with(&h, &asks, &traced, "", &[], None, |pid| {
        // Safety: ptrace on the child just started.
        let ok = unsafe { libc::ptrace(libc::PTRACE_SEIZE, pid as libc::pid_t, 0usize, 0usize) } == 0;
        seized.store(ok, std::sync::atomic::Ordering::SeqCst);
    });
    assert!(seized.load(std::sync::atomic::Ordering::SeqCst), "the role was traced");
    assert_eq!(said(&run_traced, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run_traced), Some(Refusal::Injected));
    let values = told(&h, &traced).expect("its row");
    assert_eq!(values.get("cause").map(String::as_str), Some("traced"), "{values:?}");
    assert!(!values.contains_key("preload") && !values.contains_key("source"), "a tracer is never blamed on a preload: {values:?}");
}

/// #EDE-327 (review T1, T2; piece B): the signed app with code that is no
/// file's, or with a page of its code written over, is refused as
/// `injected`; with `ptrace_scope` 0 (anyone of the person's may attach
/// after the check) as `ptrace_open`. Never asked.
#[test]
fn a_signed_app_with_written_code_or_without_yama_is_refused() {
    use ede_compositor::signed::Refusal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    pin(&h, &signer);
    let plain = signed_app(&dir.path().join("plain"), &signer, b"plain", true);
    assert!(said(&run(&h, &asks, &plain, "", &[], None), "hello").starts_with("ok"), "the signed app passes here");
    let anon = signed_app(&dir.path().join("anon"), &signer, b"anon", true);
    let run_anon = run(&h, &asks, &anon, "anonexec", &[], None);
    assert_eq!(said(&run_anon, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run_anon), Some(Refusal::Injected));
    let patched = signed_app(&dir.path().join("patched"), &signer, b"patched", true);
    let run_patched = run(&h, &asks, &patched, "patchtext", &[], None);
    assert_eq!(said(&run_patched, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run_patched), Some(Refusal::Injected));
    yama(&h, 0);
    let unguarded = signed_app(&dir.path().join("unguarded"), &signer, b"unguarded", true);
    let run_unguarded = run(&h, &asks, &unguarded, "", &[], None);
    assert_eq!(said(&run_unguarded, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run_unguarded), Some(Refusal::PtraceOpen));
}

// #EDE-327: the CLI's daemon, a dev build's Allow, the person's withdraw.

const DAEMON_UNIT: &str = "exponential-daemon.service";

/// A cgroup of the user manager's `unit`.
fn cgroup_of(unit: &str) -> String {
    // Safety: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    format!("/user.slice/user-{uid}.slice/user@{uid}.service/app.slice/{unit}")
}

/// Every asking process is taken to run in the user manager's `unit` (a
/// `.scope` = a terminal's), mapping this test binary besides its own.
fn in_unit(h: &Harness, unit: &str) -> UserManager {
    let cgroup = cgroup_of(unit);
    let mapped = loader().map(|_| std::env::current_exe().unwrap());
    // #EDE-327 (review): how it was started, from a stand-in user manager.
    let manager = UserManager::start(unit);
    let access = manager.access();
    h.with(move |ede| {
        ede.ipc.consent.unit_stand_in = Some(ede_compositor::prompts::UnitStandIn { cgroup, mapped });
        ede.ipc.consent.manager = Some(access);
        ede.ipc.consent.lasting_stand_in = Some(true);
    });
    manager
}

/// `kernel.yama.ptrace_scope` as the gate reads it: `scope`.
fn yama(h: &Harness, scope: u32) {
    // A file of its own each time: the tests run in parallel, and one
    // test's write over a file another harness reads (truncated, then
    // written) read as empty, which is Yama's 0 (#EDE-327: the random
    // refusals and the base's "asked once more").
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("ede327-ptrace-scope-{scope}-{}-{n}", std::process::id()));
    std::fs::write(&path, format!("{scope}\n")).unwrap();
    h.with(move |ede| ede.ipc.consent.ptrace_scope_path = Some(path));
}

const TERMINAL: &str = "vte-spawn-1.scope";
const FLOOR: Version = Version(0, 14, 300);

/// A CLI release `version` kept under `releases`: its `SHA256SUMS.txt`
/// naming `exe` as `asset` (else this machine's), signed by `signer` with
/// `comment` (else the release feed's).
fn release(releases: &Path, signer: &Signer, version: &str, exe: &Path, comment: Option<String>, asset: Option<&str>) {
    let dir = releases.join(version);
    std::fs::create_dir_all(&dir).unwrap();
    let asset = asset.map_or_else(ede_compositor::signed::cli_asset, str::to_string);
    let sums = format!("{}  exponential-aarch64-apple-darwin\n{}  {asset}\n{}  exponential-shot-{asset}\n", "1".repeat(64), sha256_hex(exe), "2".repeat(64));
    std::fs::write(dir.join(ede_compositor::signed::CLI_SUMS), &sums).unwrap();
    let comment = comment.unwrap_or_else(|| format!("repo:Niach/exponential ref:cli-v{version} timestamp:1797327131"));
    let signature = minisign::sign(None, &signer.secret, sums.as_bytes(), Some(&comment), None).unwrap();
    std::fs::write(dir.join(ede_compositor::signed::CLI_SUMS_SIGNATURE), signature.into_string()).unwrap();
}

/// The gate pins `signer`, keeps releases under `releases` with [`FLOOR`],
/// and its asking processes run as the CLI's unit.
fn as_daemon(h: &Harness, signer: &Signer, releases: &Path) -> UserManager {
    pin(h, signer);
    yama(h, 1);
    let manager = in_unit(h, DAEMON_UNIT);
    let releases = releases.to_path_buf();
    h.with(move |ede| {
        ede.ipc.consent.cli_dirs = Some(vec![releases]);
        ede.ipc.consent.cli_floor = Some(FLOOR);
    });
    manager
}

/// #EDE-327 (piece B, M5): with the grants service, the CLI's genuine
/// daemon is asked once per server and account, for its lifetime: the
/// default server's prompt says "Exponential", another's names its host;
/// a restart is not asked again; a CLI that names neither (older than M5)
/// is refused as `needs_update`; a no is kept and never asked again.
#[test]
fn the_cli_is_asked_once_per_server_and_account() {
    use ede_compositor::signed::Refusal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 300");
    manager.serve(&cli);
    release(&releases, &signer, "0.14.300", &cli, None, None);
    let _service = service(&h, Vec::new(), Vec::new());
    let first = run(&h, &asks, &cli, "", &[("E327_EMAIL", "p@example.org".to_string())], Some((true, Duration::ZERO)));
    assert!(said(&first, "hello").starts_with("ok"), "{:?}", first.lines);
    let asking = first.asked.unwrap().asking;
    assert_eq!(asking.title, "Allow Exponential to use your screen?");
    assert!(asking.body.starts_with("Signed in as p@example.org. "), "the account, by its server's answer: {}", asking.body);
    let home = asking.app.clone().expect("kept for the app's lifetime");
    assert_eq!(home.host, "app.exponential.at");
    let kept = move |h: &Harness, app: ede_grants::App| h.with(move |ede| ede.ipc.consent.grants.state(&app, ede_compositor::consent::Permission::ComputerUse));
    assert_eq!(kept(&h, home.app.clone()), Some(ede_grants::State::Granted));
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"), "a restart: not asked again");
    // Another server: another app, asked once, by its host.
    let elsewhere = [("E327_SERVER", "https://exp.example.org:8443".to_string())];
    let other = run(&h, &asks, &cli, "", &elsewhere, Some((false, Duration::ZERO)));
    assert_eq!(said(&other, "hello"), "Unauthorized");
    let asking = other.asked.unwrap().asking;
    assert_eq!(asking.title, "Allow Exponential, connected to exp.example.org:8443, to use your screen?");
    let other_app = asking.app.unwrap().app;
    assert_ne!(other_app, home.app);
    assert_eq!(kept(&h, other_app), Some(ede_grants::State::Denied), "its no is kept");
    let again = run(&h, &asks, &cli, "", &elsewhere, None);
    assert_eq!(said(&again, "hello"), "Unauthorized", "never asked again");
    // Another account on the default server: another app.
    let account = run(&h, &asks, &cli, "", &[("E327_ACCOUNT", "app.exponential.at-u2".to_string())], Some((true, Duration::ZERO)));
    let asking = account.asked.unwrap().asking;
    assert_ne!(asking.app.unwrap().app, home.app);
    assert!(asking.body.starts_with("Signed in to a different account than the one you allowed. "), "no address answered, another allowed: {}", asking.body);
    // A CLI older than M5.
    let old = run(&h, &asks, &cli, "", &[("E327_SERVER", String::new())], None);
    assert_eq!(said(&old, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &old), Some(Refusal::NeedsUpdate));
}

/// A process of `exe` asking for the root token, served until the
/// stand-in prompt for it arrives (`until` = the question is open) or it
/// ends; the process, the socket's listener and its directory.
fn asking_until(h: &Harness, asks: &mpsc::Receiver<StandIn>, exe: &Path, env: &[(&str, String)]) -> (std::process::Child, Option<StandIn>, UnixListener, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let mut command = asker(exe);
    command.env(ROLE, "").env("EDE172_SOCKET", &sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (k, v) in env {
        command.env(k, v);
    }
    let mut child = spawn(&mut command);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut asked = None;
    while asked.is_none() && child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "never asked");
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
        asked = asks.try_recv().ok();
        std::thread::sleep(Duration::from_millis(10));
    }
    (child, asked, listener, dir)
}

/// Serves `child` on `listener` until it ends; what it said.
fn served(h: &Harness, mut child: std::process::Child, listener: &UnixListener, while_waiting: impl Fn()) -> Vec<String> {
    use std::io::Read;
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the asking process never ended");
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
        while_waiting();
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    out.lines().filter_map(|l| l.split_once("@@ ").map(|(_, r)| r.to_string())).collect()
}

/// #EDE-327 (piece B, the VM's second turn): the app's one question does
/// not depend on its asker's connection. The asker goes: the question
/// stays open; the app's next process (another release's included) waits
/// on it, no second prompt; the person's Allow is kept for the app. A
/// dismissed question keeps nothing and is not asked again this login;
/// the next login asks once. A process of the CLI's binary that is not
/// the unit's main process (an installer's) raises nothing, keeps nothing.
#[test]
fn the_apps_question_outlives_its_asker_and_a_dismissal_is_kept_for_the_login() {
    use ede_compositor::signed::Refusal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 310");
    manager.serve(&cli);
    release(&releases, &signer, "0.14.310", &cli, None, None);
    let service = service(&h, Vec::new(), Vec::new());
    let kept = |app: ede_grants::App| h.with(move |ede| ede.ipc.consent.grants.state(&app, ede_compositor::consent::Permission::ComputerUse));
    let writes = || service.sent().into_iter().filter(|op| op != "entries" && op != "holds").collect::<Vec<_>>();

    // An installer's process: refused quietly, nothing asked or kept.
    manager.set(|u| u.main_pid = Some(1));
    let installer = run(&h, &asks, &cli, "", &[], None);
    assert_eq!(said(&installer, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &installer), Some(Refusal::NotDaemonService));
    manager.set(|u| u.main_pid = None);
    assert!(writes().is_empty(), "{:?}", writes());

    // The asker goes while asked: the question stays open.
    let (mut first, asked, _l1, _d1) = asking_until(&h, &asks, &cli, &[]);
    let asked = asked.expect("asked");
    let app = asked.asking.app.clone().expect("the app's lifetime question").app;
    first.kill().unwrap();
    first.wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(h.with(|ede| ede.ipc.consent.open.is_some()), "the app's question stays up when its asker went");
    // Its next process (an update's: another file, the same app) waits on
    // it; the person allows: it is let in and the answer kept.
    update(&cli, b"release 311");
    release(&releases, &signer, "0.14.311", &cli, None, None);
    let d2 = tempfile::tempdir().unwrap();
    let l2 = UnixListener::bind(d2.path().join("ede.sock")).unwrap();
    l2.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let second = spawn(asker(&cli).env(ROLE, "").env("EDE172_SOCKET", d2.path().join("ede.sock")).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::piped()).stderr(Stdio::null()));
    let waited = std::cell::Cell::new(false);
    let answer = std::cell::RefCell::new(Some(asked));
    let lines = served(&h, second, &l2, || {
        assert!(asks.try_recv().is_err(), "a second prompt");
        // Once its hello waits on the open question, the person answers.
        if !waited.get() && h.with(|ede| ede.ipc.consent.waiting.len() == 1) {
            waited.set(true);
            answer.borrow_mut().take().unwrap().answer.send(true).unwrap();
        }
    });
    assert!(waited.get(), "it waited on the open question: {lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("hello ok")), "{lines:?}");
    assert_eq!(kept(app.clone()), Some(ede_grants::State::Granted));
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"), "kept: not asked again");

    // Another server: another app. Dismissed (the stand-in drops its
    // answer unsaid, as Escape or a dead prompt): nothing kept, its hello
    // refused, not asked again this login.
    let elsewhere = [("E327_SERVER", "https://exp.example.org:8443".to_string())];
    let before = writes().len();
    // An open Settings page (the shell's events) hears of the dismissal
    // (the architect, the picture turn: "Not answered" without reopening).
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    let mut settings = h.ipc();
    settings.subscribe().unwrap();
    settings.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let _ = common::space::events_until_mark(&h, &mut settings, "before-the-dismissal");
    let (child, asked, l3, _d3) = asking_until(&h, &asks, &cli, &elsewhere);
    let other = asked.expect("asked").asking.app.expect("an app").app;
    let lines = served(&h, child, &l3, || {});
    assert!(lines.iter().any(|l| l.starts_with("hello Unauthorized")), "{lines:?}");
    assert_eq!(kept(other.clone()), None, "a dismissal keeps nothing");
    let heard = common::space::events_until_mark(&h, &mut settings, "after-the-dismissal");
    assert!(heard.iter().any(|k| k == "permissions_changed"), "{heard:?}");
    drop(settings);
    assert_eq!(writes().len(), before, "nothing sent to the service: {:?}", writes());
    let refused = run(&h, &asks, &cli, "", &elsewhere, None);
    assert_eq!(said(&refused, "hello"), "Unauthorized", "not asked again this login");

    // Settings shows it this login (the architect): a "dismissed" row,
    // switch off, whose switch raises the one sealed prompt. Escape there
    // keeps nothing; Don't allow is kept; Allow is kept.
    use ede_compositor::consent::Permission;
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    let row = |app: &ede_grants::App| {
        let id = app.as_str().to_string();
        h.ipc().screen_permission().unwrap().grants.into_iter().find(|r| r.app == id).map(|r| (r.state, r.email))
    };
    let switch_on = |app: &ede_grants::App, answer: Option<bool>| {
        let mut shell = h.ipc();
        let id = app.as_str().to_string();
        let t = std::thread::spawn(move || shell.screen_permission_switch(&id, Permission::ComputerUse, true));
        let ask = asks.recv_timeout(Duration::from_secs(10)).expect("the sealed consent");
        assert!(ask.asking.title.contains("exp.example.org:8443"), "named as it was asked: {}", ask.asking.title);
        match answer {
            Some(allowed) => ask.answer.send(allowed).unwrap(),
            None => drop(ask),
        }
        t.join().unwrap().unwrap().allowed
    };
    assert_eq!(row(&other), Some(("dismissed".to_string(), None)));
    assert!(!h.ipc().screen_permission_switch(other.as_str(), Permission::ComputerUse, false).unwrap().allowed, "off already");
    assert!(!switch_on(&other, None), "Escape at the switch");
    assert_eq!((row(&other).unwrap().0.as_str(), kept(other.clone())), ("dismissed", None), "keeps nothing");
    assert!(!switch_on(&other, Some(false)));
    assert_eq!((row(&other).unwrap().0.as_str(), kept(other.clone())), ("denied", Some(ede_grants::State::Denied)), "Don't allow is kept");
    let third = [("E327_SERVER", "https://exp.example.org:8443".to_string()), ("E327_ACCOUNT", "exp.example.org-u3".to_string())];
    let (child, asked, l4, _d4) = asking_until(&h, &asks, &cli, &third);
    let allowed = asked.expect("asked").asking.app.expect("an app").app;
    assert_ne!(allowed, other);
    let _ = served(&h, child, &l4, || {});
    assert_eq!(row(&allowed).map(|r| r.0), Some("dismissed".to_string()));
    assert!(switch_on(&allowed, Some(true)));
    assert_eq!((row(&allowed).unwrap().0.as_str(), kept(allowed.clone())), ("granted", Some(ede_grants::State::Granted)), "Allow is kept");
    assert!(said(&run(&h, &asks, &cli, "", &third, None), "hello").starts_with("ok"), "and lets it in, unasked");
    // An id the shell names that was never asked about: no switch.
    assert!(h.ipc().screen_permission_switch("exponential-cli:00000000000000000000000000000000", Permission::ComputerUse, true).is_err());
    // The next login (a new compositor's memory): a dismissed app is asked once.
    let fourth = [("E327_SERVER", "https://exp.example.org:8443".to_string()), ("E327_ACCOUNT", "exp.example.org-u4".to_string())];
    let (child, asked, l5, _d5) = asking_until(&h, &asks, &cli, &fourth);
    let later = asked.expect("asked").asking.app.expect("an app").app;
    let _ = served(&h, child, &l5, || {});
    h.with(|ede| ede.ipc.consent.dismissed.clear());
    assert_eq!(row(&later), None, "no row once forgotten");
    let next = run(&h, &asks, &cli, "", &fourth, Some((false, Duration::ZERO)));
    assert_eq!(next.asked.unwrap().asking.app.unwrap().app, later);
    assert_eq!(kept(later), Some(ede_grants::State::Denied), "the person's own no is kept");
}

/// `exe` replaced the way an update does: another file renamed over it.
fn update(exe: &Path, extra: &[u8]) {
    let staged = copy_as(&exe.parent().unwrap().join(".staging"), "exponential", extra);
    std::fs::rename(staged, exe).unwrap();
}

/// The CLI's genuine daemon: no question, as computer use, and again after
/// a restart and after an update to another genuine release.
#[test]
fn the_clis_signed_daemon_uses_the_screen_without_asking_across_restarts_and_updates() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 300");
    manager.serve(&cli);
    release(&releases, &signer, "0.14.300", &cli, None, None);
    let first = run(&h, &asks, &cli, "cu", &[], None);
    assert!(said(&first, "hello").starts_with("ok"), "{:?}", first.lines);
    assert_eq!(said(&first, "lock"), "Forbidden", "computer use, not root");
    assert_eq!(said(&first, "screen_permission"), "Forbidden", "its own permission is not its say");
    assert_eq!(said(&first, "mint_run"), "ok");
    // A restart of the daemon: a new process, examined on its own, let in.
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"));
    assert_eq!(h.with(|ede| ede.ipc.consent.checks_started), 2, "one examination per process");
    // An update: another genuine release over the same path.
    update(&cli, b"release 301");
    release(&releases, &signer, "0.14.301", &cli, None, None);
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"), "the updated release");
}

/// The lasting permission off ([`ede_compositor::unit_watch::LASTING`]):
/// no start of the genuine daemon is proven, so each is refused as
/// `not_daemon_service` (piece B: never asked again).
#[test]
fn without_the_lasting_permission_every_start_is_refused() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    h.with(|ede| ede.ipc.consent.lasting_stand_in = Some(false));
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 300");
    manager.serve(&cli);
    release(&releases, &signer, "0.14.300", &cli, None, None);
    for start in ["the first start", "a restart"] {
        let run = run(&h, &asks, &cli, "", &[], None);
        assert_eq!(said(&run, "hello"), "Unauthorized", "{start}");
        assert_eq!(refused_as(&h, &run), Some(ede_compositor::signed::Refusal::NotDaemonService), "{start}");
    }
}

/// What is not the CLI's genuine, uninjected daemon run by its unit is,
/// with developer builds on, asked as one (M7): a foreign or patched binary
/// at its path, the genuine one started by hand, a release below the
/// floor, of another repository, of another tag, of another asset, signed
/// with another key. The genuine one preloaded or traced is refused as
/// `injected` (piece B: never asked).
#[test]
fn what_is_not_the_clis_genuine_daemon_is_asked() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    let cli = dir.path().join("bin/exponential");
    manager.serve(&cli);
    // Each case its own content (a "Don't allow" backs that content off).
    let genuine = |n: u32| {
        update_or_copy(&cli, format!("release {n}").as_bytes());
        release(&releases, &signer, &format!("0.14.{n}"), &cli, None, None);
    };
    let asked = |case: &str, env: &[(&str, String)]| {
        let run = run(&h, &asks, &cli, "", env, Some((false, Duration::ZERO)));
        assert_eq!(said(&run, "hello"), "Unauthorized", "{case}");
        let asked = run.asked.unwrap().asking;
        assert_eq!(asked.grants, Principal::ComputerUse, "{case}");
        asked
    };
    genuine(300);
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"), "the genuine one passes here");
    // Another program at its path, and the genuine one with a byte changed.
    update(&cli, b"foreign");
    asked("a foreign binary at its path", &[]);
    update(&cli, b"release 3O0");
    asked("a patched release", &[]);
    // The genuine one with a preloaded library (a system one: the variable alone).
    genuine(302);
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let libc = maps.split_whitespace().find(|w| w.starts_with('/') && w.contains("/libc.so")).expect("this test maps a libc").to_string();
    // #EDE-327 (piece B): refused as `injected`, never asked.
    let preloaded = run(&h, &asks, &cli, "", &[("LD_PRELOAD", libc)], None);
    assert_eq!(said(&preloaded, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &preloaded), Some(ede_compositor::signed::Refusal::Injected));
    // The genuine one started by hand (a terminal's scope).
    genuine(303);
    let _terminal = in_unit(&h, TERMINAL);
    let by_hand = asked("the genuine one started by hand", &[]);
    assert!(matches!(by_hand.key, Key::Process(..)));
    let manager = in_unit(&h, DAEMON_UNIT);
    manager.serve(&cli);
    // Releases that do not count.
    update_or_copy(&cli, b"release 299");
    release(&releases, &signer, "0.14.299", &cli, None, None);
    asked("a release below the floor", &[]);
    update_or_copy(&cli, b"other repo");
    release(&releases, &signer, "0.14.304", &cli, Some("repo:someone/else ref:cli-v0.14.304 timestamp:1".into()), None);
    asked("another repository's", &[]);
    update_or_copy(&cli, b"desktop tag");
    release(&releases, &signer, "0.14.305", &cli, Some("repo:Niach/exponential ref:desktop-v0.14.305 timestamp:1".into()), None);
    asked("another tag's", &[]);
    update_or_copy(&cli, b"other asset");
    release(&releases, &signer, "0.14.306", &cli, None, Some("exponential-riscv64-unknown-linux-gnu"));
    asked("another machine's asset", &[]);
    update_or_copy(&cli, b"other key");
    release(&releases, &self::signer(), "0.14.307", &cli, None, None);
    asked("another key's", &[]);
    // Traced from its start.
    genuine(308);
    let seized = std::sync::atomic::AtomicBool::new(false);
    let traced = run_with(&h, &asks, &cli, "", &[], None, |pid| {
        // Safety: ptrace on the child just started.
        let ok = unsafe { libc::ptrace(libc::PTRACE_SEIZE, pid as libc::pid_t, 0usize, 0usize) } == 0;
        seized.store(ok, std::sync::atomic::Ordering::SeqCst);
    });
    if seized.load(std::sync::atomic::Ordering::SeqCst) {
        assert_eq!(said(&traced, "hello"), "Unauthorized");
        assert_eq!(refused_as(&h, &traced), Some(ede_compositor::signed::Refusal::Injected), "refused as injected, never asked");
    } else {
        eprintln!("skipped the traced half: this runner refuses ptrace");
    }
}

/// #EDE-327 (condition 2): a refused CLI is told why in one of the
/// fixture's classes: nothing kept or a release below the floor = it needs
/// an update; valid lists that do not name it = its list is missing; lists
/// that do not verify = not signed. Every class has its sentence.
#[test]
fn a_refused_cli_is_told_its_class() {
    use ede_compositor::signed::{find_cli_release, Refusal};
    for class in Refusal::ALL {
        assert!(class.sentence().starts_with("Refused: "), "{class:?} has no sentence in screen-permissions.json");
    }
    let dir = tempfile::tempdir().unwrap();
    let signer = signer();
    let asset = ede_compositor::signed::cli_asset();
    let releases = dir.path().join("cli-release");
    let exe = copy_as(&dir.path().join("bin"), "exponential", b"release 301");
    let hash: [u8; 32] = <sha2::Sha256 as sha2::Digest>::digest(std::fs::read(&exe).unwrap()).into();
    let class = |dirs: &[PathBuf]| find_cli_release(dirs, &signer.key, &asset, &hash, FLOOR).map_err(|e| e.class);
    assert_eq!(class(&[releases.clone()]), Err(Refusal::NeedsUpdate), "nothing kept: a CLI before the floor");
    release(&releases, &signer, "0.14.299", &exe, None, None);
    assert_eq!(class(&[releases.clone()]), Err(Refusal::NeedsUpdate), "only a release below the floor names it");
    std::fs::remove_dir_all(&releases).unwrap();
    let other = copy_as(&dir.path().join("other"), "exponential", b"release 300");
    release(&releases, &signer, "0.14.300", &other, None, None);
    assert_eq!(class(&[releases.clone()]), Err(Refusal::ReleaseListMissing), "a valid list that does not name it");
    std::fs::remove_dir_all(&releases).unwrap();
    release(&releases, &self::signer(), "0.14.301", &exe, None, None);
    assert_eq!(class(&[releases.clone()]), Err(Refusal::NotSigned), "another key's list");
    release(&releases, &signer, "0.14.301", &exe, None, None);
    assert_eq!(class(&[releases.clone()]), Ok(Version(0, 14, 301)));
}

/// #EDE-327 (condition 2): with developer builds off, a CLI that is not
/// recognised (here: it keeps no release list, a CLI before the floor) is
/// refused, never asked, and never in silence: Settings gets one row with
/// its class, once per program per login, however often it retries; a
/// recognised one has no row.
#[test]
fn a_refused_cli_gets_one_row_with_its_class() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    h.with(|ede| {
        ede.ipc.consent.developer_builds_stand_in = Some(false);
        ede.shell_stand_in = Some(std::process::id());
    });
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 300");
    manager.serve(&cli);
    for round in ["the first start", "a retry"] {
        let refused = run(&h, &asks, &cli, "", &[], None);
        assert_eq!(said(&refused, "hello"), "Unauthorized", "{round}");
    }
    assert!(asks.try_recv().is_err(), "refused, never asked");
    let rows = h.ipc().screen_permission().unwrap().refused;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].name.as_str(), rows[0].path.as_str(), rows[0].reason.as_str()), ("exponential", cli.to_str().unwrap(), "needs_update"));
    // Its release kept: recognised, in, and still the one row of this login.
    release(&releases, &signer, "0.14.300", &cli, None, None);
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"));
    assert_eq!(h.ipc().screen_permission().unwrap().refused.len(), 1);
}

/// The reader on #489: a refused program's own text never speaks in the
/// desktop's row or notification: its file name and path come escaped (a
/// new line, a right-to-left override), a variable is named only by a
/// plain name, a data directory it states never.
#[test]
fn a_refused_programs_own_text_is_never_drawn_as_words() {
    use ede_compositor::signed::Refusal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    h.with(|ede| {
        ede.ipc.consent.developer_builds_stand_in = Some(false);
        ede.shell_stand_in = Some(std::process::id());
    });
    let row = |h: &Harness, exe: &Path| {
        let escaped = ede_compositor::consent::shown(exe.to_str().unwrap());
        h.ipc().screen_permission().unwrap().refused.into_iter().find(|r| r.path == escaped)
    };
    // A path with a new line and a right-to-left override (no release
    // kept: refused as `needs_update`). The CLI's daemon is named
    // `exponential`, so the odd part is its directory (the name goes
    // through the same escaping).
    let odd = copy_as(&dir.path().join("exp\nfake\u{202e}txt"), "exponential", b"release 300");
    manager.serve(&odd);
    let refused = run(&h, &asks, &odd, "", &[], None);
    assert_eq!(said(&refused, "hello"), "Unauthorized");
    let told = row(&h, &odd).unwrap_or_else(|| panic!("its row: {:?} {:?}", h.ipc().screen_permission().unwrap().refused, refused.lines));
    assert_eq!(told.name, "exponential");
    assert!(!told.path.contains('\n') && !told.path.contains('\u{202e}') && told.path.ends_with("/exp\\nfake\\u{202e}txt/exponential"), "{:?}", told.path);
    // The genuine release, each copy its own program (one row per program).
    release(&releases, &signer, "0.14.300", &odd, None, None);
    let mut copy = 0;
    let mut started_with = |env: (&str, String)| {
        copy += 1;
        let cli = copy_as(&dir.path().join(format!("bin{copy}")), "exponential", b"release 300");
        manager.serve(&cli);
        let name = env.0.to_string();
        h.with(move |ede| ede.ipc.consent.env_extra_stand_in.retain(|n| *n != name));
        let run = run(&h, &asks, &cli, "", &[env], None);
        assert_eq!(said(&run, "hello"), "Unauthorized");
        assert_eq!(refused_as(&h, &run), Some(Refusal::NotDefaults));
        row(&h, &cli).expect("its row").values
    };
    let plain = started_with(("SOMETHING_NEW", "x".to_string()));
    assert_eq!((plain.get("variable").map(String::as_str), plain.get("cause")), (Some("SOMETHING_NEW"), None), "{plain:?}");
    let odd_name = started_with(("E327\nRUN\u{202e}ME", "x".to_string()));
    assert_eq!((odd_name.get("variable"), odd_name.get("cause").map(String::as_str)), (None, Some("unnamed")), "{odd_name:?}");
    let directory = started_with(("EXP_DATA_DIR", "/home/person/other\nRefused: nothing".to_string()));
    // Named by its variable at most, never by the directory it names
    // (a stated one: `directory`, the unit test).
    assert!(directory.values().all(|v| !v.contains("/home/person") && !v.contains("Refused")), "{directory:?}");
    assert!(asks.try_recv().is_err(), "refused, never asked");
}

/// The reader on #489: the CLI's genuine release with a library that is
/// neither root's nor signed loaded at its start (here through
/// `LD_LIBRARY_PATH`; `/etc/ld.so.preload` alike) is refused as
/// `injected`, never asked, its row naming that library (`foreign`), not
/// "changed after it started" and not "not started by the service".
#[test]
fn a_cli_loading_a_foreign_library_at_its_start_is_refused_naming_it() {
    use ede_compositor::signed::Refusal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    h.with(|ede| {
        ede.ipc.consent.developer_builds_stand_in = Some(false);
        ede.shell_stand_in = Some(std::process::id());
    });
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 300");
    manager.serve(&cli);
    release(&releases, &signer, "0.14.300", &cli, None, None);
    // The system's libc, copied where the person can write.
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let libc = PathBuf::from(maps.split_whitespace().find(|w| w.starts_with('/') && w.contains("/libc.so")).expect("this test maps a libc"));
    let libs = dir.path().join("lib");
    std::fs::create_dir(&libs).unwrap();
    let foreign = libs.join(libc.file_name().unwrap());
    std::fs::copy(&libc, &foreign).unwrap();
    let run = run(&h, &asks, &cli, "", &[("LD_LIBRARY_PATH", libs.to_str().unwrap().to_string())], None);
    assert_eq!(said(&run, "hello"), "Unauthorized");
    assert_eq!(refused_as(&h, &run), Some(Refusal::Injected));
    assert!(asks.try_recv().is_err(), "refused, never asked");
    let path = cli.to_str().unwrap().to_string();
    let row = h.ipc().screen_permission().unwrap().refused.into_iter().find(|r| r.path == path).expect("its row");
    assert_eq!(row.reason, "injected");
    assert_eq!((row.values.get("cause").map(String::as_str), row.values.get("library").map(String::as_str)), (Some("foreign"), foreign.to_str()), "{:?}", row.values);
    assert!(!row.values.contains_key("preload") && !row.values.contains_key("source"), "{:?}", row.values);
}

/// #EDE-327 (review T1-T3; piece B): the genuine release is trusted only as
/// its user manager started it: the plain unit is let in; code that is no
/// file's or a page of code written over (`injected`), a process another
/// program started and moved into the unit's cgroup, each drop-in that
/// changes how it starts, a manager that cannot be asked or is not root's
/// (`not_daemon_service`; the old unit `needs_update`), what it states it
/// runs on (`not_defaults`) and `ptrace_scope` 0 (`ptrace_open`) are
/// refused with their class, never asked.
#[test]
fn the_genuine_release_is_trusted_only_as_its_user_manager_started_it() {
    use common::user_manager::Unit;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    let cli = dir.path().join("bin/exponential");
    manager.serve(&cli);
    // Each case its own content (a "Don't allow" backs that content off).
    let n = std::cell::Cell::new(400);
    let genuine = || {
        n.set(n.get() + 1);
        update_or_copy(&cli, format!("release {}", n.get()).as_bytes());
        release(&releases, &signer, &format!("0.14.{}", n.get()), &cli, None, None);
    };
    use ede_compositor::signed::Refusal;
    let refused = |case: &str, ops: &str| {
        let run = run(&h, &asks, &cli, ops, &[], None);
        assert_eq!(said(&run, "hello"), "Unauthorized", "{case}");
        refused_as(&h, &run).unwrap_or_else(|| panic!("{case}: refused with no class"))
    };
    genuine();
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"), "the plain unit is not asked");
    // T1: what its own memory shows, with nothing in its environment.
    genuine();
    assert_eq!(refused("code that is no file's", "anonexec"), Refusal::Injected);
    genuine();
    assert_eq!(refused("libc's code written over", "patchtext"), Refusal::Injected);
    // T2: started by another program, moved into the unit's cgroup: the
    // unit's main process is another one.
    genuine();
    manager.set(|u| u.main_pid = Some(1));
    assert_eq!(refused("not the unit's main process", ""), Refusal::NotDaemonService);
    manager.set(|u| u.main_pid = None);
    // A drop-in that changes how it starts (T1, T3).
    let drop_ins: Vec<(&str, Box<dyn Fn(&mut Unit)>)> = vec![
        // A drop-in must first take back the unit's UnsetEnvironment.
        ("UnsetEnvironment= + Environment=LD_PRELOAD", Box::new(|u| { u.unset_environment.clear(); u.environment.push("LD_PRELOAD=/home/person/x.so".into()) })),
        ("UnsetEnvironment= + Environment=LD_LIBRARY_PATH", Box::new(|u| { u.unset_environment.clear(); u.environment.push("LD_LIBRARY_PATH=/home/person/lib".into()) })),
        ("UnsetEnvironment= + Environment=GCONV_PATH", Box::new(|u| { u.unset_environment.clear(); u.environment.push("GCONV_PATH=/home/person/gconv".into()) })),
        ("UnsetEnvironment= + the manager's LD_PRELOAD", Box::new(|u| { u.unset_environment.clear(); u.manager_environment.push("LD_PRELOAD=/home/person/x.so".into()) })),
        ("one name less unset", Box::new(|u| { u.unset_environment.retain(|n| n != "LD_AUDIT"); })),
        // #EDE-327: the unit an older CLI wrote (no UnsetEnvironment).
        ("the old unit", Box::new(|u| u.unset_environment.clear())),
        // #EDE-327 (N1): a drop-in or edit, a reload, a restart, both taken
        // back: the manager loaded its units after the process started.
        ("reloaded after it started", Box::new(|u| u.units_loaded = u.started + 1)),
        ("Environment=EXP_SERVER", Box::new(|u| u.environment.push("EXP_SERVER=https://elsewhere.example".into()))),
        ("EnvironmentFile", Box::new(|u| u.environment_files.push("/home/person/env".into()))),
        ("ExecStartPre", Box::new(|u| u.exec_start_pre.push("/home/person/pre".into()))),
        ("--data-dir", Box::new(|u| u.args.push("--data-dir=/home/person/other".into()))),
        ("BindPaths", Box::new(|u| u.bind_paths.push(("/home/person/lib".into(), "/usr/lib".into())))),
        ("NotifyAccess=all", Box::new(|u| u.notify_access = "all".into())),
        ("another program as ExecStart", Box::new(|u| u.exec_path = Some("/bin/sh".into()))),
        ("another session's display", Box::new(|u| u.environment.push("WAYLAND_DISPLAY=wayland-99".into()))),
        // The retake: `systemctl --user set-environment` (the manager's
        // environment, no unit change).
        ("set-environment E489_TEST", Box::new(|u| u.manager_environment.push("E489_TEST=1".into()))),
        ("set-environment XDG_CACHE_HOME", Box::new(|u| u.manager_environment.push("XDG_CACHE_HOME=/tmp/e489cache".into()))),
        // N4: the view-changing family, whole.
        ("InaccessiblePaths", Box::new(|u| u.inaccessible_paths.push("/home/person/.config".into()))),
        ("ProtectHome", Box::new(|u| u.protect_home = "read-only".into())),
        ("SELinuxContext", Box::new(|u| u.selinux_context = (false, "evil_t".into()))),
        ("WorkingDirectory", Box::new(|u| u.working_directory = "/home/person/elsewhere".into())),
    ];
    for (case, change) in &drop_ins {
        genuine();
        manager.set(|u| change(u));
        // #EDE-327 (piece B): the class the person is told: an older CLI's
        // unit heals with an update, the rest when the daemon restarts
        // itself through its manager.
        // A unit with no `UnsetEnvironment=` reads as the old unit
        // whatever else it changes: the update rewrites it whole.
        // The retake (the architect): what its service's environment holds
        // is a setting, `not_defaults`.
        let setting = ["Environment=EXP_SERVER", "another session's display", "set-environment E489_TEST", "set-environment XDG_CACHE_HOME"].contains(case);
        let class = if *case == "the old unit" || case.starts_with("UnsetEnvironment= ") {
            Refusal::NeedsUpdate
        } else if setting {
            Refusal::NotDefaults
        } else {
            Refusal::NotDaemonService
        };
        assert_eq!(refused(case, ""), class, "{case}");
        manager.set(|u| *u = Unit { serving: u.serving.clone(), ..Unit::default() });
    }
    // V8: what it states it runs on (planted in its environment, or by a
    // preload's constructor: the program reads the same): refused as
    // `not_defaults`, never asked (piece B).
    for (case, env) in [("EXP_DATA_DIR", ("EXP_DATA_DIR", "/home/person/other".to_string())), ("EXP_DEV_SERVER", ("EXP_DEV_SERVER", "https://elsewhere.example".to_string())), ("XDG_CONFIG_HOME moved", ("XDG_CONFIG_HOME", "/tmp/elsewhere".to_string()))] {
        genuine();
        let run = run(&h, &asks, &cli, "", &[env], None);
        assert_eq!(said(&run, "hello"), "Unauthorized", "{case}");
        assert_eq!(refused_as(&h, &run), Some(Refusal::NotDefaults), "{case}");
    }
    // The reader's A2: what the manager's environment hands every service
    // (set-environment, import-environment: no unit changes) is checked
    // against the daemon's list; a TLS or proxy variable, or any name not
    // on it, is refused as `not_defaults`, never asked.
    for name in ["SSL_CERT_FILE", "SSL_CERT_DIR", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "SOMETHING_NEW"] {
        // Not one of this test's own (a runner may set it).
        h.with(move |ede| ede.ipc.consent.env_extra_stand_in.retain(|n| n != name));
        genuine();
        let run = run(&h, &asks, &cli, "", &[(name, "/home/person/x".to_string())], None);
        assert_eq!(said(&run, "hello"), "Unauthorized", "{name}");
        assert_eq!(refused_as(&h, &run), Some(Refusal::NotDefaults), "{name}");
    }
    // Its manager not root's (the socket served by another process), or
    // not asked at all: trust nothing, refuse.
    genuine();
    let impostor = UserManager::start(DAEMON_UNIT);
    impostor.serve(&cli);
    let socket = impostor.socket.clone();
    h.with(move |ede| ede.ipc.consent.manager = Some(ede_compositor::user_manager::Access::StandIn { socket, manager: 1 }));
    assert_eq!(refused("a manager that is not the user manager", ""), Refusal::NotDaemonService);
    genuine();
    h.with(|ede| ede.ipc.consent.manager = None);
    assert_eq!(refused("no manager to ask", ""), Refusal::NotDaemonService);
    let access = manager.access();
    h.with(move |ede| ede.ipc.consent.manager = Some(access));
    // ptrace_scope 0: anyone of the person's may attach after the check.
    genuine();
    yama(&h, 0);
    assert_eq!(refused("ptrace_scope 0", ""), Refusal::PtraceOpen);
    yama(&h, 1);
    // T2 after the check: what changes is seen at its next mint and hello.
    genuine();
    let later = run(&h, &asks, &cli, "later", &[], None);
    assert!(said(&later, "hello").starts_with("ok"), "{:?}", later.lines);
    // Its mint is refused and its connections end (the reply may not get
    // through the connection that ends with it).
    let minted = said(&later, "later");
    assert!(minted == "Unauthorized" || minted.contains("fill whole buffer") || minted.contains("closed"), "its mint after it changed: {minted}");
    assert_eq!(said(&later, "again_later"), "Unauthorized", "its next hello is refused");
    assert_eq!(refused_as(&h, &later), Some(Refusal::Injected), "as injected, never asked");
}

/// `exe` updated to content `extra`, or made so.
fn update_or_copy(exe: &Path, extra: &[u8]) {
    if exe.exists() {
        update(exe, extra);
    } else {
        copy_as(exe.parent().unwrap(), "exponential", extra);
    }
}

/// #EDE-327 (route D): a dev build's Allow is for its content run by that
/// service of the user manager, never for its file: the same file
/// preloaded is refused as `injected` (piece B), started by hand is asked
/// again, and an Allow given to one of those is that process's alone.
#[test]
fn a_dev_builds_allow_is_its_service_s_alone() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let manager = in_unit(&h, DAEMON_UNIT);
    let dev = copy_as(&dir.path().join("bin"), "exponential", b"dev build");
    manager.serve(&dev);
    let first = run(&h, &asks, &dev, "", &[], Some((true, Duration::ZERO)));
    assert!(said(&first, "hello").starts_with("ok"));
    assert!(matches!(&first.asked.as_ref().unwrap().asking.key, Key::Unit(_, unit) if unit == DAEMON_UNIT));
    assert!(said(&run(&h, &asks, &dev, "", &[], None), "hello").starts_with("ok"), "its service's restart");
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let libc = maps.split_whitespace().find(|w| w.starts_with('/') && w.contains("/libc.so")).expect("this test maps a libc").to_string();
    for round in ["preloaded", "preloaded again"] {
        let run = run(&h, &asks, &dev, "", &[("LD_PRELOAD", libc.clone())], None);
        assert_eq!(said(&run, "hello"), "Unauthorized", "{round}");
        assert_eq!(refused_as(&h, &run), Some(ede_compositor::signed::Refusal::Injected), "{round}");
    }
    let _terminal = in_unit(&h, TERMINAL);
    for round in ["by hand", "by hand again"] {
        let run = run(&h, &asks, &dev, "", &[], Some((true, Duration::ZERO)));
        assert!(matches!(run.asked.unwrap().asking.key, Key::Process(pid, _) if pid == run.pid), "{round}");
    }
    let _scope = in_unit(&h, "evil.scope");
    assert!(run(&h, &asks, &dev, "", &[], Some((false, Duration::ZERO))).asked.is_some(), "another scope");
}

/// #EDE-327: root keeps the person's withdraw (`/var/lib/exponential-desktop/
/// screen/<uid>`, here a test's store the compositor watches). No record =
/// trusted, nobody asked; a record written by anyone ends what holds the
/// screen at once; withdrawn, the signed daemon is refused with no prompt
/// (Settings shows Off); the record gone, it is let in again. Settings only
/// reads it, from the shell's own connection.
#[test]
fn the_person_withdraws_it_and_trusts_it_again() {
    use ede_compositor::consent::Withdrawal;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let signer = signer();
    let releases = dir.path().join("cli-release");
    let manager = as_daemon(&h, &signer, &releases);
    let store = dir.path().join("screen");
    std::fs::create_dir(&store).unwrap();
    use std::os::unix::fs::PermissionsExt;
    // Its owner's alone, whatever the umask (a group-writable one is not trusted).
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Safety: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let record = ede_protocol::screen::record(&store, uid);
    let at = store.clone();
    h.with(move |ede| ede.keep_screen_withdrawal(Withdrawal::at(at, uid)));
    let cli = copy_as(&dir.path().join("bin"), "exponential", b"release 300");
    manager.serve(&cli);
    release(&releases, &signer, "0.14.300", &cli, None, None);
    // The daemon holds its connection; no record: it is in, nobody asked.
    let sock_dir = tempfile::tempdir().unwrap();
    let sock = sock_dir.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let mut child = spawn(asker(&cli).env(ROLE, "linger").env("EDE172_SOCKET", &sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::piped()).stderr(Stdio::null()));
    // #EDE-327 (review): the shell's own connection alone, not any root one.
    let not_the_shell = h.ipc().screen_permission();
    assert!(matches!(not_the_shell, Err(Error::Failed(ref f)) if f.code == ErrorCode::Forbidden), "{not_the_shell:?}");
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    let deadline = Instant::now() + Duration::from_secs(60);
    let held = loop {
        assert!(Instant::now() < deadline, "the daemon never held the screen");
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
        let now = h.ipc().screen_permission().unwrap();
        if !now.holders.is_empty() {
            break now;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(held.trusted);
    assert_eq!(held.holders.len(), 1);
    assert_eq!((held.holders[0].pid, held.holders[0].how, held.holders[0].version.as_deref()), (child.id(), ede_protocol::ScreenHow::SignedDaemon, Some("0.14.300")));
    assert!(asks.try_recv().is_err(), "nobody asked");
    // A withdraw from outside (the helper, here the test): the watch ends
    // the daemon's connection, nobody asks Settings.
    std::fs::write(&record, b"").unwrap();
    let out = {
        use std::io::Read;
        let mut out = String::new();
        child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        child.wait().unwrap();
        out
    };
    assert!(out.contains("@@ linger ") && !out.contains("@@ linger timeout"), "its connection ended: {out}");
    let withdrawn = h.ipc().screen_permission().unwrap();
    assert!(!withdrawn.trusted && withdrawn.holders.is_empty(), "{withdrawn:?}");
    assert!(asks.try_recv().is_err());
    // Withdrawn: refused, and nobody asked (twice: no back-off games).
    for round in ["withdrawn", "withdrawn again"] {
        let refused = run(&h, &asks, &cli, "", &[], None);
        assert!(!said(&refused, "hello").starts_with("ok"), "{round}: {:?}", refused.lines);
    }
    // Trusted again (the record removed): in at once, nobody asked.
    std::fs::remove_file(&record).unwrap();
    assert!(said(&run(&h, &asks, &cli, "", &[], None), "hello").starts_with("ok"));
    assert!(h.ipc().screen_permission().unwrap().trusted);
    // A new login reads the record; a store others may write counts as withdrawn.
    std::fs::write(&record, b"").unwrap();
    let mut gate = ede_compositor::consent::Gate::default();
    gate.keep_withdrawal(Withdrawal::at(store.clone(), uid));
    assert!(!gate.cli_trusted());
    std::fs::remove_file(&record).unwrap();
    gate.keep_withdrawal(Withdrawal::at(store.clone(), uid));
    assert!(gate.cli_trusted());
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o777)).unwrap();
    gate.keep_withdrawal(Withdrawal::at(store, uid));
    assert!(!gate.cli_trusted(), "an untrusted store fails closed");
    // No store at all (a nested or headless compositor): never withdrawn.
    gate.keep_withdrawal(Withdrawal::default());
    assert!(gate.cli_trusted());
}

/// #EDE-327 (the reviewer's report on 0.2.53): the person's Allow counts
/// when the prompt aborts after answering; the next process of its service
/// is not asked again.
#[test]
fn an_allow_counts_when_the_prompt_aborts_after_it() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    h.with(|ede| ede.ipc.consent.stand_in = None);
    let manager = in_unit(&h, DAEMON_UNIT);
    let out = dir.path().join("abort.out");
    let prompt = common::prompt::script(dir.path(), "allow-abort", &out);
    h.with(move |ede| ede.prompts.binary = Some(prompt));
    let dev = copy_as(&dir.path().join("bin"), "exponential", b"aborting prompt");
    manager.serve(&dev);
    let first = run(&h, &asks, &dev, "", &[], None);
    assert!(said(&first, "hello").starts_with("ok"), "the Allow before the abort: {:?}", first.lines);
    assert!(said(&run(&h, &asks, &dev, "", &[], None), "hello").starts_with("ok"), "remembered");
    let asked = common::prompt::lines(&out).iter().filter(|l| l.starts_with("mode ")).count();
    assert_eq!(asked, 1, "one prompt: {:?}", common::prompt::lines(&out));
}

/// #EDE-327 (the 0.2.53 user pass): an asker that goes while its question
/// is open takes the prompt with it; nothing is remembered the first time.
/// From the second (review), its content counts as refused: a program
/// cannot show the prompt again and again by leaving.
#[test]
fn a_prompt_whose_asker_went_closes() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    h.with(|ede| ede.ipc.consent.stand_in = None);
    let out = dir.path().join("hold.out");
    let prompt = common::prompt::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(prompt));
    let app = copy_as(&dir.path().join("bin"), "exponential", b"goes away");
    let sock = dir.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let drawn = || common::prompt::lines(&out).iter().filter(|l| *l == "drawn").count();
    for round in 1..=2 {
        let mut child = spawn(asker(&app).env(ROLE, "").env("EDE172_SOCKET", &sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::null()).stderr(Stdio::null()));
        let deadline = Instant::now() + Duration::from_secs(60);
        while drawn() < round {
            assert!(Instant::now() < deadline, "round {round}: the prompt never came: {:?}", common::prompt::lines(&out));
            if let Ok((stream, _)) = listener.accept() {
                h.with(move |ede| ede.ipc_insert(stream));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(h.with(|ede| !ede.prompts.open.is_empty()));
        child.kill().unwrap();
        child.wait().unwrap();
        while h.with(|ede| !ede.prompts.open.is_empty() || ede.ipc.consent.open.is_some()) {
            assert!(Instant::now() < deadline, "round {round}: the prompt stayed up after its asker went");
            std::thread::sleep(Duration::from_millis(50));
        }
        // A prompt that ended without a yes keeps the seat busy a moment.
        std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO + Duration::from_millis(500));
    }
    // Twice gone: the next asker of that content is refused, no prompt.
    let third = run(&h, &asks, &app, "", &[], None);
    assert_eq!(said(&third, "hello"), "Unauthorized", "{:?}", third.lines);
    assert_eq!(drawn(), 2, "no third prompt");
}

/// #EDE-327 (piece B): `Gate::holds` is the grants store's answer for
/// the CLI's genuine daemon, per permission, for its lifetime; the desktop
/// app holds nothing (M6); nothing examined holds nothing.
#[test]
fn holds_is_the_grants_stores_answer() {
    use ede_compositor::consent::{Examined, Gate, Permission};
    use ede_grants::{store::Entry, App, State};
    assert!(ede_compositor::consent::STORE_CLIENT);
    let mut gate = Gate::default();
    gate.grants.service = true;
    let all = [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead];
    for permission in all {
        assert!(!gate.holds(std::process::id(), 0, permission), "nothing examined holds nothing");
    }
    // This process, as the gate keys it: its start time (`stat` field 22).
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let start: u64 = stat.rsplit_once(')').unwrap().1.split_whitespace().nth(19).unwrap().parse().unwrap();
    let me = (std::process::id(), start);
    gate.checked(me.0, me.1, Examined::SignedDaemon(ede_compositor::signed::CLI_FLOOR), None, None);
    assert!(!gate.holds(me.0, me.1, Permission::ComputerUse), "never asked");
    let cli = App::cli("0123456789abcdef0123456789abcdef").unwrap();
    assert!(!gate.holds(me.0, me.1, Permission::ComputerUse), "M5: on no server, nothing");
    gate.stated(me.0, me.1, Ok(ede_compositor::grants::On { app: cli.clone(), host: "app.exponential.at".into(), email: None }));
    let entry = |permission, state| Entry { app: cli.clone(), permission, state, key: None, floor: None, host: None, email: None, at: 1 };
    gate.grants.entries(vec![entry(ede_grants::Permission::ComputerUse, State::Granted), entry(ede_grants::Permission::VoiceScreenRead, State::Denied)]);
    gate.grants.holds(Vec::new());
    assert!(gate.holds(me.0, me.1, Permission::ComputerUse));
    assert!(!gate.holds(me.0, me.1, Permission::VoiceScreenRead) && !gate.holds(me.0, me.1, Permission::ScreenMemoryRead), "per permission");
    // The reader (M5): the daemon signs in to another account without
    // a restart (`exec_self`: the same pid and start) and says hello
    // again: re-bound, the old account's grant does not cover it.
    let other = App::cli("fedcba9876543210fedcba9876543210").unwrap();
    gate.stated(me.0, me.1, Ok(ede_compositor::grants::On { app: other.clone(), host: "app.exponential.at".into(), email: None }));
    assert!(!gate.holds(me.0, me.1, Permission::ComputerUse), "another account: its own answer (none yet)");
    gate.unstated(me.0, me.1);
    assert!(!gate.holds(me.0, me.1, Permission::ComputerUse), "a hello that says nothing holds nothing");
    gate.stated(me.0, me.1, Ok(ede_compositor::grants::On { app: cli.clone(), host: "app.exponential.at".into(), email: None }));
    assert!(gate.holds(me.0, me.1, Permission::ComputerUse), "back on the allowed one");
    gate.grants.set(&cli, Permission::ComputerUse, State::Withdrawn);
    assert!(!gate.holds(me.0, me.1, Permission::ComputerUse), "withdrawn");
    gate.checked(me.0, me.1, Examined::SignedApp, None, None);
    for permission in all {
        assert!(!gate.holds(me.0, me.1, permission), "M6: the app holds no grant");
    }
}

/// #EDE-327 (36907e9e's VM rows): with root's developer builds on, an
/// unsigned build the person allowed holds computer use, through the
/// placeholder too; never the reads, never another process.
#[test]
fn an_allowed_developer_build_holds_computer_use() {
    use ede_compositor::consent::{Asking, Gate, Key, Permission, Principal};
    let mut gate = Gate::default();
    let me = (std::process::id(), 7);
    let asking = Asking { key: Key::Process(me.0, me.1), title: String::new(), body: String::new(), grants: Principal::ComputerUse, file: None, hash: None, unsigned: true, app: None };
    gate.answered(&asking, false, &[me], &[]);
    assert!(!gate.holds(me.0, me.1, Permission::ComputerUse), "a no holds nothing");
    gate.answered(&asking, true, &[me], &[]);
    assert!(gate.holds(me.0, me.1, Permission::ComputerUse));
    assert!(!gate.holds(me.0, me.1, Permission::ScreenMemoryRead) && !gate.holds(me.0, me.1, Permission::VoiceScreenRead));
    assert!(!gate.holds(me.0, me.1 + 1, Permission::ComputerUse), "not another process");
}

/// #EDE-327 (piece B): Settings' switch for an app's permission. On raises
/// the sealed consent, named by the host and account the app was asked
/// under; only the person's Allow there grants it, kept by the grants
/// service; a Don't allow is kept as denied. Off withdraws at once. Without a grants
/// service nothing is switched on.
#[test]
fn settings_switches_an_apps_permission_through_the_sealed_prompt() {
    use ede_compositor::consent::Permission;
    use ede_grants::{store::Entry, App, State};
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let cli = App::cli("0123456789abcdef0123456789abcdef").unwrap();
    let id = cli.as_str().to_string();
    let state = |h: &Harness, permission| {
        let cli = App::cli("0123456789abcdef0123456789abcdef").unwrap();
        h.with(move |ede| ede.ipc.consent.grants.state(&cli, permission))
    };
    let code = |r: Result<ede_protocol::SwitchAnswer, Error>| match r {
        Err(Error::Failed(f)) => Some(f.code),
        _ => None,
    };
    // The shell's own connection alone.
    assert_eq!(code(h.ipc().screen_permission_switch(&id, Permission::ComputerUse, false)), Some(ErrorCode::Forbidden));
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    // No grants service (a nested compositor): nothing to switch on.
    assert_eq!(code(h.ipc().screen_permission_switch(&id, Permission::ComputerUse, true)), Some(ErrorCode::Unavailable));
    let withdrawn = Entry { app: cli.clone(), permission: ede_grants::Permission::ComputerUse, state: State::Withdrawn, key: None, floor: None, host: Some("exp.example.org".into()), email: Some("p@example.org".into()), at: 1 };
    // The reader's 5: an app asked about without its host (a hand-made
    // entry) is not switched on: no prompt that names nobody.
    let nameless = App::cli("fedcba9876543210fedcba9876543210").unwrap();
    let unnamed = Entry { app: nameless.clone(), permission: ede_grants::Permission::ComputerUse, state: State::Withdrawn, key: None, floor: None, host: None, email: None, at: 1 };
    let service = service(&h, vec![withdrawn, unnamed], Vec::new());
    for (app, on) in [("exponential-cli:00000000000000000000000000000000", true), ("exponential-cli:00000000000000000000000000000000", false), (nameless.as_str(), true)] {
        assert_eq!(code(h.ipc().screen_permission_switch(app, Permission::ComputerUse, on)), Some(ErrorCode::Invalid), "{app} {on}: never asked about, or nameless");
    }
    assert!(asks.try_recv().is_err());
    h.with(move |ede| ede.ipc.consent.grants.entries(vec![Entry { app: cli.clone(), permission: ede_grants::Permission::ComputerUse, state: State::Withdrawn, key: None, floor: None, host: Some("exp.example.org".into()), email: Some("p@example.org".into()), at: 1 }]));
    let rows = h.ipc().screen_permission().unwrap().grants;
    assert_eq!((rows.len(), rows[0].state.as_str(), rows[0].host.as_deref(), rows[0].email.as_deref()), (1, "withdrawn", Some("exp.example.org"), Some("p@example.org")), "Settings' row");
    // On, answered no, then yes.
    for allowed in [false, true] {
        let mut shell = h.ipc();
        let switch = std::thread::spawn({
            let id = id.clone();
            move || shell.screen_permission_switch(&id, Permission::ComputerUse, true)
        });
        let ask = asks.recv_timeout(Duration::from_secs(10)).expect("the sealed consent");
        assert_eq!(ask.asking.title, "Allow Exponential, connected to exp.example.org, to use your screen?");
        assert!(ask.asking.body.starts_with("Signed in as p@example.org. "), "{}", ask.asking.body);
        ask.answer.send(allowed).unwrap();
        assert_eq!(switch.join().unwrap().unwrap().allowed, allowed);
        // The architect (the picture turn): Don't allow at the prompt a
        // Withdrawn row's switch raised is kept as the person's no.
        assert_eq!(state(&h, Permission::ComputerUse), Some(if allowed { State::Granted } else { State::Denied }), "allowed {allowed}");
    }
    // Another permission of the same app is its own question.
    assert_eq!(state(&h, Permission::VoiceScreenRead), None);
    // Off: at once, no prompt; answered once the service kept it.
    // #EDE-375 (i): with no holder at all (no app registered, no pair:
    // the app stuck or gone), the switch is the desktop's alone.
    assert_eq!(h.with(|ede| ede.holder_generation()), 0, "no holder paired");
    assert!(!h.ipc().screen_permission_switch(&id, Permission::ComputerUse, false).unwrap().allowed);
    assert_eq!(state(&h, Permission::ComputerUse), Some(State::Withdrawn));
    assert!(asks.try_recv().is_err(), "a switch off asks nothing");
    assert!(service.sent().iter().any(|op| op == "grant") && service.sent().iter().any(|op| op == "withdraw"));
    // The reader's 4: a withdraw the service did not keep is said, stays
    // in force here, and is sent again until kept.
    let mut on = h.ipc();
    let again = std::thread::spawn({
        let id = id.clone();
        move || on.screen_permission_switch(&id, Permission::ComputerUse, true)
    });
    asks.recv_timeout(Duration::from_secs(10)).expect("the sealed consent").answer.send(true).unwrap();
    assert!(again.join().unwrap().unwrap().allowed);
    service.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    let withdraws = |s: &Service| s.sent().iter().filter(|op| *op == "withdraw").count();
    let before = withdraws(&service);
    assert_eq!(code(h.ipc().screen_permission_switch(&id, Permission::ComputerUse, false)), Some(ErrorCode::Unavailable), "not kept: the shell is told");
    assert_eq!(state(&h, Permission::ComputerUse), Some(State::Withdrawn), "in force here all the same");
    let deadline = Instant::now() + Duration::from_secs(15);
    while withdraws(&service) < before + 2 {
        assert!(Instant::now() < deadline, "sent again: {:?}", service.sent());
        std::thread::sleep(Duration::from_millis(100));
    }
    // The architect: an Allow the service did not keep is not in force.
    let mut on = h.ipc();
    let refused = std::thread::spawn({
        let id = id.clone();
        move || on.screen_permission_switch(&id, Permission::ComputerUse, true)
    });
    asks.recv_timeout(Duration::from_secs(10)).expect("the sealed consent").answer.send(true).unwrap();
    assert_eq!(code(refused.join().unwrap()), Some(ErrorCode::Unavailable), "not kept: the shell is told");
    assert_eq!(state(&h, Permission::ComputerUse), Some(State::Withdrawn), "back to what it was");
    service.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    // A read the service answers with the old Granted brings it not back.
    h.with(|ede| ede.grants_refresh());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(state(&h, Permission::ComputerUse), Some(State::Withdrawn));
    assert_eq!(code(h.ipc().screen_permission_switch("evil", Permission::ComputerUse, false)), Some(ErrorCode::Invalid), "an app id only");
}

/// #EDE-327 (the reader's 6, M4): no op reaches a grant without the
/// person. Every op, from the shell's root connection, from a connection
/// holding computer use and from a plain one, with the person answering no
/// question (Escape): nothing that grants, denies or releases a Stop reaches the
/// grants service, and what the compositor keeps of the person's answers
/// and this login's Stops is as it was. (`logout` aside: it only ends the
/// compositor.)
#[test]
fn no_op_reaches_a_grant_without_the_person() {
    use ede_compositor::consent::Permission;
    use ede_grants::{holds::{Hold, Scope}, store::Entry, App, Root, State};
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let entry = |app: &str, state| Entry { app: App::new(app).unwrap(), permission: ede_grants::Permission::ComputerUse, state, key: None, floor: None, host: Some("exp.example.org".into()), email: None, at: 1 };
    let (granted, withdrawn, denied) = ("exponential-cli:11111111111111111111111111111111", "exponential-cli:22222222222222222222222222222222", "exponential-cli:33333333333333333333333333333333");
    let entries = vec![entry(granted, State::Granted), entry(withdrawn, State::Withdrawn), entry(denied, State::Denied)];
    let holds = vec![Hold { scope: Scope::Root(Root::new("chat-held").unwrap()), permission: ede_grants::Permission::ComputerUse, at: 1 }];
    let service = service(&h, entries, holds);
    // The person answers nothing (Escape at every question: a Don't allow
    // is the person's answer, kept as denied since the picture turn).
    let nobody = std::thread::spawn(move || {
        while let Ok(ask) = asks.recv_timeout(Duration::from_secs(30)) {
            drop(ask);
        }
    });
    let kept = |h: &Harness| h.with(|ede| ede.ipc.consent.grants.snapshot());
    let before = kept(&h);
    let plain = h.ipc();
    let cu = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    let shell = h.ipc();
    let window = ede_protocol::WindowId::new("w-none").unwrap();
    let mut ops = common::ops::requests(&window);
    for app in [granted, withdrawn, denied] {
        for permission in [ede_protocol::Permission::ComputerUse, ede_protocol::Permission::VoiceScreenRead] {
            ops.push(Request::ScreenPermissionSwitch { app: app.into(), permission, on: true });
        }
    }
    for mut client in [shell, cu, plain] {
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        for request in ops.iter().filter(|r| !matches!(r, Request::Logout)) {
            let _ = client.call(request.clone());
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    let sent = service.sent();
    assert!(!sent.iter().any(|op| matches!(op.as_str(), "grant" | "deny" | "release_hold")), "{sent:?}");
    assert_eq!(kept(&h), before, "the person's answers and this login's Stops as they were");
    drop(nobody);
    // The reader on #489: the same walk with the person answering no to
    // every question: a no is kept as `deny`, never becomes a grant and
    // never releases a Stop.
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let saying_no = std::thread::spawn(move || {
        while let Ok(ask) = asks.recv_timeout(Duration::from_secs(30)) {
            let _ = ask.answer.send(false);
        }
    });
    let plain = h.ipc();
    let cu = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    let shell = h.ipc();
    let before = service.sent().len();
    for mut client in [shell, cu, plain] {
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        for request in ops.iter().filter(|r| !matches!(r, Request::Logout)) {
            let _ = client.call(request.clone());
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    let sent: Vec<String> = service.sent().into_iter().skip(before).collect();
    assert!(!sent.iter().any(|op| matches!(op.as_str(), "grant" | "release_hold")), "a no is never a grant: {sent:?}");
    assert!(sent.iter().all(|op| matches!(op.as_str(), "deny" | "entries" | "holds")), "only the person's no is kept: {sent:?}");
    let held = h.with(|ede| ede.ipc.consent.grants.held(&Root::new("chat-held").unwrap(), Permission::ComputerUse));
    assert!(held, "the Stop holds");
    let _ = Permission::ComputerUse;
    drop(saying_no);
}

/// #EDE-327 (the reader on 50af4d9843): an "Allow again" the grants
/// service refused leaves the chat's Stop held here too (fail closed).
#[test]
fn a_release_the_service_refused_keeps_the_stop() {
    use ede_compositor::consent::Permission;
    let h = harness();
    let service = service(&h, Vec::new(), Vec::new());
    let held = |h: &Harness| h.with(|ede| ede.ipc.consent.grants.held(&ede_grants::Root::new("chat-r").unwrap(), Permission::ComputerUse));
    h.with(|ede| ede.screen_run_taken_back(&SessionId::new("chat-r").unwrap(), "the tray's Stop"));
    assert!(held(&h));
    service.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    h.with(|ede| ede.screen_allow_again("chat-r"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !service.sent().iter().any(|op| op == "release_hold") || !held(&h) {
        assert!(Instant::now() < deadline, "held again once refused: {:?}", service.sent());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// #EDE-327 (the reader's M2): a process waiting for the question that
/// ended before its turn is never asked about.
#[test]
fn an_asker_that_ended_is_not_asked_about() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let asks = gated(&h, dir.path().join("no-policy.toml"));
    let tool = copy_as(&dir.path().join("usr/bin"), "exp-desktop", b"m2");
    let sock = dir.path().join("ede.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let start = |sock: &Path| spawn(asker(&tool).env(ROLE, "").env("EDE172_SOCKET", sock).env("EDE172_TOKEN", root.as_str()).stdout(Stdio::null()).stderr(Stdio::null()));
    let serve = |h: &Harness| {
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
    };
    let mut first = start(&sock);
    let deadline = Instant::now() + Duration::from_secs(60);
    let open = loop {
        assert!(Instant::now() < deadline, "the first was never asked about");
        serve(&h);
        if let Ok(ask) = asks.try_recv() {
            break ask;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut second = start(&sock);
    while h.with(|ede| ede.ipc.consent.waiting.len()) < 2 {
        assert!(Instant::now() < deadline, "the second never waited");
        serve(&h);
        std::thread::sleep(Duration::from_millis(10));
    }
    second.kill().unwrap();
    second.wait().unwrap();
    open.answer.send(false).unwrap();
    let quiet = Instant::now() + Duration::from_secs(2);
    while Instant::now() < quiet {
        serve(&h);
        assert!(asks.try_recv().is_err(), "an ended process was asked about");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(h.with(|ede| ede.ipc.consent.waiting.len()), 0);
    let _ = first.kill();
    let _ = first.wait();
}

/// The reader: what a recheck takes as a written executable.
#[test]
fn an_executable_written_since_its_examination_is_told() {
    use ede_compositor::consent::ExeMeta;
    let was = ExeMeta { ctime: (10, 0), mtime: (5, 0), size: 100, nlink: 1 };
    assert!(!was.written_since(&was));
    assert!(was.written_since(&ExeMeta { size: 101, ..was }));
    assert!(was.written_since(&ExeMeta { mtime: (6, 0), ..was }));
    assert!(was.written_since(&ExeMeta { ctime: (11, 0), ..was }), "written with its times put back");
    assert!(!was.written_since(&ExeMeta { ctime: (11, 0), nlink: 0, ..was }), "an update renamed a new file over it");
    assert!(was.written_since(&ExeMeta { ctime: (11, 0), nlink: 2, ..was }), "the reader: a link of its own moves nlink at will");
}

/// #EDE-327 (the retake; the architect): while this desktop cannot read
/// the person's answers (the grants service refused it or never answered),
/// Settings is told so (`grants_read`: loading, unavailable, read), never an empty list before a read; an open
/// page hears of it and of the first read that comes in after.
#[test]
fn settings_is_told_when_the_answers_cannot_be_read() {
    use ede_grants::wire::{Reply, Request};
    let h = harness();
    let down = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let failing = down.clone();
    let answer = move |request: &Request| match request {
        _ if failing.load(std::sync::atomic::Ordering::SeqCst) => Err("the stand-in refuses this compositor".to_string()),
        Request::Entries {} => Ok(Reply { ok: true, error: None, holds: None, entries: Some(Vec::new()) }),
        Request::Holds {} => Ok(Reply { ok: true, error: None, holds: Some(Vec::new()), entries: None }),
        _ => Ok(Reply { ok: true, error: None, holds: None, entries: None }),
    };
    h.with(move |ede| {
        ede.ipc.consent.grants.service = true;
        ede.ipc.consent.service_stand_in = Some(std::sync::Arc::new(answer));
        ede.shell_stand_in = Some(std::process::id());
    });
    use ede_protocol::GrantsRead;
    let state = || h.ipc().screen_permission().unwrap().grants_read;
    let unavailable = || state() == GrantsRead::Unavailable;
    // Not asked yet (no seat, no active login): loading, never "read" (the
    // empty line only after a real read).
    assert_eq!(state(), GrantsRead::Loading, "not before anything was asked");
    let mut settings = h.ipc();
    settings.subscribe().unwrap();
    settings.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let _ = common::space::events_until_mark(&h, &mut settings, "before-the-read");
    h.with(|ede| ede.grants_activated(true, true));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !unavailable() {
        assert!(Instant::now() < deadline, "a refused read never made it unavailable");
        std::thread::sleep(Duration::from_millis(20));
    }
    let heard = common::space::events_until_mark(&h, &mut settings, "after-the-refusal");
    assert!(heard.iter().any(|k| k == "permissions_changed"), "{heard:?}");
    // The service answers again: the retry reads it, Settings is told.
    down.store(false, std::sync::atomic::Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(20);
    while unavailable() {
        assert!(Instant::now() < deadline, "the retry never read the answers");
        std::thread::sleep(Duration::from_millis(50));
    }
    let heard = common::space::events_until_mark(&h, &mut settings, "after-the-read");
    assert!(heard.iter().any(|k| k == "permissions_changed"), "{heard:?}");
    assert_eq!(state(), GrantsRead::Read);
    // Read once, it stays readable: a later failed refresh keeps the rows.
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    h.with(|ede| ede.grants_refresh());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(state(), GrantsRead::Read, "the answers kept here stand");
}
