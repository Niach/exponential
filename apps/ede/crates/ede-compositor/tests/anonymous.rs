//! #EDE-172 (P2), the anonymous level: a hello without a token on a socket
//! connection holds no grant. It reads the outputs (and whether a space is
//! ready), and every other op is refused; it never becomes more on the same
//! connection. `space_of_process` takes any grant.

mod common;

use std::{os::unix::net::UnixStream, time::Duration};

use common::{ops::requests, Session};
use ede_compositor::{backend::headless::Harness, Config};
use ede_protocol::{Capability, CaptureTarget, Client, Error, ErrorCode, Request, SessionId, PROTOCOL_VERSION};

const BLUE: u32 = 0xff00_00ff;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

fn anonymous(h: &Harness) -> Client {
    let (ours, theirs) = UnixStream::pair().unwrap();
    h.with(move |ede| ede.ipc_insert(theirs));
    Client::from_fd(ours.into()).expect("an anonymous hello")
}

fn code<T>(reply: Result<T, Error>) -> ErrorCode {
    match reply {
        Err(Error::Failed(f)) => f.code,
        Err(other) => panic!("expected a refusal, got {other:?}"),
        Ok(_) => panic!("expected a refusal, it went through"),
    }
}

/// What the person's desk is, as the compositor holds it.
fn person(h: &Harness) -> String {
    let windows = h.ipc().windows().unwrap();
    let state = h.with(|ede| {
        let pointer = ede.desk.seat.get_pointer().unwrap().current_location();
        let keys = ede.desk.seat.get_keyboard().unwrap().pressed_keys().len();
        (pointer, keys, ede.desk.clipboard.serial, ede.person_input_held(), ede.is_locked(), ede.shell_listening(), ede.ipc.grants.len(), ede.active_workspace())
    });
    format!("{windows:?} {state:?}")
}

/// The table: outside the allowlist every op is `forbidden`, and none of
/// them moves the person's desk; the outputs come back.
#[test]
fn an_anonymous_connection_asks_only_the_allowlist() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, BLUE);
    let window = h.ipc().windows().unwrap()[0].id.clone();
    let mut anonymous = anonymous(&h);
    assert!(anonymous.hello.capabilities.is_empty() && anonymous.grant().is_none(), "{:?}", anonymous.hello);
    assert_eq!(anonymous.hello.session_id.as_str(), "anonymous");
    let before = person(&h);
    for request in requests(&window) {
        match &request {
            Request::ListOutputs => assert_eq!(anonymous.outputs().unwrap().len(), 1),
            // This harness makes no spaces: it reads the op as an older
            // compositor does (space_readiness.rs has the spaces' answer).
            Request::SpaceReadiness => assert!(matches!(anonymous.call(request.clone()), Err(Error::Unsupported(_))), "{request:?}"),
            // #459: on the allowlist, by its peer: this one is no signed app.
            Request::VoiceListening { listening: true } => assert_eq!(code(anonymous.call(request.clone())), ErrorCode::Forbidden),
            r => {
                assert!(!r.anonymous(), "{r:?} is on the allowlist and has no row here");
                assert_eq!(code(anonymous.call(request.clone())), ErrorCode::Forbidden, "{request:?}");
            }
        }
    }
    assert_eq!(person(&h), before, "an anonymous connection moved the person's desk");
    std::thread::sleep(Duration::from_millis(100));
    app.roundtrip();
    assert!(!app.state.toplevels[0].closed && app.state.keys.is_empty());
}

/// #EDE-375 (i), the op walk: a bound channel holding no capability (the
/// app's, registered as the holder) asks every op; no op makes a holder
/// pair (only `holder_pair` on the shell's marked channel does), and what
/// it may still ask is exactly this list.
#[test]
fn a_channel_holding_no_capability_makes_no_pair_and_asks_little() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, BLUE);
    let window = h.ipc().windows().unwrap()[0].id.clone();
    let mut root = h.root_channel();
    let (mut bare, _) = root.open_channel(Some(SessionId::new("exponential-app").unwrap()), vec![], None).unwrap();
    h.with(|ede| {
        ede.set_ptrace_scope(1);
        ede.register_newest_as_holder();
    });
    let mut answered = Vec::new();
    for request in requests(&window) {
        let op = serde_json::to_value(&request).unwrap()["op"].as_str().unwrap().to_string();
        if bare.call(request.clone()).is_ok() {
            answered.push(op.clone());
        }
        while bare.take_fd().is_some() {}
        assert_eq!(h.with(|ede| ede.holder_generation()), 0, "{op} made a holder pair");
    }
    answered.sort();
    let expected = ["list_keyboard_layouts", "list_outputs", "list_windows", "list_workspaces", "open_channel", "pointer_position", "space_of_process", "subscribe"];
    assert_eq!(answered, expected, "what a bound channel with no capability still asks");
    let holds = Request::ScreenRunHolds { session: SessionId::new("run-1").unwrap(), root: SessionId::new("root-1").unwrap(), permission: ede_protocol::Permission::ScreenMemoryRead };
    assert_eq!(code(bare.call(holds)), ErrorCode::Forbidden, "a channel under another session reads no holds (the root grant's only)");
    assert_eq!(code(bare.call(Request::HolderPair)), ErrorCode::Forbidden, "the holder's own channel never pairs");
    assert_eq!(code(bare.call(Request::HolderRegister)), ErrorCode::Forbidden, "not the channel the compositor started the app with");
    assert_eq!(code(root.call(Request::HolderRegister)), ErrorCode::Forbidden, "root's is no app channel");
    assert_eq!(code(root.call(Request::HolderPair)), ErrorCode::Forbidden, "root's is no shell channel");
}

/// Anonymous stays anonymous: a later hello with a token on the same
/// connection is refused, and a connection that said hello with a token
/// does not turn anonymous.
#[test]
fn anonymous_is_for_the_whole_connection() {
    let h = harness();
    let root = h.with(|ede| ede.ipc.root_grant().token);
    let mut anonymous = anonymous(&h);
    assert_eq!(code(anonymous.call(Request::Hello { version: PROTOCOL_VERSION, token: Some(root), runs_on: None })), ErrorCode::Forbidden);
    assert_eq!(code(anonymous.windows()), ErrorCode::Forbidden, "still anonymous");
    let mut shell = h.ipc();
    assert_eq!(code(shell.call(Request::Hello { version: PROTOCOL_VERSION, token: None, runs_on: None })), ErrorCode::Forbidden);
    assert!(shell.windows().is_ok(), "still the root's connection");
}

/// `space_of_process` takes any grant now (#EDE-172: the polkit agent's
/// channel will hold no capability); a space grant and an anonymous
/// connection still cannot ask it.
#[test]
fn space_of_process_takes_any_grant() {
    let h = harness();
    let mut root = h.ipc();
    let nothing = root.mint(SessionId::new("polkit-agent").unwrap(), vec![], None).unwrap();
    let mut agent = h.ipc_with(nothing.token).unwrap();
    assert!(agent.space_of_process(std::process::id()).unwrap().space.is_none());
    let space = root.mint(SessionId::new("run-1").unwrap(), vec![Capability::Space], None).unwrap();
    let mut space = h.ipc_with(space.token).unwrap();
    assert_eq!(code(space.space_of_process(std::process::id())), ErrorCode::Forbidden);
    assert_eq!(code(anonymous(&h).space_of_process(std::process::id())), ErrorCode::Forbidden);
}

/// On the real socket: `Client::anonymous_at` says hello without a token
/// and reads the outputs; the connection's peer is this process.
#[test]
fn the_socket_takes_an_anonymous_hello_and_knows_its_peer() {
    let h = harness();
    let runtime = tempfile::tempdir().unwrap();
    let r = runtime.path().to_path_buf();
    let socket = h.with(move |ede| ede.ipc_listen(&r, "wayland-9")).unwrap();
    let mut anonymous = Client::anonymous_at(&socket).unwrap();
    assert_eq!(anonymous.outputs().unwrap()[0].width, 800);
    assert_eq!(code(anonymous.capture(CaptureTarget::Output { name: "HEADLESS-1".into() })), ErrorCode::Forbidden);
    let pids = h.with(|ede| ede.ipc_peers().into_iter().map(|p| p.0).collect::<Vec<_>>());
    assert!(pids.contains(&std::process::id()), "{pids:?}");
}
