//! #EXP-2804, #EDE-327: `confirm_screen_run`, one run's registration for
//! the person's screen. Nothing is asked (Computer use is asked once per app,
//! for its lifetime): the compositor answers at once from what it knows
//! (the registering connection's process holds the permission, the lock,
//! Agent space only, the person's take-back). Only computer-use grants
//! minted for a registered run (and channels on them) capture or control
//! the person's desk; the principal's own root connection sees it (screen
//! memory) and controls nothing. A registration ends, with its grants at
//! once, on `end_screen_run`, the tray's Stop, the person's Escape during a
//! hold, the lock, Agent space only, the registering connection's end and
//! another run's registration; Escape or Stop refuses that run for good
//! and the session for 30 s.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, screen_run::TAKEN_BACK_SESSION, Config};
use ede_protocol::{prompt::screen_run::Answer, CaptureTarget, Capability, Client, Error, ErrorCode, InputEvent, Request, RunId, SessionId, Token, WindowId};
use smithay::backend::input::KeyState;

const KEY_ESC: u32 = 1;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

fn s(id: &str) -> SessionId {
    SessionId::new(id).unwrap()
}

fn r(id: &str) -> RunId {
    RunId::new(id).unwrap()
}

/// The app the person allowed: a root connection speaking as computer use.
fn app(h: &Harness) -> Client {
    let client = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    client
}

fn code<T: std::fmt::Debug>(r: Result<T, Error>) -> Option<ErrorCode> {
    match r {
        Ok(_) => None,
        Err(Error::Failed(f)) => Some(f.code),
        Err(e) => panic!("{e}"),
    }
}

fn capture(client: &mut Client) -> Option<ErrorCode> {
    code(client.capture(CaptureTarget::Output { name: "HEADLESS-1".into() }))
}

fn screen(h: &Harness, token: &Token) -> Option<ErrorCode> {
    capture(&mut h.ipc_with(token.clone()).expect("the grant is alive"))
}

fn allows(h: &Harness, session: &str, run: &str) -> bool {
    let (session, run) = (s(session), r(run));
    h.with(move |ede| ede.screen_run.allows(&session, Some(&run)))
}

fn alive(h: &Harness, token: &Token) -> bool {
    let token = token.clone();
    h.with(move |ede| ede.ipc.grants.iter().any(|g| g.token == token))
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn mint(cu: &mut Client, session: &str, run: Option<&str>, capabilities: Vec<Capability>) -> Result<ede_protocol::Grant, Error> {
    cu.mint_for_run(s(session), run.map(r), capabilities, None)
}

fn register(cu: &mut Client, session: &str, run: &str) -> Answer {
    cu.confirm_screen_run(s(session), r(run), "Book the train").unwrap()
}

fn prompts(h: &Harness) -> usize {
    h.with(|ede| {
        ede.sealed_prompts_tick();
        ede.prompts.open.len()
    })
}

const ALL: [Capability; 3] = [Capability::Capture, Capability::InputPerson, Capability::Ui];

#[test]
fn a_run_is_registered_at_once_and_only_it_drives_and_sees() {
    let h = harness();
    let mut cu = app(&h);
    assert_eq!(code(mint(&mut cu, "run-a", Some("r1"), ALL.to_vec())), Some(ErrorCode::Forbidden), "input:person needs the registration");
    let looks = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Capture, Capability::Ui]).unwrap();
    assert_eq!(screen(&h, &looks.token), Some(ErrorCode::Forbidden), "a run's capture of the person's output needs the registration");
    // Review P2: no session name is exempt; the app's own connection sees.
    let named = mint(&mut cu, "epilot", None, vec![Capability::Capture, Capability::Ui]).unwrap();
    assert_eq!(screen(&h, &named.token), Some(ErrorCode::Forbidden), "a grant named like the screen memory is a run like any other");
    assert_eq!(capture(&mut cu), None, "the principal's own connection sees the screen (screen memory)");
    // The shell's own mint is not computer use's.
    assert!(h.ipc().mint(s("run-a"), vec![Capability::InputPerson], None).is_ok());

    let asked = Instant::now();
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::yes());
    assert!(asked.elapsed() < Duration::from_secs(2), "answered at once");
    assert_eq!(prompts(&h), 0, "nothing is ever asked");
    let hands = mint(&mut cu, "run-a", Some("r1"), ALL.to_vec()).expect("registered");
    assert_eq!(screen(&h, &looks.token), None, "the run sees the screen now");
    assert_eq!(code(mint(&mut cu, "run-a", Some("r2"), vec![Capability::InputPerson])), Some(ErrorCode::Forbidden), "another run of the session");
    assert_eq!(code(mint(&mut cu, "run-a", None, vec![Capability::InputPerson])), Some(ErrorCode::Forbidden), "no run named");
    assert_eq!(code(mint(&mut cu, "run-b", Some("r1"), vec![Capability::InputPerson])), Some(ErrorCode::Forbidden), "another session");
    // A channel is of its grant's run: its own session, yes; another, no.
    let mut run = h.ipc_with(hands.token.clone()).unwrap();
    assert_eq!(code(run.call(Request::OpenChannel { session_id: Some(s("run-b")), capabilities: vec![Capability::InputPerson], expires_at: None })), Some(ErrorCode::Forbidden));
    let channel: ede_protocol::Grant = serde_json::from_value(run.call(Request::OpenChannel { session_id: Some(s("run-a")), capabilities: vec![Capability::InputPerson], expires_at: None }).unwrap()).unwrap();
    drop(run);

    cu.end_screen_run(s("run-a")).unwrap();
    assert!(!allows(&h, "run-a", "r1"));
    for (name, token) in [("input:person", &hands.token), ("capture", &looks.token), ("channel", &channel.token)] {
        assert!(!alive(&h, token), "the run's {name} grant ended with the registration, at once");
    }
    // Ended is not taken back: the session registers again at once.
    assert_eq!(register(&mut cu, "run-a", "r2"), Answer::yes());
}

/// #EDE-327: the registering process must hold the Computer use permission
/// (its peer, as the compositor read it; the stand-in: a process bound to
/// the root grant by its hello).
#[test]
fn a_process_without_the_permission_is_not_allowed() {
    let h = harness();
    let mut cu = app(&h);
    // The gate forgets every process it bound (a process the person never allowed).
    h.with(|ede| ede.ipc.consent = Default::default());
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::no("not_allowed"));
    assert!(!allows(&h, "run-a", "r1"));
    assert_eq!(code(mint(&mut cu, "run-a", Some("r1"), vec![Capability::InputPerson])), Some(ErrorCode::Forbidden));
    // Its hello binds it again.
    let _again = h.ipc();
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::yes());
    assert_eq!(prompts(&h), 0);
}

/// Review P1, P3: on the person's desk, input, the hold, the clipboard and
/// the window ops are a registered run's; the principal's own connection
/// does none of them, nor a run's `ui` grant unregistered.
#[test]
fn control_of_the_persons_desk_is_a_registered_run() {
    let h = harness();
    let mut person_app = Session::connect(h.connect());
    person_app.keyboard();
    let t = person_app.toplevel("notes");
    person_app.draw(&t, 300, 200, 0xff33_55aa);
    let window = h.ipc().windows().unwrap()[0].id.clone();
    let mut cu = app(&h);
    assert!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap().allowed);
    let refused = |client: &mut Client, window: &WindowId, what: &str| {
        let calls: Vec<(&str, Result<serde_json::Value, Error>)> = vec![
            ("input", client.call(Request::Input { event: InputEvent::Key { key: 30, pressed: true }, bindings: false, person: false })),
            ("hold", client.call(Request::HoldInput)),
            ("release", client.call(Request::ReleaseInput)),
            ("clipboard text", client.call(Request::ClipboardText)),
            ("clipboard set", client.call(Request::ClipboardSet { items: vec![], sensitive: false, transient: false })),
            ("focus", client.call(Request::FocusWindow { window: window.clone() })),
            ("close", client.call(Request::CloseWindow { window: window.clone() })),
            ("move", client.call(Request::MoveWindow { window: window.clone(), x: 5, y: 5 })),
            ("desktop", client.call(Request::ToggleDesktop)),
            ("workspace", client.call(Request::SwitchWorkspace { index: 1 })),
            ("pointer", client.call(Request::PointerPosition)),
            ("bind", client.call(Request::BindShortcuts { owner: "run".into(), shortcuts: vec![ede_protocol::ShortcutSpec { id: "x".into(), trigger: "Ctrl+Alt+K".into() }] })),
            ("unbind", client.call(Request::UnbindShortcuts { owner: "run".into() })),
        ];
        for (name, r) in calls {
            assert_eq!(code(r), Some(ErrorCode::Forbidden), "{what}: {name}");
        }
    };
    refused(&mut cu, &window, "the principal's own connection, though a run is registered");
    assert_eq!(code(cu.call(Request::OpenChannel { session_id: None, capabilities: ALL.to_vec(), expires_at: None })), Some(ErrorCode::Forbidden), "no channel of the root grant itself");
    assert_eq!(capture(&mut cu), None, "it sees the screen (screen memory)");
    assert!(cu.windows().is_ok());

    // A run's ui grant unregistered, and one of the registered session's other run.
    for (session, run) in [("run-b", "r1"), ("run-a", "r2")] {
        let grant = mint(&mut cu, session, Some(run), vec![Capability::Ui]).unwrap();
        refused(&mut h.ipc_with(grant.token).unwrap(), &window, &format!("{session}/{run} unregistered"));
    }
    // The registered run: a ui grant alone focuses; input:person types.
    let ui = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Ui]).unwrap();
    let mut ui = h.ipc_with(ui.token).unwrap();
    ui.focus(window.clone()).expect("the registered run focuses");
    let hands = mint(&mut cu, "run-a", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let mut hands = h.ipc_with(hands.token).unwrap();
    hands.input(InputEvent::Key { key: 30, pressed: true }).expect("and types");
    hands.input(InputEvent::Key { key: 30, pressed: false }).unwrap();
    cu.end_screen_run(s("run-a")).unwrap();
    assert!(ui.focus(window.clone()).is_err(), "its registration ended: at once");
    assert!(hands.input(InputEvent::Key { key: 30, pressed: true }).is_err());
    // The person's shell (a root connection that is not computer use) is not held to it.
    h.ipc().focus(window).unwrap();
}

/// A registration is one run's; the same run again is answered at once;
/// another run's registration replaces it, its grants ending at once.
#[test]
fn a_registration_is_one_runs() {
    let h = harness();
    let mut cu = app(&h);
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::yes());
    let first = mint(&mut cu, "run-a", Some("r1"), ALL.to_vec()).unwrap();
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::yes());
    assert!(alive(&h, &first.token), "the same run again keeps its grants");
    assert_eq!(register(&mut cu, "run-a", "r2"), Answer::yes());
    assert!(!allows(&h, "run-a", "r1") && !alive(&h, &first.token), "the earlier run's registration and grants ended");
    assert!(allows(&h, "run-a", "r2"));
    let second = mint(&mut cu, "run-a", Some("r2"), ALL.to_vec()).unwrap();
    assert_eq!(screen(&h, &second.token), None);
}

/// Review P5: the person's Escape and the tray's Stop take the screen back:
/// that run for good, the session for 30 s; the registering connection's
/// end ends it (not taken back).
#[test]
fn the_persons_escape_and_stop_take_the_screen_back() {
    let h = harness();
    let mut cu = app(&h);

    // The tray's Stop (the shell's park_session).
    assert!(register(&mut cu, "run-stop", "r1").allowed);
    let hands = mint(&mut cu, "run-stop", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let _ = h.ipc().park_session(Some((s("run-stop"), true)));
    assert!(!allows(&h, "run-stop", "r1") && !alive(&h, &hands.token), "Stop ends the run's use of the screen");
    assert_eq!(register(&mut cu, "run-stop", "r1"), Answer::no("taken_back"), "that run, for good");
    assert_eq!(register(&mut cu, "run-stop", "r2"), Answer::no("taken_back"), "the session's next run, for 30 s");
    assert_eq!(h.with(|ede| ede.screen_use_verdict(u64::MAX, &s("run-stop"), None, ede_compositor::consent::Permission::ComputerUse)), Err("not_allowed"), "no peer comes first");
    h.with(|ede| {
        for t in ede.screen_run.taken_back.iter_mut() {
            t.2 = Instant::now() - TAKEN_BACK_SESSION - Duration::from_secs(1);
        }
    });
    assert_eq!(register(&mut cu, "run-stop", "r1"), Answer::no("taken_back"), "that run still");
    assert!(register(&mut cu, "run-stop", "r2").allowed, "a new run after 30 s");

    // The person's Escape during the run's hold.
    assert!(register(&mut cu, "run-esc", "r1").allowed);
    let hands = mint(&mut cu, "run-esc", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let mut run = h.ipc_with(hands.token.clone()).unwrap();
    run.hold_input().unwrap();
    run.input(InputEvent::Key { key: 30, pressed: true }).unwrap();
    run.input(InputEvent::Key { key: 30, pressed: false }).unwrap();
    h.with(|ede| ede.keyboard_key((KEY_ESC + 8).into(), KeyState::Pressed, 0));
    h.with(|ede| ede.keyboard_key((KEY_ESC + 8).into(), KeyState::Released, 0));
    assert!(!allows(&h, "run-esc", "r1"), "Escape takes the screen back");
    assert!(!alive(&h, &hands.token));
    assert!(run.input(InputEvent::Key { key: 30, pressed: true }).is_err(), "the run's hands are gone");
    drop(run);
    assert_eq!(register(&mut cu, "run-esc", "r1"), Answer::no("taken_back"));
    assert_eq!(register(&mut cu, "run-esc", "r2"), Answer::no("taken_back"));

    // The registering connection's end.
    let mut other = app(&h);
    assert!(register(&mut other, "run-conn", "r1").allowed);
    let hands = mint(&mut other, "run-conn", Some("r1"), vec![Capability::InputPerson]).unwrap();
    drop(other);
    wait("the registering connection's end ends its registration", || !allows(&h, "run-conn", "r1"));
    assert!(!alive(&h, &hands.token));
    // Another app connection's registration is its own.
    assert!(register(&mut cu, "run-d", "r1").allowed);
    assert!(allows(&h, "run-d", "r1"));
    assert_eq!(prompts(&h), 0, "nothing is ever asked");
}

#[test]
fn only_a_root_grant_registers_and_the_lock_ends_every_registration() {
    let h = harness();
    let run = h.ipc().mint(s("run-a"), vec![Capability::Ui], None).unwrap();
    let mut run = h.ipc_with(run.token).unwrap();
    assert_eq!(code(run.confirm_screen_run(s("run-a"), r("r1"), "x")), Some(ErrorCode::Forbidden));
    assert_eq!(code(run.end_screen_run(s("run-a"))), Some(ErrorCode::Forbidden));
    assert_eq!(code(run.set_space_only(true)), Some(ErrorCode::Forbidden));
    assert!(!allows(&h, "run-a", "r1"));

    // The lock takes the screen back from every run at once.
    let mut cu = app(&h);
    assert!(register(&mut cu, "run-l", "r1").allowed);
    let hands = mint(&mut cu, "run-l", Some("r1"), ALL.to_vec()).unwrap();
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(h.with(|ede| ede.is_locked()));
    assert!(!allows(&h, "run-l", "r1") && !alive(&h, &hands.token), "the lock ended the registration and its grants");
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::no("locked"));
    assert!(!allows(&h, "run-a", "r1"));
}

/// #EDE-327: Agent space only is the person's standing no: while the app
/// says it, every registration is refused and turning it on ends the live
/// ones at once.
#[test]
fn agent_space_only_refuses_and_ends_registrations() {
    let h = harness();
    let mut cu = app(&h);
    assert!(register(&mut cu, "run-a", "r1").allowed);
    let hands = mint(&mut cu, "run-a", Some("r1"), ALL.to_vec()).unwrap();
    cu.set_space_only(true).unwrap();
    assert!(!allows(&h, "run-a", "r1") && !alive(&h, &hands.token), "Agent space only ended the registration and its grants");
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::no("space_only"));
    assert_eq!(register(&mut cu, "run-b", "r1"), Answer::no("space_only"));
    cu.set_space_only(false).unwrap();
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::yes(), "not taken back: off again, registered");
    assert_eq!(prompts(&h), 0);
}

#[test]
fn an_unregistered_grant_still_reads_the_lists() {
    let h = harness();
    let mut person_app = Session::connect(h.connect());
    let t = person_app.toplevel_with_app_id("notes", "org.example.Notes");
    person_app.draw(&t, 300, 200, 0xff33_55aa);
    let mut cu = app(&h);
    let process = mint(&mut cu, "epilot", None, vec![Capability::Capture, Capability::Ui]).unwrap();
    let mut process = h.ipc_with(process.token).unwrap();
    let listed = process.windows().unwrap();
    assert_eq!(listed.len(), 1);
    // A title is content: none unregistered; the rest of the list stays.
    assert_eq!(listed[0].title, None, "no title unregistered");
    assert_eq!(listed[0].app_id, None, "nor an app id");
    assert!(listed[0].width > 0 && !listed[0].id.as_str().is_empty(), "ids, geometry and state stay");
    let own = cu.windows().unwrap();
    assert_eq!(own[0].title.as_deref(), Some("notes"), "the principal's own connection keeps titles (screen memory)");
    assert_eq!(own[0].app_id.as_deref(), Some("org.example.Notes"), "and app ids: the excluded-apps filter needs them");
    assert_eq!(listed_app_id(&h).as_deref(), Some("org.example.Notes"));
    assert!(cu.call(Request::ListWorkspaces).is_ok());
    assert_eq!(h.ipc().windows().unwrap()[0].title.as_deref(), Some("notes"), "the person's shell reads them");
    assert!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap().allowed);
    let run = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Ui]).unwrap();
    assert_eq!(h.ipc_with(run.token.clone()).unwrap().windows().unwrap()[0].title.as_deref(), Some("notes"), "a registered run reads the titles");
    let other = mint(&mut cu, "run-a", Some("r2"), vec![Capability::Ui]).unwrap();
    assert_eq!(h.ipc_with(other.token).unwrap().windows().unwrap()[0].title, None, "the session's other run does not");
    cu.end_screen_run(s("run-a")).unwrap();
    for request in [Request::ListOutputs, Request::ListWorkspaces, Request::ListKeyboardLayouts] {
        assert!(process.call(request.clone()).is_ok(), "{request:?}");
    }
    assert_eq!(capture(&mut process), Some(ErrorCode::Forbidden));
    assert_eq!(code(process.call(Request::ToggleDesktop)), Some(ErrorCode::Forbidden));
}

/// Review G2, G3, services: events of the person's desk, picking a region
/// and the services (media, sound with `ui`) are a registered run's.
#[test]
fn events_picks_and_services_wait_for_the_registration() {
    let h = harness();
    let mut cu = app(&h);
    let quiet = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Capture, Capability::Ui]).unwrap();
    let mut quiet = h.ipc_with(quiet.token).unwrap();
    quiet.subscribe().unwrap();
    quiet.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    assert_eq!(code(quiet.call(Request::PickRegion { mode: ede_protocol::PickMode::Area })), Some(ErrorCode::Forbidden), "a run's grant never picks");
    let unnamed = mint(&mut cu, "run-x", None, vec![Capability::Capture]).unwrap();
    assert_eq!(code(h.ipc_with(unnamed.token).unwrap().call(Request::PickRegion { mode: ede_protocol::PickMode::Area })), Some(ErrorCode::Forbidden), "nor a grant without a run");
    assert_eq!(code(quiet.call(Request::OpenServices { capabilities: vec![Capability::Ui] })), Some(ErrorCode::Forbidden), "no services unregistered");

    // A window opens on the person's desk: nothing heard unregistered.
    let mut person_app = Session::connect(h.connect());
    let t = person_app.toplevel("notes");
    person_app.draw(&t, 300, 200, 0xff33_55aa);
    wait("the window maps", || h.ipc().windows().unwrap().len() == 1);
    assert!(quiet.next_event().is_err(), "an event of the person's desk reached an unregistered run");

    assert!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap().allowed);
    assert_ne!(code(quiet.call(Request::OpenServices { capabilities: vec![Capability::Ui] })), Some(ErrorCode::Forbidden), "the services, registered (none run here)");
    let t2 = person_app.toplevel("mail");
    person_app.draw(&t2, 200, 100, 0xff33_55aa);
    let heard = quiet.next_event().expect("registered, the person's desk is heard");
    let _ = heard;
}

fn listed_app_id(h: &Harness) -> Option<String> {
    h.ipc().windows().unwrap()[0].app_id.clone()
}
