/// #EXP-2074 (chat-express.json: FINAL = a row of its OWN lane follows
/// or the turn ended): a subagent's narration stays open under the main
/// lane's and another subagent's newer rows, and ends with its own lane's
/// next row; the main lane's the same way.
#[test]
fn a_narration_is_final_by_its_own_lane() {
    use steer::feed::{FeedItem, FeedKind};
    let item = |id: u64, kind: FeedKind| FeedItem { id, kind, seq: None };
    let narration = |id, lane: Option<&str>| {
        item(id, FeedKind::Narration { text: "Checked.".into(), message_id: None, subagent_id: lane.map(str::to_string), at: None })
    };
    let input = |id, lane: Option<&str>| item(id, FeedKind::UserMessage { text: "go".into(), subagent_id: lane.map(str::to_string), at: None });
    let items = vec![narration(1, Some("sub-a")), narration(2, None), input(3, Some("sub-b"))];
    // The turn works: nothing of their own lane follows 1, 2 or 3.
    assert!(!super::narration_is_final(&items, 1, true));
    assert!(!super::narration_is_final(&items, 2, true));
    // The turn ended (or the view is not live): every row is final.
    assert!(super::narration_is_final(&items, 1, false));
    assert!(super::narration_is_final(&items, 2, false));
    // Its own lane's next row ends each.
    let mut more = items.clone();
    more.push(input(4, Some("sub-a")));
    assert!(super::narration_is_final(&more, 1, true));
    assert!(!super::narration_is_final(&more, 2, true));
    more.push(input(5, None));
    assert!(super::narration_is_final(&more, 2, true));
    // A row the feed no longer holds is final.
    assert!(super::narration_is_final(&more, 99, true));
}

/// #EXP-1873: quiet check-ins (the schedule firing, the quiet call) leave
/// ONE row, the last firing's, covering the run; a message after quiet
/// is shown and makes its check-in a normal turn.
#[test]
fn quiet_check_ins_collapse_onto_the_last_firing() {
    use steer::feed::{FeedItem, FeedKind, FeedRowSpec};
    let item = |id: u64, kind: FeedKind| FeedItem { id, kind, seq: None };
    let fire = |id| item(id, FeedKind::UserMessage { text: "[schedule] Schedule `hourly` fired".into(), subagent_id: None, at: None });
    let quiet = |id: u64| {
        item(
            id,
            FeedKind::Tool {
                name: "mcp__exponential__exponential_session_self_quiet".into(),
                detail: None,
                subagent_id: None,
                call_id: Some(format!("call-{id}")),
                tool_kind: None,
                settled: true,
                failed: false,
                diff: None,
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            },
        )
    };
    let reply = |id| item(id, FeedKind::Narration { text: "No change since my last update.".into(), message_id: None, subagent_id: None, at: None });
    let items = vec![reply(1), fire(2), quiet(3), fire(4), quiet(5), fire(6), quiet(7), reply(8)];
    let mut rows: Vec<FeedRowSpec> = items.iter().enumerate().map(|(ix, item)| FeedRowSpec::Single { id: item.id, item: ix }).collect();
    let check_ins = super::drop_silent_rows(&mut rows, &items, &[]);
    assert_eq!(rows.iter().map(FeedRowSpec::id).collect::<Vec<_>>(), vec![1, 4, 6, 7, 8]);
    assert_eq!(check_ins.get(&4).map(Vec::len), Some(2));
    assert_eq!(check_ins.len(), 1);
}

/// #FEED-317: a quiet tick's work folds into the line; a tick that
/// posted a card (a `show` call) keeps its rows and splits the run.
#[test]
fn quiet_ticks_fold_their_work() {
    use steer::feed::{FeedItem, FeedKind, FeedRowSpec};
    let item = |id: u64, kind: FeedKind| FeedItem { id, kind, seq: None };
    let fire = |id: u64, at| item(id, FeedKind::UserMessage { text: "[schedule] Schedule `hourly` fired".into(), subagent_id: None, at: Some(at) });
    let tool = |id: u64, name: &str| {
        item(
            id,
            FeedKind::Tool {
                name: name.into(),
                detail: None,
                subagent_id: None,
                call_id: Some(format!("call-{id}")),
                tool_kind: None,
                settled: true,
                failed: false,
                diff: None,
                output: None,
                preview: None,
                script: None,
                settled_at: None,
                started_at: None,
            },
        )
    };
    let quiet = |id| tool(id, "mcp__exponential__exponential_session_self_quiet");
    let items = vec![
        fire(1, 1_000),
        tool(2, "Bash"),
        quiet(3),
        fire(4, 2_000),
        quiet(5),
        fire(6, 3_000),
        tool(7, "mcp__exponential__exponential_show"),
        quiet(8),
        fire(9, 4_000),
        quiet(10),
    ];
    let mut rows: Vec<FeedRowSpec> = items.iter().enumerate().map(|(ix, item)| FeedRowSpec::Single { id: item.id, item: ix }).collect();
    let check_ins = super::drop_silent_rows(&mut rows, &items, &[]);
    assert_eq!(rows.iter().map(FeedRowSpec::id).collect::<Vec<_>>(), vec![4, 7, 8, 9]);
    assert_eq!(check_ins.get(&4), Some(&vec![Some(1_000), Some(2_000)]));
    assert_eq!(check_ins.get(&9), Some(&vec![Some(4_000)]));
    assert_eq!(check_ins.len(), 2);
}

/// A long chat's replay: the drain takes the backlog in order, bounded,
/// so a frame and input run between batches.
#[test]
fn a_drained_batch_keeps_its_order_and_its_bound() {
    let (tx, rx) = flume::unbounded();
    for ix in 0..super::DRAIN_BATCH_MAX + 2 {
        tx.send(ViewerEvent::LocalMessage(ix.to_string())).unwrap();
    }
    let text = |event: &ViewerEvent| match event {
        ViewerEvent::LocalMessage(text) => text.clone(),
        _ => unreachable!(),
    };
    let first = rx.try_recv().unwrap();
    let batch = super::next_batch(first, &rx);
    assert_eq!(batch.len(), super::DRAIN_BATCH_MAX);
    assert_eq!(text(&batch[0]), "0");
    assert_eq!(text(&batch[super::DRAIN_BATCH_MAX - 1]), (super::DRAIN_BATCH_MAX - 1).to_string());
    let first = rx.try_recv().unwrap();
    assert_eq!(super::next_batch(first, &rx).len(), 2);
    assert!(rx.is_empty());
}

/// EXP-1266: the transcript menu's Copy dispatches after the native menu
/// closes, through whatever holds focus — here nothing does — so only an
/// App-global handler reaches it, and it copies the text snapshotted
/// when the menu opened.
#[gpui::test]
async fn transcript_menu_copy_reaches_the_clipboard_without_focus(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(super::ensure_copy_action_registered);
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(super::CopyTranscriptSelection { text: "docker exec -it openclaw".into() }),
            cx,
        );
    });
    cx.run_until_parked();
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("docker exec -it openclaw"));
}

/// The synthetic rows (orphan workflow cards, then the conversation
/// cards with no row to sit above) key ascending between the feed and
/// the working row, and a position past the room never reaches the
/// working row's id nor wraps into the feed's ids.
/// #EXP-1383: the chat follows its restarted engine — only a FINISHED
/// local engine hands over, and only to a LIVE one.
#[test]
fn a_finished_local_engine_hands_the_view_to_the_live_one() {
    assert!(follows_engine(true, false));
    assert!(!follows_engine(false, false), "our own engine is still live");
    assert!(!follows_engine(true, true), "nothing live to follow");
    assert!(!follows_engine(false, true));
}
/// #EXP-1412: only a live row hosted by this device seeds from its local
/// journal: a moved session's transcript here is stale.
#[test]
fn a_journal_seed_needs_a_live_row_on_this_device() {
    let row = |status: &str, device: Option<&str>| domain::rows::SessionRow {
        status: Some(status.to_string()),
        device_id: device.map(str::to_string),
        ..domain::rows::SessionRow::default()
    };
    assert!(super::may_seed_from_journal(&row("idle", Some("here")), "here"));
    assert!(super::may_seed_from_journal(&row("running", Some("here")), "here"));
    assert!(!super::may_seed_from_journal(&row("idle", Some("there")), "here"));
    assert!(!super::may_seed_from_journal(&row("idle", None), "here"));
    assert!(!super::may_seed_from_journal(&row("ended", Some("here")), "here"));
}
#[test]
fn synthetic_row_ids_stay_below_the_working_row() {
    use crate::transcript_rows::{ORPHAN_ROW_BASE, WORKING_ROW_ID};
    assert_eq!(super::synthetic_row_id(0), Some(ORPHAN_ROW_BASE));
    let last = super::synthetic_row_id(super::SYNTHETIC_ROWS - 1).unwrap();
    assert!(last < WORKING_ROW_ID);
    assert!(super::synthetic_row_id(511) < super::synthetic_row_id(512));
    assert_eq!(super::synthetic_row_id(super::SYNTHETIC_ROWS), None);
    assert_eq!(super::synthetic_row_id(usize::MAX), None);
}

#[test]
fn rate_limit_caption_keeps_message_and_countdown_apart() {
    assert_eq!(
        rate_limit_caption(Some("  Weekly limit hit "), Some("resets in 2h 57m".into())),
        ("Weekly limit hit".to_string(), Some("resets in 2h 57m".to_string())),
    );
    assert_eq!(
        rate_limit_caption(Some("   "), None),
        ("Rate limit reached".to_string(), None),
    );
    assert_eq!(rate_limit_caption(None, None).0, "Rate limit reached");
    // FEED-61: the muted span names the wall's scope, ×4.
    assert_eq!(
        rate_limit_detail(Some("resets in 2h 57m".into())),
        "resets in 2h 57m · per account"
    );
    assert_eq!(rate_limit_detail(None), "per account");
}

use super::*;

/// #EXP-1990 (transcript-grouping.json): a transcript's person rows read
/// their synced author: a teammate's message is theirs, in the feed's
/// order, and a chat only the viewer wrote into resolves nothing.
#[test]
fn person_rows_read_their_synced_author() {
    let message = |id: &str, kind: &str, author: Option<&str>, body: &str| -> domain::rows::MessageRow {
        serde_json::from_value(serde_json::json!({
            "id": id, "session_id": "g1", "root_id": "g1", "author_kind": kind, "author_id": author, "body": body,
            "created_at": "2026-11-23T10:00:00.000Z"
        }))
        .unwrap()
    };
    let mine = [message("m1", "user", Some("u-me"), "hi"), message("m2", "agent", None, "hello")];
    assert!(PersonAuthors::of(&mine, "u-me").is_none());
    let group = [
        message("m1", "user", Some("u-me"), "Cut the build?"),
        message("m2", "agent", None, "On it."),
        message("m3", "user", Some("u-mira"), " Looks good "),
        message("m4", "user", Some("u-me"), "Looks good"),
    ];
    let mut authors = PersonAuthors::of(&group, "u-me").expect("a teammate wrote");
    assert_eq!(authors.next("Cut the build?").as_deref(), Some("u-me"));
    // The same text twice: the feed's order names each.
    assert_eq!(authors.next("Looks good").as_deref(), Some("u-mira"));
    assert_eq!(authors.next("Looks good").as_deref(), Some("u-me"));
    // A row no synced message names: the caller keeps the viewer.
    assert_eq!(authors.next("never synced"), None);
}

/// #EXP-1990 (transcript-grouping.json MEMBER INPUTS), over a recorded
/// group chat feed: each member line is a message by that member (the
/// viewer's own right, a teammate's left under their name: the synced
/// one, else the line's), its bubble and its synced-tail compare the
/// body alone.
#[test]
fn a_group_chats_member_lines_are_their_members_bubbles() {
    use domain::transcript_grouping::{feed_input, transcript_layout, FeedInput, TranscriptChat, TranscriptInput, TranscriptItem, TranscriptSide};
    let feed = [
        "Message from Alex Carter (member u-alex): Cut the release?",
        "Message from Mira C. (member u-mira): Also check the changelog.\n\n![shot.png](/api/attachments/a1)",
        "Message from Jo (member u-gone): bye",
        "plain line",
    ];
    let mut input = TranscriptInput {
        viewer_id: Some("u-alex".to_string()),
        chat: TranscriptChat { session_id: "g1".into(), agent_id: Some("ag1".into()), ..TranscriptChat::default() },
        ..TranscriptInput::default()
    };
    for (index, text) in feed.iter().enumerate() {
        let item = match feed_input(text) {
            Some(FeedInput::Member { name, user_id, .. }) => {
                let synced = (user_id == "u-mira").then(|| "Mira Chen".to_string());
                member_line_item(index.to_string(), &user_id, &name, "u-alex", synced, &mut input.members)
            }
            _ => TranscriptItem::message(index.to_string(), domain::contract::MESSAGE_AUTHOR_KIND_USER, Some("u-alex"), None),
        };
        input.items.push(item);
    }
    let layouts = transcript_layout(&input);
    let read = |index: usize| {
        let layout = &layouts[index];
        (layout.side, layout.sender.as_ref().map(|sender| sender.name.as_str()))
    };
    assert_eq!(read(0).0, TranscriptSide::Own);
    assert_eq!(read(1), (TranscriptSide::Other, Some("Mira Chen")));
    assert_eq!(read(2), (TranscriptSide::Other, Some("Jo")));
    assert_eq!(read(3).0, TranscriptSide::Own);
    // The viewer is never a listed member (their bubble wears no name).
    assert!(input.members.iter().all(|member| member.id != "u-alex"));
    // The bubble, find in chat and the synced tail read the body alone.
    assert_eq!(member_body(feed[0]), "Cut the release?");
    assert_eq!(member_body(feed[1]), "Also check the changelog.\n\n![shot.png](/api/attachments/a1)");
    assert_eq!(member_body(feed[3]), "plain line");
    // A not-live feed never draws a member line's synced row again.
    let item = |id: u64, text: &str| FeedItem {
        id,
        kind: FeedKind::UserMessage { text: text.into(), subagent_id: None, at: Some(1_000) },
        seq: None,
    };
    let message = |id: &str, author: &str, body: &str, at: &str| -> domain::rows::MessageRow {
        serde_json::from_value(serde_json::json!({
            "id": id, "session_id": "g1", "root_id": "g1", "author_kind": "user", "author_id": author, "body": body,
            "created_at": at, "consumed_at": at
        }))
        .unwrap()
    };
    let recorded = [item(1, feed[0])];
    let synced = [
        message("m1", "u-alex", "Cut the release?", "2026-11-23T10:00:00.000Z"),
        message("m2", "u-mira", "Later line", "2026-11-23T10:00:05.000Z"),
    ];
    let tail = synced_tail_rows(false, false, &recorded, &synced);
    assert_eq!(tail.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["m2"]);
    assert_eq!(tail[0].author_id.as_deref(), Some("u-mira"));
    // #EXP-2119: the viewer's consumed line a dropped feed has no echo of
    // is held by the HANDOFF too: drawn by the tail alone.
    let mine = [message("m3", "u-alex", "One more", "2026-11-23T10:00:07.000Z")];
    let rows = synced_tail_rows(false, false, &recorded, &mine);
    assert_eq!(rows.len(), 1);
    let mut own = crate::session_outbox::own_tail("u-alex", &mine, &["m3".to_string()], &[]);
    assert_eq!(own.len(), 1);
    without_synced(&mut own, &rows);
    assert!(own.is_empty());
}

/// #EXP-2075 (steer-enet.json SYNCED TAIL): a teammate's consumed press,
/// bodied or bodiless, follows a not-live feed as its input line (their
/// author kept); once the feed holds its `[action]` line it is not
/// drawn twice.
#[test]
fn a_teammates_consumed_press_follows_the_feed_once() {
    let item = |id: u64, text: &str| FeedItem {
        id,
        kind: FeedKind::UserMessage { text: text.into(), subagent_id: None, at: Some(1_000) },
        seq: None,
    };
    let press = |id: &str, name: &str, body: &str| -> domain::rows::MessageRow {
        serde_json::from_value(serde_json::json!({
            "id": id, "session_id": "g1", "root_id": "g1", "author_kind": "user", "author_id": "u-mira", "body": body,
            "card": { "kind": "action", "name": name, "context": null, "surfaceId": "n:g1:msg_01#1", "block": "n:g1:msg_01#1", "messageId": null },
            "created_at": "2026-11-23T10:00:05.000Z", "consumed_at": "2026-11-23T10:00:06.000Z"
        }))
        .unwrap()
    };
    let synced = [press("p1", "reply", "Ship it"), press("p2", "refresh", "")];
    let tail = synced_tail_rows(false, false, &[item(1, "Cut the release?")], &synced);
    assert_eq!(tail.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["p1", "p2"]);
    assert!(tail.iter().all(|row| row.author_id.as_deref() == Some("u-mira")));
    let (_, body) = domain::chat_express::parse_action_input(&tail[0].text).expect("a press reads as its input line");
    assert_eq!(body, "Ship it");
    let (card, body) = domain::chat_express::parse_action_input(&tail[1].text).expect("a press reads as its input line");
    assert_eq!((card.name.as_str(), body.as_str()), ("refresh", ""));
    // The feed holds both `[action]` lines: none again.
    let card = |name: &str| domain::chat_express::ActionCard {
        kind: "action".into(),
        name: name.into(),
        context: None,
        surface_id: "n:g1:msg_01#1".into(),
        block: Some("n:g1:msg_01#1".into()),
        message_id: None,
    };
    let recorded = [
        item(1, "Cut the release?"),
        item(2, &domain::chat_express::action_input(&card("reply"), "Ship it")),
        item(3, &domain::chat_express::action_input(&card("refresh"), "")),
    ];
    assert!(synced_tail_rows(false, false, &recorded, &synced).is_empty());
}

/// #EXP-2084: a child's reply the device consumed is in the feed as that
/// session's input; a not-live feed (a cold start) never draws its
/// synced row a second time, even when the device's clock is behind the
/// server's.
#[test]
fn a_childs_reply_the_feed_echoes_never_draws_twice() {
    let recorded = [
        FeedItem {
            id: 1,
            kind: FeedKind::UserMessage {
                text: "Message from Fix the login (session s-child): The PR is open.".into(),
                subagent_id: None,
                at: Some(1_000),
            },
            seq: Some(1),
        },
        FeedItem { id: 2, kind: FeedKind::Narration { text: "Noted.".into(), message_id: None, subagent_id: None, at: Some(2_000) }, seq: Some(2) },
    ];
    let reply = |id: &str, from: &str, body: &str| -> domain::rows::MessageRow {
        serde_json::from_value(serde_json::json!({
            "id": id, "session_id": "p1", "root_id": "p1", "author_kind": "agent", "author_session_id": from, "body": body,
            "created_at": "2026-11-23T20:30:00.000Z", "consumed_at": "2026-11-23T20:35:00.000Z"
        }))
        .unwrap()
    };
    let synced = [
        reply("r1", "s-child", "The PR is open."),
        reply("r2", "s-child", "CI is green."),
        reply("r3", "s-other", "The PR is open."),
    ];
    let tail = synced_tail_rows(false, false, &recorded, &synced);
    assert_eq!(tail.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["r2", "r3"]);
}

/// EXP-1294 rfix: a card's row is the one carrying ITS question id —
/// never the newest open card of its kind (an agent's tool-posted ask
/// waiting beside an engine ask that has no row yet).
#[test]
fn a_cards_row_is_the_one_with_its_question_id_never_the_newest_open_card() {
    let row = |id: &str, card: serde_json::Value, answered: bool| domain::rows::MessageRow {
        id: id.into(),
        card: Some(card),
        answered_at: answered.then(|| "2026-10-19T00:00:00Z".to_string()),
        ..Default::default()
    };
    let messages = vec![
        row("m-engine", serde_json::json!({"kind": "question", "question": "Which?", "questionId": "q-1"}), false),
        row("m-tool", serde_json::json!({"kind": "question", "question": "Ship?", "options": ["Yes"]}), false),
    ];
    assert_eq!(card_row_id(&messages, "q-1").as_deref(), Some("m-engine"));
    // The engine's next ask has no row yet: nobody's row (the live
    // layer answers), never the tool card's.
    assert_eq!(card_row_id(&messages, "q-2"), None);
    // An answered row is never answered again; a re-emitted id takes
    // the newest open row, whichever kind.
    let messages = vec![
        row("m-old", serde_json::json!({"kind": "question", "question": "Which?", "questionId": "q-1"}), true),
        row("m-new", serde_json::json!({"kind": "plan", "pages": [{"text": "# Plan"}], "questionId": "q-1"}), false),
        row("m-text", serde_json::json!({"kind": "text", "questionId": "q-1"}), false),
    ];
    assert_eq!(card_row_id(&messages, "q-1").as_deref(), Some("m-new"));
    assert_eq!(card_row_id(&messages[..1], "q-1"), None);
}

// ── A session tab that exists at boot dials once an account is active ──

#[test]
fn a_pending_dial_retries_until_it_succeeds_then_never_again() {
    let (tx, rx) = flume::unbounded::<ViewerEvent>();
    let mut pending = PendingDial(Some(tx));
    // Boot: nobody signed in, the dial has nothing to dial with.
    assert_eq!(pending.attempt(|_| None::<()>), None);
    assert!(pending.is_pending(), "a failed dial keeps the sender for the next edge");
    // The account edge: the dial gets a live sender into the feed.
    let dialled = pending.attempt(|tx| {
        tx.send(ViewerEvent::Phase(ViewerPhase::Live)).ok()?;
        Some("handle")
    });
    assert_eq!(dialled, Some("handle"));
    assert!(matches!(rx.try_recv(), Ok(ViewerEvent::Phase(ViewerPhase::Live))));
    assert!(!pending.is_pending());
    // Later session edges never dial a second socket.
    assert_eq!(pending.attempt(|_| -> Option<&str> { panic!("dialled twice") }), None);
}

#[test]
fn a_source_that_never_waited_has_nothing_to_dial() {
    let mut pending = PendingDial(None);
    assert!(!pending.is_pending());
    assert_eq!(pending.attempt(|_| -> Option<()> { panic!("dialled") }), None);
}

// ── EXP-698: `[Image #N]` pills in a sent message ──────────────────────

fn text(body: &str) -> MarkerSegment {
    MarkerSegment::Text(body.to_string())
}

#[test]
fn a_message_splits_into_prose_and_marker_runs() {
    assert_eq!(
        split_image_markers("crop [Image #2] please", 2),
        vec![text("crop"), MarkerSegment::Marker(2), text("please")]
    );
}

#[test]
fn a_marker_may_stand_alone_or_bookend_the_prose() {
    assert_eq!(
        split_image_markers("[Image #1]", 1),
        vec![MarkerSegment::Marker(1)]
    );
    assert_eq!(
        split_image_markers("[Image #1] fix this", 1),
        vec![MarkerSegment::Marker(1), text("fix this")]
    );
    assert_eq!(
        split_image_markers("fix this [Image #1]", 1),
        vec![text("fix this"), MarkerSegment::Marker(1)]
    );
}

#[test]
fn adjacent_markers_keep_their_order_and_numbers() {
    assert_eq!(
        split_image_markers("[Image #2][Image #1]", 2),
        vec![MarkerSegment::Marker(2), MarkerSegment::Marker(1)]
    );
}

#[test]
fn a_message_with_no_markers_is_one_run() {
    assert_eq!(
        split_image_markers("just words", 1),
        vec![text("just words")]
    );
    assert!(split_image_markers("   ", 1).is_empty());
}

#[test]
fn a_near_miss_token_stays_prose() {
    // Only the exact contract token is a marker — anything else must
    // survive as the words the sender typed.
    for near_miss in ["[Image #]", "[Image #x]", "[Image #1", "[image #1]"] {
        assert_eq!(
            split_image_markers(near_miss, 4),
            vec![text(near_miss)],
            "{near_miss} is not a marker"
        );
    }
}

/// The web rule: a marker references one of the message's embeds or it is
/// not a marker. Out of range it folds back into the prose VERBATIM —
/// the sender's words are never silently eaten.
#[test]
fn an_out_of_range_marker_folds_back_into_the_prose() {
    assert_eq!(
        split_image_markers("crop [Image #3] please", 2),
        vec![text("crop [Image #3] please")]
    );
    // Zero is out of range too — the numbering is 1-based.
    assert_eq!(
        split_image_markers("[Image #0]", 2),
        vec![text("[Image #0]")]
    );
    // With NO embeds nothing is ever a chip.
    assert_eq!(
        split_image_markers("crop [Image #1]", 0),
        vec![text("crop [Image #1]")]
    );
}

#[test]
fn an_out_of_range_marker_beside_a_valid_one_keeps_both_intact() {
    assert_eq!(
        split_image_markers("[Image #1] and [Image #9] too", 1),
        vec![
            MarkerSegment::Marker(1),
            text("and [Image #9] too"),
        ]
    );
}

/// Seams lose spaces and tabs (the flow's gap replaces them) but NEVER a
/// line break — callers split per line, and a swallowed `\n` would
/// silently reflow the sender's message.
#[test]
fn seam_trimming_takes_spaces_but_not_newlines() {
    assert_eq!(
        split_image_markers("crop \t[Image #1]\t please", 1),
        vec![text("crop"), MarkerSegment::Marker(1), text("please")]
    );
    assert_eq!(
        split_image_markers("a\n[Image #1]\nb", 1),
        vec![text("a\n"), MarkerSegment::Marker(1), text("\nb")]
    );
}

#[test]
fn the_split_agrees_with_the_shared_parser() {
    // The pill numbers the view renders and the markers the contract
    // reports are the same list, in the same order.
    let message = "crop [Image #2] then [Image #1]";
    let from_split: Vec<u32> = split_image_markers(message, 2)
        .into_iter()
        .filter_map(|run| match run {
            MarkerSegment::Marker(number) => Some(number),
            MarkerSegment::Text(_) => None,
        })
        .collect();
    assert_eq!(from_split, parse_steer_message(message).markers);
}

#[test]
fn the_marker_range_is_one_based_and_inclusive() {
    assert!(!image_marker_in_range(0, 2));
    assert!(image_marker_in_range(1, 2));
    assert!(image_marker_in_range(2, 2));
    assert!(!image_marker_in_range(3, 2));
    assert!(!image_marker_in_range(1, 0));
}

/// EXP-847: the chip names the JOB when the spawning call said one, and
/// falls back to the agent type otherwise; the type then rides a secondary
/// caption, and never twice.
#[test]
fn a_subagent_chip_prefers_the_spawning_calls_title() {
    assert_eq!(
        subagent_label(Some("  Audit the shape proxies  "), "explore"),
        "Audit the shape proxies"
    );
    assert_eq!(subagent_label(None, " explore "), "explore");
    assert_eq!(subagent_label(Some("   "), "explore"), "explore");
    // The type is a caption ONLY beside a title.
    assert_eq!(
        subagent_type_caption(Some("Audit the shape proxies"), "explore").as_deref(),
        Some("explore")
    );
    assert_eq!(subagent_type_caption(None, "explore"), None);
    // …and never a repeat of the title it sits beside.
    assert_eq!(subagent_type_caption(Some("explore"), "explore"), None);
    assert_eq!(subagent_type_caption(Some("Audit"), "  "), None);
}

/// EXP-848: the turn slot is the AUTHORITY and everything else is a veto
/// — and the default (`turn_working: false`) never pulses.
#[test]
fn the_working_predicate_needs_a_turn_in_flight_and_no_veto() {
    let working = || WorkingFacts {
        empty_feed: false,
        live: true,
        row_ended: false,
        turn_working: true,
        awaiting_input: false,
        needs_input: false,
        staging: false,
        blocked: false,
        compacting: false,
    };
    assert!(is_working(&working()));
    // No turn in flight is the common case: a live run between turns.
    assert!(!is_working(&WorkingFacts { turn_working: false, ..working() }));
    // Every veto, one at a time.
    assert!(!is_working(&WorkingFacts { empty_feed: true, ..working() }));
    assert!(!is_working(&WorkingFacts { live: false, ..working() }));
    assert!(!is_working(&WorkingFacts { row_ended: true, ..working() }));
    assert!(!is_working(&WorkingFacts { awaiting_input: true, ..working() }));
    assert!(!is_working(&WorkingFacts { needs_input: true, ..working() }));
    assert!(!is_working(&WorkingFacts { staging: true, ..working() }));
    assert!(!is_working(&WorkingFacts { blocked: true, ..working() }));
    assert!(!is_working(&WorkingFacts { compacting: true, ..working() }));
}

/// FEED-26 + EXP-848: the idle caption and a pulsing "Working…" are
/// mutually exclusive by construction — `stale_minutes` asks the same
/// predicate, so a mid-turn run never reads as stalled.
#[test]
fn the_idle_caption_never_sits_under_a_working_run() {
    let mid_turn = WorkingFacts {
        empty_feed: false,
        live: true,
        row_ended: false,
        turn_working: true,
        awaiting_input: false,
        needs_input: false,
        staging: false,
        blocked: false,
        compacting: false,
    };
    assert!(is_working(&mid_turn), "the run the header must NOT call stale");
    // Quiet with no turn in flight is the real FEED-26 case, and the
    // caption is free to name it.
    assert!(!is_working(&WorkingFacts { turn_working: false, ..mid_turn }));
}

/// FEED-26: the threshold is shared byte-for-byte with the other three
/// clients — 10 minutes, and the caption counts WHOLE minutes.
#[test]
fn the_stale_activity_window_is_ten_minutes() {
    assert_eq!(STALE_ACTIVITY_AFTER, Duration::from_secs(600));
    assert!(STALE_TICK < STALE_ACTIVITY_AFTER);
}

/// EXP-1279: the settle's `script` log (folded into the row by the feed)
/// is what the desktop Script card groups; without one it is the title.
#[test]
fn the_script_card_reads_the_settled_log() {
    let row = |script: Option<steer::frames::ScriptLog>| FeedItem {
        id: 1,
        kind: FeedKind::Tool {
            name: "mcp__codemode__exec".into(),
            detail: None,
            subagent_id: None,
            call_id: Some("tc-1".into()),
            tool_kind: None,
            settled: true,
            failed: false,
            diff: None,
            output: None,
            preview: None,
            script,
            settled_at: None,
            started_at: None,
        },
        seq: None,
    };
    let log = steer::frames::ScriptLog {
        count: Some(3),
        elapsed_ms: Some(2_140),
        calls: vec![
            steer::frames::ScriptLogCall {
                tool: "exponential.exponential_issues_get".into(),
                subject: Some("APP-5".into()),
                ok: true,
                ms: Some(180),
            },
            steer::frames::ScriptLogCall {
                tool: "exponential.exponential_issues_pr_files".into(),
                subject: Some("APP-9".into()),
                ok: false,
                ms: None,
            },
        ],
        source: Some("return 1".into()),
    };
    let (input, failed, source) = script_card_input(&row(Some(log)));
    assert!(!input.running && !failed);
    assert_eq!(input.count, Some(3));
    assert_eq!(input.elapsed_ms, Some(2_140));
    assert_eq!(input.calls.as_ref().map(Vec::len), Some(2));
    assert_eq!(source.as_deref(), Some("return 1"));
    let card = steer::script_card::script_card(&input);
    assert_eq!(card.groups.len(), 2);
    assert!(card.meta.is_some());

    let (bare, _, source) = script_card_input(&row(None));
    assert_eq!(bare, steer::script_card::ScriptCardInput::default());
    assert_eq!(source, None);
}

// ── EXP-820: ask completion, the card keyboard, inline rows ────────────

fn step(id: FeedItemId, ask: &str, index: Option<u32>, total: u32, resolved: bool) -> FeedItem {
    FeedItem {
        id,
        kind: FeedKind::Question(steer::QuestionCard {
            text: format!("q{id}"),
            question_id: match index {
                Some(n) => format!("{ask}#{n}"),
                None => format!("{ask}#submit"),
            },
            ask_id: Some(ask.to_string()),
            index,
            total: Some(total),
            resolved,
            ..Default::default()
        }),
        seq: None,
    }
}

/// The submit step resolving ends the ask; an answered numbered step
/// alone does not — the next step (or the submit step) is still owed.
#[test]
fn an_ask_completes_on_its_resolved_submit_step() {
    let a = step(1, "ask", Some(1), 3, true);
    let b = step(2, "ask", Some(2), 3, true);
    let c = step(3, "ask", Some(3), 3, true);
    assert!(!ask_complete(&[&a]));
    assert!(!ask_complete(&[&a, &b, &c]), "every step answered, submit still owed");
    let submit_open = step(4, "ask", None, 3, false);
    assert!(!ask_complete(&[&a, &b, &c, &submit_open]));
    let submit_done = step(4, "ask", None, 3, true);
    assert!(ask_complete(&[&a, &b, &c, &submit_done]));
}

/// A one-question ask has no submit step: its lone step answered IS the
/// end (the bug: the stepper kept "Waiting for the next question…").
#[test]
fn a_lone_step_ask_completes_when_its_step_resolves() {
    let open = step(1, "ask", Some(1), 1, false);
    assert!(!ask_complete(&[&open]));
    let done = step(1, "ask", Some(1), 1, true);
    assert!(ask_complete(&[&done]));
    // `total` missing falls back to the step count.
    let mut untotaled = step(1, "ask", Some(1), 1, true);
    untotaled.question_mut().unwrap().total = None;
    assert!(ask_complete(&[&untotaled]));
    // No numbered step at all (a submit step alone, still open) is not
    // vacuously complete.
    let lone_submit = step(1, "ask", None, 0, false);
    assert!(!ask_complete(&[&lone_submit]));
    assert!(!ask_complete(&[]));
}

/// A dismissed step ends the ask whatever else is open.
#[test]
fn a_dismissed_step_completes_the_ask() {
    let a = step(1, "ask", Some(1), 3, true);
    let mut b = step(2, "ask", Some(2), 3, true);
    b.question_mut().unwrap().dismissed = true;
    assert!(ask_complete(&[&a, &b]));
}

/// The keyboard drives the card only while no field wants the keys: the
/// inline answer field always wins, the composer once it has a draft or
/// an open `/` menu; with the composer hidden the view holds the keys.
#[test]
fn the_card_keyboard_yields_to_a_field_that_wants_the_keys() {
    // (pending, inline_open, composer_visible, draft_empty, slash_open)
    assert!(!keyboard_drives_card(false, false, false, true, false), "no card");
    assert!(keyboard_drives_card(true, false, false, true, false), "composer hidden");
    assert!(
        keyboard_drives_card(true, false, false, false, false),
        "a stale draft never blocks a hidden composer"
    );
    assert!(!keyboard_drives_card(true, true, false, true, false), "inline field open");
    assert!(keyboard_drives_card(true, false, true, true, false), "composer shown, empty");
    assert!(!keyboard_drives_card(true, false, true, false, false), "composer has a draft");
    assert!(!keyboard_drives_card(true, false, true, true, true), "slash menu open");
}

fn option(label: &str, free_text: bool) -> QuestionOption {
    QuestionOption {
        label: label.to_string(),
        key: label.to_lowercase(),
        description: None,
        free_text,
    }
}

/// Which rows open the inline field instead of answering: a free-text
/// row and a plan card's LAST option, never a multi-select's rows.
#[test]
fn inline_rows_are_the_free_text_row_and_the_plan_reject() {
    let question = steer::QuestionCard {
        options: vec![option("Yes", false), option("Type something.", true)],
        ..Default::default()
    };
    assert_eq!(inline_placeholder(&question, 0), None);
    assert_eq!(inline_placeholder(&question, 1), Some(FREE_TEXT_PLACEHOLDER));
    assert_eq!(inline_placeholder(&question, 2), None, "out of range");

    let plan = steer::QuestionCard {
        plan_mode: true,
        options: vec![
            option("Yes, and auto-accept edits", false),
            option("Yes, and manually approve edits", false),
            option("No, keep planning", false),
        ],
        ..Default::default()
    };
    assert_eq!(inline_placeholder(&plan, 0), None);
    assert_eq!(inline_placeholder(&plan, 1), None);
    assert_eq!(inline_placeholder(&plan, 2), Some(PLAN_REJECT_PLACEHOLDER));
    assert!(is_plan_reject(&plan, 2));
    assert!(!is_plan_reject(&question, 1));

    let multi = steer::QuestionCard {
        multi_select: true,
        options: vec![option("A", false), option("Type something.", true)],
        ..Default::default()
    };
    assert_eq!(inline_placeholder(&multi, 1), None, "multi-select rows only toggle");
}

#[test]
fn the_ask_counter_hides_itself_for_a_single_step() {
    assert_eq!(ask_counter(Some(2), 3).as_deref(), Some("2 of 3"));
    assert_eq!(ask_counter(None, 3).as_deref(), Some("3 questions"));
    assert_eq!(ask_counter(Some(1), 1), None);
    assert_eq!(ask_counter(None, 0), None);
}

/// EXP-847: the caption says what the subagent DID (the collapsed group's
/// own `toolGroupSummary`, its first letter joined into the sentence). With
/// no rows left to summarise it falls back to the publisher's count, which
/// pluralizes (the tool-RUN group never has to — it only forms at two or
/// more).
#[test]
fn the_subagent_caption_reads_the_tool_group_summary() {
    assert_eq!(
        subagent_caption(false, 3, Some("Read 3 files")),
        "running · read 3 files"
    );
    assert_eq!(
        subagent_caption(true, 4, Some("Ran 2 commands · edited 2 files · 1 failed")),
        "done · ran 2 commands · edited 2 files · 1 failed"
    );
    // A blank summary is no summary at all.
    assert_eq!(subagent_caption(true, 0, Some("  ")), "done");
    // EXP-748: the replay whose rows were evicted keeps the count.
    assert_eq!(subagent_caption(false, 0, None), "running");
    assert_eq!(subagent_caption(false, 1, None), "running · 1 tool call");
    assert_eq!(subagent_caption(true, 7, None), "done · 7 tool calls");
}

/// EXP-846: a LIST answer's preview counts, and pluralizes.
#[test]
fn a_list_result_preview_counts_its_rows() {
    assert_eq!(exp_tool_result_count(0), "0 results");
    assert_eq!(exp_tool_result_count(1), "1 result");
    assert_eq!(exp_tool_result_count(17), "17 results");
}

/// EXP-846: a non-issue preview is NAMED by its identifier, its title
/// second, and nothing when the answer named neither (the caption then
/// stands alone).
#[test]
fn a_preview_is_named_by_its_identifier_then_its_title() {
    let preview = |identifier: Option<&str>, title: Option<&str>| steer::frames::ToolPreview {
        identifier: identifier.map(str::to_string),
        title: title.map(str::to_string),
        ..Default::default()
    };
    assert_eq!(
        exp_preview_label(&preview(Some("EXP-42"), Some("Fix it"))).as_deref(),
        Some("EXP-42")
    );
    assert_eq!(
        exp_preview_label(&preview(None, Some("  Release train  "))).as_deref(),
        Some("Release train")
    );
    assert_eq!(exp_preview_label(&preview(Some("  "), Some(" "))), None);
    assert_eq!(exp_preview_label(&steer::frames::ToolPreview::default()), None);
}

#[test]
fn long_card_bodies_fold_behind_show_more() {
    assert!(!card_clampable("short"));
    assert!(card_clampable(&"x".repeat(CARD_FOLD_CHARS + 1)));
    assert!(!card_clampable(&"x".repeat(CARD_FOLD_CHARS)));
    assert!(card_clampable(&"line\n".repeat(CARD_FOLD_LINES + 1)));
    assert!(!card_clampable(&"line\n".repeat(CARD_FOLD_LINES - 1)));
}


/// EXP-724: the `/clear` confirm is the same four strings on
/// web, iOS, Android and here. `Cancel` is [`AlertSpec`]'s own footer
/// label, which is why it is asserted against the alert, not a constant.
#[test]
fn the_clear_confirm_copy_mirrors_the_web_dialog() {
    assert_eq!(slash_commands::confirm_title("clear"), "Run /clear?");
    assert_eq!(
        slash_commands::CONFIRM_BODY,
        "The agent forgets everything in this session so far. Files in the worktree are kept."
    );
    assert_eq!(slash_commands::confirm_button("clear"), "Run /clear");
}

/// The two compaction strings the strip and its marker row render come
/// straight off the feed, byte-identical with the other three clients.
#[test]
fn the_compaction_copy_mirrors_the_web_labels() {
    assert_eq!(COMPACTING_LABEL, "Compacting context…");
    // EXP-861: the queue bar's two captions, byte-identical ×4 too.
    assert_eq!(QUEUE_STRIP_TITLE, "Queued");
    assert_eq!(steer::feed::QUEUE_REMOVE_LABEL, "Remove from queue");
    assert_eq!(COMPACTED_LABEL, "Context compacted");
}

/// EXP-746 review UI-2: attaching to a live engine seeds the phase through
/// this, and `can_send` compares against `ViewerPhase::Live` — so a tab
/// reopened over a long-running session has a live composer on its first
/// paint, without waiting for a replayed edge that a full backlog may have
/// evicted (`engine::LocalFeed` replays the latest phase for that too).
#[test]
fn an_engine_phase_becomes_the_matching_viewer_phase() {
    assert_eq!(
        viewer_phase(engine::EnginePhase::Connecting),
        ViewerPhase::Connecting
    );
    assert_eq!(viewer_phase(engine::EnginePhase::Live), ViewerPhase::Live);
    assert!(matches!(
        viewer_phase(engine::EnginePhase::Ended),
        ViewerPhase::Ended { outcome: None }
    ));
}

/// EXP-758: a run that died on its handshake says WHY, on one capped
/// line. The old behaviour was an empty tab whose only word was
/// "ended".
#[test]
fn a_failure_reason_becomes_a_one_line_banner() {
    assert_eq!(
        failure_banner("codex app-server exited: status 127"),
        "Session failed: codex app-server exited: status 127"
    );
    // Multi-line stderr collapses to one line.
    assert_eq!(
        failure_banner("initialize failed\n  caused by: broken pipe\n"),
        "Session failed: initialize failed caused by: broken pipe"
    );
    // …and a long one is capped.
    let long = "x".repeat(FAILURE_BANNER_MAX * 2);
    assert_eq!(
        failure_banner(&long).len(),
        "Session failed: ".len() + FAILURE_BANNER_MAX
    );
    // A blank reason is still a FAILURE — the exit callback only hands
    // one over when the run died (EXP-877).
    assert_eq!(failure_banner("   \n "), FAILURE_FALLBACK);
    // The phase mapping carries it.
    assert_eq!(
        viewer_phase(engine::EnginePhase::Failed("boom".to_string())),
        ViewerPhase::Ended {
            outcome: Some("Session failed: boom".to_string())
        }
    );
}

/// EXP-877: the footer prints a model's NAME, not its wire value — the
/// picker's own label for an alias, the codex label for a slug, and a
/// capitalised fallback for anything this build does not know (so a new
/// tier still reads as a name). Byte-identical with `MODEL_CHOICES`.
#[test]
fn the_footer_prints_a_models_name() {
    assert_eq!(model_label("opus"), "Opus");
    assert_eq!(model_label("fable"), "Fable");
    assert_eq!(model_label("sonnet"), "Sonnet");
    assert_eq!(model_label("gpt-6-luna"), "GPT-6 Luna");
    // Unknown to this build: raised, never dropped.
    assert_eq!(model_label("claude-opus-4-7"), "Claude-opus-4-7");
    // A BLANK value never reaches here (`render_model_pin` renders
    // nothing for codex's CLI default), and produces nothing if it does.
    assert_eq!(model_label(""), "");
    // The picker's labels ARE the table — a rename there renames here.
    for (label, value) in crate::coding_selects::MODEL_CHOICES {
        assert_eq!(model_label(value), label);
    }
}

/// EXP-877: an ended run banners a FAILURE and nothing else. A plain end
/// (the engine's `Ended`) and a publisher's `bye` token (`exit:0`, the
/// history handshake's `history`) render no strip at all — the header's
/// status is where "ended" belongs.
#[test]
fn only_a_real_failure_still_banners_an_ended_run() {
    assert_eq!(
        ended_banner(Some(&failure_banner("boom"))).as_deref(),
        Some("Session failed: boom")
    );
    assert_eq!(
        ended_banner(Some(&failure_banner(""))).as_deref(),
        Some(FAILURE_FALLBACK)
    );
    // A plain `bye`, whatever outcome it carried.
    assert_eq!(ended_banner(None), None);
    assert_eq!(ended_banner(Some("exit:0")), None);
    assert_eq!(ended_banner(Some("history")), None);
    assert_eq!(ended_banner(Some("")), None);
}

/// EXP-758: `Failed` precedes `Ended`, and the feed closing can add a
/// third plain end after both. Only the FIRST reason survives.
#[test]
fn a_later_plain_end_never_erases_the_failure_reason() {
    let failed = ViewerPhase::Ended {
        outcome: Some("Session failed: boom".to_string()),
    };
    let plain = ViewerPhase::Ended { outcome: None };
    assert_eq!(merge_ended_phase(&failed, plain.clone()), failed);
    // A plain end still records itself when nothing better is there…
    assert_eq!(
        merge_ended_phase(&ViewerPhase::Live, plain.clone()),
        plain.clone()
    );
    // …and a reason still lands on an end that had none.
    assert_eq!(merge_ended_phase(&plain, failed.clone()), failed);
    // Every other phase is a plain overwrite.
    assert_eq!(
        merge_ended_phase(&ViewerPhase::Connecting, ViewerPhase::Live),
        ViewerPhase::Live
    );
}

/// EXP-1294: a SHARED session is any member's to message and Stop, a
/// private one only its starter's; nobody signed in steers nothing
/// private.
#[test]
fn who_may_steer_a_session() {
    let row = |shared: bool| -> domain::rows::SessionRow {
        serde_json::from_value(serde_json::json!({
            "id": "sess-1",
            "user_id": "user-1",
            "shared": shared,
        }))
        .unwrap()
    };
    assert!(may_steer(&row(true), Some("user-2")));
    assert!(may_steer(&row(true), None));
    assert!(may_steer(&row(false), Some("user-1")));
    assert!(!may_steer(&row(false), Some("user-2")));
    assert!(!may_steer(&row(false), None));
}

/// EXP-1294: a plan picker DECIDES (its last option rejects, carrying
/// the note), a question answers with its free text, else its picks.
#[test]
fn a_card_answer_maps_onto_sessions_answer() {
    let plan = steer::QuestionCard {
        plan_mode: true,
        options: vec![option("Yes", false), option("No, keep planning", false)],
        ..Default::default()
    };
    let approve = card_answer_input(&plan, "m-1".into(), &["yes".into()], &[], None, Some("x".into()));
    assert_eq!(approve.decision.as_deref(), Some("approved"));
    assert_eq!(approve.feedback, None, "only a reject carries the note");
    let reject = card_answer_input(
        &plan,
        "m-1".into(),
        &["no, keep planning".into()],
        &[],
        None,
        Some("smaller steps".into()),
    );
    assert_eq!(reject.decision.as_deref(), Some("rejected"));
    assert_eq!(reject.feedback.as_deref(), Some("smaller steps"));
    assert_eq!(approve.fresh, None, "the engine's picker has no fresh-context option");

    let question = steer::QuestionCard { options: vec![option("A", false), option("B", false)], ..Default::default() };
    let picks = card_answer_input(&question, "m-2".into(), &[], &["A".into(), "B".into()], None, None);
    assert_eq!(picks.answer.as_deref(), Some("A, B"));
    assert_eq!(picks.decision, None);
    let typed = card_answer_input(&question, "m-2".into(), &[], &["Other".into()], Some("free"), None);
    assert_eq!(typed.answer.as_deref(), Some("free"));
    assert_eq!(typed.message_id, "m-2");
}

mod work_elapsed_tests {
    use super::{device_offline_copy, work_elapsed_ms};

    #[test]
    fn a_work_card_counts_from_the_call_start() {
        // Running: start to now.
        assert_eq!(work_elapsed_ms(Some(1_000), None, true, 6_000), Some(5_000));
        // Finished: start to the settle, never to now.
        assert_eq!(work_elapsed_ms(Some(1_000), Some(4_000), false, 60_000), Some(3_000));
        // No start stamp, or a finished call without its settle: nothing.
        assert_eq!(work_elapsed_ms(None, Some(4_000), false, 60_000), None);
        assert_eq!(work_elapsed_ms(Some(1_000), None, false, 60_000), None);
        // A skewed clock never goes negative.
        assert_eq!(work_elapsed_ms(Some(9_000), None, true, 6_000), Some(0));
    }

    /// VAPP-171: the device-offline copy ×4, never "No transcript".
    #[test]
    fn device_offline_copy_names_the_machine() {
        assert_eq!(device_offline_copy(Some("buildbox")), "buildbox is offline. The transcript lives on that machine.");
        assert_eq!(device_offline_copy(None), "The device is offline. The transcript lives on that machine.");
        assert_eq!(device_offline_copy(Some("  ")), "The device is offline. The transcript lives on that machine.");
    }
}
