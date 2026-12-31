use super::*;
use crate::test_support::canned_server_recording;

const DEV: &str = "dev-1";
const SECTION: &str = "## Issues\n\n- EXP-1 A";

fn row(id: &str, status: &str, device: &str) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        device_id: Some(device.to_string()),
        status: Some(status.to_string()),
        ..WorkItem::default()
    }
}

fn forward(id: &str, session_id: &str, copy: Option<&str>) -> WorkMessage {
    WorkMessage {
        id: id.to_string(),
        session_id: session_id.to_string(),
        author_kind: Some("user".to_string()),
        body: Some("Please look.".to_string()),
        issue_brief: copy.map(str::to_string),
        forwarded_issue_count: Some(1),
        ..WorkMessage::default()
    }
}

fn asked(id: &str, copy: Option<&str>) -> Asked {
    Asked { message_id: id.to_string(), count: 1, copy: copy.map(str::to_string) }
}

fn ask_of(messages: Vec<Asked>) -> Ask {
    Ask { session_id: "s1".to_string(), messages }
}

fn section(id: &str, text: &str) -> Section {
    Section { message_id: id.to_string(), issue_brief: text.to_string() }
}

fn http(status: u16, message: &str) -> WorkError {
    WorkError::Http { status, message: message.to_string() }
}

fn unknown_call() -> WorkError {
    http(404, "No procedure found on path \"sessions.forwardedIssues\"")
}

/// The sentences are the contract's.
#[test]
fn the_unavailable_section_replays_the_fixture() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../packages/domain-contract/fixtures/session-brief.json")).unwrap();
    assert_eq!(ISSUES_HEADING, fixture["headings"]["issues"]);
    assert_eq!(UNAVAILABLE_ONE, fixture["unavailableIssues"]["one"]);
    assert_eq!(UNAVAILABLE_MANY, fixture["unavailableIssues"]["many"]);
    let mut replayed = 0;
    for case in fixture["forwardedIssuesCases"].as_array().unwrap() {
        let gone = case["unavailable"].as_i64().unwrap();
        if gone > 0 && case["input"].as_array().unwrap().is_empty() {
            assert_eq!(unavailable_section(gone), case["expected"], "{}", case["name"]);
            replayed += 1;
        }
    }
    assert_eq!(replayed, 2);
}

/// Only a pending message of a running or idle session on this device that
/// forwards issues waits and is asked for, one ask per session.
#[test]
fn a_pass_asks_for_what_it_may_hand_on() {
    let sessions = [
        row("s1", "idle", DEV),
        row("s2", "running", DEV),
        row("queued", "queued", DEV),
        row("ended", "ended", DEV),
        row("elsewhere", "idle", "dev-2"),
    ];
    let messages = vec![
        forward("m1", "s1", Some("copy")),
        forward("m2", "s1", Some("  ")),
        forward("m3", "s2", None),
        forward("m4", "queued", None),
        forward("m5", "ended", None),
        forward("m6", "elsewhere", None),
        WorkMessage { consumed_at: Some("t".to_string()), ..forward("m7", "s1", None) },
        WorkMessage { forwarded_issue_count: None, ..forward("m8", "s1", Some("older row")) },
        WorkMessage { forwarded_issue_count: Some(0), ..forward("m9", "s1", None) },
    ];
    let store = ForwardedIssues::default();
    let pass = store.settle(DEV, &sessions, &messages, |_, _| false, Instant::now());
    let waiting: Vec<&str> = pass.messages.iter().filter(|m| m.awaits_issues).map(|m| m.id.as_str()).collect();
    assert_eq!(waiting, ["m1", "m2", "m3"]);
    assert_eq!(
        pass.asks,
        vec![
            Ask { session_id: "s1".to_string(), messages: vec![asked("m1", Some("copy")), asked("m2", None)] },
            Ask { session_id: "s2".to_string(), messages: vec![asked("m3", None)] },
        ]
    );
    // Nothing forwarded: the pass's own rows, untouched.
    let plain = [WorkMessage { forwarded_issue_count: None, ..forward("m8", "s1", None) }];
    let pass = store.settle(DEV, &sessions, &plain, |_, _| false, Instant::now());
    assert!(matches!(pass.messages, Cow::Borrowed(_)) && pass.asks.is_empty());
}

/// What was fetched replaces the row's copy; it is asked for again once it
/// is old, unless the engine has the message already.
#[test]
fn a_section_is_used_while_it_is_fresh() {
    let sessions = [row("s1", "idle", DEV)];
    let messages = [forward("m1", "s1", Some("the copy"))];
    let store = ForwardedIssues::default();
    let t0 = Instant::now();
    let answer = read_answer(&ask_of(vec![asked("m1", Some("the copy"))]), Ok(vec![section("m1", SECTION)]));
    assert_eq!(store.keep("s1", answer, t0), None);
    let fresh = store.settle(DEV, &sessions, &messages, |_, _| false, t0);
    assert!(fresh.asks.is_empty() && !fresh.messages[0].awaits_issues);
    assert_eq!(fresh.messages[0].issue_brief.as_deref(), Some(SECTION));
    let handed = store.settle(DEV, &sessions, &messages, |_, _| true, t0 + FRESH_FOR * 2);
    assert!(handed.asks.is_empty() && !handed.messages[0].awaits_issues);
    assert_eq!(handed.messages[0].issue_brief.as_deref(), Some(SECTION));
    let old = store.settle(DEV, &sessions, &messages, |_, _| false, t0 + FRESH_FOR);
    assert!(old.messages[0].awaits_issues && old.asks.len() == 1);
    // Consumed: forgotten.
    let consumed = [WorkMessage { consumed_at: Some("t".to_string()), ..messages[0].clone() }];
    store.settle(DEV, &sessions, &consumed, |_, _| false, t0);
    assert!(store.settle(DEV, &sessions, &messages, |_, _| false, t0).messages[0].awaits_issues);
}

/// An issue that is gone is part of a normal answer; a message the server
/// leaves out of one takes its copy, else says the issues are unavailable.
#[test]
fn a_successful_answer_leaves_nothing_waiting() {
    let gone = unavailable_section(1);
    let ask = ask_of(vec![asked("m1", Some("copy")), asked("m2", Some("copy")), asked("m3", None)]);
    let answer = read_answer(&ask, Ok(vec![section("m1", &gone), section("other", SECTION)]));
    assert!(!answer.missing);
    assert_eq!(
        answer.sections,
        vec![
            ("m1".to_string(), gone.clone()),
            ("m2".to_string(), "copy".to_string()),
            ("m3".to_string(), gone),
        ]
    );
}

/// A server without the call: the row's copy, and without one it waits. A
/// failure hands nothing on, whether a copy is there or not.
#[test]
fn without_an_answer_only_an_older_server_uses_the_copy() {
    let ask = ask_of(vec![asked("m1", Some("copy")), asked("m2", None)]);
    let older = read_answer(&ask, Err(unknown_call()));
    assert_eq!(older, Answer { sections: vec![("m1".to_string(), "copy".to_string())], missing: true });
    let with_copy = read_answer(&ask_of(vec![asked("m1", Some("copy"))]), Err(unknown_call()));
    assert!(!with_copy.missing);
    for err in [
        http(500, "boom"),
        http(404, "Session not found"),
        http(409, "This session runs on another device"),
        WorkError::Transport { message: "down".to_string(), offline: true },
        WorkError::Unauthorized,
    ] {
        assert_eq!(read_answer(&ask, Err(err.clone())), Answer { sections: Vec::new(), missing: true }, "{err}");
    }
}

/// Failures in a row wait longer, up to the last step; an answer starts over.
#[test]
fn failed_fetches_back_off() {
    let store = ForwardedIssues::default();
    let failed = || Answer { sections: Vec::new(), missing: true };
    let now = Instant::now();
    for wait in RETRY {
        assert_eq!(store.keep("s1", failed(), now), Some(wait));
    }
    assert_eq!(store.keep("s1", failed(), now), Some(RETRY[RETRY.len() - 1]));
    assert_eq!(store.keep("s2", failed(), now), Some(RETRY[0]), "per session");
    assert_eq!(store.keep("s1", Answer::default(), now), None);
    assert_eq!(store.keep("s1", failed(), now), Some(RETRY[0]));
}

/// Over the wire: one failed fetch, then the answer. While the first try and
/// its wait are under way no second fetch starts for the session.
#[test]
fn one_failed_fetch_is_tried_again_and_then_settles() {
    let (base, requests) = canned_server_recording(vec![
        (500, r#"{"error":{"message":"boom","code":-32603,"data":{"code":"INTERNAL_SERVER_ERROR","httpStatus":500}}}"#.to_string()),
        (200, r###"{"result":{"data":[{"messageId":"m1","issueBrief":"## Issues\n\n- EXP-1 A"}]}}"###.to_string()),
    ]);
    let sink: Arc<dyn WorkSink> =
        Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
    let live = Arc::new(LiveRegistry::default());
    let sessions = [row("s1", "idle", DEV)];
    let messages = [forward("m1", "s1", Some("the copy"))];
    let started = Instant::now();
    let found = loop {
        let pass = live.forwarded_issues(DEV, &sessions, &messages);
        if pass.asks.is_empty() {
            break pass.messages[0].clone();
        }
        assert!(pass.messages[0].awaits_issues);
        ask(&live, &sink, DEV, pass.asks);
        assert!(started.elapsed() < Duration::from_secs(20), "never settled");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(started.elapsed() >= RETRY[0], "the wait after the failure");
    assert!(!found.awaits_issues);
    assert_eq!(found.issue_brief.as_deref(), Some(SECTION));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests.iter().all(|r| r.starts_with("GET /api/trpc/sessions.forwardedIssues?input=")), "{requests:?}");
}
