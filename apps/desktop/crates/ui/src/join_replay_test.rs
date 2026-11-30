//! #FEED-327 (steer-enet.json JOIN REPLAY COMMIT) on the desktop: a long
//! chat painted from its stored tail (the newest rows) keeps that tail while
//! the replay answering its join pauses mid-burst past the quiet window AND
//! the staging cap; only the replay's marker swaps the whole replay in. The
//! base desktop committed the partial replay on the quiet/cap timer: the
//! list jumped to the replay's OLDEST stretch, then back.

use std::time::Duration;

use gpui::{px, Entity};
use sync::{ShapeRow as _, Store};

use domain::rows::SessionRow;

use super::SessionChatScreenView;

fn seed(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "agent_id": "ag1", "status": "idle", "shared": true,
            "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |collection, cx| {
            collection.seed(root.key(), root);
            cx.notify();
        });
    });
}

fn line(n: u64) -> steer::ActivityEvent {
    let body = format!("Message {n}");
    if n % 2 == 0 { steer::ActivityEvent::user_message(body) } else { steer::ActivityEvent::narration(body) }
}

fn inner(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> Entity<crate::steer_viewer::SteerSessionView> {
    cx.update(|_, cx| view.read(cx).root_view.read(cx).inner().clone())
}

fn texts(steer: &Entity<crate::steer_viewer::SteerSessionView>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
    steer.read_with(cx, |steer, _| {
        steer
            .feed_for_test()
            .items()
            .iter()
            .filter_map(|item| match &item.kind {
                steer::FeedKind::Narration { text, .. } | steer::FeedKind::UserMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    })
}

/// The staging clocks are real `Instant`s (the quiet window, the cap), the
/// tick a test-executor timer: both move.
fn wait(cx: &mut gpui::VisualTestContext, ms: u64) {
    for _ in 0..(ms / 100) {
        std::thread::sleep(Duration::from_millis(100));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_join_replay_paused_past_quiet_and_cap_keeps_the_painted_tail_until_its_marker(cx: &mut gpui::TestAppContext) {
    seed(cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let steer = inner(&view, cx);
    // The stored tail painted on open: the chat's NEWEST rows.
    let painted: Vec<steer::ViewerEvent> = (490..500).map(|n| steer::ViewerEvent::Activity(n, line(n))).collect();
    steer.update(cx, |inner, cx| inner.apply_events_for_test(painted, cx));
    let before = texts(&steer, cx);
    assert_eq!(before.len(), 10);
    // The join is answered: its replay starts, in seq order (OLDEST first),
    // and the slow link pauses after the first stretch.
    let mut first = vec![
        steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
        steer::ViewerEvent::Connected(true),
        steer::ViewerEvent::Reset,
    ];
    first.extend((0..50).map(|n| steer::ViewerEvent::Activity(n, line(n))));
    steer.update(cx, |inner, cx| inner.apply_events_for_test(first, cx));
    // Past REPLAY_QUIET (400 ms) and REPLAY_MAX (3 s).
    wait(cx, 4_000);
    assert_eq!(texts(&steer, cx), before, "the painted tail stays: no jump to the replay's oldest rows");
    // The rest of the burst, then its marker: the whole replay at once.
    let mut rest: Vec<steer::ViewerEvent> = (50..500).map(|n| steer::ViewerEvent::Activity(n, line(n))).collect();
    rest.push(steer::ViewerEvent::Synced { first_seq: 0, truncated: false });
    steer.update(cx, |inner, cx| inner.apply_events_for_test(rest, cx));
    let after = texts(&steer, cx);
    assert_eq!(after.len(), 500);
    assert_eq!(after.last(), before.last(), "the newest row is the same row");
}

/// A REPUBLISH (a later `activity_reset`) still commits on the quiet window.
#[gpui::test]
fn a_republish_still_commits_on_the_quiet_window(cx: &mut gpui::TestAppContext) {
    seed(cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    cx.simulate_resize(gpui::size(px(1440.), px(900.)));
    let steer = inner(&view, cx);
    let mut join = vec![
        steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
        steer::ViewerEvent::Connected(true),
        steer::ViewerEvent::Reset,
        steer::ViewerEvent::Activity(1, line(1)),
        steer::ViewerEvent::Synced { first_seq: 1, truncated: false },
    ];
    // The publisher resets its log: no marker follows.
    join.extend([steer::ViewerEvent::Reset, steer::ViewerEvent::Activity(1, line(3))]);
    steer.update(cx, |inner, cx| inner.apply_events_for_test(join, cx));
    assert_eq!(texts(&steer, cx), vec!["Message 1".to_string()]);
    wait(cx, 1_000);
    assert_eq!(texts(&steer, cx), vec!["Message 3".to_string()]);
}
