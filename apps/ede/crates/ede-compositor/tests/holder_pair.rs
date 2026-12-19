//! #EDE-375 (i), headless: the compositor brokers the holder pair. The app
//! it started registers on the channel it was started with (once, only
//! there, only under Yama >= 1); the shell's supervisor opens this start's
//! shell channel, and only that channel pairs; the app gets its end as
//! `holder.peer`, the shell its own in the reply; a second pair is a new
//! generation and the app keeps only the newest.
//!
//! The helpers are this test binary started again (`HOLDER_ROLE`).

use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};

use ede_compositor::{
    backend::headless::Harness,
    helpers::{Channel, Spec, APP, SHELL},
    Config,
};
use ede_protocol::{events, Capability, Client, Error, ErrorCode};

const ROLE: &str = "HOLDER_ROLE";
const OUT: &str = "HOLDER_OUT";

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(1280, 800)])
}

fn spec(name: &str, role: &str, out: &Path, channel: Channel) -> Spec {
    let argv = [std::env::current_exe().unwrap().to_string_lossy().into_owned(), "--exact".into(), format!("role_{role}"), "--ignored".into(), "--nocapture".into(), "--test-threads=1".into()].into();
    Spec { name: name.into(), argv, channel: Some(channel), wayland: None, env: vec![(ROLE.into(), role.into()), (OUT.into(), out.to_string_lossy().into_owned())] }
}

fn report(out: &Path, what: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let text = std::fs::read_to_string(out).unwrap_or_default();
        if text.lines().any(|l| l.starts_with(what)) {
            return text;
        }
        assert!(Instant::now() < deadline, "the helper never said {what:?}; it said {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn say(line: &str) {
    let out = std::env::var_os(OUT).expect("where to report");
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(out).unwrap();
    file.write_all(format!("{line}\n").as_bytes()).unwrap();
}

fn stay() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn outcome<T>(r: Result<T, Error>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(Error::Failed(f)) => format!("{:?}", f.code),
        Err(e) => e.to_string(),
    }
}

fn app_channel() -> Channel {
    Channel::Child { session: APP.into(), capabilities: vec![] }
}

/// The shell and the app are paired over the compositor's pair, twice;
/// the app keeps the newest; nothing else registers or pairs.
#[test]
fn the_shell_and_the_app_are_paired_by_the_compositor_and_nothing_else_is() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let (app_out, shell_out) = (dir.path().join("app"), dir.path().join("shell"));
    let (app, shell) = (spec(APP, "app", &app_out, app_channel()), spec(SHELL, "shell", &shell_out, Channel::Root));
    h.with(move |ede| {
        ede.set_ptrace_scope(1);
        ede.helpers.base_env = Some(std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect());
        ede.start_helpers_with(vec![shell, app]);
    });
    let shell_said = report(&shell_out, "done");
    let app_said = report(&app_out, "peer 2");
    assert!(app_said.contains("sibling-register Forbidden\n"), "a channel opened from the app's registered: {app_said}");
    assert!(app_said.contains("register ok\n"), "{app_said}");
    assert!(app_said.contains("register-again Conflict\n"), "a second registration while one lives: {app_said}");
    assert!(app_said.contains("pair-on-app Forbidden\n"), "the app's channel paired: {app_said}");
    assert!(shell_said.contains("supervisor-pair Forbidden\n"), "the supervisor's own (root) channel paired: {shell_said}");
    assert!(shell_said.contains("sibling-pair Forbidden\n"), "a channel opened from the shell's paired: {shell_said}");
    assert!(shell_said.contains("shell-register Forbidden\n"), "the shell registered as the holder: {shell_said}");
    assert!(shell_said.contains("paired 1 ok1\n"), "{shell_said}");
    assert!(shell_said.contains("paired 2 ok2\n"), "{shell_said}");
    assert!(shell_said.contains("first eof\n"), "the app kept an older pair: {shell_said}");
    // Root and a minted grant: neither registers nor pairs.
    let mut root = h.root_channel();
    assert_eq!(outcome(root.holder_register()), "Forbidden");
    assert_eq!(outcome(root.holder_pair()), "Forbidden");
    let token = root.mint(ede_protocol::SessionId::new("x").unwrap(), vec![Capability::Ui], None).unwrap().token;
    let mut minted = h.ipc_with(token).unwrap();
    assert_eq!(outcome(minted.holder_register()), "Forbidden");
    assert_eq!(outcome(minted.holder_pair()), "Forbidden");
    assert_eq!(h.with(|ede| ede.holder_generation()), 2, "only the shell's two pairs");
    // Yama lowered after the registration: the next pair is refused and
    // the registration ends.
    h.with(|ede| ede.set_ptrace_scope(0));
    std::fs::write(format!("{}.go", shell_out.display()), b"").unwrap();
    let shell_said = report(&shell_out, "after-yama");
    assert!(shell_said.contains("after-yama Unavailable\n"), "{shell_said}");
    assert_eq!(h.with(|ede| ede.holder_generation()), 2, "no pair under Yama 0");
}

/// Under Yama 0 any program of the person's may attach to the app: it
/// registers no holder, and the shell's pair names that cause.
#[test]
fn under_yama_0_the_app_registers_no_holder() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let (app_out, shell_out) = (dir.path().join("app"), dir.path().join("shell"));
    let (app, shell) = (spec(APP, "app", &app_out, app_channel()), spec(SHELL, "shell_yama", &shell_out, Channel::Root));
    h.with(move |ede| {
        ede.set_ptrace_scope(0);
        ede.helpers.base_env = Some(std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect());
        ede.start_helpers_with(vec![app, shell]);
    });
    let said = report(&app_out, "register ");
    assert!(said.contains("register Forbidden\n"), "{said}");
    let said = report(&shell_out, "pair ");
    assert!(said.contains("pair Unavailable\n"), "{said}");
}

#[test]
#[ignore = "#EDE-375: a role of the holder pair tests"]
fn role_app() {
    if std::env::var(ROLE).as_deref() != Ok("app") {
        return;
    }
    let mut channel = Client::inherited().expect("a channel at fd 3").expect("hello over it");
    ede_protocol::process::refuse_ptrace().unwrap();
    let held = channel.hello.capabilities.clone();
    let (mut sibling, _) = channel.open_channel(None, held, None).expect("a channel opened from the app's");
    say(&format!("sibling-register {}", outcome(sibling.holder_register())));
    let registered = outcome(channel.holder_register());
    say(&format!("register {registered}"));
    if registered != "ok" {
        stay();
    }
    say(&format!("register-again {}", outcome(channel.holder_register())));
    say(&format!("pair-on-app {}", outcome(channel.holder_pair())));
    let mut newest: Option<UnixStream> = None;
    loop {
        let event = channel.next_event().expect("an event");
        if event.kind != events::HOLDER_PEER {
            continue;
        }
        let generation = event.data["generation"].as_u64().unwrap();
        let mut end = UnixStream::from(channel.take_fd().expect("the app's end"));
        // Only the newest: the older end closes here.
        drop(newest.take());
        let mut hi = [0u8; 2];
        end.read_exact(&mut hi).unwrap();
        end.write_all(format!("ok{generation}").as_bytes()).unwrap();
        newest.replace(end);
        say(&format!("peer {generation}"));
    }
}

#[test]
#[ignore = "#EDE-375: a role of the holder pair tests"]
fn role_shell() {
    if std::env::var(ROLE).as_deref() != Ok("shell") {
        return;
    }
    let mut supervisor = Client::inherited().expect("a channel at fd 3").expect("hello over it");
    say(&format!("supervisor-pair {}", outcome(supervisor.holder_pair())));
    let held = supervisor.hello.capabilities.clone();
    let (mut shell, _) = supervisor.open_channel(None, held.clone(), None).expect("this start's shell channel");
    let (mut sibling, _) = shell.open_channel(None, held, None).expect("a channel opened from the shell's");
    say(&format!("sibling-pair {}", outcome(sibling.holder_pair())));
    say(&format!("shell-register {}", outcome(shell.holder_register())));
    let pair = |shell: &mut Client| loop {
        match shell.holder_pair() {
            Ok(pair) => return pair,
            Err(Error::Failed(f)) if f.code == ErrorCode::NotFound || f.code == ErrorCode::Conflict => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => panic!("{e}"),
        }
    };
    let mut ends = Vec::new();
    for _ in 0..2 {
        let (fd, generation) = pair(&mut shell);
        let mut end = UnixStream::from(fd);
        end.write_all(b"hi").unwrap();
        let mut ok = [0u8; 3];
        end.read_exact(&mut ok).unwrap();
        say(&format!("paired {generation} {}", String::from_utf8_lossy(&ok)));
        ends.push(end);
        std::thread::sleep(PAIR_GAP);
    }
    ends[0].set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut byte = [0u8; 1];
    say(&format!("first {}", if matches!(ends[0].read(&mut byte), Ok(0)) { "eof" } else { "open" }));
    say("done");
    // The test lowers Yama, then says go: the registration ends at the next pair.
    let go = format!("{}.go", std::env::var(OUT).unwrap());
    while !Path::new(&go).exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(PAIR_GAP);
    say(&format!("after-yama {}", outcome(shell.holder_pair().map(|_| ()))));
    stay();
}

/// Past the compositor's rate limit.
const PAIR_GAP: Duration = Duration::from_millis(700);

#[test]
#[ignore = "#EDE-375: a role of the holder pair tests"]
fn role_shell_yama() {
    if std::env::var(ROLE).as_deref() != Ok("shell_yama") {
        return;
    }
    let mut supervisor = Client::inherited().expect("a channel at fd 3").expect("hello over it");
    let held = supervisor.hello.capabilities.clone();
    let (mut shell, _) = supervisor.open_channel(None, held, None).expect("this start's shell channel");
    // After the app's refused registration.
    std::thread::sleep(Duration::from_millis(500));
    say(&format!("pair {}", outcome(shell.holder_pair())));
    stay();
}
