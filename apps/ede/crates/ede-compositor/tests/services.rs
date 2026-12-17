//! #EDE-172 (P13), headless: the services daemon behind the compositor
//! (`[session] helpers = "compositor"`). The compositor starts it with its
//! intake at fd 3 and hands it a connection for each `open_services` a
//! grant asks for, with exactly the capabilities asked, never more than the
//! grant holds; a daemon started again gets a new intake; without a daemon
//! of its own the compositor has none to hand over (its unit serves the
//! socket).
//!
//! The daemon is this test binary started again (`EDE172_SERVICES_ROLE`).

use std::{
    io::Write,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ede_compositor::{
    backend::headless::Harness,
    helpers::{Channel, Spec},
    Config,
};
use ede_protocol::{read_frame, write_frame, Capability, Error, ErrorCode, SessionId};

const ROLE: &str = "EDE172_SERVICES_ROLE";
const OUT: &str = "EDE172_SERVICES_OUT";

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

/// The daemon stand-in as the compositor's helper.
fn daemon(out: &Path) -> Spec {
    let argv = [std::env::current_exe().unwrap().to_string_lossy().into_owned(), "--exact".into(), "role_daemon".into(), "--ignored".into(), "--nocapture".into(), "--test-threads=1".into()].into();
    Spec { name: "test-services".into(), argv, channel: Some(Channel::Intake), wayland: None, env: vec![(ROLE.into(), "daemon".into()), (OUT.into(), out.to_string_lossy().into_owned())] }
}

/// The lines the stand-in wrote to `out`, once `count` of them contain `what`.
fn report(out: &Path, what: &str, count: usize) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = std::fs::read_to_string(out).unwrap_or_default();
        if text.lines().filter(|l| l.contains(what)).count() >= count {
            return text;
        }
        assert!(Instant::now() < deadline, "the daemon never said {what:?} {count} times; it said {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The asker's end answers as the daemon's end of the same connection.
fn served(fd: OwnedFd) -> String {
    let mut stream = UnixStream::from(fd);
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    String::from_utf8(read_frame(&mut stream).expect("the daemon answers on the handed connection")).unwrap()
}

fn code(result: Result<OwnedFd, Error>) -> ErrorCode {
    match result {
        Err(Error::Failed(f)) => f.code,
        Ok(_) => panic!("handed over"),
        Err(e) => panic!("{e}"),
    }
}

/// The shell's root channel gets a connection holding what it asked; a
/// child holding `ui` gets one with `ui` and is refused `system`; what the
/// daemon got with each is what was asked.
#[test]
fn the_intake_carries_the_capabilities_of_the_grant_that_asked() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("report");
    let spec = daemon(&out);
    let env: Vec<_> = std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect();
    h.with(move |ede| {
        ede.helpers.base_env = Some(env);
        ede.start_helpers_with(vec![spec]);
    });
    report(&out, "intake", 1);
    assert!(h.with(|ede| ede.services.running()));

    let mut root = h.root_channel();
    assert_eq!(served(root.open_services(vec![Capability::Ui, Capability::System]).unwrap()), "served 1");
    let said = report(&out, "handed", 1);
    let shell_session = root.hello.session_id.as_str().to_string();
    assert!(said.contains(&format!("handed {shell_session} [\"ui\",\"system\"]")), "{said}");

    let (mut apps, _) = root.open_channel(Some(SessionId::new("apps").unwrap()), vec![Capability::Ui], None).unwrap();
    assert_eq!(code(apps.open_services(vec![Capability::System])), ErrorCode::Forbidden, "no more than the grant holds");
    assert_eq!(code(apps.open_services(vec![Capability::Ui, Capability::Capture])), ErrorCode::Forbidden);
    assert_eq!(served(apps.open_services(vec![Capability::Ui]).unwrap()), "served 2");
    let said = report(&out, "handed", 2);
    assert!(said.contains("handed apps [\"ui\"]"), "{said}");
    assert_eq!(said.lines().filter(|l| l.contains("handed")).count(), 2, "a refused ask reached the daemon: {said}");
}

/// A daemon that ends is started again with a new intake, and connections
/// are handed to the new one.
#[test]
fn a_daemon_started_again_gets_a_new_intake() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("report");
    let spec = daemon(&out);
    let env: Vec<_> = std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect();
    h.with(move |ede| {
        ede.helpers.base_env = Some(env);
        ede.start_helpers_with(vec![spec]);
    });
    report(&out, "intake", 1);
    let first = h.with(|ede| ede.helpers.pid("test-services")).expect("the daemon runs");
    // Safety: ending the test's own child.
    unsafe { libc::kill(first as libc::pid_t, libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        h.with(|ede| ede.helpers_tick());
        if h.with(|ede| ede.helpers.pid("test-services")).is_some_and(|pid| pid != first) {
            break;
        }
        assert!(Instant::now() < deadline, "the daemon was not started again");
        std::thread::sleep(Duration::from_millis(50));
    }
    report(&out, "intake", 2);
    let mut root = h.root_channel();
    assert_eq!(served(root.open_services(vec![Capability::Ui]).unwrap()), "served 1", "the new daemon took it");
}

/// Without a daemon of its own (the units run it) the compositor hands
/// over nothing.
#[test]
fn without_its_daemon_the_compositor_hands_over_nothing() {
    let h = harness();
    let mut root = h.root_channel();
    assert_eq!(code(root.open_services(vec![Capability::Ui])), ErrorCode::Unavailable);
}

/// The stand-in: take the intake at fd 3, say so, then for each connection
/// say what came with it and answer on it.
#[test]
#[ignore = "#EDE-172: a role of the services tests"]
fn role_daemon() {
    if std::env::var(ROLE).as_deref() != Ok("daemon") {
        return;
    }
    let out = PathBuf::from(std::env::var_os(OUT).unwrap());
    let say = |line: &str| {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap();
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    };
    let fd: i32 = std::env::var(ede_protocol::CONTROL_FD_ENV).unwrap().parse().unwrap();
    // Safety: the compositor handed this descriptor to this process for this use.
    let intake = unsafe { OwnedFd::from_raw_fd(fd) };
    say(&format!("intake at {fd}"));
    let mut kept = Vec::new();
    let mut n = 0;
    while let Some((handed, connection)) = ede_protocol::intake::receive(&intake).unwrap() {
        n += 1;
        say(&format!("handed {} {} person={}", handed.session_id.as_str(), serde_json::to_string(&handed.capabilities).unwrap(), handed.person));
        let mut stream = UnixStream::from(connection);
        write_frame(&mut stream, format!("served {n}").as_bytes()).unwrap();
        kept.push(stream);
    }
    say("intake closed");
}

// ---- #EDE-316: the secrets helper and its link -----------------------------

/// A stand-in for helper `name` (the secrets helper or the services daemon)
/// that reports what comes on its link intake.
fn linked(name: &str, channel: Channel, out: &Path) -> Spec {
    let argv = [std::env::current_exe().unwrap().to_string_lossy().into_owned(), "--exact".into(), "role_linked".into(), "--ignored".into(), "--nocapture".into(), "--test-threads=1".into()].into();
    Spec { name: name.into(), argv, channel: Some(channel), wayland: None, env: vec![(ROLE.into(), name.into()), (OUT.into(), out.to_string_lossy().into_owned())] }
}

/// With the secrets helper among its helpers, the compositor gives it a
/// control channel of its own (a bound child grant) and links it to the
/// services daemon: each end comes over the side's link intake, made by
/// the compositor (their parent), and they hear each other. The daemon
/// started again gets a new link, and so does the secrets helper; without
/// the secrets helper the daemon gets no link intake at all.
#[test]
fn the_secrets_helper_and_the_services_daemon_are_linked_by_the_compositor() {
    use ede_compositor::services::{SECRETS, SERVICES};
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("report");
    let specs = vec![linked(SECRETS, Channel::Child { session: SECRETS.into(), capabilities: vec![] }, &out), linked(SERVICES, Channel::Intake, &out)];
    let env: Vec<_> = std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect();
    h.with(move |ede| {
        ede.helpers.base_env = Some(env);
        ede.start_helpers_with(specs);
    });
    let said = report(&out, "heard", 2);
    assert!(said.contains(&format!("{SECRETS} control at 3")), "{said}");
    // Its environment is the allow list, the folders the compositor
    // resolved and the descriptors' names; nothing else of the test's.
    let env = said.lines().find(|l| l.starts_with(&format!("{SECRETS} env "))).unwrap();
    for key in env.trim_start_matches(&format!("{SECRETS} env ")).split(',') {
        assert!(ede_compositor::helpers::SECRETS_ENV.contains(&key) || key.starts_with("EDE_") || key == ede_protocol::process::HELPERS_ENV, "{key} reached the secrets helper: {env}");
    }
    assert!(said.lines().any(|l| l.starts_with(&format!("{SERVICES} env ")) && l.contains("PATH")), "the services daemon keeps its pinned environment");
    assert!(said.contains(&format!("{SECRETS} link from the parent")), "{said}");
    assert!(said.contains(&format!("{SERVICES} link from the parent")), "{said}");
    assert!(said.contains(&format!("{SECRETS} heard {SERVICES}")), "{said}");
    assert!(said.contains(&format!("{SERVICES} heard {SECRETS}")), "{said}");

    let first = h.with(|ede| ede.helpers.pid(SERVICES)).expect("the daemon runs");
    // Safety: ending the test's own child.
    unsafe { libc::kill(first as libc::pid_t, libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        h.with(|ede| ede.helpers_tick());
        if h.with(|ede| ede.helpers.pid(SERVICES)).is_some_and(|pid| pid != first) {
            break;
        }
        assert!(Instant::now() < deadline, "the daemon was not started again");
        std::thread::sleep(Duration::from_millis(50));
    }
    let said = report(&out, &format!("{SECRETS} heard {SERVICES}"), 2);
    report(&out, &format!("{SERVICES} heard {SECRETS}"), 2);
    assert!(!said.contains("not the parent"), "{said}");
}

/// Without the secrets helper the services daemon has no link intake.
#[test]
fn without_the_secrets_helper_the_daemon_has_no_link() {
    use ede_compositor::services::SERVICES;
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("report");
    let specs = vec![linked(SERVICES, Channel::Intake, &out)];
    let env: Vec<_> = std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect();
    h.with(move |ede| {
        ede.helpers.base_env = Some(env);
        ede.start_helpers_with(specs);
    });
    let said = report(&out, "no link", 1);
    assert!(said.contains(&format!("{SERVICES} no link")), "{said}");
}

/// The session's list: the secrets helper only when `[secrets] enabled`,
/// and then before the services daemon (which is how the daemon gets its
/// link intake), with a channel of its own holding no capability.
#[test]
fn the_secrets_helper_starts_only_when_enabled() {
    use ede_compositor::services::{SECRETS, SERVICES};
    let names = |on| ede_compositor::helpers::session_specs(on).into_iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(!names(false).iter().any(|n| n == SECRETS));
    let on = names(true);
    let (secrets, services) = (on.iter().position(|n| n == SECRETS).unwrap(), on.iter().position(|n| n == SERVICES).unwrap());
    assert!(secrets < services, "{on:?}");
    let spec = ede_compositor::helpers::session_specs(true).into_iter().find(|s| s.name == SECRETS).unwrap();
    assert_eq!(spec.channel, Some(Channel::Child { session: SECRETS.into(), capabilities: vec![] }));
    assert_eq!(spec.argv[1], "serve");
    assert!(!Config::default().secrets.enabled, "off by default");
    assert!(Config::parse("[secrets]\nenabled = true\n").unwrap().secrets.enabled);
}

/// The stand-in of the linked helpers: its control channel (the secrets
/// helper's), then each link: who made it, and what the other side says.
#[test]
#[ignore = "#EDE-316: a role of the services tests"]
fn role_linked() {
    let Ok(name) = std::env::var(ROLE) else { return };
    if !name.starts_with("exponential-") {
        return;
    }
    let out = PathBuf::from(std::env::var_os(OUT).unwrap());
    let say = |line: &str| {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap();
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    };
    if let Ok(fd) = std::env::var(ede_protocol::CONTROL_FD_ENV) {
        say(&format!("{name} control at {fd}"));
    }
    // #EDE-316: what of the environment reached it.
    let mut keys: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).filter(|k| !k.starts_with("EDE172_")).collect();
    keys.sort();
    say(&format!("{name} env {}", keys.join(",")));
    let Ok(fd) = std::env::var(ede_compositor::services::LINK_FD_ENV) else {
        say(&format!("{name} no link"));
        // Keep running as a helper does.
        std::thread::sleep(Duration::from_secs(60));
        return;
    };
    let fd: i32 = fd.parse().unwrap();
    // Safety: the compositor handed this descriptor to this process for this use.
    let intake = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut kept = Vec::new();
    while let Some((_, link)) = ede_protocol::intake::receive(&intake).unwrap() {
        let mut stream = UnixStream::from(link);
        let cred = peer_pid(&stream);
        let parent = std::os::unix::process::parent_id() as i32;
        say(&format!("{name} link from {}", if cred == parent { "the parent".to_string() } else { format!("{cred}, not the parent") }));
        write_frame(&mut stream, name.as_bytes()).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        if let Ok(frame) = read_frame(&mut stream) {
            say(&format!("{name} heard {}", String::from_utf8_lossy(&frame)));
        }
        kept.push(stream);
    }
}

fn peer_pid(stream: &UnixStream) -> i32 {
    use std::os::fd::AsRawFd;
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // Safety: getsockopt into a ucred of the size given.
    unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    cred.pid
}

// ---- #EDE-316: the person is the shell the compositor started -------------

/// The shell stand-in as the compositor's helper: root's channel, as the
/// supervisor gets it.
fn shell(out: &Path) -> Spec {
    let argv = [std::env::current_exe().unwrap().to_string_lossy().into_owned(), "--exact".into(), "role_shell".into(), "--ignored".into(), "--nocapture".into(), "--test-threads=1".into()].into();
    Spec { name: ede_compositor::helpers::SHELL.into(), argv, channel: Some(Channel::Root), wayland: None, env: vec![(ROLE.into(), "shell".into()), (OUT.into(), out.to_string_lossy().into_owned())] }
}

/// Only the shell the compositor started is the person: its helper channel
/// and the channel it opens on its own grant get connections marked so. A
/// root channel the compositor did not start a helper with (what a
/// consented `exponential-ctl` or a `control.toml` binary holds: the root
/// session, every capability) gets an unmarked one, and so does a named
/// child of the shell's grant.
#[test]
fn only_the_shell_the_compositor_started_is_the_person() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let (daemon_out, shell_out) = (dir.path().join("daemon"), dir.path().join("shell"));
    let specs = vec![daemon(&daemon_out), shell(&shell_out)];
    let env: Vec<_> = std::env::vars_os().filter(|(k, _)| k != "LD_PRELOAD").collect();
    h.with(move |ede| {
        ede.helpers.base_env = Some(env);
        ede.start_helpers_with(specs);
    });
    report(&shell_out, "done", 1);
    let said = report(&daemon_out, "handed", 3);
    assert_eq!(said.lines().filter(|l| l.contains("person=true")).count(), 2, "the supervisor's channel and the shell's: {said}");
    assert!(said.lines().any(|l| l.contains("handed apps") && l.contains("person=false")), "a named child of the shell's grant is not the person: {said}");

    // A root channel of its own (ctl-like): root's session, not the person.
    let mut root = h.root_channel();
    assert_eq!(served(root.open_services(vec![Capability::Ui, Capability::System]).unwrap()), "served 4");
    let said = report(&daemon_out, "handed", 4);
    let last = said.lines().filter(|l| l.contains("handed")).last().unwrap();
    assert!(last.ends_with("person=false"), "{said}");
    // A channel it opens on its own root grant is not the shell's either.
    let (channel, _) = root.open_channel_fd(None, root.hello.capabilities.clone(), None).unwrap();
    let mut opened = ede_protocol::Client::from_fd(channel).unwrap();
    assert_eq!(served(opened.open_services(vec![Capability::Ui]).unwrap()), "served 5");
    let said = report(&daemon_out, "handed", 5);
    assert!(said.lines().filter(|l| l.contains("handed")).last().unwrap().ends_with("person=false"), "{said}");
    // And no connection but a helper's own channel learns which helper it is.
    assert!(matches!(root.call(ede_protocol::Request::HelperHello), Err(Error::Failed(f)) if f.code == ErrorCode::Forbidden));
}

/// The shell stand-in: services on its helper channel, on a channel it
/// opens on that grant (the shell's), and on a named child (not the shell).
#[test]
#[ignore = "#EDE-316: a role of the services tests"]
fn role_shell() {
    if std::env::var(ROLE).as_deref() != Ok("shell") {
        return;
    }
    let out = PathBuf::from(std::env::var_os(OUT).unwrap());
    let say = |line: &str| {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap();
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    };
    let mut supervisor = ede_protocol::Client::inherited().expect("a channel").unwrap();
    let held = supervisor.hello.capabilities.clone();
    let (helper, pid) = supervisor.helper_hello().unwrap();
    say(&format!("helper {helper} {}", pid == std::process::id()));
    let _ = served(supervisor.open_services(vec![Capability::Ui]).unwrap());
    let (channel, _) = supervisor.open_channel_fd(None, held, None).unwrap();
    let mut shell = ede_protocol::Client::from_fd(channel).unwrap();
    let _ = served(shell.open_services(vec![Capability::Ui, Capability::System]).unwrap());
    let (apps, _) = shell.open_channel_fd(Some(SessionId::new("apps").unwrap()), vec![Capability::Ui], None).unwrap();
    let mut apps = ede_protocol::Client::from_fd(apps).unwrap();
    let _ = served(apps.open_services(vec![Capability::Ui]).unwrap());
    say("done");
    std::thread::sleep(Duration::from_secs(30));
}

/// #EDE-316: the secrets helper's environment, from the compositor's: the
/// allow list (absolute folders only), the state folder it resolved, and
/// the config file it read; never a loader variable or a log filter.
#[test]
fn the_secrets_helper_gets_an_allow_list() {
    use ede_compositor::helpers::{secrets_env, SECRETS_CONFIG_ENV, SECRETS_STATE_ENV};
    let base: Vec<(std::ffi::OsString, std::ffi::OsString)> = [("HOME", "/home/p"), ("XDG_STATE_HOME", "relative/state"), ("XDG_CONFIG_HOME", "/home/p/.config"), ("LD_PRELOAD", "/tmp/x.so"), ("RUST_LOG", "trace"), ("PATH", "/home/p/bin:/usr/bin"), ("XDG_RUNTIME_DIR", "run")].iter().map(|(k, v)| (k.into(), v.into())).collect();
    let env: std::collections::BTreeMap<String, String> = secrets_env(&base, Some(Path::new("/home/p/.config/exponential-desktop/compositor.toml"))).into_iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    assert_eq!(env.get(SECRETS_STATE_ENV).map(String::as_str), Some("/home/p/.local/state/exponential-desktop/secrets"), "a relative XDG_STATE_HOME is not followed");
    assert_eq!(env.get(SECRETS_CONFIG_ENV).map(String::as_str), Some("/home/p/.config/exponential-desktop/compositor.toml"));
    assert_eq!(env.keys().cloned().collect::<Vec<_>>(), ["EDE_SECRETS_CONFIG", "EDE_SECRETS_STATE_DIR", "HOME", "XDG_CONFIG_HOME"], "{env:?}");
}
