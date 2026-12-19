//! #EXP-2804: `confirm_screen_run`, one run's use of the person's screen.
//! The yes is for (session, run): only computer-use grants minted for that
//! run (and channels on them) capture or control the person's desk; the
//! principal's own root connection sees it (screen memory) and controls
//! nothing. The yes ends, with its grants at once, on `end_screen_run`,
//! the tray's Stop, the person's Escape during a hold, the asking
//! connection's end, ten idle minutes and another run's question; the
//! person's Escape or Stop declines that run for good and the session for
//! 30 s. The permissions in force are the shell's to read (#EDE-340). The question: one at a time, none while locked, a timeout, a
//! backoff for unanswered ones that never pauses the seat.
//!
//! The prompt is the compositor's own sealed prompt; here either the
//! test's answer (`screen_run.answer_with`) or a stand-in process that
//! never answers (the real one: `sealed_prompts.rs`).

mod common;

use std::{
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

use common::Session;
use ede_compositor::{
    backend::headless::Harness,
    screen_run::{At, BACKOFF, IDLE, TAKEN_BACK_SESSION, TIMEOUT},
    Config,
};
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

fn answer_with(h: &Harness, yes: Option<bool>) {
    h.with(move |ede| ede.screen_run.answer_with = yes);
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

const ALL: [Capability; 3] = [Capability::Capture, Capability::InputPerson, Capability::Ui];

#[test]
fn a_run_without_a_yes_neither_drives_nor_sees_the_persons_screen() {
    let h = harness();
    let mut cu = app(&h);
    assert_eq!(code(mint(&mut cu, "run-a", Some("r1"), ALL.to_vec())), Some(ErrorCode::Forbidden), "input:person needs the person's yes");
    let looks = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Capture, Capability::Ui]).unwrap();
    assert_eq!(screen(&h, &looks.token), Some(ErrorCode::Forbidden), "a run's capture of the person's output needs the yes");
    // Review P2: no session name is exempt; the app's own connection sees.
    let named = mint(&mut cu, "epilot", None, vec![Capability::Capture, Capability::Ui]).unwrap();
    assert_eq!(screen(&h, &named.token), Some(ErrorCode::Forbidden), "a grant named like the screen memory is a run like any other");
    assert_eq!(capture(&mut cu), None, "the principal's own connection sees the screen (screen memory)");
    // The shell's own mint is not computer use's.
    assert!(h.ipc().mint(s("run-a"), vec![Capability::InputPerson], None).is_ok());

    answer_with(&h, Some(false));
    assert_eq!(cu.confirm_screen_run(s("run-a"), r("r1"), "Book the train").unwrap(), Answer::no("declined"));
    assert_eq!(code(mint(&mut cu, "run-a", Some("r1"), vec![Capability::InputPerson])), Some(ErrorCode::Forbidden));

    answer_with(&h, Some(true));
    assert_eq!(cu.confirm_screen_run(s("run-a"), r("r1"), "Book the train").unwrap(), Answer::yes());
    let hands = mint(&mut cu, "run-a", Some("r1"), ALL.to_vec()).expect("allowed for this run");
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
        assert!(!alive(&h, token), "the run's {name} grant ended with the yes, at once");
    }
}

/// Review P1, P3: on the person's desk, input, the hold, the clipboard and
/// the window ops are a run's with a yes; the principal's own connection
/// does none of them, nor a run's `ui` grant without the yes.
#[test]
fn control_of_the_persons_desk_is_a_run_with_a_yes() {
    let h = harness();
    let mut person_app = Session::connect(h.connect());
    person_app.keyboard();
    let t = person_app.toplevel("notes");
    person_app.draw(&t, 300, 200, 0xff33_55aa);
    let window = h.ipc().windows().unwrap()[0].id.clone();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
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
    refused(&mut cu, &window, "the principal's own connection, though a run has a yes");
    assert_eq!(code(cu.call(Request::OpenChannel { session_id: None, capabilities: ALL.to_vec(), expires_at: None })), Some(ErrorCode::Forbidden), "no channel of the root grant itself");
    assert_eq!(capture(&mut cu), None, "it sees the screen (screen memory)");
    assert!(cu.windows().is_ok());

    // A run's ui grant without a yes, and one of the allowed session's other run.
    for (session, run) in [("run-b", "r1"), ("run-a", "r2")] {
        let grant = mint(&mut cu, session, Some(run), vec![Capability::Ui]).unwrap();
        refused(&mut h.ipc_with(grant.token).unwrap(), &window, &format!("{session}/{run} without a yes"));
    }
    // The allowed run: a ui grant alone focuses; input:person types.
    let ui = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Ui]).unwrap();
    let mut ui = h.ipc_with(ui.token).unwrap();
    ui.focus(window.clone()).expect("the allowed run focuses");
    let hands = mint(&mut cu, "run-a", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let mut hands = h.ipc_with(hands.token).unwrap();
    hands.input(InputEvent::Key { key: 30, pressed: true }).expect("and types");
    hands.input(InputEvent::Key { key: 30, pressed: false }).unwrap();
    cu.end_screen_run(s("run-a")).unwrap();
    assert!(ui.focus(window.clone()).is_err(), "its yes ended: at once");
    assert!(hands.input(InputEvent::Key { key: 30, pressed: true }).is_err());
    // The person's shell (a root connection that is not computer use) is not held to it.
    h.ipc().focus(window).unwrap();
}

/// Review P4: the yes is one run's; another run's question ends it; a run
/// asking again is answered at once; ten idle minutes end it.
#[test]
fn a_yes_is_one_runs_and_ends_when_idle() {
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap().allowed);
    let first = mint(&mut cu, "run-a", Some("r1"), ALL.to_vec()).unwrap();
    // The same run again: yes, without asking the person.
    answer_with(&h, Some(false));
    assert_eq!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap(), Answer::yes());
    // Another run of the session: the first run's yes ends, whatever the answer.
    assert_eq!(cu.confirm_screen_run(s("run-a"), r("r2"), "y").unwrap(), Answer::no("declined"));
    assert!(!allows(&h, "run-a", "r1") && !alive(&h, &first.token), "the earlier run's yes and grants ended");
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-a"), r("r2"), "y").unwrap().allowed);
    let second = mint(&mut cu, "run-a", Some("r2"), ALL.to_vec()).unwrap();
    // Use keeps it; ten minutes without input, hold or capture end it.
    h.with(|ede| ede.screen_run.allowed[0].used = At::now() - IDLE + Duration::from_secs(5));
    assert_eq!(screen(&h, &second.token), None);
    h.with(|ede| ede.screen_run_tick());
    assert!(allows(&h, "run-a", "r2"), "a capture is use");
    h.with(|ede| {
        ede.screen_run.allowed[0].used = At::now() - IDLE - Duration::from_secs(1);
        ede.screen_run_tick();
    });
    assert!(!allows(&h, "run-a", "r2") && !alive(&h, &second.token), "idle: the yes and its grants ended");
}

/// Review P5, and every way the person or the asker ends a yes.
#[test]
fn the_persons_escape_and_stop_take_the_screen_back() {
    let h = harness();
    answer_with(&h, Some(true));
    let mut cu = app(&h);

    // The tray's Stop (the shell's park_session).
    assert!(cu.confirm_screen_run(s("run-stop"), r("r1"), "a").unwrap().allowed);
    let hands = mint(&mut cu, "run-stop", Some("r1"), vec![Capability::InputPerson]).unwrap();
    let _ = h.ipc().park_session(Some((s("run-stop"), true)));
    assert!(!allows(&h, "run-stop", "r1") && !alive(&h, &hands.token), "Stop ends the run's use of the screen");
    assert_eq!(cu.confirm_screen_run(s("run-stop"), r("r1"), "a").unwrap(), Answer::no("declined"), "that run, for good");
    assert_eq!(cu.confirm_screen_run(s("run-stop"), r("r2"), "a").unwrap(), Answer::no("declined"), "the session's next run, for 30 s");
    h.with(|ede| {
        for t in ede.screen_run.taken_back.iter_mut() {
            t.2 = At::now() - TAKEN_BACK_SESSION - Duration::from_secs(1);
        }
    });
    assert_eq!(cu.confirm_screen_run(s("run-stop"), r("r1"), "a").unwrap(), Answer::no("declined"), "that run still");
    assert!(cu.confirm_screen_run(s("run-stop"), r("r2"), "a").unwrap().allowed, "a new run after 30 s");

    // The person's Escape during the run's hold.
    assert!(cu.confirm_screen_run(s("run-esc"), r("r1"), "b").unwrap().allowed);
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
    assert_eq!(cu.confirm_screen_run(s("run-esc"), r("r1"), "b").unwrap(), Answer::no("declined"));
    assert_eq!(cu.confirm_screen_run(s("run-esc"), r("r2"), "b").unwrap(), Answer::no("declined"));

    // The asking connection's end.
    let mut other = app(&h);
    assert!(other.confirm_screen_run(s("run-conn"), r("r1"), "c").unwrap().allowed);
    let hands = mint(&mut other, "run-conn", Some("r1"), vec![Capability::InputPerson]).unwrap();
    drop(other);
    wait("the asker's end ends its yes", || !allows(&h, "run-conn", "r1"));
    assert!(!alive(&h, &hands.token));
    // Another app connection's yes is its own.
    assert!(cu.confirm_screen_run(s("run-d"), r("r1"), "d").unwrap().allowed);
    assert!(allows(&h, "run-d", "r1"));
}

#[test]
fn only_a_root_grant_asks_and_the_lock_ends_every_yes() {
    let h = harness();
    answer_with(&h, Some(true));
    let run = h.ipc().mint(s("run-a"), vec![Capability::Ui], None).unwrap();
    let mut run = h.ipc_with(run.token).unwrap();
    assert_eq!(code(run.confirm_screen_run(s("run-a"), r("r1"), "x")), Some(ErrorCode::Forbidden));
    assert_eq!(code(run.end_screen_run(s("run-a"))), Some(ErrorCode::Forbidden));
    assert!(!allows(&h, "run-a", "r1"));

    // The lock takes the screen back from every run at once.
    let mut cu = app(&h);
    assert!(cu.confirm_screen_run(s("run-l"), r("r1"), "x").unwrap().allowed);
    let hands = mint(&mut cu, "run-l", Some("r1"), ALL.to_vec()).unwrap();
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(h.with(|ede| ede.is_locked()));
    assert!(!allows(&h, "run-l", "r1") && !alive(&h, &hands.token), "the lock ended the yes and its grants");
    assert_eq!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap(), Answer::no("locked"));
    assert!(!allows(&h, "run-a", "r1"));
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

/// This process's backoff step and whether it waits now.
fn backoff(h: &Harness) -> Option<(usize, bool)> {
    h.with(|ede| ede.screen_run.backoff.first().map(|(_, step, until)| (*step, *until > At::now())))
}

fn no_wait(h: &Harness) {
    h.with(|ede| {
        for b in ede.screen_run.backoff.iter_mut() {
            b.2 = At::now();
        }
    });
}

/// Review P6: one question at a time; unanswered ones (a timeout, the
/// asker gone) back the asker off step by step, never the seat; an answer
/// resets it.
#[test]
fn unanswered_questions_back_the_asker_off_and_never_pause_the_seat() {
    let h = harness();
    let _dir = silent_prompt(&h);
    let mut first = app(&h);
    let asked = std::thread::spawn(move || first.confirm_screen_run(s("run-a"), r("r1"), "the long one").unwrap());
    wait("the question opens", || open(&h));
    assert_eq!(prompts(&h), 1, "the compositor's own sealed prompt");
    let mut second = app(&h);
    assert_eq!(code(second.confirm_screen_run(s("run-b"), r("r1"), "x")), Some(ErrorCode::Conflict), "one question at a time");

    h.with(|ede| {
        if let Some(p) = ede.screen_run.open.as_mut() {
            p.since = At::now() - TIMEOUT - Duration::from_secs(1);
        }
        ede.screen_run_tick();
    });
    assert_eq!(asked.join().unwrap(), Answer::no("timeout"));
    wait("the prompt is gone", || prompts(&h) == 0);
    assert!(!allows(&h, "run-a", "r1"));
    assert!(h.with(|ede| ede.prompts.busy_until.is_none()), "an unanswered question does not pause consent, the chooser or Approve");
    assert_eq!(backoff(&h), Some((0, true)), "the asker waits {:?}", BACKOFF[0]);
    assert_eq!(second.confirm_screen_run(s("run-b"), r("r1"), "x").unwrap(), Answer::no("busy"), "the same process, backing off");

    // The asker gone: the next step.
    no_wait(&h);
    let mut third = app(&h);
    third.set_call_timeout(Duration::from_secs(2));
    let gave_up = std::thread::spawn(move || third.call(Request::ConfirmScreenRun { session: s("run-c"), run: r("r1"), summary: "x".into(), continues: None, memory: false, voice: None }).is_err());
    wait("the question opens", || open(&h) && prompts(&h) == 1);
    assert!(gave_up.join().unwrap(), "no answer came");
    wait("the question closes with its asker", || !open(&h) && prompts(&h) == 0);
    assert_eq!(backoff(&h), Some((1, true)), "the asker waits {:?}", BACKOFF[1]);
    assert!(h.with(|ede| ede.prompts.busy_until.is_none()));

    // An answer resets it; the person's no pauses the seat.
    no_wait(&h);
    answer_with(&h, Some(false));
    assert_eq!(second.confirm_screen_run(s("run-b"), r("r1"), "x").unwrap(), Answer::no("declined"));
    assert_eq!(backoff(&h), None);
    assert!(h.with(|ede| ede.prompts.busy_until.is_some_and(|u| u > Instant::now())), "the person's no pauses the seat");
}

/// #EDE-322: the stand-in for the real prompt ([`common::prompt`]).
#[test]
#[ignore = "#EDE-322: a role of the screen-use tests"]
fn role_prompt() {
    common::prompt::role();
}

/// #EDE-322: the display changes under the question (its output's scale):
/// it ends as `display_changed`, neither the person's no (no seat pause)
/// nor the asker's silence (no backoff); the next question is asked.
#[test]
fn a_question_the_display_ended_is_nobodys_no() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = common::prompt::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let mut cu = app(&h);
    let asked = std::thread::spawn(move || cu.confirm_screen_run(s("run-d"), r("r1"), "x").unwrap());
    wait("the prompt never drew", || common::prompt::lines(&out).iter().any(|l| l == "drawn"));
    // As the person's config changes it: a program's `set_output` is
    // refused while the question is up.
    assert_eq!(code(h.ipc().set_output("HEADLESS-1", None, Some(1.5), None)), Some(ErrorCode::Conflict));
    let scale = |h: &Harness, scale: f64| h.with(move |ede| ede.set_output("HEADLESS-1", &ede_compositor::outputs::OutputChange { scale: Some(scale), ..Default::default() })).unwrap();
    scale(&h, 1.5);
    assert_eq!(asked.join().unwrap(), Answer::no("display_changed"));
    wait("the prompt is gone", || prompts(&h) == 0);
    assert!(!allows(&h, "run-d", "r1"));
    assert!(h.with(|ede| ede.prompts.busy_until.is_none_or(|u| u <= Instant::now() + ede_compositor::prompts::BUSY_AFTER_NO)), "the seat pauses longer than its 3 s");
    assert_eq!(backoff(&h), None, "the first one backs the asker off");

    // Read: the second in a row backs it off as an unanswered one.
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    let mut cu = app(&h);
    let asked = std::thread::spawn(move || cu.confirm_screen_run(s("run-d"), r("r1"), "x").unwrap());
    wait("the prompt never drew again", || common::prompt::lines(&out).iter().filter(|l| *l == "drawn").count() == 2);
    scale(&h, 1.0);
    assert_eq!(asked.join().unwrap(), Answer::no("display_changed"));
    assert_eq!(backoff(&h), Some((0, true)), "the second one in a row did not back the asker off");
    wait("the prompt is gone", || prompts(&h) == 0);
    no_wait(&h);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    answer_with(&h, Some(true));
    assert!(app(&h).confirm_screen_run(s("run-d"), r("r1"), "x").unwrap().allowed, "the next question is asked");
}

/// #EXP-2818 (the screen-run clock): the display's ends are kept on the
/// clock that counts sleep, like every other time of a question. Two ends
/// with a suspend longer than `DISPLAY_WINDOW` between them are not "in a
/// row": the second one backs nobody off.
#[test]
fn a_display_end_before_a_suspend_is_not_in_a_row_with_one_after_it() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = common::prompt::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let scale = |h: &Harness, scale: f64| h.with(move |ede| ede.set_output("HEADLESS-1", &ede_compositor::outputs::OutputChange { scale: Some(scale), ..Default::default() })).unwrap();
    let mut cu = app(&h);
    let asked = std::thread::spawn(move || cu.confirm_screen_run(s("run-n"), r("r1"), "x").unwrap());
    wait("the prompt never drew", || common::prompt::lines(&out).iter().any(|l| l == "drawn"));
    scale(&h, 1.5);
    assert_eq!(asked.join().unwrap(), Answer::no("display_changed"));
    wait("the prompt is gone", || prompts(&h) == 0);
    assert_eq!(h.with(|ede| ede.screen_run.display_ends.len()), 1);
    // The machine sleeps past the window.
    h.with(|ede| ede.screen_run.slept += ede_compositor::prompts::DISPLAY_WINDOW + Duration::from_secs(1));
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    let mut cu = app(&h);
    let asked = std::thread::spawn(move || cu.confirm_screen_run(s("run-n"), r("r1"), "x").unwrap());
    wait("the prompt never drew again", || common::prompt::lines(&out).iter().filter(|l| *l == "drawn").count() == 2);
    scale(&h, 1.0);
    assert_eq!(asked.join().unwrap(), Answer::no("display_changed"));
    assert_eq!(backoff(&h), None, "an end from before the sleep made this one the second in a row");
    assert_eq!(h.with(|ede| ede.screen_run.display_ends.len()), 1, "the old end was forgotten");
}

#[test]
fn without_a_prompt_installed_it_is_unavailable() {
    let h = harness();
    h.with(|ede| ede.prompts.binary = Some("/nonexistent/exponential-sealed".into()));
    let mut cu = app(&h);
    let answer = cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap();
    assert!(!answer.allowed);
    assert!(matches!(answer.reason.as_deref(), Some("unavailable")), "{answer:?}");
    assert!(!allows(&h, "run-a", "r1"));
}

/// What stays open to a computer-use grant without a yes (ePilot's process
/// grant, `{capture, ui}`, for the banner, the doctor): the lists and the
/// pointer; never a capture of the person's screen (that is the root
/// connection's, screen memory) nor any window management.
#[test]
fn a_grant_without_a_yes_still_reads_the_lists() {
    let h = harness();
    let mut person_app = Session::connect(h.connect());
    let t = person_app.toplevel_with_app_id("notes", "org.example.Notes");
    person_app.draw(&t, 300, 200, 0xff33_55aa);
    let mut cu = app(&h);
    let process = mint(&mut cu, "epilot", None, vec![Capability::Capture, Capability::Ui]).unwrap();
    let mut process = h.ipc_with(process.token).unwrap();
    let listed = process.windows().unwrap();
    assert_eq!(listed.len(), 1);
    // A title is content: none without a yes; the rest of the list stays.
    assert_eq!(listed[0].title, None, "no title without a yes");
    assert_eq!(listed[0].app_id, None, "nor an app id");
    assert!(listed[0].width > 0 && !listed[0].id.as_str().is_empty(), "ids, geometry and state stay");
    let own = cu.windows().unwrap();
    assert_eq!(own[0].title.as_deref(), Some("notes"), "the principal's own connection keeps titles (screen memory)");
    assert_eq!(own[0].app_id.as_deref(), Some("org.example.Notes"), "and app ids: the excluded-apps filter needs them");
    assert_eq!(listed_app_id(&h).as_deref(), Some("org.example.Notes"));
    assert!(cu.call(Request::ListWorkspaces).is_ok());
    assert_eq!(h.ipc().windows().unwrap()[0].title.as_deref(), Some("notes"), "the person's shell reads them");
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap().allowed);
    let run = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Ui]).unwrap();
    assert_eq!(h.ipc_with(run.token.clone()).unwrap().windows().unwrap()[0].title.as_deref(), Some("notes"), "an allowed run reads the titles");
    let other = mint(&mut cu, "run-a", Some("r2"), vec![Capability::Ui]).unwrap();
    assert_eq!(h.ipc_with(other.token).unwrap().windows().unwrap()[0].title, None, "the session's other run does not");
    cu.end_screen_run(s("run-a")).unwrap();
    for request in [Request::ListOutputs, Request::ListWorkspaces, Request::ListKeyboardLayouts] {
        assert!(process.call(request.clone()).is_ok(), "{request:?}");
    }
    assert_eq!(capture(&mut process), Some(ErrorCode::Forbidden));
    assert_eq!(code(process.call(Request::ToggleDesktop)), Some(ErrorCode::Forbidden));
}

/// The chat's next turn: a turn ended with `keep` parks its yes (its
/// grants end at once); the next turn naming it in `continues` gets yes
/// without a prompt only within `PARK`, on the same connection, with the
/// person's real keyboard or pointer used within `PRESENT`.
#[test]
fn a_yes_carries_to_the_next_turn_only_while_the_person_is_there() {
    use ede_compositor::screen_run::{PARK, PRESENT};
    let h = harness();
    let mut cu = app(&h);
    // A prompt would say no: a yes below came without one.
    let first_turn = |cu: &mut Client, session: &str| {
        answer_with(&h, Some(true));
        assert!(cu.confirm_screen_run(s(session), r("t1"), "x").unwrap().allowed);
        let hands = mint(cu, session, Some("t1"), ALL.to_vec()).unwrap();
        cu.end_screen_turn(s(session), r("t1")).unwrap();
        assert!(!alive(&h, &hands.token), "the turn's grants end with it, at once");
        assert!(!allows(&h, session, "t1"), "a parked yes allows nothing");
        answer_with(&h, Some(false));
    };
    let person = |h: &Harness, ago: Duration, device: Option<bool>| {
        h.with(move |ede| {
            ede.arm.virtual_event = device;
            ede.screen_run.present = None;
            ede.note_person_input();
            ede.arm.virtual_event = None;
            if let Some(at) = ede.screen_run.present.as_mut() {
                *at -= ago;
            }
        });
    };
    let next = |cu: &mut Client, session: &str| cu.continue_screen_run(s(session), r("t2"), Some(r("t1")), "x").unwrap();

    // Within both windows: yes, no prompt; the new run holds it.
    first_turn(&mut cu, "chat-a");
    person(&h, Duration::from_secs(5), None);
    assert_eq!(next(&mut cu, "chat-a"), Answer::yes());
    assert!(allows(&h, "chat-a", "t2") && !allows(&h, "chat-a", "t1"));
    assert!(mint(&mut cu, "chat-a", Some("t2"), ALL.to_vec()).is_ok());

    // The person last seen longer ago than PRESENT: the prompt.
    first_turn(&mut cu, "chat-b");
    person(&h, PRESENT + Duration::from_secs(1), None);
    assert_eq!(next(&mut cu, "chat-b"), Answer::no("declined"), "asked the person");

    // Parked longer than PARK: the prompt (the tick forgets it).
    first_turn(&mut cu, "chat-c");
    person(&h, Duration::ZERO, None);
    h.with(|ede| {
        for y in ede.screen_run.allowed.iter_mut() {
            y.parked = y.parked.map(|p| p - PARK - Duration::from_secs(1));
        }
    });
    assert_eq!(next(&mut cu, "chat-c"), Answer::no("declined"));

    // Presence only from a virtual device, trusted or not: the prompt.
    for trusted in [false, true] {
        first_turn(&mut cu, "chat-d");
        person(&h, Duration::ZERO, Some(trusted));
        assert_eq!(next(&mut cu, "chat-d"), Answer::no("declined"), "a virtual device (trusted: {trusted}) is not the person");
    }

    // Another connection: the prompt.
    first_turn(&mut cu, "chat-e");
    person(&h, Duration::ZERO, None);
    let mut other = app(&h);
    assert_eq!(next(&mut other, "chat-e"), Answer::no("declined"));

    // A run never approved: the prompt.
    person(&h, Duration::ZERO, None);
    assert_eq!(next(&mut cu, "chat-f"), Answer::no("declined"));

    // `end_screen_run` without keep: nothing parked remains.
    first_turn(&mut cu, "chat-g");
    cu.end_screen_run(s("chat-g")).unwrap();
    person(&h, Duration::ZERO, None);
    assert_eq!(next(&mut cu, "chat-g"), Answer::no("declined"));

    // Stop: declined (the person took it back).
    first_turn(&mut cu, "chat-h");
    let _ = h.ipc().park_session(Some((s("chat-h"), true)));
    person(&h, Duration::ZERO, None);
    assert_eq!(next(&mut cu, "chat-h"), Answer::no("declined"));
    assert!(!allows(&h, "chat-h", "t2"));

    // The lock: nothing parked survives it.
    first_turn(&mut cu, "chat-i");
    let mut locker = Session::connect(h.connect());
    let lock = locker.lock();
    assert!(h.with(|ede| ede.screen_run.allowed.is_empty()), "the lock ended the parked yes");
    drop(lock);
    drop(locker);
}

/// Review G2, G3, services: events of the person's desk, picking a region
/// and the services (media, sound with `ui`) are a run's with the yes.
#[test]
fn events_picks_and_services_wait_for_the_yes() {
    let h = harness();
    let mut cu = app(&h);
    let quiet = mint(&mut cu, "run-a", Some("r1"), vec![Capability::Capture, Capability::Ui]).unwrap();
    let mut quiet = h.ipc_with(quiet.token).unwrap();
    quiet.subscribe().unwrap();
    quiet.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    assert_eq!(code(quiet.call(Request::PickRegion { mode: ede_protocol::PickMode::Area })), Some(ErrorCode::Forbidden), "a run's grant never picks");
    let unnamed = mint(&mut cu, "run-x", None, vec![Capability::Capture]).unwrap();
    assert_eq!(code(h.ipc_with(unnamed.token).unwrap().call(Request::PickRegion { mode: ede_protocol::PickMode::Area })), Some(ErrorCode::Forbidden), "nor a grant without a run");
    assert_eq!(code(quiet.call(Request::OpenServices { capabilities: vec![Capability::Ui] })), Some(ErrorCode::Forbidden), "no services without the yes");

    // A window opens on the person's desk: nothing heard without the yes.
    let mut person_app = Session::connect(h.connect());
    let t = person_app.toplevel("notes");
    person_app.draw(&t, 300, 200, 0xff33_55aa);
    wait("the window maps", || h.ipc().windows().unwrap().len() == 1);
    assert!(quiet.next_event().is_err(), "an event of the person's desk reached a run without the yes");

    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-a"), r("r1"), "x").unwrap().allowed);
    assert_ne!(code(quiet.call(Request::OpenServices { capabilities: vec![Capability::Ui] })), Some(ErrorCode::Forbidden), "the services, with the yes (none run here)");
    let t2 = person_app.toplevel("mail");
    person_app.draw(&t2, 200, 100, 0xff33_55aa);
    let heard = quiet.next_event().expect("with the yes, the person's desk is heard");
    let _ = heard;
}

/// Driven input (a run typing on the person's seat) never counts as the
/// person being there: the next turn is asked again.
#[test]
fn driven_input_never_counts_as_the_person() {
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("chat"), r("t1"), "x").unwrap().allowed);
    let hands = mint(&mut cu, "chat", Some("t1"), vec![Capability::InputPerson]).unwrap();
    let mut hands = h.ipc_with(hands.token).unwrap();
    for pressed in [true, false] {
        hands.input(InputEvent::Key { key: 30, pressed }).unwrap();
    }
    hands.input(InputEvent::PointerMotion { x: 10.0, y: 10.0 }).unwrap();
    assert_eq!(h.with(|ede| ede.screen_run.present), None, "a run's input is not the person's presence");
    drop(hands);
    cu.end_screen_turn(s("chat"), r("t1")).unwrap();
    answer_with(&h, Some(false));
    assert_eq!(cu.continue_screen_run(s("chat"), r("t2"), Some(r("t1")), "x").unwrap(), Answer::no("declined"), "asked the person");
}

/// The lock ends a parked yes too: after unlocking, the next turn is asked
/// again though the person is there.
#[test]
fn no_carry_over_across_a_lock() {
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("chat"), r("t1"), "x").unwrap().allowed);
    cu.end_screen_turn(s("chat"), r("t1")).unwrap();
    let mut locker = Session::connect(h.connect());
    locker.keyboard();
    let lock = locker.lock();
    assert!(h.with(|ede| ede.is_locked()));
    // A lock client may unlock once its surface is shown and `locked` came.
    let surfaces = locker.lock_surfaces(&lock);
    locker.draw_lock(&surfaces[0], 0xff00_00ff);
    let _ = h.capture(0);
    wait("the lock is confirmed", || {
        locker.roundtrip();
        locker.state.locked
    });
    lock.unlock_and_destroy();
    locker.roundtrip();
    assert!(!h.with(|ede| ede.is_locked()));
    h.with(|ede| ede.note_person_input());
    answer_with(&h, Some(false));
    assert_eq!(cu.continue_screen_run(s("chat"), r("t2"), Some(r("t1")), "x").unwrap(), Answer::no("declined"), "asked the person after the lock");
}

fn listed_app_id(h: &Harness) -> Option<String> {
    h.ipc().windows().unwrap()[0].app_id.clone()
}

/// #EXP-2818: a yes covers the app's screen memory (the screen's last ten
/// minutes) only when the person was asked in the words that say so. The
/// reply's `memory` says it; a yes given without them never grows into
/// one with them, neither for the same run nor when it is continued.
#[test]
fn a_yes_covers_screen_memory_only_when_the_person_was_asked_in_those_words() {
    let here = |h: &Harness| {
        h.with(|ede| {
            ede.arm.virtual_event = None;
            ede.screen_run.present = None;
            ede.note_person_input();
        })
    };

    // Asked with the words: the yes says so, and so does the next turn's
    // continuation of it, without a prompt.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run(s("mem-a"), r("t1"), None, "Assistant", true).unwrap(), Answer::yes_with(true));
    answer_with(&h, Some(false));
    assert_eq!(cu.ask_screen_run(s("mem-a"), r("t1"), None, "Assistant", true).unwrap(), Answer::yes_with(true), "the run's own yes, asked again");
    assert_eq!(cu.ask_screen_run(s("mem-a"), r("t1"), None, "Assistant", false).unwrap(), Answer::yes(), "asked without: answered without");
    cu.end_screen_turn(s("mem-a"), r("t1")).unwrap();
    here(&h);
    assert_eq!(cu.ask_screen_run(s("mem-a"), r("t2"), Some(r("t1")), "Assistant", true).unwrap(), Answer::yes_with(true), "continued, no prompt");
    // A next turn that asks without the words narrows the yes: asking with
    // them again in that turn gets the live screen only.
    cu.end_screen_turn(s("mem-a"), r("t2")).unwrap();
    here(&h);
    assert_eq!(cu.ask_screen_run(s("mem-a"), r("t3"), Some(r("t2")), "Assistant", false).unwrap(), Answer::yes());
    assert_eq!(cu.ask_screen_run(s("mem-a"), r("t3"), None, "Assistant", true).unwrap(), Answer::yes(), "never more than the turn was given");

    // Asked without the words: the run's yes is for the live screen, and
    // its parked yes is not continued by a turn that wants memory: the
    // person is asked (here: no).
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run(s("mem-b"), r("t1"), None, "Assistant", false).unwrap(), Answer::yes());
    answer_with(&h, Some(false));
    assert_eq!(cu.ask_screen_run(s("mem-b"), r("t1"), None, "Assistant", true).unwrap(), Answer::yes(), "no memory in a yes that never named it");
    cu.end_screen_turn(s("mem-b"), r("t1")).unwrap();
    here(&h);
    assert_eq!(cu.ask_screen_run(s("mem-b"), r("t2"), Some(r("t1")), "Assistant", true).unwrap(), Answer::no("declined"), "asked the person");
    assert!(!allows(&h, "mem-b", "t1") && !allows(&h, "mem-b", "t2"));
}

/// #EXP-2818 (`screen_run_holds`): the app asks before every read of its
/// stored screen whether the run's yes still holds. It never raises a
/// prompt; a parked yes, an ended one, a locked screen and another run's
/// yes all read as no; only the root grant's holders ask.
#[test]
fn whether_a_yes_holds_is_answered_without_ever_asking_the_person() {
    let h = harness();
    let mut cu = app(&h);
    let holds = |cu: &mut Client, session: &str, run: &str| cu.screen_run_holds(s(session), r(run)).unwrap();
    // No yes: no, and no prompt (one would be answered yes here).
    answer_with(&h, Some(true));
    assert_eq!(holds(&mut cu, "hold-a", "t1"), Answer::no("ended"));
    assert!(!allows(&h, "hold-a", "t1"), "asking whether it holds gave no yes");
    assert_eq!(cu.ask_screen_run(s("hold-a"), r("t1"), None, "Assistant", true).unwrap(), Answer::yes_with(true));
    assert_eq!(holds(&mut cu, "hold-a", "t1"), Answer::yes_with(true));
    assert_eq!(holds(&mut cu, "hold-a", "t2"), Answer::no("ended"), "another run of the session");
    // A yes without the screen-memory words holds, without memory.
    assert_eq!(cu.ask_screen_run(s("hold-b"), r("t1"), None, "EXP-1", false).unwrap(), Answer::yes());
    assert_eq!(holds(&mut cu, "hold-b", "t1"), Answer::yes());
    // Parked: it allows nothing, reading included.
    cu.end_screen_turn(s("hold-a"), r("t1")).unwrap();
    assert_eq!(holds(&mut cu, "hold-a", "t1"), Answer::no("ended"));
    // Ended (the tray's Stop, Escape, the idle end all end it the same way).
    cu.end_screen_run(s("hold-b")).unwrap();
    assert_eq!(holds(&mut cu, "hold-b", "t1"), Answer::no("ended"));
    // A run's own grant never asks.
    let run = h.ipc().mint(s("hold-c"), vec![Capability::Ui], None).unwrap();
    let mut run = h.ipc_with(run.token).unwrap();
    assert_eq!(code(run.screen_run_holds(s("hold-a"), r("t1"))), Some(ErrorCode::Forbidden));
}

/// A fresh desk whose app asked for voice conversation `v1` of session
/// `talk` (turn `t1`, with the screen-memory words), got the person's yes
/// and ended that turn. Nobody is at the keyboard, and the turn ended
/// longer ago than `PARK`.
fn spoken() -> (Harness, Client) {
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t1"), None, "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    cu.end_screen_turn(s("talk"), r("t1")).unwrap();
    unattended(&h);
    // From here on a prompt would be answered no.
    answer_with(&h, Some(false));
    (h, cu)
}

/// Nobody at the keyboard or pointer, and every parked yes parked for
/// longer than `PARK`.
fn unattended(h: &Harness) {
    h.with(|ede| {
        ede.screen_run.present = None;
        for y in ede.screen_run.allowed.iter_mut() {
            y.parked = y.parked.map(|p| p - ede_compositor::screen_run::PARK - Duration::from_secs(1));
        }
        ede.screen_run_tick();
    });
}

/// The yes of `talk` was given `ago` ago.
fn given(h: &Harness, ago: Duration) {
    h.with(move |ede| {
        for y in ede.screen_run.allowed.iter_mut() {
            y.voice = y.voice.take().map(|(id, at)| (id, at - ago));
        }
    });
}

/// #EXP-2818 (decided): the voice conversation's yes. Whoever only speaks
/// is not at the keyboard: one yes, asked in the conversation's words,
/// holds for that conversation's turns, on the asking connection, until 30
/// minutes after the yes by this clock; then the person is asked again.
#[test]
fn a_voice_conversations_yes_holds_for_its_turns_until_its_time_is_over() {
    use ede_compositor::screen_run::VOICE;
    // Its next turns, without a prompt (one would be answered no), though
    // nobody is at the keyboard and the turn ended long ago.
    let (h, mut cu) = spoken();
    assert!(!allows(&h, "talk", "t1"), "between two turns it allows nothing");
    assert_eq!(cu.screen_run_holds(s("talk"), r("t1")).unwrap(), Answer::no("ended"));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    assert_eq!(cu.screen_run_holds(s("talk"), r("t2")).unwrap(), Answer::yes_for(true, true));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), None, "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true), "the turn's own yes, asked again");
    cu.end_screen_turn(s("talk"), r("t2")).unwrap();
    unattended(&h);
    // No sliding window: 29 minutes after the YES it still holds, however
    // lately it was used...
    given(&h, VOICE - Duration::from_secs(60));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t3"), Some(r("t2")), "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    assert!(allows(&h, "talk", "t3"));
    let hands = mint(&mut cu, "talk", Some("t3"), ALL.to_vec()).unwrap();
    assert_eq!(screen(&h, &hands.token), None);
    // ...and 30 minutes after it it ends in the middle of a turn, its
    // grants with it; the next turn is asked.
    given(&h, Duration::from_secs(61));
    assert!(!allows(&h, "talk", "t3"), "over before the tick");
    assert_eq!(cu.screen_run_holds(s("talk"), r("t3")).unwrap(), Answer::no("ended"));
    h.with(|ede| ede.screen_run_tick());
    assert!(h.with(|ede| ede.screen_run.allowed.is_empty()) && !alive(&h, &hands.token), "the tick ended it and its grants");
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t4"), Some(r("t3")), "Your Assistant", true, Some("v1")).unwrap(), Answer::no("declined"), "asked the person");

    // Over while parked between two turns: asked, tick or no tick.
    let (h, mut cu) = spoken();
    given(&h, VOICE + Duration::from_secs(1));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::no("declined"));
    assert!(h.with(|ede| ede.screen_run.allowed.is_empty()));
}

/// ATTACK (#EXP-2818): the conversation's yes carries to nothing else: a
/// second voice conversation, another session, another connection (another
/// program holding the root grant), a turn that is not spoken, and a run
/// that is no screen-memory reader are all asked.
#[test]
fn a_voice_conversations_yes_carries_to_nothing_else() {
    let asked = Answer::no("declined");
    // A second voice conversation of the same session.
    let (h, mut cu) = spoken();
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v2")).unwrap(), asked);
    assert!(h.with(|ede| ede.screen_run.allowed.is_empty()), "and the first one's yes ended with the question");
    // A second one, though the person is at the keyboard and the turn only
    // just ended: a conversation's question is never answered by the turn rule.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t1"), None, "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    cu.end_screen_turn(s("talk"), r("t1")).unwrap();
    h.with(|ede| {
        ede.arm.virtual_event = None;
        ede.note_person_input();
    });
    answer_with(&h, Some(false));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v2")).unwrap(), asked);
    // Another session naming the same conversation and turn.
    let (_h, mut cu) = spoken();
    assert_eq!(cu.ask_screen_run_of(s("other"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), asked);
    // Another connection (the app again, or another holder of the grant).
    let (h, _cu) = spoken();
    let mut second = app(&h);
    assert_eq!(second.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), asked);
    // The session's turn that is not spoken (typed, a child's report, a
    // steer, an answered card): the turn rule, and nobody is there.
    let (_h, mut cu) = spoken();
    assert_eq!(cu.ask_screen_run(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true).unwrap(), asked);
    // ...and with the person there and the turn just over it is one
    // turn's yes from then on: the conversation does not come back.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t1"), None, "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    cu.end_screen_turn(s("talk"), r("t1")).unwrap();
    h.with(|ede| {
        ede.arm.virtual_event = None;
        ede.note_person_input();
    });
    answer_with(&h, Some(false));
    assert_eq!(cu.ask_screen_run(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true).unwrap(), Answer::yes_with(true));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), None, "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_with(true), "one turn's yes");
    cu.end_screen_turn(s("talk"), r("t2")).unwrap();
    unattended(&h);
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t3"), Some(r("t2")), "Your Assistant", true, Some("v1")).unwrap(), asked);

    // A run that is no screen-memory reader (a coding run, a child) asks
    // for a conversation: it gets one turn's yes, in one turn's words, and
    // its next turn is asked.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run_of(s("coder"), r("t1"), None, "EXP-1", false, Some("v1")).unwrap(), Answer::yes());
    assert!(h.with(|ede| ede.screen_run.allowed.iter().all(|y| y.voice.is_none())));
    cu.end_screen_turn(s("coder"), r("t1")).unwrap();
    unattended(&h);
    answer_with(&h, Some(false));
    assert_eq!(cu.ask_screen_run_of(s("coder"), r("t2"), Some(r("t1")), "EXP-1", false, Some("v1")).unwrap(), asked);
    // Only the root grant's holders ask at all.
    let run = h.ipc().mint(s("coder"), vec![Capability::Ui], None).unwrap();
    let mut run = h.ipc_with(run.token).unwrap();
    assert_eq!(code(run.ask_screen_run_of(s("talk"), r("t9"), None, "x", true, Some("v1"))), Some(ErrorCode::Forbidden));
}

/// #EXP-2818: what ends a turn's yes ends the conversation's at once,
/// parked or not: the tray's Stop, the person's Escape during a hold, the
/// lock, the app's `end_screen_run` (the conversation's or the run's end,
/// Computer use off) and the asking connection's end.
#[test]
fn a_voice_conversations_yes_ends_at_once_like_a_turns() {
    let asked = Answer::no("declined");
    let none = |h: &Harness| h.with(|ede| ede.screen_run.allowed.is_empty());
    // The tray's Stop, between two turns.
    let (h, mut cu) = spoken();
    let _ = h.ipc().park_session(Some((s("talk"), true)));
    assert!(none(&h));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), asked);
    // The person's Escape during a spoken turn's hold.
    let (h, mut cu) = spoken();
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    let hands = mint(&mut cu, "talk", Some("t2"), vec![Capability::InputPerson]).unwrap();
    let mut run = h.ipc_with(hands.token.clone()).unwrap();
    run.hold_input().unwrap();
    h.with(|ede| ede.keyboard_key((KEY_ESC + 8).into(), KeyState::Pressed, 0));
    h.with(|ede| ede.keyboard_key((KEY_ESC + 8).into(), KeyState::Released, 0));
    assert!(none(&h) && !alive(&h, &hands.token));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t3"), Some(r("t2")), "Your Assistant", true, Some("v1")).unwrap(), asked);
    // The lock.
    let (h, mut cu) = spoken();
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(none(&h));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::no("locked"));
    // The app says the conversation is over.
    let (h, mut cu) = spoken();
    cu.end_screen_run(s("talk")).unwrap();
    assert!(none(&h));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), asked);
    // The asking connection ends (the app quits).
    let (h, cu) = spoken();
    drop(cu);
    wait("the asker's end ends the conversation's yes", || none(&h));
}

/// Review T1: every time of a yes is read from the clock that counts
/// sleep (`CLOCK_BOOTTIME`, `screen_run::At`), so a yes never keeps its
/// remaining time across a suspend, whether or not the lock is set to
/// follow it. `slept` is the test's sleep: the clock counts it, nothing
/// else in the compositor hears of it.
#[test]
fn a_suspend_counts_against_every_yes() {
    use ede_compositor::screen_run::{PARK, PRESENT, VOICE};
    let sleep = |h: &Harness, time: Duration| h.with(move |ede| ede.screen_run.slept += time);
    let at_the_keyboard = |h: &Harness| {
        h.with(|ede| {
            ede.arm.virtual_event = None;
            ede.note_person_input();
        })
    };
    let asked = Answer::no("declined");

    // A turn's yes, parked, the lid closed for longer than PARK: asked,
    // though the person is back at the keyboard.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("nap"), r("t1"), "x").unwrap().allowed);
    cu.end_screen_turn(s("nap"), r("t1")).unwrap();
    sleep(&h, PARK + Duration::from_secs(1));
    at_the_keyboard(&h);
    answer_with(&h, Some(false));
    assert_eq!(cu.continue_screen_run(s("nap"), r("t2"), Some(r("t1")), "x").unwrap(), asked);

    // The person's presence does not outlast a sleep longer than PRESENT.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("nap"), r("t1"), "x").unwrap().allowed);
    at_the_keyboard(&h);
    sleep(&h, PRESENT + Duration::from_secs(1));
    cu.end_screen_turn(s("nap"), r("t1")).unwrap();
    answer_with(&h, Some(false));
    assert_eq!(cu.continue_screen_run(s("nap"), r("t2"), Some(r("t1")), "x").unwrap(), asked);

    // A yes in its turn, asleep for the idle time: ended, its grants too.
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("nap"), r("t1"), "x").unwrap().allowed);
    let hands = mint(&mut cu, "nap", Some("t1"), ALL.to_vec()).unwrap();
    sleep(&h, IDLE);
    h.with(|ede| ede.screen_run_tick());
    assert!(!allows(&h, "nap", "t1") && !alive(&h, &hands.token));

    // The voice conversation's yes: 10 minutes awake, then asleep past
    // the 30th minute: over, parked...
    let (h, mut cu) = spoken();
    given(&h, Duration::from_secs(600));
    sleep(&h, VOICE - Duration::from_secs(599));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), asked);
    // ...and in a turn, before any tick.
    let (h, mut cu) = spoken();
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    sleep(&h, VOICE);
    assert!(!allows(&h, "talk", "t2"));
    assert_eq!(cu.screen_run_holds(s("talk"), r("t2")).unwrap(), Answer::no("ended"));
    // A sleep shorter than what is left ends nothing.
    let (h, mut cu) = spoken();
    sleep(&h, VOICE - Duration::from_secs(60));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
}

/// The person at their own keyboard now (a real device's event).
fn here(h: &Harness) {
    h.with(|ede| {
        ede.arm.virtual_event = None;
        ede.note_person_input();
    });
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

fn rows(shell: &mut Client) -> Vec<(String, String, bool, bool)> {
    shell.screen_runs().unwrap().into_iter().map(|r| (r.session.to_string(), r.label, r.parked, r.until.is_some())).collect()
}

fn row(session: &str, label: &str, parked: bool, until: bool) -> (String, String, bool, bool) {
    (session.into(), label.into(), parked, until)
}

/// #EDE-340 (`list_screen_runs`): every yes in force, with the label the
/// question showed. Asking again or continuing the yes under another label
/// changes nothing; only a new yes of the person's does.
#[test]
fn the_shell_reads_every_permission_in_force_with_the_label_the_person_read() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert!(rows(&mut tray).is_empty());
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-a"), r("t1"), "EXP-1 Fix the login").unwrap().allowed);
    assert!(cu.confirm_screen_run(s("run-b"), r("t1"), "Your Assistant").unwrap().allowed);
    assert_eq!(rows(&mut tray), [row("run-a", "EXP-1 Fix the login", false, false), row("run-b", "Your Assistant", false, false)], "two permissions, two rows, no end time");
    // The run asks again under another name: its own yes, its old label.
    answer_with(&h, Some(false));
    assert!(cu.confirm_screen_run(s("run-a"), r("t1"), "Something harmless").unwrap().allowed);
    // Parked between two turns: still there (it can be continued, and stopped).
    cu.end_screen_turn(s("run-a"), r("t1")).unwrap();
    assert_eq!(rows(&mut tray)[0], row("run-a", "EXP-1 Fix the login", true, false));
    here(&h);
    assert!(cu.continue_screen_run(s("run-a"), r("t2"), Some(r("t1")), "Something harmless").unwrap().allowed);
    assert_eq!(rows(&mut tray)[0], row("run-a", "EXP-1 Fix the login", false, false), "continued: the label the person said yes to");
    // Every end takes the row with it: the turn rule's 120 s...
    cu.end_screen_turn(s("run-a"), r("t2")).unwrap();
    unattended(&h);
    assert_eq!(rows(&mut tray), [row("run-b", "Your Assistant", false, false)]);
    // ...ten idle minutes, the run's end (Computer use off), the asker's end, the lock.
    h.with(|ede| {
        for y in ede.screen_run.allowed.iter_mut() {
            y.used -= IDLE;
        }
        ede.screen_run_tick();
    });
    assert!(rows(&mut tray).is_empty());
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-c"), r("t1"), "c").unwrap().allowed);
    cu.end_screen_run(s("run-c")).unwrap();
    assert!(rows(&mut tray).is_empty());
    assert!(cu.confirm_screen_run(s("run-d"), r("t1"), "d").unwrap().allowed);
    drop(cu);
    wait("the asker's end ends its row", || rows(&mut tray).is_empty());
    let mut cu = app(&h);
    assert!(cu.confirm_screen_run(s("run-e"), r("t1"), "e").unwrap().allowed);
    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    assert!(rows(&mut tray).is_empty(), "the lock");
}

/// #EDE-340: only a voice conversation's yes has an end time: this clock's,
/// never later than the real end; over, it is no row, tick or no tick.
#[test]
fn a_voice_conversations_row_carries_the_time_it_really_ends() {
    use ede_compositor::screen_run::VOICE;
    let wall = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let before = wall();
    let (h, _cu) = spoken();
    let mut tray = shell(&h);
    let info = tray.screen_runs().unwrap().remove(0);
    assert_eq!((info.label.as_str(), info.voice, info.parked), ("Your Assistant", true, true));
    let (until, voice) = (info.until.unwrap(), VOICE.as_millis() as i64);
    assert!(until % 1000 == 0 && until > before + voice - 2000 && until <= wall() + voice, "{until}");
    given(&h, Duration::from_secs(600));
    let later = tray.screen_runs().unwrap().remove(0).until.unwrap();
    assert!((until - 602_000..=until - 598_000).contains(&later), "given ten minutes ago: ends ten minutes sooner");
    // A suspend counts: ten minutes asleep, ten minutes less left.
    h.with(|ede| ede.screen_run.slept += Duration::from_secs(600));
    let slept = tray.screen_runs().unwrap().remove(0).until.unwrap();
    assert!((later - 602_000..=later - 598_000).contains(&slept));
    h.with(|ede| ede.screen_run.slept += VOICE - Duration::from_secs(1200));
    assert!(rows(&mut tray).is_empty(), "over before the tick");
}

/// #EDE-340 (`take_back_screen`): the row's Stop. The permission ends at
/// once, in use or parked, with its grants; the run is told that the person
/// took it back and is not asked again; the asker is not backed off and the
/// seat does not pause; nothing is parked, so the session's agent space
/// goes on and no Stopped row appears.
#[test]
fn stop_takes_one_permission_back_at_once_and_touches_nothing_else() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    answer_with(&h, Some(true));
    assert!(cu.confirm_screen_run(s("run-a"), r("t1"), "a").unwrap().allowed);
    assert!(cu.confirm_screen_run(s("run-b"), r("t1"), "b").unwrap().allowed);
    let hands = mint(&mut cu, "run-a", Some("t1"), ALL.to_vec()).unwrap();
    // The run has an agent space too: its grant is no part of the yes.
    let space = cu.mint(s("run-a"), vec![Capability::Space], None).unwrap();
    assert_eq!(screen(&h, &hands.token), None);
    let left = tray.take_back_screen(s("run-a")).unwrap();
    assert_eq!(left.iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["run-b"], "answers what is left");
    assert!(!allows(&h, "run-a", "t1") && !alive(&h, &hands.token));
    assert!(alive(&h, &space.token), "its agent space's grant goes on");
    // Told so, and not asked (a prompt would be answered yes here).
    assert_eq!(cu.screen_run_holds(s("run-a"), r("t1")).unwrap(), Answer::no("taken_back"));
    let Err(Error::Failed(refused)) = mint(&mut cu, "run-a", Some("t1"), vec![Capability::InputPerson]) else { panic!("refused") };
    assert_eq!((refused.code, refused.message.as_str()), (ErrorCode::Forbidden, ede_protocol::prompt::screen_run::TAKEN_BACK_REFUSAL));
    assert_eq!(cu.confirm_screen_run(s("run-a"), r("t1"), "a").unwrap(), Answer::no("declined"));
    assert!(backoff(&h).is_none(), "no backoff");
    assert!(cu.confirm_screen_run(s("run-z"), r("t1"), "z").unwrap().allowed, "another session is asked at once");
    assert!(h.ipc().park_session(None).unwrap().is_empty(), "nothing is parked");
    // A stale row's Stop (nothing in force): the session's next question is asked.
    assert_eq!(tray.take_back_screen(s("run-new")).unwrap().len(), 2);
    assert!(cu.confirm_screen_run(s("run-new"), r("t1"), "new").unwrap().allowed);
    // Parked between two turns: gone too, and the next turn cannot continue it.
    cu.end_screen_turn(s("run-b"), r("t1")).unwrap();
    here(&h);
    tray.take_back_screen(s("run-b")).unwrap();
    assert_eq!(cu.continue_screen_run(s("run-b"), r("t2"), Some(r("t1")), "b").unwrap(), Answer::no("declined"));
    // A voice conversation's: its next turn has to ask again.
    let (h, mut cu) = spoken();
    let mut tray = shell(&h);
    assert!(tray.take_back_screen(s("talk")).unwrap().is_empty());
    h.with(|ede| {
        for t in ede.screen_run.taken_back.iter_mut() {
            t.2 -= TAKEN_BACK_SESSION + Duration::from_secs(1);
        }
    });
    answer_with(&h, Some(true));
    assert_eq!(cu.ask_screen_run_of(s("talk"), r("t2"), Some(r("t1")), "Your Assistant", true, Some("v1")).unwrap(), Answer::yes_for(true, true));
    assert_eq!(tray.screen_runs().unwrap().len(), 1, "a new yes, a new row");
}

/// ATTACK (#EDE-340): nobody but the shell the compositor started learns
/// which runs have the person's yes, or ends one: not the app the person
/// allowed, not another holder of the root token, not a run's own grant,
/// not a space grant (nor an anonymous connection: `anonymous.rs`,
/// `space_grants.rs`); and no one else hears that they changed.
#[test]
fn only_the_shell_reads_or_takes_back_and_hears() {
    let h = harness();
    let mut cu = app(&h);
    answer_with(&h, Some(true));
    let mut tray = shell(&h);
    tray.subscribe().unwrap();
    let mut root = h.ipc();
    root.subscribe().unwrap();
    assert!(cu.confirm_screen_run(s("run-a"), r("t1"), "secret plan").unwrap().allowed);
    let hands = mint(&mut cu, "run-a", Some("t1"), ALL.to_vec()).unwrap();
    let space = cu.mint(s("run-a"), vec![Capability::Space], None).unwrap();
    for (who, client) in [("the app", &mut cu), ("a root token", &mut h.ipc()), ("the run", &mut h.ipc_with(hands.token.clone()).unwrap()), ("its space grant", &mut h.ipc_with(space.token).unwrap())] {
        assert_eq!(code(client.screen_runs()), Some(ErrorCode::Forbidden), "{who} reads");
        assert_eq!(code(client.take_back_screen(s("run-a"))), Some(ErrorCode::Forbidden), "{who} takes back");
    }
    // A client like the shell in everything but who started it: the root
    // token, this very process (the stand-in's), a channel on its own grant.
    let held = root.hello.capabilities.clone();
    let (mut channel, _) = root.open_channel(None, held.clone(), None).unwrap();
    assert_eq!(code(channel.screen_runs()), Some(ErrorCode::Forbidden));
    assert_eq!(code(channel.take_back_screen(s("run-a"))), Some(ErrorCode::Forbidden));
    // The shell's own channel (its capture loop's connection) is the shell's.
    let (mut own, _) = tray.open_channel(None, held, None).unwrap();
    assert_eq!(own.screen_runs().unwrap().len(), 1);
    assert!(allows(&h, "run-a", "t1"));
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

/// #EXP-2804: the prompt names only the ways back that work for the run:
/// Stop only for a session with an agent space (its computer-use tray row),
/// "works in its own agent space" only then; a run without one (the
/// Assistant, a run placed on a display) is told the lock, Computer use off
/// and Esc while it acts.
#[test]
fn the_prompt_names_stop_only_for_a_run_with_a_tray_row() {
    use ede_protocol::prompt::screen_run;
    let h = harness();
    let desk = h.with(|ede| ede.screen_run_question(&s("run-desk"), "Look at my screen".into()));
    assert!(!desk.space);
    let body = screen_run::body(&desk.summary, &desk.session, desk.space);
    assert!(!body.contains("Stop") && !body.contains("agent space"), "{body}");
    assert!(body.contains("Locking your screen, switching Computer use off or Esc while it types or clicks takes your screen back."), "{body}");
    let dir = tempfile::tempdir().unwrap();
    let spaces = dir.path().join("wayland-test.spaces");
    h.with(move |ede| {
        ede.spaces.open(spaces);
        ede.create_space(s("run-space"), 640, 480).expect("a space");
    });
    let space = h.with(|ede| ede.screen_run_question(&s("run-space"), "Book a table".into()));
    assert!(space.space);
    let body = screen_run::body(&space.summary, &space.session, space.space);
    assert!(body.contains("It otherwise works in its own agent space: a separate desktop, not a security barrier. Stop in the computer-use tray, locking your screen, switching Computer use off or Esc while it types or clicks takes your screen back."), "{body}");
    assert!(!h.with(|ede| ede.screen_run_question(&s("run-desk"), "x".into())).space, "another session's space is not this run's");
}
