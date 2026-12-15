//! #EXP-2804: `confirm_screen_run`, one run's use of the person's screen.
//! Without the person's yes for its session, a computer-use grant neither
//! holds `input:person` nor captures the person's outputs and windows;
//! ePilot's screen memory (`epilot`) keeps its capture. The yes ends on
//! `end_screen_run`, the tray's Stop, the person's Escape during a hold
//! and the asking connection's end, with the session's `input:person`
//! grants. The question itself: one at a time, none while locked, a
//! timeout, busy after a no, closed with its asker.
//!
//! The prompt is the compositor's own sealed prompt; here either the
//! test's answer (`screen_run.answer_with`) or a stand-in process that
//! never answers.

mod common;

use std::{
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

use common::Session;
use ede_compositor::{backend::headless::Harness, screen_run::TIMEOUT, Config};
use ede_protocol::{prompt::screen_run::Answer, CaptureTarget, Capability, Client, Error, ErrorCode, InputEvent, Request, SessionId};
use smithay::backend::input::KeyState;

const KEY_ESC: u32 = 1;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

fn s(id: &str) -> SessionId {
    SessionId::new(id).unwrap()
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

fn screen(h: &Harness, token: &ede_protocol::Token) -> Option<ErrorCode> {
    let mut run = h.ipc_with(token.clone()).expect("the grant is alive");
    code(run.capture(CaptureTarget::Output { name: "HEADLESS-1".into() }))
}

fn answer_with(h: &Harness, yes: Option<bool>) {
    h.with(move |ede| ede.screen_run.answer_with = yes);
}

fn allows(h: &Harness, id: &str) -> bool {
    let id = s(id);
    h.with(move |ede| ede.screen_run.allows(&id))
}

fn alive(h: &Harness, token: &ede_protocol::Token) -> bool {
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

#[test]
fn without_a_yes_computer_use_neither_drives_nor_sees_the_persons_screen() {
    let h = harness();
    let mut cu = app(&h);
    assert_eq!(code(cu.mint(s("run-a"), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None)), Some(ErrorCode::Forbidden), "input:person needs the person's yes");
    let looks = cu.mint(s("run-a"), vec![Capability::Capture, Capability::Ui], None).unwrap();
    assert_eq!(screen(&h, &looks.token), Some(ErrorCode::Forbidden), "capture of the person's output needs the yes");
    // A channel opened on it holds no input:person either.
    let memory = cu.mint(s("epilot"), vec![Capability::Capture, Capability::Ui], None).unwrap();
    assert_eq!(screen(&h, &memory.token), None, "the screen memory keeps its capture");
    // The shell's own mint and the root connection are not computer use's.
    let shells = h.ipc().mint(s("run-a"), vec![Capability::InputPerson], None);
    assert!(shells.is_ok());

    answer_with(&h, Some(false));
    assert_eq!(cu.confirm_screen_run(s("run-a"), "Book the train").unwrap(), Answer::no("declined"));
    assert_eq!(code(cu.mint(s("run-a"), vec![Capability::InputPerson], None)), Some(ErrorCode::Forbidden));

    answer_with(&h, Some(true));
    assert_eq!(cu.confirm_screen_run(s("run-a"), "Book the train").unwrap(), Answer::yes());
    let hands = cu.mint(s("run-a"), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None).expect("allowed for this run");
    assert_eq!(screen(&h, &looks.token), None, "the run sees the screen now");
    assert_eq!(code(cu.mint(s("run-b"), vec![Capability::InputPerson], None)), Some(ErrorCode::Forbidden), "only the run the person allowed");
    // A channel of another session on the allowed grant: not allowed.
    let mut run = h.ipc_with(hands.token.clone()).unwrap();
    assert_eq!(code(run.call(Request::OpenChannel { session_id: Some(s("run-b")), capabilities: vec![Capability::InputPerson], expires_at: None })), Some(ErrorCode::Forbidden));
    drop(run);

    cu.end_screen_run(s("run-a")).unwrap();
    assert!(!allows(&h, "run-a"));
    assert!(!alive(&h, &hands.token), "its input:person grant ended with the yes");
    assert!(alive(&h, &looks.token), "a grant without input:person stays");
    assert_eq!(screen(&h, &looks.token), Some(ErrorCode::Forbidden), "and sees nothing again");
}

#[test]
fn only_a_root_grant_asks_and_a_space_never() {
    let h = harness();
    answer_with(&h, Some(true));
    let run = h.ipc().mint(s("run-a"), vec![Capability::Ui], None).unwrap();
    let mut run = h.ipc_with(run.token).unwrap();
    assert_eq!(code(run.confirm_screen_run(s("run-a"), "x")), Some(ErrorCode::Forbidden));
    assert_eq!(code(run.end_screen_run(s("run-a"))), Some(ErrorCode::Forbidden));
    assert!(!allows(&h, "run-a"));
}

#[test]
fn the_trays_stop_the_persons_escape_and_the_askers_end_each_end_the_yes() {
    let h = harness();
    answer_with(&h, Some(true));
    let mut cu = app(&h);

    // The tray's Stop (the shell's park_session).
    assert!(cu.confirm_screen_run(s("run-stop"), "a").unwrap().allowed);
    let hands = cu.mint(s("run-stop"), vec![Capability::InputPerson], None).unwrap();
    let _ = h.ipc().park_session(Some((s("run-stop"), true)));
    assert!(!allows(&h, "run-stop") && !alive(&h, &hands.token), "Stop ends the run's use of the screen");

    // The person's Escape during the run's hold.
    assert!(cu.confirm_screen_run(s("run-esc"), "b").unwrap().allowed);
    let hands = cu.mint(s("run-esc"), vec![Capability::InputPerson], None).unwrap();
    let mut run = h.ipc_with(hands.token.clone()).unwrap();
    run.hold_input().unwrap();
    run.input(InputEvent::Key { key: 30, pressed: true }).unwrap();
    run.input(InputEvent::Key { key: 30, pressed: false }).unwrap();
    h.with(|ede| ede.keyboard_key((KEY_ESC + 8).into(), KeyState::Pressed, 0));
    h.with(|ede| ede.keyboard_key((KEY_ESC + 8).into(), KeyState::Released, 0));
    assert!(!allows(&h, "run-esc"), "Escape takes the screen back");
    assert!(!alive(&h, &hands.token));
    assert!(run.input(InputEvent::Key { key: 30, pressed: true }).is_err(), "the run's hands are gone");
    drop(run);

    // The asking connection's end.
    let mut other = app(&h);
    assert!(other.confirm_screen_run(s("run-conn"), "c").unwrap().allowed);
    let hands = other.mint(s("run-conn"), vec![Capability::InputPerson], None).unwrap();
    drop(other);
    wait("the asker's end ends its yes", || !allows(&h, "run-conn"));
    assert!(!alive(&h, &hands.token));
    // The other app's yes is its own.
    assert!(cu.confirm_screen_run(s("run-d"), "d").unwrap().allowed);
    assert!(allows(&h, "run-d"));
}

#[test]
fn none_is_asked_while_locked() {
    let h = harness();
    answer_with(&h, Some(true));
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(h.with(|ede| ede.is_locked()));
    let mut cu = app(&h);
    assert_eq!(cu.confirm_screen_run(s("run-a"), "x").unwrap(), Answer::no("locked"));
    assert!(!allows(&h, "run-a"));
}

/// A prompt that shows and never answers.
fn silent_prompt(h: &Harness) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("exponential-sealed");
    std::fs::write(&path, "#!/bin/sh\nexec sleep 600\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = path.to_string_lossy().into_owned();
    h.with(move |ede| ede.prompts.binary = Some(path));
    dir
}

fn open(h: &Harness) -> bool {
    h.with(|ede| ede.screen_run.open.is_some())
}

fn prompts(h: &Harness) -> usize {
    h.with(|ede| {
        ede.sealed_prompts_tick();
        ede.prompts.open.len()
    })
}

#[test]
fn one_question_at_a_time_a_timeout_then_busy() {
    let h = harness();
    let _dir = silent_prompt(&h);
    let mut first = app(&h);
    let asked = std::thread::spawn(move || first.confirm_screen_run(s("run-a"), "the long one").unwrap());
    wait("the question opens", || open(&h));
    assert_eq!(prompts(&h), 1, "the compositor's own sealed prompt");

    let mut second = app(&h);
    assert_eq!(code(second.confirm_screen_run(s("run-b"), "x")), Some(ErrorCode::Conflict), "one question at a time");

    h.with(|ede| {
        if let Some(p) = ede.screen_run.open.as_mut() {
            p.since = Instant::now() - TIMEOUT - Duration::from_secs(1);
        }
        ede.screen_run_tick();
    });
    assert_eq!(asked.join().unwrap(), Answer::no("timeout"));
    wait("the prompt is gone", || prompts(&h) == 0);
    assert!(!allows(&h, "run-a"));
    // An unanswered prompt is a no: the seat waits a moment.
    assert_eq!(second.confirm_screen_run(s("run-b"), "x").unwrap(), Answer::no("busy"));
}

#[test]
fn the_askers_end_closes_its_question() {
    let h = harness();
    let _dir = silent_prompt(&h);
    let mut cu = app(&h);
    cu.set_call_timeout(Duration::from_secs(2));
    // The asker gives up and its connection ends with the thread.
    let gave_up = std::thread::spawn(move || cu.call(Request::ConfirmScreenRun { session: s("run-a"), summary: "x".into() }).is_err());
    wait("the question opens", || open(&h) && prompts(&h) == 1);
    assert!(gave_up.join().unwrap(), "no answer came");
    wait("the question closes with its asker", || !open(&h) && prompts(&h) == 0);
    assert!(!allows(&h, "run-a"));
}

#[test]
fn without_a_prompt_installed_it_is_unavailable() {
    let h = harness();
    h.with(|ede| ede.prompts.binary = Some("/nonexistent/exponential-sealed".into()));
    let mut cu = app(&h);
    let answer = cu.confirm_screen_run(s("run-a"), "x").unwrap();
    assert!(!answer.allowed);
    assert!(matches!(answer.reason.as_deref(), Some("unavailable") | Some("declined")), "{answer:?}");
    assert!(!allows(&h, "run-a"));
}
