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
//! another run's registration. Each registration names its session's root
//! (pinned at the first); Escape or Stop takes the screen back from the
//! whole tree, with no timer and no op that undoes it here.

mod common;

use std::time::{Duration, Instant};

use common::{ops::requests, Session};
use ede_compositor::{backend::headless::Harness, Config};
use ede_protocol::{prompt::screen_run::Answer, Permission, CaptureTarget, Capability, Client, Error, ErrorCode, InputEvent, Request, RunId, SessionId, Token, WindowId};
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

/// The app the person allowed: a root connection speaking as computer use,
/// which said its Agent space only (off).
fn app(h: &Harness) -> Client {
    let mut client = unstated_app(h);
    client.set_space_only(false).unwrap();
    client
}

/// [`app`] before it said its Agent space only.
fn unstated_app(h: &Harness) -> Client {
    let client = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    client
}

fn code<T>(r: Result<T, Error>) -> Option<ErrorCode> {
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

/// A registration of a root session (its own root).
fn register(cu: &mut Client, session: &str, run: &str) -> Answer {
    under(cu, session, run, session)
}

/// A registration of `session` in the tree of `root`.
fn under(cu: &mut Client, session: &str, run: &str, root: &str) -> Answer {
    cu.confirm_screen_run(s(session), r(run), s(root)).unwrap()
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
/// (its peer, as the compositor read it; `consent::Gate::holds` by the app
/// it examined, in these tests the harness's held set).
#[test]
fn a_process_without_the_permission_is_not_allowed() {
    let h = harness();
    let mut cu = app(&h);
    // Its process holds nothing (a process the person never allowed).
    let held = h.with(|ede| std::mem::take(&mut ede.screen_run.held_for_tests));
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::no("not_allowed"));
    assert!(!allows(&h, "run-a", "r1"));
    assert_eq!(code(mint(&mut cu, "run-a", Some("r1"), vec![Capability::InputPerson])), Some(ErrorCode::Forbidden));
    // Held again: allowed.
    h.with(move |ede| ede.screen_run.held_for_tests = held);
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
    assert!(register(&mut cu, "run-a", "r1").allowed);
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

/// Review P5, #459 read: the person's Escape and the tray's Stop take the
/// screen back from the session's whole tree (its pinned root), with no
/// timer: a stopped session never gets the desk back by waiting and
/// registering a new run. The registering connection's end ends a
/// registration (not taken back).
#[test]
fn the_persons_escape_and_stop_take_the_screen_back() {
    let h = harness();
    let mut cu = app(&h);

    // The tray's Stop (the shell's park_session) on a child's row.
    assert!(under(&mut cu, "chat", "r0", "chat").allowed);
    assert!(under(&mut cu, "child", "r1", "chat").allowed);
    let hands = mint(&mut cu, "child", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let root_hands = mint(&mut cu, "chat", Some("r0"), vec![Capability::InputPerson]).unwrap();
    let _ = h.ipc().park_session(Some((s("child"), true)));
    assert!(!allows(&h, "child", "r1") && !alive(&h, &hands.token), "Stop ends the run's use of the screen");
    assert!(!allows(&h, "chat", "r0") && !alive(&h, &root_hands.token), "and its whole tree's");
    assert_eq!(under(&mut cu, "child", "r2", "chat"), Answer::no("taken_back"), "a new run of the session");
    assert_eq!(under(&mut cu, "chat", "r3", "chat"), Answer::no("taken_back"), "its root");
    assert_eq!(under(&mut cu, "sibling", "r1", "chat"), Answer::no("taken_back"), "a session of the tree it never saw");
    assert_eq!(h.with(|ede| ede.screen_use_verdict(u64::MAX, &s("child"), None, ede_compositor::consent::Permission::ComputerUse)), Err("not_allowed"), "no peer comes first");
    // No timer: what was taken back stays so (there is no tick to wait for).
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(under(&mut cu, "child", "r4", "chat"), Answer::no("taken_back"), "no wait gives it back");
    // Another tree is not touched.
    assert!(under(&mut cu, "other", "r1", "other").allowed);

    // A Stop on a session that never registered covers it by its own id.
    let _ = h.ipc().park_session(Some((s("fresh"), true)));
    assert_eq!(under(&mut cu, "fresh", "r1", "elsewhere"), Answer::no("taken_back"), "naming a root later does not escape it");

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
    assert_eq!(register(&mut cu, "run-esc", "r2"), Answer::no("taken_back"), "the session's next run too");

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
    assert_eq!(code(run.confirm_screen_run(s("run-a"), r("r1"), s("run-a"))), Some(ErrorCode::Forbidden));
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
    assert!(register(&mut cu, "run-a", "r1").allowed);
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

    assert!(register(&mut cu, "run-a", "r1").allowed);
    assert_ne!(code(quiet.call(Request::OpenServices { capabilities: vec![Capability::Ui] })), Some(ErrorCode::Forbidden), "the services, registered (none run here)");
    let t2 = person_app.toplevel("mail");
    person_app.draw(&t2, 200, 100, 0xff33_55aa);
    let heard = quiet.next_event().expect("registered, the person's desk is heard");
    let _ = heard;
}

fn listed_app_id(h: &Harness) -> Option<String> {
    h.ipc().windows().unwrap()[0].app_id.clone()
}

fn pressed(ede: &ede_compositor::Ede) -> Vec<u32> {
    let mut keys: Vec<u32> = ede.desk.seat.get_keyboard().unwrap().pressed_keys().iter().map(|k| k.raw() - 8).collect();
    keys.sort();
    keys
}

/// A Stop lets go at once (the reader on #459): inside the call that ends a
/// run's grants, every connection holding one (a channel, or one that said
/// hello with the run's token) has its keys up and its hold over, before
/// any next event, and the person's keyboard is theirs again.
#[test]
fn a_stop_lets_go_of_held_input_at_once() {
    const KEY_A: u32 = 30;
    let h = harness();
    let mut cu = app(&h);
    for (session, stop, channel) in [("by-end", false, false), ("by-stop", true, false), ("channel-by-end", false, true), ("channel-by-stop", true, true)] {
        assert!(register(&mut cu, session, "r1").allowed);
        let hands = mint(&mut cu, session, Some("r1"), vec![Capability::InputPerson]).unwrap();
        let mut hello = h.ipc_with(hands.token.clone()).unwrap();
        // A channel opened on the run's grant holds it, or the hello connection itself.
        let mut run = if channel { hello.open_channel(None, vec![Capability::InputPerson], None).unwrap().0 } else { h.ipc_with(hands.token.clone()).unwrap() };
        run.hold_input().unwrap();
        run.input(InputEvent::Key { key: KEY_A, pressed: true }).unwrap();
        assert_eq!(h.with(|ede| (pressed(ede), ede.desk.hold.holders.len())), (vec![KEY_A], 1), "{session}: the agent holds A down");
        // The end and the look in one dispatch: no event runs in between.
        let id = s(session);
        let (keys, holders) = h.with(move |ede| {
            if stop {
                ede.screen_run_taken_back(&id, "the tray's Stop");
            } else {
                ede.end_screen_run(&id, "end_screen_run");
            }
            (pressed(ede), ede.desk.hold.holders.len())
        });
        assert_eq!((keys, holders), (vec![], 0), "{session}: the key is up and the hold over within the call");
        // #EDE-327 (piece B): a Stop is a hold on that chat's root alone.
        let (root, other) = (ede_grants::Root::new(session).unwrap(), ede_grants::Root::new("another-chat").unwrap());
        let held = h.with(move |ede| (ede.ipc.consent.grants.held(&root, ede_protocol::Permission::ComputerUse), ede.ipc.consent.grants.held(&other, ede_protocol::Permission::ComputerUse)));
        assert_eq!(held, (stop, false), "{session}: held by a Stop only, that chat only");
        assert!(run.input(InputEvent::Key { key: KEY_A, pressed: true }).is_err(), "{session}: its connection is gone");
        assert!(hello.input(InputEvent::Key { key: KEY_A, pressed: true }).is_err(), "{session}: and the hello one");
        h.with(|ede| ede.keyboard_key((KEY_A + 8).into(), KeyState::Pressed, 0));
        assert_eq!(h.with(|ede| pressed(ede)), vec![KEY_A], "{session}: the person's key reaches the seat");
        h.with(|ede| ede.keyboard_key((KEY_A + 8).into(), KeyState::Released, 0));
        assert_eq!(h.with(|ede| pressed(ede)), Vec::<u32>::new());
    }
}

/// #459 read: the root is pinned at a session's first registration; a
/// registration naming another, or none, is refused `bad_root` (logged),
/// and a check without a root is refused, never keyed by the session's own
/// id.
#[test]
fn the_root_is_pinned_and_required() {
    let h = harness();
    let mut cu = app(&h);
    assert!(under(&mut cu, "child", "r1", "chat").allowed);
    assert_eq!(under(&mut cu, "child", "r2", "other"), Answer::no("bad_root"), "another root than the pin");
    assert!(allows(&h, "child", "r1"), "the refused registration changed nothing");
    let none = cu.call(Request::ConfirmScreenRun { session: s("lone"), run: r("r1"), root: None, summary: String::new(), continues: None, permission: None, spoken: false }).unwrap();
    assert_eq!(serde_json::from_value::<Answer>(none).unwrap(), Answer::no("bad_root"), "a registration names its root");
    let conn = h.with(|ede| ede.newest_conn_id());
    assert_eq!(h.with(move |ede| ede.screen_use_verdict(conn, &s("lone"), None, ede_compositor::consent::Permission::ScreenMemoryRead)), Err("bad_root"), "a read without a root: fail closed");
    assert_eq!(h.with(move |ede| ede.screen_use_verdict(conn, &s("child"), None, ede_compositor::consent::Permission::ComputerUse)), Ok(()), "a pinned session's own root answers");
}

/// #459 read: Agent space only never silently reads as off: a connection
/// that has not said it is refused `unstated`.
#[test]
fn a_connection_that_has_not_said_agent_space_only_is_refused() {
    let h = harness();
    let mut cu = unstated_app(&h);
    assert_eq!(register(&mut cu, "run-a", "r1"), Answer::no("unstated"));
    cu.set_space_only(false).unwrap();
    assert!(register(&mut cu, "run-a", "r1").allowed);
    // Another connection of the same app has its own say.
    let mut second = unstated_app(&h);
    assert_eq!(register(&mut second, "run-b", "r1"), Answer::no("unstated"));
}

/// #459 (voice): `confirm_screen_run` under `voiceScreenRead` registers a
/// run that only SEES the person's desk: through the same chain (here: the
/// permission held), fixed until it ends; screen memory's permission never
/// registers.
#[test]
fn a_voice_run_registers_under_its_own_permission() {
    let h = harness();
    let mut cu = app(&h);
    let voice = |cu: &mut Client, session: &str, run: &str| cu.confirm_screen_run_as(s(session), r(run), s("chat"), Permission::VoiceScreenRead).unwrap();
    assert_eq!(cu.confirm_screen_run_as(s("mem"), r("r1"), s("chat"), Permission::ScreenMemoryRead).unwrap(), Answer::no("not_registrable"));

    assert_eq!(voice(&mut cu, "call", "r1"), Answer::yes());
    assert!(!allows(&h, "call", "r1"), "it does not control");
    assert!(h.with(|ede| ede.screen_run.sees(&s("call"), Some(&r("r1")))), "it sees");
    assert_eq!(under(&mut cu, "call", "r1", "chat"), Answer::no("other_permission"), "the same run never becomes computer use");
    assert_eq!(under(&mut cu, "call", "r2", "chat"), Answer::no("other_permission"), "nor another run of the session while it lives");
    assert_eq!(voice(&mut cu, "call", "r2"), Answer::yes(), "another run under the same permission replaces it");
    cu.end_screen_run(s("call")).unwrap();
    assert_eq!(under(&mut cu, "call", "r3", "chat"), Answer::yes(), "after its end, another permission");
    assert_eq!(voice(&mut cu, "call", "r4"), Answer::no("other_permission"), "and the other way round");
    cu.end_screen_run(s("call")).unwrap();

    // The same chain: Agent space only, and nothing held without B.
    cu.set_space_only(true).unwrap();
    assert_eq!(voice(&mut cu, "call", "r5"), Answer::no("space_only"));
    cu.set_space_only(false).unwrap();
    let held = h.with(|ede| std::mem::take(&mut ede.screen_run.held_for_tests));
    assert_eq!(voice(&mut cu, "call", "r6"), Answer::no("not_allowed"), "the placeholder holds voice for nobody");
    h.with(move |ede| ede.screen_run.held_for_tests = held);
    assert_eq!(prompts(&h), 0);
}

fn outcome(reply: Result<serde_json::Value, Error>) -> String {
    match reply {
        Ok(_) => "ok".into(),
        Err(Error::Failed(f)) => format!("{:?}", f.code),
        Err(e) => format!("{e}"),
    }
}

/// #459 (voice): what a run that only sees may do is an allow list:
/// capture of the person's desk. Its grants hold capture alone (a mint or
/// channel of anything else is refused), and every op answers it as it
/// answers an unregistered run's grant but the captures, so an op added
/// later is closed to it by default. Stop ends it like any run.
#[test]
fn a_voice_run_only_sees() {
    let h = harness();
    let mut notes = Session::connect(h.connect());
    notes.keyboard();
    let t = notes.toplevel("notes");
    notes.draw(&t, 300, 200, 0xff00_00ff);
    let window = h.ipc().windows().unwrap()[0].id.clone();
    let mut cu = app(&h);
    assert!(cu.confirm_screen_run_as(s("call"), r("r1"), s("chat"), Permission::VoiceScreenRead).unwrap().allowed);
    for wider in [vec![Capability::Capture, Capability::Ui], vec![Capability::InputPerson], vec![Capability::Ui], vec![Capability::Capture, Capability::InputPerson]] {
        assert_eq!(code(mint(&mut cu, "call", Some("r1"), wider.clone())), Some(ErrorCode::Forbidden), "{wider:?}");
    }
    let sees = mint(&mut cu, "call", Some("r1"), vec![Capability::Capture]).unwrap();
    let plain = mint(&mut cu, "plain", Some("r1"), vec![Capability::Capture]).unwrap();
    assert_eq!(code(h.ipc_with(sees.token.clone()).unwrap().open_channel(Some(s("call")), vec![Capability::Ui], None)), Some(ErrorCode::Forbidden), "nor a channel wider than capture");

    for request in requests(&window) {
        // Voice listening is by the process, not the grant (and a declaring
        // connection's end is a closing event): its own tests below.
        if matches!(request, Request::VoiceListening { .. }) {
            continue;
        }
        let (voice, unregistered) = (outcome(h.ipc_with(sees.token.clone()).unwrap().call(request.clone())), outcome(h.ipc_with(plain.token.clone()).unwrap().call(request.clone())));
        match &request {
            Request::Capture { target: CaptureTarget::Output { .. } | CaptureTarget::Window { .. }, .. } => {
                assert_eq!((voice.as_str(), unregistered.as_str()), ("ok", "Forbidden"), "{request:?}");
            }
            _ => assert_eq!(voice, unregistered, "{request:?}: a run that only sees may do no more than an unregistered one"),
        }
    }

    // Stop ends it like any run.
    let _ = h.ipc().park_session(Some((s("call"), true)));
    assert!(!h.with(|ede| ede.screen_run.sees(&s("call"), Some(&r("r1")))) && !alive(&h, &sees.token));
    drop(notes);
}

/// #459 (Voice listening): a spoken turn's registration of root `chat`.
fn spoken(cu: &mut Client, session: &str, run: &str, permission: Permission) -> Answer {
    cu.confirm_screen_run_spoken(s(session), r(run), s("chat"), permission, true).unwrap()
}

fn generation(h: &Harness) -> Option<u64> {
    h.with(|ede| ede.screen_run.listening())
}

/// No hearing app declared: listening. A `false` ends, at once and with
/// held input let go, every voice run and every spoken Computer use run;
/// a plain run stays. A later `true` reopens nothing already running: the
/// generation moved on.
#[test]
fn voice_listening_false_ends_spoken_runs_at_once() {
    const KEY_A: u32 = 30;
    let h = harness();
    let mut cu = app(&h);
    let start = generation(&h).expect("no hearing app declared: listening");
    assert!(spoken(&mut cu, "said", "r1", Permission::ComputerUse).allowed);
    assert!(spoken(&mut cu, "call", "r1", Permission::VoiceScreenRead).allowed);
    assert!(register(&mut cu, "typed", "r1").allowed);
    let hands = mint(&mut cu, "said", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let mut run = h.ipc_with(hands.token.clone()).unwrap();
    run.hold_input().unwrap();
    run.input(InputEvent::Key { key: KEY_A, pressed: true }).unwrap();
    assert_eq!(h.with(|ede| pressed(ede)), vec![KEY_A]);

    let mut hearing = h.ipc();
    let after = hearing.voice_listening(false).unwrap();
    assert!(after > start, "a closing event moves the generation on");
    assert_eq!(h.with(|ede| (pressed(ede), ede.desk.hold.holders.len())), (vec![], 0), "the spoken run's key is up and its hold over");
    assert!(!allows(&h, "said", "r1") && !h.with(|ede| ede.screen_run.sees(&s("call"), Some(&r("r1")))), "both spoken registrations ended");
    assert!(allows(&h, "typed", "r1"), "a typed turn's run stays");
    assert!(!alive(&h, &hands.token));

    // This app is the signed one here (the harness's process): its own
    // `false` declared it, so it is not listening until it says so.
    assert_eq!(generation(&h), None);
    let refused = spoken(&mut cu, "said", "r2", Permission::ComputerUse);
    assert_eq!((refused.allowed, refused.reason.as_deref()), (false, Some("not_listening")));
    assert_eq!(cu.confirm_screen_run_as(s("call"), r("r2"), s("chat"), Permission::VoiceScreenRead).unwrap().reason.as_deref(), Some("not_listening"), "a voice run is spoken by its nature");
    assert!(register(&mut cu, "typed2", "r1").allowed, "a typed turn is not the hearing app's");
    // `true` before any call: listening again, at a generation no running turn recorded.
    let again = hearing.voice_listening(true).unwrap();
    assert_eq!(generation(&h), Some(again));
    assert_ne!(again, start, "false then true never reopens a turn that recorded the old generation");
}

/// The hearing app's connection ends: not listening (never toward
/// listening) until the app says so again; the lock: the same.
#[test]
fn a_gone_app_and_the_lock_are_not_listening() {
    let h = harness();
    let mut cu = app(&h);
    let mut hearing = h.ipc();
    let start = hearing.voice_listening(true).unwrap();
    assert!(spoken(&mut cu, "call", "r1", Permission::VoiceScreenRead).allowed);
    drop(hearing);
    wait("the app's end is a closing event", || generation(&h).is_none());
    assert!(!h.with(|ede| ede.screen_run.sees(&s("call"), Some(&r("r1")))));
    let mut back = h.ipc();
    let now = back.voice_listening(true).unwrap();
    assert!(now > start && generation(&h) == Some(now), "the app says it again after its reconnect");

    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(h.with(|ede| ede.is_locked()));
    assert_eq!(generation(&h), None, "the lock: not listening until the app says so");
}

/// Two hearing apps (an update): one not listening = not listening.
#[test]
fn two_apps_one_muted_is_not_listening() {
    let h = harness();
    let _cu = app(&h);
    let (mut one, mut two) = (h.ipc(), h.ipc());
    one.voice_listening(true).unwrap();
    two.voice_listening(true).unwrap();
    assert!(generation(&h).is_some());
    two.voice_listening(false).unwrap();
    assert_eq!(generation(&h), None);
    one.voice_listening(true).unwrap();
    assert_eq!(generation(&h), None, "the other one still is not");
}

/// #EDE-340: a connection of the shell the compositor started (the
/// headless harness's stand-in for it).
fn shell(h: &Harness) -> Client {
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let client = h.ipc();
    h.with(|ede| ede.shell_stand_in = None);
    client
}

fn rows(shell: &mut Client) -> Vec<(String, Permission, bool)> {
    shell.screen_runs().unwrap().into_iter().map(|r| (r.session.to_string(), r.permission, r.spoken)).collect()
}

fn row(root: &str, permission: Permission, spoken: bool) -> (String, Permission, bool) {
    (root.into(), permission, spoken)
}

/// #EDE-340 (`list_screen_runs`): one row per (pinned root, permission) of
/// the registrations in force, named by the root, never by a run's own
/// session; every end takes it with it.
#[test]
fn the_shell_reads_one_row_per_tree_and_permission() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert!(rows(&mut tray).is_empty());
    assert!(under(&mut cu, "chat", "r0", "chat").allowed);
    assert!(under(&mut cu, "child", "r1", "chat").allowed);
    assert!(register(&mut cu, "other", "r1").allowed);
    assert_eq!(rows(&mut tray), [row("chat", Permission::ComputerUse, false), row("other", Permission::ComputerUse, false)], "the child is its root's row");
    assert_eq!(spoken(&mut cu, "talk", "r1", Permission::VoiceScreenRead), Answer::yes());
    assert_eq!(rows(&mut tray), [row("chat", Permission::ComputerUse, false), row("chat", Permission::VoiceScreenRead, true), row("other", Permission::ComputerUse, false)], "a voice run of the tree: its own row, after the tree's computerUse row");
    let mut reader = app(&h);
    assert_eq!(reader.confirm_screen_run_spoken(s("late"), r("r1"), s("late"), Permission::VoiceScreenRead, true).unwrap(), Answer::yes());
    assert!(under(&mut reader, "late-child", "r2", "late").allowed);
    let late: Vec<_> = rows(&mut tray).into_iter().filter(|r| r.0 == "late").map(|r| r.1).collect();
    assert_eq!(late, [Permission::ComputerUse, Permission::VoiceScreenRead], "computerUse first, also when it came second");
    drop(reader);
    wait("the reader's end ends its rows", || rows(&mut tray).len() == 3);
    // The run's end, the registering connection's end, the lock.
    cu.end_screen_run(s("other")).unwrap();
    assert_eq!(rows(&mut tray).len(), 2);
    let mut second = app(&h);
    assert!(register(&mut second, "gone", "r1").allowed);
    drop(second);
    wait("the registering connection's end ends its row", || rows(&mut tray).len() == 2);
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(rows(&mut tray).is_empty(), "the lock");
}

/// #EDE-340 (`take_back_screen`): the row's Stop names the root and takes
/// the screen back from the whole tree at once, as Escape does, with its
/// grants; another tree and the tree's agent spaces go on; nothing is
/// parked. An id the compositor never knew takes nothing back.
#[test]
fn stop_on_a_row_takes_its_tree_back_and_touches_nothing_else() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert!(under(&mut cu, "chat", "r0", "chat").allowed);
    assert!(under(&mut cu, "child", "r1", "chat").allowed);
    assert!(register(&mut cu, "other", "r1").allowed);
    let hands = mint(&mut cu, "child", Some("r1"), ALL.to_vec()).unwrap();
    let space = cu.mint(s("child"), vec![Capability::Space], None).unwrap();
    assert_eq!(screen(&h, &hands.token), None);
    let left = tray.take_back_screen(s("chat")).unwrap();
    assert_eq!(left.iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["other"], "answers what is left");
    assert!(!allows(&h, "child", "r1") && !allows(&h, "chat", "r0") && !alive(&h, &hands.token));
    assert!(alive(&h, &space.token), "its agent space's grant goes on");
    assert_eq!(under(&mut cu, "child", "r2", "chat"), Answer::no("taken_back"));
    assert_eq!(under(&mut cu, "sibling", "r1", "chat"), Answer::no("taken_back"), "a session of the tree it never saw");
    assert!(allows(&h, "other", "r1"), "another tree is not touched");
    // #EDE-327 (piece B, the reader on the #346 merge): a row's Stop is the
    // same hold on the root as Escape's, kept by the grants service, so a
    // compositor restart does not forget it.
    let held = |root: &str| {
        let root = ede_grants::Root::new(root).unwrap();
        h.with(move |ede| [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead].map(|p| ede.ipc.consent.grants.held(&root, p)))
    };
    assert_eq!((held("chat"), held("other")), ([true; 3], [false; 3]));
    assert!(h.ipc().park_session(None).unwrap().is_empty(), "nothing is parked");
    // An id the compositor never pinned or registered: nothing taken back.
    assert_eq!(tray.take_back_screen(s("never")).unwrap().len(), 1);
    assert!(register(&mut cu, "never", "r1").allowed);
    assert_eq!(prompts(&h), 0, "nothing is ever asked");
}

/// ATTACK (#EDE-340): nobody but the shell the compositor started learns
/// which trees are registered, or takes one back: not the app the person
/// allowed, not another holder of the root token, not a run's own grant,
/// not a space grant, not a channel on another root connection (nor an
/// anonymous connection: `anonymous.rs`, `space_grants.rs`); and no one
/// else hears that they changed.
#[test]
fn only_the_shell_reads_or_takes_back_and_hears() {
    let h = harness();
    let mut cu = app(&h);
    let mut tray = shell(&h);
    tray.subscribe().unwrap();
    let mut root = h.ipc();
    root.subscribe().unwrap();
    assert!(register(&mut cu, "run-a", "r1").allowed);
    let hands = mint(&mut cu, "run-a", Some("r1"), ALL.to_vec()).unwrap();
    let space = cu.mint(s("run-a"), vec![Capability::Space], None).unwrap();
    for (who, client) in [("the app", &mut cu), ("a root token", &mut h.ipc()), ("the run", &mut h.ipc_with(hands.token.clone()).unwrap()), ("its space grant", &mut h.ipc_with(space.token).unwrap())] {
        assert_eq!(code(client.screen_runs()), Some(ErrorCode::Forbidden), "{who} reads");
        assert_eq!(code(client.take_back_screen(s("run-a"))), Some(ErrorCode::Forbidden), "{who} takes back");
    }
    let held = root.hello.capabilities.clone();
    let (mut channel, _) = root.open_channel(None, held.clone(), None).unwrap();
    assert_eq!(code(channel.screen_runs()), Some(ErrorCode::Forbidden));
    assert_eq!(code(channel.take_back_screen(s("run-a"))), Some(ErrorCode::Forbidden));
    // The shell's own channel (its capture loop's connection) is the shell's.
    let (mut own, _) = tray.open_channel(None, held, None).unwrap();
    assert_eq!(own.screen_runs().unwrap().len(), 1);
    assert!(allows(&h, "run-a", "r1"));
    // The shell hears that they changed, and nothing of what.
    let heard = loop {
        let event = tray.next_event().unwrap();
        if event.kind == ede_protocol::events::SCREEN_RUNS {
            break event;
        }
    };
    assert!(heard.data.is_null(), "{heard:?}");
    // The other root subscriber: the lock's word comes, theirs never did.
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    loop {
        let event = root.next_event().unwrap();
        assert_ne!(event.kind, ede_protocol::events::SCREEN_RUNS);
        if event.kind == ede_protocol::events::SESSION_LOCKED {
            break;
        }
    }
}

/// Who may say it: `true` never from a process the compositor did not
/// examine as the signed app; `false` from any process outside a space.
#[test]
fn only_the_signed_app_says_it_listens() {
    let h = harness();
    let mut other = h.ipc();
    assert_eq!(code(other.voice_listening(true)), Some(ErrorCode::Forbidden), "an unexamined peer's true");
    let start = generation(&h).unwrap();
    assert!(other.voice_listening(false).unwrap() > start, "anyone outside a space may close");
    assert!(generation(&h).is_some(), "but only a declared hearing app stays not listening");
}

/// The app says its state again every few seconds on the same connection:
/// the same state is no event (no generation, nothing ended); `false` then
/// `true` (a call's end) is one.
#[test]
fn the_same_state_again_is_no_event() {
    let h = harness();
    let mut cu = app(&h);
    let mut hearing = h.ipc();
    let on = hearing.voice_listening(true).unwrap();
    assert_eq!(hearing.voice_listening(true).unwrap(), on);
    let off = hearing.voice_listening(false).unwrap();
    assert_eq!(hearing.voice_listening(false).unwrap(), off, "muted again: nothing new");
    let back = hearing.voice_listening(true).unwrap();
    assert!(spoken(&mut cu, "call", "r1", Permission::VoiceScreenRead).allowed);
    assert_eq!(hearing.voice_listening(true).unwrap(), back);
    assert!(h.with(|ede| ede.screen_run.sees(&s("call"), Some(&r("r1")))), "a restated true ends nothing");
    // A call's end: false then true, one event, listening after it.
    let ended = hearing.voice_listening(false).unwrap();
    assert_eq!(ended, back + 1);
    assert_eq!(hearing.voice_listening(true).unwrap(), ended);
    assert!(!h.with(|ede| ede.screen_run.sees(&s("call"), Some(&r("r1")))));
    assert_eq!(generation(&h), Some(ended));
}

/// #459 (reader): after an update the old app's executable reads
/// "… (deleted)": any signed app's say clears every gone one.
#[test]
fn any_signed_apps_say_clears_a_gone_app() {
    let h = harness();
    let _cu = app(&h);
    h.with(|ede| {
        ede.screen_run.hearing_gone.insert("/usr/lib/exponential/exponential (deleted)".into());
    });
    assert_eq!(generation(&h), None);
    let mut hearing = h.ipc();
    hearing.voice_listening(true).unwrap();
    assert!(generation(&h).is_some());
}

/// #EDE-327 (piece B): the app's check before each screen action answers
/// for that chat: allowed while registered, taken back after its Stop
/// (another chat untouched), allowed again only by the person's "Allow
/// again"; a session it never registered is not allowed.
#[test]
fn the_holds_check_answers_per_chat() {
    use ede_protocol::HoldReason;
    let h = harness();
    let mut cu = app(&h);
    assert!(register(&mut cu, "chat-a", "r1").allowed);
    assert!(register(&mut cu, "chat-b", "r1").allowed);
    let mut holds = |cu: &mut Client, session: &str| cu.screen_run_holds(&s(session), &s(session), Permission::ComputerUse).unwrap().reason;
    assert_eq!(holds(&mut cu, "chat-a"), HoldReason::Allowed);
    assert_eq!(holds(&mut cu, "never-registered"), HoldReason::NotAllowed);
    // The same process asks on a fresh connection.
    let mut fresh = app(&h);
    assert_eq!(holds(&mut fresh, "chat-a"), HoldReason::Allowed, "any connection of the registering process");
    h.with(|ede| ede.screen_run_taken_back(&s("chat-a"), "the tray's Stop"));
    assert_ne!(holds(&mut cu, "chat-a"), HoldReason::Allowed, "after its Stop");
    assert!(!register(&mut cu, "chat-a", "r2").allowed, "a Stop holds until the person allows again");
    assert_eq!(holds(&mut cu, "chat-b"), HoldReason::Allowed, "another chat keeps the screen");
    h.with(|ede| ede.screen_allow_again("chat-a"));
    assert!(register(&mut cu, "chat-a", "r3").allowed);
    assert_eq!(holds(&mut cu, "chat-a"), HoldReason::Allowed);
    // The capturer (Screen memory) under Agent space only: nothing read.
    let capturer = SessionId::new(ede_protocol::CAPTURER).unwrap();
    let mut capture = |cu: &mut Client| cu.screen_run_holds(&capturer, &capturer, Permission::VoiceScreenRead).unwrap().reason;
    assert_eq!(capture(&mut cu), HoldReason::Allowed);
    cu.set_space_only(true).unwrap();
    assert_eq!(capture(&mut cu), HoldReason::SpaceOnly);
}

/// #459: a process that answers each `voice_listening` the test hands it
/// (the call in `go.<pid>.<i>`, its reply in `out.<pid>.<i>`), on one
/// connection of its own, after its hello with the root token (as the
/// app says it).
const PY_VOICE: &str = "import os, socket, struct, time\nif os.environ.get('V459_UNDUMP'):\n    import ctypes\n    assert ctypes.CDLL(None, use_errno=True).prctl(4, 0, 0, 0, 0) == 0\ns = socket.socket(socket.AF_UNIX)\ns.connect(os.environ['V459_SOCKET'])\nd = os.environ['V459_DIR']\np = os.getpid()\ndef exact(n):\n    b = b''\n    while len(b) < n:\n        c = s.recv(n - len(b))\n        if not c:\n            raise SystemExit('closed')\n        b += c\n    return b\nif os.environ.get('V459_HELLO'):\n    hello = open(os.path.join(d, 'hello'), 'rb').read()\n    s.sendall(struct.pack('<I', len(hello)) + hello)\n    exact(struct.unpack('<I', exact(4))[0])\ni = 0\nwhile True:\n    go = os.path.join(d, 'go.%d.%d' % (p, i))\n    while not os.path.exists(go):\n        time.sleep(0.01)\n    call = open(go, 'rb').read()\n    s.sendall(struct.pack('<I', len(call)) + call)\n    body = exact(struct.unpack('<I', exact(4))[0])\n    out = os.path.join(d, 'out.%d.%d' % (p, i))\n    open(out + '.part', 'wb').write(body)\n    os.rename(out + '.part', out)\n    i += 1\n";

/// Processes running [`PY_VOICE`]: the compositor's helpers, or one by hand.
struct Voice {
    dir: tempfile::TempDir,
    listener: std::os::unix::net::UnixListener,
    said: std::collections::HashMap<u32, usize>,
    env: Vec<(String, String)>,
    argv: Vec<String>,
}

impl Voice {
    fn new(h: &Harness, python: &std::path::Path) -> Voice {
        let dir = tempfile::tempdir().unwrap();
        let root = h.with(|ede| ede.ipc.root_grant().token);
        let hello = serde_json::to_vec(&ede_protocol::Call { id: 0, request: Request::Hello { version: ede_protocol::PROTOCOL_VERSION, token: Some(root), runs_on: None } }).unwrap();
        std::fs::write(dir.path().join("hello"), hello).unwrap();
        let sock = dir.path().join("ede.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let env = vec![("V459_SOCKET".to_string(), sock.display().to_string()), ("V459_DIR".to_string(), dir.path().display().to_string())];
        let argv = vec![python.display().to_string(), "-I".into(), "-c".into(), PY_VOICE.into()];
        Voice { dir, listener, said: Default::default(), env, argv }
    }

    /// Started by the compositor as its helper `name`.
    fn helper(&self, h: &Harness, name: &str) {
        self.helper_with(h, name, &[]);
    }

    /// [`Voice::helper`] with `extra` in its environment.
    fn helper_with(&self, h: &Harness, name: &str, extra: &[(&str, &str)]) {
        let mut env = self.env.clone();
        env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        env.push(("V459_HELLO".into(), "1".into()));
        let spec = ede_compositor::helpers::Spec { name: name.into(), argv: self.argv.clone(), channel: None, wayland: None, env };
        h.with(move |ede| ede.start_helpers_with(vec![spec]));
    }

    /// Started by hand (no helper of the compositor's).
    fn by_hand(&self) -> std::process::Child {
        std::process::Command::new(&self.argv[0]).args(&self.argv[1..]).envs(self.env.iter().cloned()).env("V459_HELLO", "1").stdout(std::process::Stdio::null()).spawn().unwrap()
    }

    /// Process `pid` says `listening`: the compositor's reply.
    fn say(&mut self, h: &Harness, pid: u32, listening: bool) -> serde_json::Value {
        let i = *self.said.entry(pid).and_modify(|n| *n += 1).or_insert(0);
        let call = serde_json::to_vec(&ede_protocol::Call { id: i as u64 + 1, request: Request::VoiceListening { listening } }).unwrap();
        let go = self.dir.path().join(format!("go.{pid}.{i}"));
        std::fs::write(self.dir.path().join("part"), call).unwrap();
        std::fs::rename(self.dir.path().join("part"), &go).unwrap();
        let out = self.dir.path().join(format!("out.{pid}.{i}"));
        let deadline = Instant::now() + Duration::from_secs(20);
        while !out.exists() {
            assert!(Instant::now() < deadline, "process {pid} never said what it was answered");
            if let Ok((stream, _)) = self.listener.accept() {
                h.with(move |ede| ede.ipc_insert(stream));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap()
    }
}

fn python() -> Option<std::path::PathBuf> {
    let found = std::fs::canonicalize("/usr/bin/python3").ok();
    if found.is_none() {
        eprintln!("skipped: no /usr/bin/python3");
    }
    found
}

fn helper_pid(h: &Harness, name: &'static str) -> Option<u32> {
    h.with(move |ede| ede.helpers.running.iter().find(|r| r.spec.name == name).and_then(|r| r.child.as_ref()).map(|c| c.id()))
}

fn replied(said: &serde_json::Value) -> bool {
    said["type"] == "reply"
}

fn forbidden(said: &serde_json::Value) -> bool {
    said["type"] == "error" && said["error"]["code"] == "forbidden"
}

/// A harness whose Yama reads `scope` (the check does not depend on the
/// machine's).
fn harness_with_yama(scope: &str) -> (Harness, tempfile::TempDir) {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ptrace_scope");
    std::fs::write(&path, scope).unwrap();
    h.with(move |ede| ede.ipc.consent.ptrace_scope_path = Some(path));
    (h, dir)
}

/// #459 (the default eDE mode): the Exponential app the compositor started
/// itself is root and never examined, and still the hearing app, by its
/// spawn record: its `false` stands (a spoken run and a voice run that
/// start after the Mute are refused, the voice hold check carries no
/// generation) and said again is no new closing event; its `true` lifts
/// it; the lock is not listening.
#[test]
fn the_app_the_compositor_started_mutes_and_its_mute_stands() {
    let Some(python) = python() else { return };
    let (h, _yama) = harness_with_yama("1");
    let mut voice = Voice::new(&h, &python);
    voice.helper(&h, ede_compositor::helpers::APP);
    let app_pid = helper_pid(&h, ede_compositor::helpers::APP).unwrap();
    let said = voice.say(&h, app_pid, false);
    assert!(replied(&said), "{said}");
    assert_eq!(generation(&h), None, "its false stands: the voice hold check carries no generation");
    let closed = h.with(|ede| ede.screen_run.listening_generation);
    assert!(replied(&voice.say(&h, app_pid, false)));
    assert_eq!(h.with(|ede| ede.screen_run.listening_generation), closed, "muted again (the 5 s restate): no new closing event");
    let mut cu = app(&h);
    let refused = spoken(&mut cu, "said", "r1", Permission::ComputerUse);
    assert_eq!((refused.allowed, refused.reason.as_deref()), (false, Some("not_listening")), "a spoken run that starts after the Mute");
    assert_eq!(cu.confirm_screen_run_as(s("call"), r("r1"), s("chat"), Permission::VoiceScreenRead).unwrap().reason.as_deref(), Some("not_listening"));
    let said = voice.say(&h, app_pid, true);
    assert!(replied(&said), "its true is accepted: {said}");
    assert!(generation(&h).is_some(), "listening again");
    assert!(spoken(&mut cu, "said", "r2", Permission::ComputerUse).allowed);

    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert_eq!(generation(&h), None, "the lock: not listening until the app says so");
}

/// #459: the app restarted while muted comes back not listening until the
/// new one says `true`; the old one's spawn record goes with its reaping,
/// so its (pid, start) is never the app again: a process by hand (a
/// launched app) is refused `true`.
#[test]
fn a_muted_app_restarted_is_not_listening_and_its_old_record_is_gone() {
    let Some(python) = python() else { return };
    let (h, _yama) = harness_with_yama("1");
    let mut voice = Voice::new(&h, &python);
    voice.helper(&h, ede_compositor::helpers::APP);
    let old = h.with(|ede| ede.helpers.app_process()).unwrap();
    assert!(replied(&voice.say(&h, old.pid, false)));
    // Safety: kill has no memory preconditions; `old.pid` is the harness's own unreaped child.
    unsafe { libc::kill(old.pid as i32, libc::SIGKILL) };
    wait("the app's end is reaped and it starts again", || {
        h.with(move |ede| {
            ede.helpers_tick();
            ede.helpers.app_process().is_some_and(|now| now != old)
        })
    });
    let now = h.with(|ede| ede.helpers.app_process()).unwrap();
    let (pid, start) = (old.pid, old.start);
    assert!(!h.with(move |ede| ede.helpers.app_process().is_some_and(|a| (a.pid, a.start) == (pid, start))), "the old record went with its reaping");
    assert_eq!(generation(&h), None, "came back not listening");
    let mut by_hand = voice.by_hand();
    let said = voice.say(&h, by_hand.id(), true);
    assert_eq!(said["type"], "error", "a process the compositor did not start as the app (its hello with the root token is refused too): {said}");
    let _ = by_hand.kill();
    let _ = by_hand.wait();
    assert_eq!(generation(&h), None);
    assert!(replied(&voice.say(&h, now.pid, true)));
    assert!(generation(&h).is_some(), "the new app's true lifts it");
}

/// #459: no other helper the compositor started (the shell, the portal,
/// polkit, the secrets helper, the lock client) says it listens; any of
/// them may still close, as any process outside a space may, without it
/// standing. With Yama at 0 not even the app is taken at its word.
#[test]
fn only_the_app_helper_says_it_listens_and_only_under_yama() {
    let Some(python) = python() else { return };
    let (h, yama) = harness_with_yama("1");
    let mut voice = Voice::new(&h, &python);
    voice.helper(&h, "exponential-shell");
    let shell_pid = helper_pid(&h, "exponential-shell").unwrap();
    let said = voice.say(&h, shell_pid, true);
    assert!(forbidden(&said), "{said}");
    let start = generation(&h).unwrap();
    assert!(replied(&voice.say(&h, shell_pid, false)));
    assert!(h.with(|ede| ede.screen_run.listening_generation) > start, "a closing event");
    assert!(generation(&h).is_some(), "but it does not stand");

    std::fs::write(yama.path().join("ptrace_scope"), "0").unwrap();
    voice.helper(&h, ede_compositor::helpers::APP);
    let app_pid = helper_pid(&h, ede_compositor::helpers::APP).unwrap();
    assert!(forbidden(&voice.say(&h, app_pid, true)), "Yama 0: any program may attach to it");
}

/// #459 meets #EDE-375: the app makes itself non-dumpable, so the
/// compositor reads neither its executable nor its mappings; its Mute
/// still stands, by its spawn record, no tracer, Yama, and its
/// `/proc/<pid>` files being root's while it runs as the person (no exec since).
#[test]
fn a_non_dumpable_app_the_compositor_started_mutes_too() {
    let Some(python) = python() else { return };
    let (h, _yama) = harness_with_yama("1");
    let mut voice = Voice::new(&h, &python);
    voice.helper_with(&h, ede_compositor::helpers::APP, &[("V459_UNDUMP", "1")]);
    let app_pid = helper_pid(&h, ede_compositor::helpers::APP).unwrap();
    let said = voice.say(&h, app_pid, false);
    assert!(replied(&said), "{said}");
    assert_eq!(std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(format!("/proc/{app_pid}/status")).unwrap()), 0, "it is non-dumpable");
    assert!(std::fs::read_link(format!("/proc/{app_pid}/exe")).is_err(), "its executable cannot be read");
    assert_eq!(generation(&h), None, "its false stands");
    let mut cu = app(&h);
    let refused = spoken(&mut cu, "said", "r1", Permission::ComputerUse);
    assert_eq!((refused.allowed, refused.reason.as_deref()), (false, Some("not_listening")));
    assert!(replied(&voice.say(&h, app_pid, true)), "its true is accepted");
    assert!(generation(&h).is_some());
}

/// #459 (the reader's SIGTERM lead): an APP helper that never started (its
/// spawn failed) has no spawn record, is no hearing app, and ticking,
/// reaping and dropping the helpers signals nothing: this test's own
/// process group (shared with every helper, none calls setpgid) lives on.
#[test]
fn an_app_helper_that_never_started_is_no_one_and_signals_nothing() {
    let h = harness();
    let spec = ede_compositor::helpers::Spec { name: ede_compositor::helpers::APP.into(), argv: vec!["/nonexistent/exponential-app".into()], channel: None, wayland: None, env: vec![] };
    h.with(move |ede| ede.start_helpers_with(vec![spec]));
    assert_eq!(h.with(|ede| ede.helpers.app_process()), None, "no child, no record");
    for _ in 0..3 {
        h.with(|ede| ede.helpers_tick());
    }
    assert_eq!(h.with(|ede| ede.helpers.app_process()), None);
    let mut other = h.ipc();
    assert_eq!(code(other.voice_listening(true)), Some(ErrorCode::Forbidden), "no app to be");
    drop(other);
    drop(h);
    // Still here: a stray kill(0, …) would have ended this test's group.
    std::thread::sleep(Duration::from_millis(200));
}

/// #459 (reader): while the app the compositor started is not taken at its
/// word (here Yama 0), its Mute still stands, by its spawn record: a
/// spoken run after it is refused; its `true` stays refused until the
/// conditions hold again, then lifts. A process the compositor did not
/// start as the app leaves no standing state with its `false`.
#[test]
fn a_mute_from_the_refused_app_child_stands_and_only_it() {
    let Some(python) = python() else { return };
    let (h, yama) = harness_with_yama("0");
    let mut voice = Voice::new(&h, &python);
    voice.helper(&h, ede_compositor::helpers::APP);
    let app_pid = helper_pid(&h, ede_compositor::helpers::APP).unwrap();
    assert!(replied(&voice.say(&h, app_pid, false)));
    assert_eq!(generation(&h), None, "its Mute stands although it is refused");
    let mut cu = app(&h);
    let refused = spoken(&mut cu, "said", "r1", Permission::ComputerUse);
    assert_eq!((refused.allowed, refused.reason.as_deref()), (false, Some("not_listening")));
    assert!(forbidden(&voice.say(&h, app_pid, true)), "its true keeps every condition");
    assert_eq!(generation(&h), None, "still muted: the closed side");
    std::fs::write(yama.path().join("ptrace_scope"), "1").unwrap();
    assert!(replied(&voice.say(&h, app_pid, true)), "the conditions hold again");
    assert!(generation(&h).is_some(), "its true lifts it");

    // Not the spawn record: its false closes, nothing stands.
    let mut by_hand = voice.by_hand();
    let start = generation(&h).unwrap();
    let said = voice.say(&h, by_hand.id(), false);
    let _ = by_hand.kill();
    let _ = by_hand.wait();
    assert!(replied(&said), "anyone outside a space may close: {said}");
    assert!(h.with(|ede| ede.screen_run.listening_generation) > start, "a closing event");
    assert!(generation(&h).is_some(), "but no standing state");
}
