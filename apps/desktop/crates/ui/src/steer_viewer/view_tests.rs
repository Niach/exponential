//! #EXP-2416: characterization tests of the session view's own state,
//! recorded before `steer_viewer.rs` split into area modules: the feed's
//! reset/replay (staging, its marker, a keepalive, a dropped socket), the
//! answer lock, and the composer's submit path. They pin what the view
//! does today; the pure rules underneath have their own tests.

use gpui::{Entity, VisualTestContext};
use serde_json::json;
use sync::Store;

use steer::{ActivityEvent, FeedKind, ViewerEvent, ViewerPhase};

use super::SteerSessionView;

const SESSION: &str = "5f0c8a3e-2b41-4d6a-9e57-0c1d2b3a4f60";

fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut gpui::App) {
    collection.update(cx, |c, cx| {
        for row in rows.as_array().unwrap() {
            let row: T = serde_json::from_value(row.clone()).unwrap();
            c.seed(row.key(), row);
        }
        cx.notify();
    });
}

struct Harness<'a> {
    steer: Entity<SteerSessionView>,
    cx: &'a mut VisualTestContext,
    _dir: tempfile::TempDir,
}

/// The viewer `u1` on the session `row` (merged over their own private
/// root), with `messages` synced; the server is a closed port, so every
/// call fails at once and never leaves the machine.
fn harness(row: serde_json::Value, messages: serde_json::Value, cx: &mut gpui::TestAppContext) -> Harness<'_> {
    let dir = crate::test_home::tempdir().unwrap();
    std::fs::write(
        dir.path().join("accounts.json"),
        json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:9", "userId": "u1", "email": "me@example.test", "name": "Me"}]}).to_string(),
    )
    .unwrap();
    let db = dir.path().join("local.sqlite");
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    let data = dir.path().to_path_buf();
    let mut session = json!({
        "id": SESSION, "team_id": "t1", "root_id": SESSION, "user_id": "u1", "status": "idle", "shared": false, "device_id": "d1",
        "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T09:00:00.000Z",
    });
    session.as_object_mut().unwrap().extend(row.as_object().unwrap().clone());
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        crate::init(cx);
        cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data });
        cx.set_global(crate::session_outbox::SessionOutbox::in_memory_for_test());
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        Store::global(cx).clone().connect_local("acc", &db, rx, cx).unwrap();
        let c = Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "One", "slug": "one"}]), cx);
        seed(&c.sessions, json!([session]), cx);
        seed(&c.messages, messages, cx);
    });
    cx.run_until_parked();
    let (screen, vcx) = cx.add_window_view(|window, cx| crate::session_screen::SessionScreenView::new(SESSION.to_string(), window, cx));
    vcx.run_until_parked();
    let steer = screen.read_with(vcx, |screen, _| screen.inner().clone());
    Harness { steer, cx: vcx, _dir: dir }
}

fn line(text: &str) -> ActivityEvent {
    ActivityEvent::narration(text.to_string())
}

fn question(id: &str) -> ActivityEvent {
    ActivityEvent::Question {
        text: "Ship it?".into(),
        options: vec![steer::QuestionOption::new("Yes", "1"), steer::QuestionOption::new("No", "2")],
        multi_select: None,
        plan_mode: None,
        id: id.to_string(),
        ask_id: None,
        index: None,
        total: None,
        header: None,
        at: None,
    }
}

impl Harness<'_> {
    fn apply(&mut self, events: Vec<ViewerEvent>) {
        self.steer.update(self.cx, |steer, cx| steer.apply_events_for_test(events, cx));
    }

    /// The feed's prose rows, oldest first.
    fn texts(&mut self) -> Vec<String> {
        self.steer.read_with(self.cx, |steer, _| {
            steer
                .feed_for_test()
                .items()
                .iter()
                .filter_map(|item| match &item.kind {
                    FeedKind::Narration { text, .. } | FeedKind::UserMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        })
    }

    fn staging(&mut self) -> bool {
        self.steer.read_with(self.cx, |steer, _| steer.feed.is_staging())
    }

    fn replayed(&mut self) -> bool {
        self.steer.read_with(self.cx, |steer, _| steer.replayed)
    }

    /// The feed row of the card `question_id`.
    fn card(&mut self, question_id: &str) -> steer::FeedItemId {
        self.steer.read_with(self.cx, |steer, _| {
            steer
                .feed
                .items()
                .iter()
                .find(|item| item.question().is_some_and(|card| card.question_id == question_id))
                .map(|item| item.id)
                .expect("the card is in the feed")
        })
    }

    fn answer(&mut self, item: steer::FeedItemId, key: &str) {
        let key = key.to_string();
        self.steer.update(self.cx, |steer, cx| steer.answer(item, vec![key], vec!["Yes".into()], None, None, cx));
    }

    fn locked(&mut self, question_id: &str) -> bool {
        self.steer.read_with(self.cx, |steer, _| steer.feed.is_answer_locked(question_id))
    }

    fn notice(&mut self) -> Option<String> {
        self.steer.read_with(self.cx, |steer, _| steer.notice.as_ref().map(|notice| notice.to_string()))
    }

    fn draft(&mut self) -> String {
        self.steer.read_with(self.cx, |steer, cx| steer.composer_for_test().read(cx).value().to_string())
    }

    /// Types `text` into the composer and presses Send (Enter's path).
    fn submit(&mut self, text: &str) {
        let steer = self.steer.clone();
        let text = text.to_string();
        self.cx.update(|window, cx| {
            steer.update(cx, |steer, cx| {
                steer.composer_for_test().update(cx, |state, cx| state.set_value(text, window, cx));
                steer.send(window, cx);
            })
        });
        self.cx.run_until_parked();
    }

    fn sent(&mut self, text: &str) -> Option<api::sessions::SendInput> {
        self.cx.update(|_, cx| crate::session_outbox::sent_input_for_test(SESSION, text, cx))
    }
}

// ── Reset / replay ──────────────────────────────────────────────────────

#[gpui::test]
fn a_reset_stages_the_replay_until_its_marker_swaps_it_in(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), json!([]), cx);
    h.apply(vec![ViewerEvent::Phase(ViewerPhase::Live), ViewerEvent::Activity(1, line("one")), ViewerEvent::Activity(2, line("two"))]);
    assert_eq!(h.texts(), ["one", "two"]);
    assert!(!h.replayed());

    // The republish buffers: the painted feed stays as it is.
    h.apply(vec![ViewerEvent::Reset, ViewerEvent::Activity(1, line("one")), ViewerEvent::Activity(2, line("two, edited"))]);
    assert!(h.staging());
    assert_eq!(h.texts(), ["one", "two"]);

    // The marker commits the replay over the span it names.
    h.apply(vec![ViewerEvent::Synced { first_seq: 1, truncated: false }]);
    assert!(!h.staging());
    assert!(h.replayed());
    assert_eq!(h.texts(), ["one", "two, edited"]);

    // A live row after the replay appends as usual.
    h.apply(vec![ViewerEvent::Activity(3, line("three"))]);
    assert_eq!(h.texts(), ["one", "two, edited", "three"]);
}

#[gpui::test]
fn a_keepalive_commits_a_markerless_replay(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), json!([]), cx);
    h.apply(vec![ViewerEvent::Activity(1, line("stored"))]);
    // The join's replay (a socket that just connected), with no marker.
    h.apply(vec![ViewerEvent::Connected(true), ViewerEvent::Reset, ViewerEvent::Activity(1, line("replayed"))]);
    assert!(h.staging());
    assert_eq!(h.texts(), ["stored"]);
    h.apply(vec![ViewerEvent::Keepalive]);
    assert!(!h.staging());
    assert!(h.replayed());
    assert_eq!(h.texts(), ["replayed"]);
}

#[gpui::test]
fn a_dropped_socket_discards_the_partial_replay(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), json!([]), cx);
    h.apply(vec![ViewerEvent::Activity(1, line("painted"))]);
    h.apply(vec![ViewerEvent::Connected(true), ViewerEvent::Reset, ViewerEvent::Activity(1, line("half a replay"))]);
    assert!(h.staging());
    h.apply(vec![ViewerEvent::Connected(false)]);
    assert!(!h.staging());
    assert!(!h.replayed());
    assert_eq!(h.texts(), ["painted"]);
    // A marker arriving after the drop has nothing to commit.
    h.apply(vec![ViewerEvent::Synced { first_seq: 1, truncated: false }]);
    assert_eq!(h.texts(), ["painted"]);
}

// ── The answer lock ─────────────────────────────────────────────────────

#[gpui::test]
fn a_card_no_row_carries_and_no_socket_takes_is_refused_and_never_locks(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), json!([]), cx);
    h.apply(vec![ViewerEvent::Phase(ViewerPhase::Live), ViewerEvent::Activity(1, question("q-1"))]);
    let card = h.card("q-1");
    h.answer(card, "1");
    assert!(!h.locked("q-1"));
    assert_eq!(h.notice().as_deref(), Some(super::NOT_CONNECTED));
}

#[gpui::test]
fn a_rowed_card_locks_on_the_answer_and_a_failed_answer_unlocks_it(cx: &mut gpui::TestAppContext) {
    let messages = json!([{
        "id": "m-card", "session_id": SESSION, "root_id": "r-parent", "author_kind": "agent", "body": "",
        "card": {"kind": "question", "question": "Ship it?", "questionId": "q-1"},
        "created_at": "2026-11-04T09:01:00.000Z",
    }]);
    // A child session: its messages read from the synced collection (a
    // root's come off its chat page).
    let mut h = harness(json!({"root_id": "r-parent", "parent_id": "r-parent"}), messages, cx);
    h.apply(vec![ViewerEvent::Phase(ViewerPhase::Live), ViewerEvent::Activity(1, question("q-1"))]);
    let card = h.card("q-1");
    h.answer(card, "1");
    assert!(h.locked("q-1"), "the answer locks its card at once");
    let status = |h: &mut Harness<'_>| h.steer.read_with(h.cx, |steer, _| steer.feed.answer_state("q-1").map(|state| state.status));
    assert_eq!(status(&mut h), Some(steer::AnswerStatus::Sending));
    // A second press while the first is in flight sends nothing more.
    h.answer(card, "2");
    assert!(h.locked("q-1"));
    assert_eq!(h.notice(), None);
    // The server refused (a closed port): the card opens again.
    h.cx.run_until_parked();
    assert!(!h.locked("q-1"));
    assert_eq!(status(&mut h), Some(steer::AnswerStatus::Error));
}

// ── The composer's submit path ──────────────────────────────────────────

#[gpui::test]
fn a_send_moves_the_draft_into_the_outbox(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), json!([]), cx);
    h.submit("Ship the fix");
    let input = h.sent("Ship the fix").expect("the press went to the outbox");
    assert_eq!(input.session_id.as_deref(), Some(SESSION));
    assert_eq!(h.draft(), "", "the field empties at the press");
}

#[gpui::test]
fn a_blank_draft_sends_nothing(cx: &mut gpui::TestAppContext) {
    let mut h = harness(json!({}), json!([]), cx);
    h.submit("   ");
    assert!(h.sent("").is_none());
    assert!(h.sent("   ").is_none());
    assert_eq!(h.draft(), "   ");
}

#[gpui::test]
fn a_reader_who_may_not_message_sends_nothing(cx: &mut gpui::TestAppContext) {
    // Someone else's private session.
    let mut h = harness(json!({"user_id": "u2"}), json!([]), cx);
    assert!(!h.steer.read_with(h.cx, |steer, _| steer.may_message()));
    h.submit("Hello");
    assert!(h.sent("Hello").is_none());
    assert_eq!(h.draft(), "Hello", "the draft stays");
}
