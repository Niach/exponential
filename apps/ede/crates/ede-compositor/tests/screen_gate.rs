//! #EXP-2898 (#EDE-327): Exponential's one screen question. Asked at the
//! first run grant on the person's screen, for every chat after it; the
//! answer is kept (Settings switches it, off takes the screen back at
//! once); the tray's Stop holds per chat; agent spaces need no answer.

mod common;

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc, Arc,
};

use ede_compositor::{backend::headless::Harness, consent::StandIn, screen_gate, Config};
use ede_protocol::{CaptureTarget, Capability, Client, Error, ErrorCode, RunId, SessionId, Token};

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

fn s(id: &str) -> SessionId {
    SessionId::new(id).unwrap()
}

/// The app: a root connection speaking as computer use; then the gate on,
/// the person a stand-in who says `says` and counts the questions.
fn app(h: &Harness, says: bool) -> (Client, Arc<AtomicUsize>) {
    let client = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    let (tx, rx) = mpsc::channel::<StandIn>();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    std::thread::spawn(move || {
        for question in rx {
            assert_eq!(question.asking.title, screen_gate::TITLE);
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = question.answer.send(says);
        }
    });
    h.with(move |ede| {
        ede.ipc.consent.on = true;
        ede.ipc.consent.stand_in = Some(tx);
    });
    (client, asked)
}

const ALL: [Capability; 3] = [Capability::Capture, Capability::InputPerson, Capability::Ui];

fn run(cu: &mut Client, chat: &str) -> Result<ede_protocol::Grant, Error> {
    cu.mint_screen_run(s(chat), RunId::new("r1").unwrap(), &format!("Chat {chat}"), ALL.to_vec(), None)
}

fn code<T: std::fmt::Debug>(r: Result<T, Error>) -> Option<ErrorCode> {
    match r {
        Ok(_) => None,
        Err(Error::Failed(f)) => Some(f.code),
        Err(e) => panic!("{e}"),
    }
}

fn sees(h: &Harness, token: &Token) -> Option<ErrorCode> {
    code(h.ipc_with(token.clone()).and_then(|mut c| c.capture(CaptureTarget::Output { name: "HEADLESS-1".into() })))
}

fn alive(h: &Harness, token: &Token) -> bool {
    let token = token.clone();
    h.with(move |ede| ede.ipc.grants.iter().any(|g| g.token == token))
}

#[test]
fn one_yes_serves_every_chat_and_is_kept() {
    let h = harness();
    let (mut cu, asked) = app(&h, true);
    let a = run(&mut cu, "a").expect("the person said yes");
    let b = run(&mut cu, "b").expect("no new question");
    assert_eq!(asked.load(Ordering::SeqCst), 1, "asked once, for the app and the CLI together");
    assert_eq!(sees(&h, &a.token), None);
    assert_eq!(h.with(|ede| ede.screen_gate.allowed), Some(true));
    let rows: Vec<(String, String)> = h.with(|ede| ede.screen_runs().into_iter().map(|r| (r.session.to_string(), r.label)).collect());
    assert_eq!(rows, [("a".to_string(), "Chat a".to_string()), ("b".to_string(), "Chat b".to_string())], "the tray's chats");
    // The root connection itself controls nothing on the person's desk, and
    // input:person is a run's only.
    assert_eq!(code(cu.mint(s("c"), vec![Capability::InputPerson], None)), Some(ErrorCode::Forbidden));
    // Agent spaces need no answer.
    assert!(cu.mint(s("space"), vec![Capability::Space], None).is_ok());
    assert!(alive(&h, &b.token));
}

#[test]
fn a_no_is_kept_and_settings_switch_it() {
    let h = harness();
    let (mut cu, asked) = app(&h, false);
    assert_eq!(code(run(&mut cu, "a")), Some(ErrorCode::Forbidden));
    assert_eq!(code(run(&mut cu, "b")), Some(ErrorCode::Forbidden), "refused without a new question");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(h.with(|ede| ede.screen_permission(Some(true))).allowed, Some(true));
    let a = run(&mut cu, "a").expect("switched on in Settings");
    assert_eq!(h.with(|ede| ede.screen_permission(Some(false))).allowed, Some(false));
    assert!(!alive(&h, &a.token), "off takes the screen back at once");
    assert_eq!(code(run(&mut cu, "a")), Some(ErrorCode::Forbidden));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn stop_holds_per_chat_until_logout() {
    let h = harness();
    let (mut cu, _) = app(&h, true);
    let a = run(&mut cu, "a").unwrap();
    let b = run(&mut cu, "b").unwrap();
    h.with(|ede| ede.stop_screen_run(&SessionId::new("a").unwrap()));
    assert!(!alive(&h, &a.token) && alive(&h, &b.token), "only that chat's grants end");
    match run(&mut cu, "a") {
        Err(Error::Failed(f)) => assert!(f.message.starts_with("stopped by user"), "{f:?}"),
        other => panic!("{other:?}"),
    }
    assert!(run(&mut cu, "b").is_ok());
    let rows: Vec<String> = h.with(|ede| ede.screen_runs().into_iter().map(|r| r.session.to_string()).collect());
    assert_eq!(rows, ["b"]);
}

/// A question nobody answered (the prompt closed without a word) is no
/// answer: nothing is kept, the mint is refused, the next one asks again.
#[test]
fn an_unanswered_question_is_not_kept() {
    let h = harness();
    let cu_conn = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    let mut cu = cu_conn;
    // A "prompt" that ends at once without answering.
    h.with(|ede| {
        ede.ipc.consent.on = true;
        ede.prompts.binary = Some("/bin/true".into());
    });
    assert!(run(&mut cu, "a").is_err(), "no answer is no grant");
    assert_eq!(h.with(|ede| ede.screen_gate.allowed), None, "and nothing kept");
    let path = h.with(|ede| ede.screen_gate.path.clone());
    assert!(path.is_none_or(|p| !p.exists()), "no file written");
    let (mut cu, asked) = app(&h, true);
    run(&mut cu, "a").expect("asked again, and allowed");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}
