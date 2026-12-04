use super::*;
use crate::frames::{
    ConfigValue, ContextSegment, ContextSegmentKey, ContextSegmentSource,
};

/// EXP-884: the generation moves on every mutation — a row, a slot, an
/// answer lock — and never on a read, so a renderer can memoise
/// whole-feed derivations against it.
#[test]
fn the_generation_moves_on_every_mutation_and_no_read() {
    let mut feed = SteerFeed::new();
    let start = feed.generation();
    let _ = (feed.items(), feed.subagents(), feed.active_question_ids(), feed.row_specs());
    assert_eq!(feed.generation(), start, "reads never move it");
    feed.apply(ActivityEvent::narration("hello"));
    let after_row = feed.generation();
    assert_ne!(after_row, start);
    feed.apply(ActivityEvent::turn(crate::frames::TurnState::Started));
    let after_slot = feed.generation();
    assert_ne!(after_slot, after_row, "a latest-wins slot counts too");
    feed.note_answer_sent("q-1", vec!["1".into()], vec!["Yes".into()]);
    assert_ne!(feed.generation(), after_slot, "an answer lock counts");
    let before_echo = feed.generation();
    feed.push_local_message("sent");
    assert_ne!(feed.generation(), before_echo);
}

// Ported from apps/web/src/lib/steer-session-store.test.ts (the reducer
// half — the socket half lives in `viewer`) and the agent-feed helpers.

fn question(id: &str, text: &str) -> ActivityEvent {
    ActivityEvent::Question {
        text: text.into(),
        options: vec![QuestionOption::new("Yes", "1"), QuestionOption::new("No", "2")],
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

fn texts(feed: &SteerFeed) -> Vec<String> {
    feed.items()
        .iter()
        .map(|item| match &item.kind {
            FeedKind::Narration { text, .. } | FeedKind::UserMessage { text, .. } => {
                text.clone()
            }
            FeedKind::Tool { name, .. } => name.clone(),
            FeedKind::Permission { tool, .. } => tool.clone(),
            FeedKind::Subagent { subagent_id, .. } => subagent_id.clone(),
            FeedKind::Question(card) => card.text.clone(),
            FeedKind::Compaction => COMPACTED_LABEL.to_string(),
            FeedKind::ApiError { message, .. } => message.clone(),
            FeedKind::Thought { thought_id, .. } => thought_id.clone(),
        })
        .collect()
}

// ── Appending, trimming, blanks ────────────────────────────────────────

/// EXP-783: a run far past the OLD 2000-event cap keeps every event —
/// the renderer windows, the feed does not truncate.
#[test]
fn applies_activity_frames_and_keeps_the_whole_run() {
    let mut feed = SteerFeed::new();
    for i in 0..5_000 {
        feed.apply(ActivityEvent::narration(format!("line {i}")));
    }
    assert_eq!(feed.len(), 5_000);
    assert_eq!(texts(&feed).first().unwrap(), "line 0");
    assert_eq!(texts(&feed).last().unwrap(), "line 4999");
}

/// The byte budget evicts from the oldest end, keeps the newest item
/// however large, and leaves the running count consistent.
#[test]
fn the_byte_budget_evicts_the_oldest_and_always_keeps_one() {
    let mut feed = SteerFeed::new();
    let chunk = "x".repeat(64 * 1024);
    // 200 × 64 KiB = 12.8 MiB, comfortably inside the 16 MiB budget.
    for i in 0..200 {
        feed.apply(ActivityEvent::narration(format!("{i}{chunk}")));
    }
    assert_eq!(feed.len(), 200, "nothing is evicted under the budget");
    assert!(feed.bytes() <= FEED_BYTE_CAP, "{} bytes", feed.bytes());

    // Past it, the oldest go and the count lands under the budget.
    for i in 200..400 {
        feed.apply(ActivityEvent::narration(format!("{i}{chunk}")));
    }
    assert!(feed.len() < 400, "the oldest were evicted");
    assert!(feed.bytes() <= FEED_BYTE_CAP, "{} bytes", feed.bytes());
    assert!(texts(&feed).last().unwrap().starts_with("399"));

    let huge = "y".repeat(FEED_BYTE_CAP + 1);
    feed.apply(ActivityEvent::narration(huge));
    assert_eq!(feed.len(), 1, "the newest item survives on its own");
    assert!(texts(&feed)[0].starts_with('y'));
}

/// `row_specs_from(0)` is `row_specs()` — the window is a restriction,
/// never a different grouping.
#[test]
fn a_window_from_zero_is_the_whole_projection() {
    let mut feed = SteerFeed::new();
    for i in 0..50 {
        feed.apply(ActivityEvent::narration(format!("line {i}")));
        feed.apply(ActivityEvent::tool(format!("Bash {i}"), None));
        feed.apply(ActivityEvent::tool(format!("Read {i}"), None));
    }
    assert_eq!(feed.row_specs_from(0), feed.row_specs());
    assert!(feed.row_specs().len() > 1);
}

/// A window that cuts a tool run re-keys the boundary row onto the first
/// item the reader can actually see.
#[test]
fn a_window_cut_mid_tool_run_rekeys_the_boundary_row() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("hello"));
    for i in 0..6 {
        feed.apply(ActivityEvent::tool(format!("Bash {i}"), None));
    }
    let whole = feed.row_specs();
    // narration + one tool run.
    assert_eq!(whole.len(), 2);
    let windowed = feed.row_specs_from(4);
    assert_eq!(windowed.len(), 1);
    assert_eq!(windowed[0].item_indices(), &[4, 5, 6]);
    assert_eq!(windowed[0].id(), feed.items()[4].id);
    // The absolute indices still resolve against the WHOLE feed.
    assert_eq!(windowed[0].resolve(feed.items()).id(), feed.items()[4].id);
}

/// EXP-783: a replay that names its span keeps the pages the reader had
/// already scrolled back to load, instead of swapping the run away.
#[test]
fn a_replay_that_names_its_span_keeps_the_prefix_below_it() {
    let mut feed = SteerFeed::new();
    for seq in 0..6u64 {
        feed.apply_seq(Some(seq), ActivityEvent::narration(format!("line {seq}")));
    }
    let first_ids: Vec<FeedItemId> = feed.items().iter().map(|item| item.id).collect();

    // The relay's log only reaches back to seq 3.
    feed.apply_reset();
    for seq in 3..8u64 {
        feed.apply_seq(Some(seq), ActivityEvent::narration(format!("line {seq}")));
    }
    feed.apply_synced_from(3);

    assert_eq!(
        texts(&feed),
        vec!["line 0", "line 1", "line 2", "line 3", "line 4", "line 5", "line 6", "line 7"]
    );
    // The retained rows kept their identity, so nothing the reader had
    // open or expanded moved.
    assert_eq!(
        feed.items()[..3].iter().map(|item| item.id).collect::<Vec<_>>(),
        first_ids[..3]
    );
    // …and the ids stay strictly increasing across the seam.
    assert!(feed.items().windows(2).all(|pair| pair[0].id < pair[1].id));

    // Without a span it is still the full swap.
    feed.apply_reset();
    feed.apply_seq(Some(9), ActivityEvent::narration("only"));
    feed.apply_synced();
    assert_eq!(texts(&feed), vec!["only"]);
}

/// EXP-783: an older page lands in FRONT, below every id on screen, and a
/// re-asked page cannot double the transcript.
#[test]
fn an_older_page_is_prepended_and_never_doubles() {
    let mut feed = SteerFeed::new();
    for seq in 5..8u64 {
        feed.apply_seq(Some(seq), ActivityEvent::narration(format!("line {seq}")));
    }
    assert_eq!(feed.oldest_seq(), Some(5));

    let page: Vec<(Option<u64>, ActivityEvent)> = (2..5u64)
        .map(|seq| (Some(seq), ActivityEvent::narration(format!("line {seq}"))))
        .collect();
    assert_eq!(feed.prepend_page(page.clone()), 3);
    assert_eq!(
        texts(&feed),
        vec!["line 2", "line 3", "line 4", "line 5", "line 6", "line 7"]
    );
    assert!(feed.items().windows(2).all(|pair| pair[0].id < pair[1].id));
    assert_eq!(feed.oldest_seq(), Some(2));

    // The same page again is entirely at-or-above the oldest seq: nothing.
    assert_eq!(feed.prepend_page(page), 0);
    assert_eq!(feed.len(), 6);

    // A page arriving mid-replay is dropped — the replay decides the prefix.
    feed.apply_reset();
    assert_eq!(
        feed.prepend_page(vec![(Some(0), ActivityEvent::narration("nope"))]),
        0
    );
}

/// EXP-846/848: an older page carries its own `config_state`, `usage`,
/// `rate_limit`, `turn` and compaction edges — history, all of it. Folding
/// it must leave the LIVE latest-wins slots exactly as the newest frames
/// set them (the scratch feed in `prepend_page` is that guard), while its
/// ROWS still land in front.
#[test]
fn an_older_page_never_touches_the_latest_wins_slots() {
    use crate::frames::{CompactionPhase, ConfigMode, TurnState};

    let mut feed = SteerFeed::new();
    // The live tail: a settled run, configured in build mode, metered.
    feed.apply_seq(
        Some(10),
        ActivityEvent::ConfigState {
            options: Vec::new(),
            current_mode: Some("bypassPermissions".to_string()),
            modes: Some(vec![
                ConfigMode::new("plan", "Plan"),
                ConfigMode::new("bypassPermissions", "Build"),
            ]),
            commands: None,
            at: None,
        },
    );
    feed.apply_seq(Some(11), ActivityEvent::usage(1_000, 200_000, Some(0.5)));
    feed.apply_seq(Some(12), ActivityEvent::turn(TurnState::Ended));
    feed.apply_seq(Some(13), ActivityEvent::narration("the newest line"));

    let page: Vec<(Option<u64>, ActivityEvent)> = vec![
        (
            Some(1),
            ActivityEvent::ConfigState {
                options: Vec::new(),
                current_mode: Some("plan".to_string()),
                modes: Some(vec![ConfigMode::new("plan", "Plan")]),
                commands: None,
                at: None,
            },
        ),
        (Some(2), ActivityEvent::usage(180_000, 200_000, Some(9.0))),
        (Some(3), ActivityEvent::turn(TurnState::Started)),
        (
            Some(4),
            ActivityEvent::rate_limit("rejected", Some(1), Some("walled".to_string())),
        ),
        (Some(5), ActivityEvent::compaction(CompactionPhase::Started, None)),
        (Some(6), ActivityEvent::narration("an old line")),
    ];
    assert!(feed.prepend_page(page) > 0);

    // The rows arrived…
    assert_eq!(texts(&feed), vec!["an old line", "the newest line"]);
    // …and NOT one slot moved.
    assert_eq!(
        feed.config().and_then(|config| config.current_mode.clone()),
        Some("bypassPermissions".to_string())
    );
    assert_eq!(
        feed.usage().map(|usage| usage.context_used),
        Some(1_000)
    );
    assert_eq!(feed.turn_state(), TurnState::Ended);
    assert!(feed.rate_limit().is_none(), "history cannot wall a live run");
    assert!(feed.compacting().is_none(), "history cannot start a compaction");
}

#[test]
fn blank_events_never_enter_the_feed() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("   "));
    feed.apply(ActivityEvent::user_message("\n"));
    feed.apply(ActivityEvent::Permission {
        tool: " ".into(),
        detail: None,
        at: None,
    });
    // A question with no options is not answerable, so it is not a card.
    feed.apply(ActivityEvent::Question {
        text: "Which?".into(),
        options: vec![],
        multi_select: None,
        plan_mode: None,
        id: "q1".into(),
        ask_id: None,
        index: None,
        total: None,
        header: None,
        at: None,
    });
    assert!(feed.is_empty());
    // A blank tool detail is dropped, but the call itself renders.
    feed.apply(ActivityEvent::tool("Edit", Some("  ".into())));
    assert_eq!(
        feed.items()[0].kind,
        FeedKind::Tool {
            name: "Edit".into(),
            detail: None,
            subagent_id: None,
            call_id: None,
            tool_kind: None,
            settled: false,
            failed: false,
            diff: None,
            output: None,
            preview: None,
            script: None,
            settled_at: None,
            started_at: None,
        }
    );
}

/// EXP-1279: a script's log folds into its tool row on the settle and
/// weighs in the byte budget; an update without one keeps it.
#[test]
fn a_script_log_folds_into_its_tool_row() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Tool {
        name: "mcp__codemode__exec".into(),
        detail: None,
        id: Some("tc-s".into()),
        tool_kind: Some(ToolKind::Script),
        subagent_id: None,
        at: None,
    });
    let before = feed.bytes;
    let log = crate::frames::ScriptLog {
        count: Some(1),
        elapsed_ms: Some(10),
        calls: vec![crate::frames::ScriptLogCall {
            tool: "exponential.exponential_issues_get".into(),
            subject: Some("EXP-1".into()),
            ok: true,
            ms: Some(9),
        }],
        source: Some("return 1".into()),
    };
    feed.apply(ActivityEvent::ToolUpdate {
        id: "tc-s".into(),
        status: Some(ToolUpdateStatus::Completed),
        diff: None,
        output: None,
        at: None,
        preview: None,
        script: Some(log.clone()),
    });
    feed.apply(ActivityEvent::tool_update("tc-s", Some(ToolUpdateStatus::Completed), None));
    match &feed.items()[0].kind {
        FeedKind::Tool { script, settled, .. } => {
            assert!(*settled);
            assert_eq!(script.as_ref(), Some(&log));
        }
        other => panic!("{other:?}"),
    }
    assert!(feed.bytes > before, "the log weighs in the budget");
}

// ── EXP-785/786: tool_update folds into its tool row ─────────────────

fn tool_with_id(id: &str, kind: ToolKind) -> ActivityEvent {
    ActivityEvent::Tool {
        name: "Edit".into(),
        detail: Some("src/a.rs".into()),
        id: Some(id.into()),
        tool_kind: Some(kind),
        subagent_id: None,
        at: None,
    }
}

fn tool_state(feed: &SteerFeed, at: usize) -> (bool, bool, Option<String>) {
    match &feed.items()[at].kind {
        FeedKind::Tool {
            settled,
            failed,
            diff,
            ..
        } => (*settled, *failed, diff.clone()),
        other => panic!("not a tool row: {other:?}"),
    }
}

/// EXP-1241: the settle's `at` rides on the row (the comment card's
/// time until its comment syncs); a status-less update never sets it.
#[test]
fn a_settling_update_stamps_its_time() {
    let settled_at = |feed: &SteerFeed| match &feed.items()[0].kind {
        FeedKind::Tool { settled_at, .. } => *settled_at,
        other => panic!("not a tool row: {other:?}"),
    };
    let update = |status: Option<ToolUpdateStatus>, at: Option<i64>| ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status,
        diff: None,
        output: None,
        at,
        preview: None,
        script: None,
    };
    let mut feed = SteerFeed::new();
    feed.apply(tool_with_id("tc-1", ToolKind::Other));
    feed.apply(update(None, Some(1_000)));
    assert_eq!(settled_at(&feed), None);
    feed.apply(update(Some(ToolUpdateStatus::Completed), Some(2_000)));
    assert_eq!(settled_at(&feed), Some(2_000));
    // A later settle without a time keeps the one it had.
    feed.apply(update(Some(ToolUpdateStatus::Completed), None));
    assert_eq!(settled_at(&feed), Some(2_000));
}

#[test]
fn a_tool_update_settles_and_diffs_its_row_and_never_adds_one() {
    let mut feed = SteerFeed::new();
    feed.apply(tool_with_id("tc-1", ToolKind::Edit));
    feed.apply(ActivityEvent::narration("between"));
    feed.apply(tool_with_id("tc-2", ToolKind::Execute));
    let bytes = feed.bytes();

    feed.apply(ActivityEvent::tool_update(
        "tc-1",
        Some(ToolUpdateStatus::Completed),
        Some("--- a/src/a.rs\n+++ b/src/a.rs\n".into()),
    ));
    assert_eq!(feed.len(), 3, "an update is never a row");
    assert_eq!(
        tool_state(&feed, 0),
        (true, false, Some("--- a/src/a.rs\n+++ b/src/a.rs\n".to_string()))
    );
    assert_eq!(tool_state(&feed, 2), (false, false, None));
    // The diff weighs against the budget.
    assert_eq!(feed.bytes(), bytes + "--- a/src/a.rs\n+++ b/src/a.rs\n".len());
    assert!(matches!(
        &feed.items()[0].kind,
        FeedKind::Tool { call_id: Some(id), tool_kind: Some(ToolKind::Edit), .. } if id == "tc-1"
    ));

    // A failed settle wins over the completed one; the diff stays.
    feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Failed), None));
    assert!(tool_state(&feed, 0).0);
    assert!(tool_state(&feed, 0).1);
    assert!(tool_state(&feed, 0).2.is_some());
    // A status-less update carrying only a diff does not settle.
    feed.apply(ActivityEvent::tool_update("tc-2", None, Some("+x\n".into())));
    assert_eq!(tool_state(&feed, 2), (false, false, Some("+x\n".to_string())));
}

#[test]
fn a_tool_update_for_an_unknown_id_is_dropped() {
    let mut feed = SteerFeed::new();
    feed.apply(tool_with_id("tc-1", ToolKind::Read));
    let bytes = feed.bytes();
    feed.apply(ActivityEvent::tool_update(
        "tc-evicted",
        Some(ToolUpdateStatus::Failed),
        Some("+never\n".into()),
    ));
    assert_eq!(feed.len(), 1);
    assert_eq!(feed.bytes(), bytes);
    assert_eq!(tool_state(&feed, 0), (false, false, None));
    // An id-less legacy tool row never matches either.
    feed.apply(ActivityEvent::tool("Grep", None));
    feed.apply(ActivityEvent::tool_update("", Some(ToolUpdateStatus::Completed), None));
    assert_eq!(tool_state(&feed, 1), (false, false, None));
}

#[test]
fn a_tool_update_folds_into_the_newest_row_with_that_id() {
    let mut feed = SteerFeed::new();
    feed.apply(tool_with_id("tc-1", ToolKind::Edit));
    feed.apply(tool_with_id("tc-1", ToolKind::Edit));
    feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Completed), None));
    assert_eq!(tool_state(&feed, 0), (false, false, None));
    assert_eq!(tool_state(&feed, 1), (true, false, None));
}

/// EXP-846: a settle's MCP preview lands ON the tool row and an empty one
/// never replaces what a previous update carried.
#[test]
fn a_tool_update_preview_lands_on_the_tool_row() {
    let mut feed = SteerFeed::new();
    feed.apply(tool_with_id("tc-1", ToolKind::Other));
    let preview = crate::frames::ToolPreview {
        identifier: Some("EXP-42".into()),
        title: Some("Fix the flicker".into()),
        ..crate::frames::ToolPreview::default()
    };
    feed.apply(ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status: Some(ToolUpdateStatus::Completed),
        script: None,
        diff: None,
        output: None,
        at: None,
        preview: Some(preview.clone()),
    });
    let row_preview = |feed: &SteerFeed| match &feed.items()[0].kind {
        FeedKind::Tool { preview, .. } => preview.clone(),
        other => panic!("expected a tool row, got {other:?}"),
    };
    assert_eq!(row_preview(&feed), Some(preview.clone()));
    // An EMPTY preview says nothing, so the row keeps the one it has.
    feed.apply(ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status: None,
        script: None,
        diff: Some("+x\n".into()),
        output: None,
        at: None,
        preview: Some(crate::frames::ToolPreview::default()),
    });
    assert_eq!(row_preview(&feed), Some(preview));
    // …and an update for a row nobody holds is still dropped whole.
    feed.apply(ActivityEvent::ToolUpdate {
        id: "tc-9".into(),
        status: Some(ToolUpdateStatus::Completed),
        script: None,
        diff: None,
        output: None,
        at: None,
        preview: None,
    });
    assert_eq!(feed.len(), 1);
}

/// EXP-895: an `execute` settle's command output folds onto the tool row,
/// weighs against the byte budget, and is never cleared by a later update
/// that carries none.
#[test]
fn a_tool_update_output_lands_on_the_tool_row_and_counts_its_bytes() {
    let mut feed = SteerFeed::new();
    feed.apply(tool_with_id("tc-1", ToolKind::Execute));
    let empty = feed.bytes();
    let printed = "\\ 2 more lines truncated\n12 passed\n";
    feed.apply(ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status: Some(ToolUpdateStatus::Completed),
        script: None,
        diff: None,
        output: Some(printed.into()),
        at: None,
        preview: None,
    });
    let row_output = |feed: &SteerFeed| match &feed.items()[0].kind {
        FeedKind::Tool { output, .. } => output.clone(),
        other => panic!("expected a tool row, got {other:?}"),
    };
    assert_eq!(row_output(&feed), Some(printed.to_string()));
    assert_eq!(feed.bytes(), empty + printed.len());
    // A later update with no output leaves the settled one alone, and a
    // BLANK one says nothing either.
    feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Failed), None));
    assert_eq!(row_output(&feed), Some(printed.to_string()));
    feed.apply(ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status: None,
        script: None,
        diff: None,
        output: Some("   ".into()),
        at: None,
        preview: None,
    });
    assert_eq!(row_output(&feed), Some(printed.to_string()));
    assert_eq!(feed.len(), 1, "an update is never a row of its own");
}

/// EXP-895: the ONE expanded row — the last item, and only while it is an
/// unsettled tool call.
#[test]
fn the_live_tool_row_is_the_last_unsettled_tool_call_and_nothing_else() {
    let mut feed = SteerFeed::new();
    assert_eq!(live_tool_row_id(feed.items()), None, "an empty feed runs nothing");
    feed.apply(ActivityEvent::narration("Running the tests."));
    assert_eq!(live_tool_row_id(feed.items()), None, "prose is not a tool row");

    feed.apply(tool_with_id("tc-1", ToolKind::Execute));
    let running = feed.items()[1].id;
    assert_eq!(live_tool_row_id(feed.items()), Some(running));

    // Its settle folds INTO that row — the row stays last, and stops
    // being live.
    feed.apply(ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Completed), None));
    assert_eq!(live_tool_row_id(feed.items()), None);

    // A second call runs; the row before it is compact again even though
    // that one never settled.
    feed.apply(tool_with_id("tc-2", ToolKind::Execute));
    let second = feed.items()[2].id;
    assert_eq!(live_tool_row_id(feed.items()), Some(second));
    // Anything the agent says after a call moves the transcript on.
    feed.apply(ActivityEvent::narration("All green."));
    assert_eq!(live_tool_row_id(feed.items()), None);
}

// ── EXP-848: the turn slot ─────────────────────────────────────────────

/// EXP-1245: the owner's conversation input — main-transcript messages and
/// the turn EDGES (a republished identical edge logs nothing), with the
/// publisher's time.
#[test]
fn the_turn_log_records_messages_and_edges() {
    use crate::frames::TurnState;
    let turn = |state: TurnState, started_at: Option<i64>, at: Option<i64>| ActivityEvent::Turn {
        state,
        started_at,
        tokens: None,
        writing: None,
        at,
    };
    let mut feed = SteerFeed::new();
    feed.apply(turn(TurnState::Started, Some(1_000), Some(1_000)));
    feed.apply(turn(TurnState::Started, Some(1_000), Some(1_500)));
    feed.apply(turn(TurnState::Ended, Some(1_000), Some(2_000)));
    feed.apply(turn(TurnState::Ended, Some(1_000), Some(2_100)));
    feed.apply(ActivityEvent::UserMessage { text: "next".into(), subagent_id: None, at: Some(3_000) });
    feed.apply(ActivityEvent::UserMessage {
        text: "to the subagent".into(),
        subagent_id: Some("s1".into()),
        at: Some(3_100),
    });
    feed.apply(turn(TurnState::Started, Some(3_010), Some(3_010)));
    assert_eq!(
        feed.turn_log(),
        &[
            TurnEdge::Started { at: 1_000 },
            TurnEdge::Ended { at: 2_000 },
            TurnEdge::Message { at: 3_000, text: "next".into() },
            TurnEdge::Started { at: 3_010 },
        ]
    );
    // A local send logs once: its transcript twin is consumed.
    feed.push_local_message("go");
    feed.apply(ActivityEvent::UserMessage { text: "go".into(), subagent_id: None, at: Some(9_000) });
    assert_eq!(
        feed.turn_log().iter().filter(|edge| matches!(edge, TurnEdge::Message { .. })).count(),
        2
    );
}

/// EXP-1245: the turn log survives an EXP-783 swap that retains a
/// prefix (its edges stay), a message sent mid-replay is logged exactly
/// once by the commit, and an older page's edges join it in front.
#[test]
fn the_turn_log_survives_swaps_and_older_pages() {
    use crate::frames::TurnState;
    let turn = |state: TurnState, at: i64| ActivityEvent::Turn {
        state,
        started_at: (state == TurnState::Started).then_some(at),
        tokens: None,
        writing: None,
        at: Some(at),
    };
    let message = |text: &str, at: i64| ActivityEvent::UserMessage {
        text: text.into(),
        subagent_id: None,
        at: Some(at),
    };
    let mut feed = SteerFeed::new();
    feed.apply_seq(Some(10), message("first", 1_000));
    feed.apply_seq(Some(11), turn(TurnState::Started, 1_010));
    feed.apply_seq(Some(12), turn(TurnState::Ended, 1_500));
    feed.apply_seq(Some(13), ActivityEvent::narration("old tail"));

    // The relay's log reaches back to seq 13 only; a message is sent
    // while the replay stages.
    feed.apply_reset();
    feed.push_local_message("steer me");
    feed.apply_seq(Some(13), ActivityEvent::narration("old tail"));
    feed.apply_seq(Some(14), turn(TurnState::Started, 2_000));
    feed.apply_synced_from(13);
    // Its transcript twin is swallowed, so the commit's log is the one.
    feed.apply(message("steer me", 9_000));
    let log = feed.turn_log();
    assert_eq!(
        &log[..4],
        &[
            TurnEdge::Message { at: 1_000, text: "first".into() },
            TurnEdge::Started { at: 1_010 },
            TurnEdge::Ended { at: 1_500 },
            TurnEdge::Started { at: 2_000 },
        ]
    );
    assert_eq!(log.len(), 5);
    assert!(matches!(&log[4], TurnEdge::Message { text, .. } if text == "steer me"));

    // An older page: its message and edges land in FRONT of the log.
    let page = vec![
        (Some(1), message("earliest", 100)),
        (Some(2), turn(TurnState::Started, 110)),
        (Some(3), turn(TurnState::Ended, 200)),
    ];
    assert_eq!(feed.prepend_page(page), 1);
    assert_eq!(
        &feed.turn_log()[..4],
        &[
            TurnEdge::Message { at: 100, text: "earliest".into() },
            TurnEdge::Started { at: 110 },
            TurnEdge::Ended { at: 200 },
            TurnEdge::Message { at: 1_000, text: "first".into() },
        ]
    );
    assert_eq!(feed.turn_log().len(), 8);
}

#[test]
fn turn_is_a_slot_that_defaults_to_ended() {
    let mut feed = SteerFeed::new();
    // Before anything says otherwise a feed is IDLE — this is what keeps
    // every client from pulsing "Working…" at a run it just connected to.
    assert_eq!(feed.turn_state(), crate::frames::TurnState::Ended);
    feed.apply(ActivityEvent::turn(crate::frames::TurnState::Started));
    assert_eq!(feed.turn_state(), crate::frames::TurnState::Started);
    assert!(feed.is_empty(), "never a row");
    feed.apply(ActivityEvent::turn(crate::frames::TurnState::Ended));
    assert_eq!(feed.turn_state(), crate::frames::TurnState::Ended);
    assert!(feed.is_empty());
}

// ── EXP-861: the queue slot ────────────────────────────────────────────

#[test]
fn queue_is_a_slot_that_replaces_whole_and_clears_on_empty() {
    let mut feed = SteerFeed::new();
    assert!(feed.queue().is_empty());
    let held = |id: &str, text: &str| crate::frames::QueuedMessage {
        id: id.to_string(),
        text: text.to_string(),
        sent: false,
    };
    feed.apply(ActivityEvent::queue(vec![held("m1", "first")]));
    assert_eq!(feed.queue().len(), 1);
    assert!(feed.is_empty(), "never a row");
    feed.apply(ActivityEvent::queue(vec![held("m1", "first"), held("m2", "second")]));
    assert_eq!(feed.queue().len(), 2);
    // The optimistic half of an unqueue drops one line locally.
    feed.remove_queued("m1");
    assert_eq!(feed.queue().len(), 1);
    assert_eq!(feed.queue()[0].id, "m2");
    feed.remove_queued("no-such-id");
    assert_eq!(feed.queue().len(), 1);
    feed.apply(ActivityEvent::queue(Vec::new()));
    assert!(feed.queue().is_empty());
    assert_eq!(QUEUE_STRIP_TITLE, "Queued");
    assert_eq!(QUEUE_REMOVE_LABEL, "Remove from queue");
}

// ── EXP-784: the rate-limit slot ───────────────────────────────────────

#[test]
fn rate_limit_is_a_slot_and_an_empty_or_ok_status_clears_it() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::rate_limit(
        "allowed_warning",
        Some(1_700_000_000_000),
        Some("  80% of the 5-hour window  ".into()),
    ));
    assert!(feed.is_empty(), "never a row");
    assert_eq!(
        feed.rate_limit(),
        Some(&SessionRateLimit {
            status: "allowed_warning".into(),
            resets_at: Some(1_700_000_000_000),
            message: Some("  80% of the 5-hour window  ".into()),
        })
    );
    feed.apply(ActivityEvent::rate_limit("rejected", None, Some("".into())));
    assert_eq!(
        feed.rate_limit(),
        Some(&SessionRateLimit { status: "rejected".into(), resets_at: None, message: None })
    );
    feed.apply(ActivityEvent::rate_limit("ok", None, None));
    assert_eq!(feed.rate_limit(), None);
    feed.apply(ActivityEvent::rate_limit("rejected", None, None));
    feed.apply(ActivityEvent::rate_limit("", None, None));
    assert_eq!(feed.rate_limit(), None);
}

#[test]
fn a_replay_swap_repaints_the_rate_limit_from_the_staged_events() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::rate_limit("rejected", None, None));
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("replayed"));
    feed.apply(ActivityEvent::rate_limit("allowed_warning", None, None));
    feed.apply_synced();
    assert_eq!(feed.rate_limit().map(|r| r.status.as_str()), Some("allowed_warning"));
    // A replay that carries none leaves the slot empty, not stale.
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("again"));
    feed.apply_synced();
    assert_eq!(feed.rate_limit(), None);
}

// ── Diff: latest replaces, empty clears (EXP-688) ──────────────────────

#[test]
fn diffs_replace_the_previous_one_and_never_enter_the_feed() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::diff("--- a\n+++ b\n"));
    assert_eq!(feed.latest_diff(), Some("--- a\n+++ b\n"));
    assert!(feed.is_empty());
    feed.apply(ActivityEvent::diff("--- c\n+++ d\n"));
    assert_eq!(feed.latest_diff(), Some("--- c\n+++ d\n"));
    // EXP-688: an empty diff means the branch no longer differs.
    feed.apply(ActivityEvent::diff("   "));
    assert_eq!(feed.latest_diff(), None);
}

// ── Compaction (EXP-724) ───────────────────────────────────────────────

/// EXP-1324: `started` opens ONE Reasoning row, `ended` settles that
/// same row with its duration; a lone `ended` is a settled row.
#[test]
fn thought_edges_fold_into_one_reasoning_row() {
    let edge = |id: &str, state, duration_ms| ActivityEvent::Thought {
        id: id.to_string(),
        state,
        duration_ms,
        subagent_id: None,
        at: None,
    };
    let mut feed = SteerFeed::new();
    feed.apply(edge("t1", crate::frames::ThoughtState::Started, None));
    feed.apply(edge("t1", crate::frames::ThoughtState::Started, None));
    assert_eq!(feed.len(), 1);
    assert!(matches!(feed.items()[0].kind, FeedKind::Thought { running: true, .. }));
    feed.apply(edge("t1", crate::frames::ThoughtState::Ended, Some(5400)));
    assert_eq!(feed.len(), 1);
    assert!(matches!(
        feed.items()[0].kind,
        FeedKind::Thought { running: false, duration_ms: Some(5400), .. }
    ));
    feed.apply(edge("t2", crate::frames::ThoughtState::Ended, Some(10)));
    assert_eq!(feed.len(), 2);
    assert!(matches!(feed.items()[1].kind, FeedKind::Thought { running: false, .. }));
}

#[test]
fn a_compaction_shows_the_strip_until_ended_then_leaves_a_marker() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::compaction(CompactionPhase::Started, Some("manual")));
    assert_eq!(
        feed.compacting(),
        Some(&Compaction {
            trigger: Some("manual".into())
        })
    );
    // The strip is state, never a row.
    assert!(feed.is_empty());
    feed.apply(ActivityEvent::compaction(CompactionPhase::Ended, None));
    assert_eq!(feed.compacting(), None);
    assert_eq!(feed.items()[0].kind, FeedKind::Compaction);
    // A bare `ended` (codex auto-compaction) still marks the timeline.
    feed.apply(ActivityEvent::compaction(CompactionPhase::Ended, None));
    assert_eq!(feed.len(), 2);
    assert_eq!(COMPACTING_LABEL, "Compacting context…");
    assert_eq!(COMPACTED_LABEL, "Context compacted");
}

#[test]
fn the_caller_can_drop_a_stale_compaction_and_the_swap_does_too() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::compaction(CompactionPhase::Started, None));
    feed.clear_compaction();
    assert_eq!(feed.compacting(), None);

    feed.apply(ActivityEvent::compaction(CompactionPhase::Started, None));
    feed.apply_reset();
    // Still up while staging — the reset clears nothing on the spot.
    assert!(feed.compacting().is_some());
    feed.apply(ActivityEvent::narration("replayed"));
    feed.apply_synced();
    // The replay carried no `started`, so the swap re-derived "not
    // compacting".
    assert_eq!(feed.compacting(), None);
    assert_eq!(texts(&feed), vec!["replayed".to_string()]);
}

// ── Live config + usage (EXP-746) ──────────────────────────────────────

fn config_event(model: &str, mode: Option<&str>) -> ActivityEvent {
    ActivityEvent::ConfigState {
        options: vec![ConfigOption {
            value: Some(model.to_string()),
            values: Some(vec![
                ConfigValue::new("opus", "Opus"),
                ConfigValue::new("sonnet", "Sonnet"),
            ]),
            ..ConfigOption::new("model", "Model")
        }],
        current_mode: mode.map(str::to_string),
        modes: Some(vec![ConfigMode::new("plan", "Plan")]),
        commands: Some(vec![ConfigCommand::new("review", "Review the diff")]),
        at: None,
    }
}

/// EXP-1051: a two-segment breakdown — the measured base and an estimated
/// project segment that carries the one `detail` string.
fn context_layout_segments(base: i64, project: i64) -> Vec<ContextSegment> {
    vec![
        ContextSegment {
            key: ContextSegmentKey::Base,
            tokens: base,
            source: ContextSegmentSource::Measured,
            detail: None,
        },
        ContextSegment {
            key: ContextSegmentKey::Project,
            tokens: project,
            source: ContextSegmentSource::Estimated,
            detail: Some("CLAUDE.md".to_string()),
        },
    ]
}

fn context_layout_event(base: i64, project: i64) -> ActivityEvent {
    ActivityEvent::context_layout(context_layout_segments(base, project))
}

#[test]
fn config_state_is_a_slot_not_a_row() {
    let mut feed = SteerFeed::new();
    assert_eq!(feed.config(), None);
    feed.apply(config_event("opus", Some("plan")));
    let config = feed.config().expect("a config snapshot");
    assert_eq!(config.options.len(), 1);
    assert_eq!(config.options[0].value.as_deref(), Some("opus"));
    assert_eq!(config.current_mode.as_deref(), Some("plan"));
    assert_eq!(config.modes, vec![ConfigMode::new("plan", "Plan")]);
    assert_eq!(
        config.commands,
        vec![ConfigCommand::new("review", "Review the diff")]
    );
    // The chips are state; nothing lands in the transcript.
    assert!(feed.is_empty());
    // A blank current_mode is "no mode", not a mode named "".
    feed.apply(config_event("opus", Some("  ")));
    assert_eq!(feed.config().unwrap().current_mode, None);
}

#[test]
fn a_newer_config_state_replaces_the_snapshot() {
    let mut feed = SteerFeed::new();
    feed.apply(config_event("opus", Some("plan")));
    // The publisher always re-emits the FULL config — an absent modes /
    // commands list is authoritative, not "keep the old ones".
    feed.apply(ActivityEvent::ConfigState {
        options: vec![ConfigOption::new("effort", "Effort")],
        current_mode: None,
        modes: None,
        commands: None,
        at: None,
    });
    let config = feed.config().unwrap();
    assert_eq!(config.options, vec![ConfigOption::new("effort", "Effort")]);
    assert_eq!(config.current_mode, None);
    assert!(config.modes.is_empty());
    assert!(config.commands.is_empty());
    assert!(feed.is_empty());
}

#[test]
fn usage_is_a_slot_and_a_zero_size_clears_it() {
    let mut feed = SteerFeed::new();
    assert_eq!(feed.usage(), None);
    feed.apply(ActivityEvent::usage(124_000, 200_000, Some(1.25)));
    assert_eq!(
        feed.usage(),
        Some(SessionUsage {
            context_used: 124_000,
            context_size: 200_000,
            cost_usd: Some(1.25),
        })
    );
    assert!(feed.is_empty());
    feed.apply(ActivityEvent::usage(130_000, 200_000, None));
    assert_eq!(feed.usage().unwrap().context_used, 130_000);
    assert_eq!(feed.usage().unwrap().cost_usd, None);
    // A zero context size is the engine saying "unknown" — clear the
    // meter rather than draw 0/0.
    feed.apply(ActivityEvent::usage(0, 0, None));
    assert_eq!(feed.usage(), None);
}

/// EXP-1051: `context_layout` is a slot right behind `usage`, latest-wins
/// WHOLE — the frame published after a `/clear` REPLACES the vec rather
/// than merging into it, and it never becomes a feed row.
#[test]
fn context_layout_is_a_slot_and_a_later_frame_replaces_the_whole_vec() {
    let mut feed = SteerFeed::new();
    assert!(feed.context_layout().is_empty());
    feed.apply(context_layout_event(21_000, 9_800));
    assert_eq!(
        feed.context_layout(),
        context_layout_segments(21_000, 9_800).as_slice()
    );
    assert!(feed.is_empty(), "state, never a transcript row");
    // A `/clear` republishes the whole breakdown — the newest frame is
    // the whole truth, not a patch onto the old segments.
    feed.apply(ActivityEvent::context_layout(vec![ContextSegment {
        key: ContextSegmentKey::Base,
        tokens: 18_500,
        source: ContextSegmentSource::Measured,
        detail: None,
    }]));
    assert_eq!(feed.context_layout().len(), 1);
    assert_eq!(feed.context_layout()[0].tokens, 18_500);
}

#[test]
fn a_replay_swap_repaints_config_and_usage_from_the_staged_events() {
    let mut feed = SteerFeed::new();
    feed.apply(config_event("opus", Some("plan")));
    feed.apply(ActivityEvent::usage(10, 200, None));
    feed.apply(context_layout_event(21_000, 9_800));

    feed.apply_reset();
    // Still up while staging — the reset clears nothing on the spot.
    assert!(feed.config().is_some());
    assert!(feed.usage().is_some());
    assert!(!feed.context_layout().is_empty());

    // The relay replays its latest-wins slots after the log, inside the
    // same staged burst.
    feed.apply(ActivityEvent::narration("replayed"));
    feed.apply(config_event("sonnet", None));
    feed.apply(ActivityEvent::usage(20, 200, Some(0.5)));
    feed.apply(context_layout_event(18_500, 4_200));
    feed.apply_synced();
    assert_eq!(
        feed.config().unwrap().options[0].value.as_deref(),
        Some("sonnet")
    );
    assert_eq!(feed.usage().unwrap().context_used, 20);
    assert_eq!(
        feed.context_layout(),
        context_layout_segments(18_500, 4_200).as_slice()
    );
    assert_eq!(texts(&feed), vec!["replayed".to_string()]);

    // A replay that carried NONE of the kinds (an old publisher, a PTY
    // run) leaves the slots empty rather than showing stale chips.
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("second"));
    feed.apply_synced();
    assert_eq!(feed.config(), None);
    assert_eq!(feed.usage(), None);
    assert!(feed.context_layout().is_empty());
}

// ── Echo dedupe (EXP-78) ───────────────────────────────────────────────

#[test]
fn a_local_message_swallows_its_transcript_twin_once() {
    let mut feed = SteerFeed::new();
    feed.push_local_message("do the thing");
    assert_eq!(texts(&feed), vec!["do the thing"]);
    // The transcript echo of the SAME text is skipped…
    feed.apply(ActivityEvent::user_message("do the thing"));
    assert_eq!(feed.len(), 1);
    // …but only once: a genuinely repeated turn still renders.
    feed.apply(ActivityEvent::user_message("do the thing"));
    assert_eq!(feed.len(), 2);
}

#[test]
fn the_echo_fifo_is_capped_at_eight() {
    let mut feed = SteerFeed::new();
    for i in 0..ECHO_CAP + 2 {
        feed.note_local_echo(&format!("msg {i}"));
    }
    // The two oldest fell off the FIFO, so their twins render.
    feed.apply(ActivityEvent::user_message("msg 0"));
    feed.apply(ActivityEvent::user_message("msg 1"));
    assert_eq!(texts(&feed), vec!["msg 0", "msg 1"]);
    // A still-remembered one is deduped away.
    feed.apply(ActivityEvent::user_message("msg 5"));
    assert_eq!(feed.len(), 2);
}

// ── Question identity (protocol v2) ────────────────────────────────────

#[test]
fn a_re_emitted_question_replaces_its_card_in_place() {
    let mut feed = SteerFeed::new();
    feed.apply(question("toolu_01", "Which color?"));
    feed.apply(ActivityEvent::narration("thinking"));
    let card_id = feed.items()[0].id;

    // The desktop learned another option and re-publishes the same id.
    feed.apply(ActivityEvent::Question {
        text: "Which color?".into(),
        options: vec![
            QuestionOption::new("Yes", "1"),
            QuestionOption::new("No", "2"),
            QuestionOption {
                free_text: true,
                ..QuestionOption::new("Type something.", "3")
            },
        ],
        multi_select: None,
        plan_mode: None,
        id: "toolu_01".into(),
        ask_id: None,
        index: None,
        total: None,
        header: Some("Color".into()),
        at: None,
    });
    assert_eq!(feed.len(), 2, "replaced, not appended");
    assert_eq!(feed.items()[0].id, card_id, "the card keeps its identity");
    let card = feed.items()[0].question().unwrap();
    assert_eq!(card.options.len(), 3);
    assert_eq!(card.header.as_deref(), Some("Color"));
    // Position holds: the narration is still after it.
    assert_eq!(texts(&feed)[1], "thinking");
}

#[test]
fn a_re_emission_never_un_resolves_a_card() {
    let mut feed = SteerFeed::new();
    feed.apply(question("toolu_01", "Which color?"));
    feed.apply(ActivityEvent::QuestionResolved {
        id: Some("toolu_01".into()),
        ask_id: None,
        answers: Some(vec!["Red".into()]),
        dismissed: None,
        at: None,
    });
    feed.apply(question("toolu_01", "Which color?"));
    let card = feed.items()[0].question().unwrap();
    assert!(card.resolved);
    assert_eq!(card.answer.as_deref(), Some("Red"));
}

// ── question_resolved ──────────────────────────────────────────────────

#[test]
fn a_by_id_resolution_folds_every_answer_into_that_card() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    feed.apply(question("q2", "And?"));
    feed.apply(ActivityEvent::QuestionResolved {
        id: Some("q1".into()),
        ask_id: None,
        answers: Some(vec!["Red".into(), "Blue".into()]),
        dismissed: None,
        at: None,
    });
    let first = feed.items()[0].question().unwrap();
    assert!(first.resolved);
    assert_eq!(first.answer.as_deref(), Some("Red, Blue"));
    assert!(!feed.items()[1].question().unwrap().resolved);
}

#[test]
fn an_ask_resolution_lands_answers_positionally_and_skips_the_submit_step() {
    let mut feed = SteerFeed::new();
    for index in 1..=2u32 {
        feed.apply(ActivityEvent::Question {
            text: format!("Step {index}"),
            options: vec![QuestionOption::new("Yes", "1")],
            multi_select: None,
            plan_mode: None,
            id: format!("ask#{index}"),
            ask_id: Some("ask".into()),
            index: Some(index),
            total: Some(2),
            header: None,
            at: None,
        });
    }
    // The ask's final review/submit step: askId, no index.
    feed.apply(ActivityEvent::Question {
        text: "Submit answers?".into(),
        options: vec![QuestionOption::new("Submit", "\r")],
        multi_select: None,
        plan_mode: None,
        id: "ask#submit".into(),
        ask_id: Some("ask".into()),
        index: None,
        total: None,
        header: None,
        at: None,
    });
    feed.apply(ActivityEvent::QuestionResolved {
        id: None,
        ask_id: Some("ask".into()),
        answers: Some(vec!["Red".into(), "Blue".into()]),
        dismissed: None,
        at: None,
    });
    let answers: Vec<Option<String>> = feed
        .items()
        .iter()
        .filter_map(|item| item.question())
        .map(|card| card.answer.clone())
        .collect();
    assert_eq!(
        answers,
        vec![
            Some("Red".to_string()),
            Some("Blue".to_string()),
            None, // the submit step consumes none
        ]
    );
    assert!(feed.items().iter().all(|item| item
        .question()
        .is_none_or(|card| card.resolved)));
}

#[test]
fn a_dismissal_retires_every_card_of_the_ask_with_no_answer() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Question {
        text: "Step 1".into(),
        options: vec![QuestionOption::new("Yes", "1")],
        multi_select: None,
        plan_mode: None,
        id: "ask#1".into(),
        ask_id: Some("ask".into()),
        index: Some(1),
        total: Some(1),
        header: None,
        at: None,
    });
    feed.apply(ActivityEvent::QuestionResolved {
        id: None,
        ask_id: Some("ask".into()),
        answers: None,
        dismissed: Some(true),
        at: None,
    });
    let card = feed.items()[0].question().unwrap();
    assert!(card.resolved && card.dismissed);
    assert_eq!(card.answer, None);
}

#[test]
fn an_id_less_ask_less_resolution_retires_every_pending_card() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "One"));
    feed.apply(question("q2", "Two"));
    feed.apply(ActivityEvent::QuestionResolved {
        id: None,
        ask_id: None,
        answers: Some(vec!["A".into(), "B".into()]),
        dismissed: None,
        at: None,
    });
    let answers: Vec<Option<String>> = feed
        .items()
        .iter()
        .filter_map(|item| item.question())
        .map(|card| card.answer.clone())
        .collect();
    assert_eq!(answers, vec![Some("A".into()), Some("B".into())]);
}

/// #EXP-1864: a narration row keeps the `at` of its FIRST fragment,
/// the bubble's `HH:mm`; later fragments merge without moving it.
#[test]
fn a_narration_keeps_its_first_fragments_time() {
    let mut feed = SteerFeed::new();
    let fragment = |text: &str, at: i64| ActivityEvent::Narration {
        text: text.into(),
        before_question_id: None,
        message_id: Some("m1".into()),
        subagent_id: None,
        at: Some(at),
    };
    feed.apply(fragment("Hello ", 1_000));
    feed.apply(fragment("world", 9_000));
    assert_eq!(feed.items().len(), 1);
    assert!(matches!(&feed.items()[0].kind, FeedKind::Narration { text, at: Some(1_000), .. } if text == "Hello world"));
}

// ── Narration splicing (EXP-483) ───────────────────────────────────────

#[test]
fn anchored_narration_splices_above_its_question_by_ask_or_question_id() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("before"));
    feed.apply(question("toolu_01", "Approve?"));
    feed.apply(ActivityEvent::Narration {
        text: "the prose that was withheld".into(),
        before_question_id: Some("toolu_01".into()),
        message_id: None,
        subagent_id: None,
        at: None,
    });
    assert_eq!(
        texts(&feed),
        vec!["before", "the prose that was withheld", "Approve?"]
    );
}

#[test]
fn an_unmatched_anchor_appends_as_ever() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("before"));
    feed.apply(ActivityEvent::Narration {
        text: "orphan".into(),
        before_question_id: Some("evicted".into()),
        message_id: None,
        subagent_id: None,
        at: None,
    });
    assert_eq!(texts(&feed), vec!["before", "orphan"]);
}

// ── Answer locks ───────────────────────────────────────────────────────

#[test]
fn an_answer_locks_its_card_until_the_ack_or_the_timeout() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    let key = answer_key(&feed.items()[0]).unwrap();
    assert!(!feed.is_answer_locked(&key));

    feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
    assert!(feed.is_answer_locked(&key));
    assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Sending);

    feed.apply(ActivityEvent::AnswerAck {
        id: "q1".into(),
        ask_id: None,
        at: None,
    });
    assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Acked);
    assert!(feed.is_answer_locked(&key));

    // An acked card stays locked even if a stale deadline fires.
    feed.fail_answer(&key);
    assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Acked);
}

#[test]
fn a_missing_ack_re_enables_the_card() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    let key = answer_key(&feed.items()[0]).unwrap();
    feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
    feed.fail_answer(&key);
    assert_eq!(feed.answer_state(&key).unwrap().status, AnswerStatus::Error);
    assert!(!feed.is_answer_locked(&key));
}

#[test]
fn a_resolution_drops_the_lock_so_a_stale_deadline_cannot_reopen_it() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    let key = answer_key(&feed.items()[0]).unwrap();
    feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
    feed.apply(ActivityEvent::QuestionResolved {
        id: Some("q1".into()),
        ask_id: None,
        answers: Some(vec!["Yes".into()]),
        dismissed: None,
        at: None,
    });
    assert!(feed.answer_state(&key).is_none());
    feed.fail_answer(&key);
    assert!(feed.answer_state(&key).is_none());
}

// ── EXP-656 staged replay ──────────────────────────────────────────────

#[test]
fn a_reset_stages_instead_of_blanking_the_feed() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("already reading this"));

    feed.apply_reset();
    assert!(feed.is_staging());
    // The visible feed does NOT move while the replay buffers.
    feed.apply(ActivityEvent::narration("replayed 1"));
    feed.apply(ActivityEvent::narration("replayed 2"));
    assert_eq!(texts(&feed), vec!["already reading this"]);
    assert_eq!(feed.staged_len(), 2);

    feed.apply_synced();
    assert!(!feed.is_staging());
    assert_eq!(texts(&feed), vec!["replayed 1", "replayed 2"]);
}

#[test]
fn the_quiet_timer_fallback_commits_the_same_swap() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("old"));
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("replayed"));
    // No `activity_synced` (a publisher-driven republish carries none).
    feed.force_swap();
    assert!(!feed.is_staging());
    assert_eq!(texts(&feed), vec!["replayed"]);
}

/// #FEED-327 regression: a join replay that pauses mid-burst past the
/// quiet window and the cap keeps the painted (stored) tail exactly as it
/// is until its marker; only then does the whole replay swap in.
#[test]
fn a_join_replay_keeps_the_painted_tail_past_quiet_and_cap_until_its_marker() {
    use crate::enet_steer::{ReplayKind, ReplayTrigger};
    let mut feed = SteerFeed::new();
    // The stored tail: the NEWEST rows, painted on open.
    feed.apply_seq(Some(498), ActivityEvent::narration("newest 1"));
    feed.apply_seq(Some(499), ActivityEvent::narration("newest 2"));
    feed.apply_join_reset();
    assert_eq!(feed.staging_kind(), Some(ReplayKind::Join));
    // The replay's OLDEST stretch arrives, then the link pauses.
    feed.apply_seq(Some(0), ActivityEvent::narration("oldest 1"));
    feed.apply_seq(Some(1), ActivityEvent::narration("oldest 2"));
    assert!(!feed.commit_on(ReplayTrigger::Quiet));
    assert!(!feed.commit_on(ReplayTrigger::Cap));
    assert!(feed.is_staging());
    assert_eq!(texts(&feed), vec!["newest 1", "newest 2"], "no jump to the replay's oldest rows");
    // The rest of the burst and its marker.
    feed.apply_seq(Some(498), ActivityEvent::narration("newest 1"));
    feed.apply_seq(Some(499), ActivityEvent::narration("newest 2"));
    feed.apply_synced_from(0);
    assert!(!feed.is_staging());
    assert_eq!(texts(&feed), vec!["oldest 1", "oldest 2", "newest 1", "newest 2"]);
}

#[test]
fn a_join_replay_commits_on_a_keepalive_and_a_republish_on_quiet() {
    use crate::enet_steer::{ReplayKind, ReplayTrigger};
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("painted"));
    feed.apply_join_reset();
    feed.apply(ActivityEvent::narration("replayed"));
    assert!(feed.commit_on(ReplayTrigger::Keepalive));
    assert_eq!(texts(&feed), vec!["replayed"]);
    // A later reset is a republish: quiet commits it, as before.
    feed.apply_reset();
    assert_eq!(feed.staging_kind(), Some(ReplayKind::Republish));
    feed.apply(ActivityEvent::narration("republished"));
    assert!(feed.commit_on(ReplayTrigger::Quiet));
    assert_eq!(texts(&feed), vec!["republished"]);
    assert!(!feed.commit_on(ReplayTrigger::Cap), "nothing staging");
}

#[test]
fn a_second_reset_restarts_the_window_and_keeps_the_visible_feed() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("visible"));
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("superseded"));
    feed.apply_reset();
    assert_eq!(feed.staged_len(), 0);
    assert_eq!(texts(&feed), vec!["visible"]);
    feed.apply(ActivityEvent::narration("the real replay"));
    feed.apply_synced();
    assert_eq!(texts(&feed), vec!["the real replay"]);
}

#[test]
fn a_discarded_staging_keeps_the_visible_feed() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("visible"));
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("half a replay"));
    feed.discard_staging();
    assert!(!feed.is_staging());
    assert_eq!(texts(&feed), vec!["visible"]);
    // A synced with nothing staged is a no-op, never a wipe.
    feed.apply_synced();
    assert_eq!(texts(&feed), vec!["visible"]);
}

#[test]
fn the_swap_preserves_the_leading_ids_so_rows_keep_their_identity() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("one"));
    feed.apply(ActivityEvent::narration("two"));
    let ids: Vec<FeedItemId> = feed.items().iter().map(|item| item.id).collect();

    feed.apply_reset();
    feed.apply(ActivityEvent::narration("one"));
    feed.apply(ActivityEvent::narration("two"));
    feed.apply(ActivityEvent::narration("three"));
    feed.apply_synced();

    let after: Vec<FeedItemId> = feed.items().iter().map(|item| item.id).collect();
    assert_eq!(after[..2], ids[..], "the unchanged prefix keeps its ids");
}

#[test]
fn a_message_sent_during_a_replay_survives_the_swap_exactly_once() {
    let mut feed = SteerFeed::new();
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("history"));
    feed.push_local_message("steer me");
    assert_eq!(texts(&feed), vec!["steer me"], "it renders immediately");

    feed.apply_synced();
    // The replay predates the message, so the commit re-appends it.
    assert_eq!(texts(&feed), vec!["history", "steer me"]);
    // …and re-arms the dedupe, so the transcript twin is still swallowed.
    feed.apply(ActivityEvent::user_message("steer me"));
    assert_eq!(feed.len(), 2);
}

#[test]
fn a_message_the_replay_carried_back_is_not_duplicated() {
    let mut feed = SteerFeed::new();
    feed.apply_reset();
    feed.push_local_message("steer me");
    // The desktop's republish already contains the message.
    feed.apply(ActivityEvent::narration("working"));
    feed.apply(ActivityEvent::user_message("steer me"));
    feed.apply_synced();
    assert_eq!(texts(&feed), vec!["working", "steer me"]);
}

#[test]
fn an_in_flight_answer_lock_survives_the_swap() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    let key = answer_key(&feed.items()[0]).unwrap();
    feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);

    // The reconnect replays the card as UNANSWERED — the tap must stand.
    feed.apply_reset();
    feed.apply(question("q1", "Which?"));
    feed.apply_synced();
    assert!(feed.is_answer_locked(&key));
    assert_eq!(feed.answer_state(&key).unwrap().labels, vec!["Yes"]);
}

#[test]
fn a_lock_for_a_card_the_replay_dropped_is_not_carried() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    let key = answer_key(&feed.items()[0]).unwrap();
    feed.note_answer_sent(&key, vec!["1".into()], vec!["Yes".into()]);
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("the card aged out"));
    feed.apply_synced();
    assert!(feed.answer_state(&key).is_none());
}

#[test]
fn the_swap_clears_the_stale_diff_before_replaying() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::diff("--- old\n"));
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("no diff this time"));
    feed.apply_synced();
    assert_eq!(feed.latest_diff(), None);
}

/// Release review R3: the edit-run gate never parses a patch when a
/// member with NONE names its file — that member is a stub row on its
/// own. A patchless member with no subject still takes the full check
/// (and yields nothing).
#[test]
fn an_edit_run_with_a_subject_and_no_patch_has_rows_without_a_parse() {
    let tool = |id: u64, detail: Option<&str>| FeedItem {
        id,
        kind: FeedKind::Tool {
            name: "Edit".to_string(),
            detail: detail.map(str::to_string),
            subagent_id: None,
            call_id: None,
            tool_kind: ToolKind::parse("edit"),
            settled: false,
            failed: false,
            diff: None,
            output: None,
            preview: None,
            script: None,
            settled_at: None,
            started_at: None,
        },
        seq: None,
    };
    let items = vec![tool(1, None), tool(2, Some("  src/a.rs ")), tool(3, Some("   "))];
    assert!(edit_run_has_rows(&items, &[1]));
    assert!(edit_run_has_rows(&items, &[0, 1, 2]));
    assert!(!edit_run_has_rows(&items, &[0]));
    assert!(!edit_run_has_rows(&items, &[0, 2]), "a blank subject is no subject");
}

/// EXP-927 (release review R2): the swap blanks the strip's two slots
/// too — a replay that carries neither means the run has neither.
#[test]
fn the_swap_clears_the_task_list_and_background_tasks() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::task_list(vec![crate::frames::TaskListEntry {
        content: "Read the issue".to_string(),
        status: crate::frames::TaskListStatus::Pending,
    }]));
    feed.apply(ActivityEvent::background_tasks(vec![crate::BackgroundTask {
        id: "b1".to_string(),
        kind: crate::BackgroundTaskKind::Shell,
        description: "Sleep in the background".to_string(),
        tool_id: None,
        started_at: None,
    }]));
    assert_eq!(feed.task_list().len(), 1);
    assert_eq!(feed.background_tasks().len(), 1);
    feed.apply_reset();
    feed.apply(ActivityEvent::narration("no strip this time"));
    feed.apply_synced();
    assert!(feed.task_list().is_empty());
    assert!(feed.background_tasks().is_empty());
}

/// #EXP-1538 (dock.json LOCAL FIRST): a fresh feed seeded with the
/// session's last-known slots holds them through the join's staging
/// window, and the replay's ONE commit restates them (here: a new task
/// list, no queue).
#[test]
fn seeded_slots_hold_until_the_replay_restates_them() {
    let entry = |content: &str| crate::frames::TaskListEntry {
        content: content.to_string(),
        status: crate::frames::TaskListStatus::Pending,
    };
    let mut live = SteerFeed::new();
    live.apply(ActivityEvent::task_list(vec![entry("Read the issue")]));
    live.apply(ActivityEvent::queue(vec![crate::frames::QueuedMessage {
        id: "q1".to_string(),
        text: "and then".to_string(),
        ..Default::default()
    }]));
    let kept = live.stream_slots();
    assert!(!kept.is_empty());

    // BEFORE (an unseeded fresh view): nothing to draw until the commit
    // that ends the join's whole replay.
    let mut unseeded = SteerFeed::new();
    unseeded.apply_reset();
    unseeded.apply(ActivityEvent::narration("the replayed history"));
    unseeded.apply(ActivityEvent::task_list(vec![entry("Read the issue")]));
    assert!(unseeded.stream_slots().is_empty(), "blank through the replay");
    unseeded.apply_synced();
    assert_eq!(unseeded.task_list(), &[entry("Read the issue")]);

    let mut fresh = SteerFeed::new();
    assert!(fresh.stream_slots().is_empty());
    fresh.seed_stream_slots(kept.clone());
    assert_eq!(fresh.stream_slots(), kept, "drawn before any frame");
    fresh.apply_reset();
    fresh.apply(ActivityEvent::narration("the replayed history"));
    fresh.apply(ActivityEvent::task_list(vec![entry("Write the fix")]));
    assert_eq!(fresh.stream_slots(), kept, "staging never blanks the seed");
    fresh.apply_synced();
    assert_eq!(fresh.task_list(), &[entry("Write the fix")]);
    assert!(fresh.queue().is_empty(), "a replay with no queue means none");
}

// ── Projections ────────────────────────────────────────────────────────

#[test]
fn consecutive_plain_tool_calls_collapse_into_one_row() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("prose"));
    feed.apply(ActivityEvent::tool("Read", None));
    feed.apply(ActivityEvent::tool("Edit", None));
    feed.apply(ActivityEvent::tool("Bash", None));
    feed.apply(ActivityEvent::narration("more prose"));
    feed.apply(ActivityEvent::tool("Grep", None));

    let rows = feed.rows();
    assert_eq!(rows.len(), 4);
    assert!(matches!(rows[0], FeedRow::Single(_)));
    match &rows[1] {
        FeedRow::ToolRun { items, .. } => assert_eq!(items.len(), 3),
        other => panic!("expected a tool run, got {other:?}"),
    }
    assert!(matches!(rows[2], FeedRow::Single(_)));
    // A LONE tool call is its own single row, never a run of one.
    assert!(matches!(rows[3], FeedRow::Single(_)));
}

/// EXP-776: the owned index specs are the SAME grouping as the borrowed
/// rows — a renderer caching specs paints exactly what `rows()` would.
#[test]
fn row_specs_resolve_to_the_same_rows_as_the_borrowed_grouping() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("prose"));
    feed.apply(ActivityEvent::tool("Read", None));
    feed.apply(ActivityEvent::tool("Edit", None));
    feed.apply(ActivityEvent::Subagent {
        id: "agent_01".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Started,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    feed.apply(ActivityEvent::Tool {
        name: "Grep".into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some("agent_01".into()),
        at: None,
    });
    for index in 1..=2u32 {
        feed.apply(ActivityEvent::Question {
            text: format!("Step {index}"),
            options: vec![QuestionOption::new("Yes", "1")],
            multi_select: None,
            plan_mode: None,
            id: format!("q{index}"),
            ask_id: Some("ask_1".into()),
            index: Some(index),
            total: Some(2),
            header: None,
            at: None,
        });
    }
    feed.apply(ActivityEvent::tool("Bash", None));
    feed.apply(ActivityEvent::narration("done"));

    let specs = feed.row_specs();
    let resolved: Vec<FeedRow<'_>> = specs
        .iter()
        .map(|spec| spec.resolve(feed.items()))
        .collect();
    assert_eq!(resolved, feed.rows());
    assert_eq!(
        specs.iter().map(FeedRowSpec::id).collect::<Vec<_>>(),
        feed.rows().iter().map(FeedRow::id).collect::<Vec<_>>()
    );
    // Every item lands in exactly one row, in feed order within it.
    let mut seen: Vec<usize> = specs
        .iter()
        .flat_map(|spec| spec.item_indices().iter().copied())
        .collect();
    seen.sort_unstable();
    assert_eq!(seen, (0..feed.items().len()).collect::<Vec<_>>());
    assert!(matches!(specs[1], FeedRowSpec::ToolRun { ref items, .. } if items == &[1, 2]));
    assert!(matches!(specs[2], FeedRowSpec::Subagent { ref items, .. } if items == &[3, 4]));
    assert!(matches!(specs[3], FeedRowSpec::Ask { ref items, .. } if items == &[5, 6]));
}

#[test]
fn ask_cards_and_subagent_events_collect_into_their_own_rows() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Subagent {
        id: "agent_01".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Started,
        detail: Some("Map the crate".into()),
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    feed.apply(ActivityEvent::Tool {
        name: "Grep".into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some("agent_01".into()),
        at: None,
    });
    feed.apply(ActivityEvent::narration("meanwhile"));
    for index in 1..=2u32 {
        feed.apply(ActivityEvent::Question {
            text: format!("Step {index}"),
            options: vec![QuestionOption::new("Yes", "1")],
            multi_select: None,
            plan_mode: None,
            id: format!("ask#{index}"),
            ask_id: Some("ask".into()),
            index: Some(index),
            total: Some(2),
            header: None,
            at: None,
        });
    }
    // A later attributed call joins the subagent row it already opened.
    feed.apply(ActivityEvent::Tool {
        name: "Read".into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some("agent_01".into()),
        at: None,
    });

    let rows = feed.rows();
    assert_eq!(rows.len(), 3);
    match &rows[0] {
        FeedRow::Subagent {
            subagent_id, items, ..
        } => {
            assert_eq!(subagent_id, "agent_01");
            assert_eq!(items.len(), 3, "marker + both attributed calls");
        }
        other => panic!("expected a subagent row, got {other:?}"),
    }
    assert!(matches!(rows[1], FeedRow::Single(_)));
    match &rows[2] {
        FeedRow::Ask { ask_id, items, .. } => {
            assert_eq!(ask_id, "ask");
            assert_eq!(items.len(), 2);
        }
        other => panic!("expected an ask row, got {other:?}"),
    }
}

#[test]
fn subagents_are_summarized_in_first_appearance_order() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Started,
        detail: Some("first".into()),
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    feed.apply(ActivityEvent::Tool {
        name: "Grep".into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some("a1".into()),
        at: None,
    });
    feed.apply(ActivityEvent::Subagent {
        id: "a2".into(),
        agent_type: "plan".into(),
        status: SubagentStatus::Started,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    // EXP-350: an old desktop stamps the FALLBACK type on the completed
    // edge — it must never degrade the label, and its detail wins.
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: SUBAGENT_FALLBACK_TYPE.into(),
        status: SubagentStatus::Completed,
        detail: Some("done exploring".into()),
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });

    let agents = feed.subagents();
    assert_eq!(agents.len(), 2);
    assert_eq!(agents[0].subagent_id, "a1");
    assert_eq!(agents[0].agent_type, "explore");
    // EXP-847: no publisher named a title, so the chip falls back to the
    // agent type.
    assert_eq!(agents[0].title, None);
    assert!(agents[0].done);
    assert_eq!(agents[0].detail.as_deref(), Some("done exploring"));
    assert_eq!(agents[0].tool_count, 1);
    assert_eq!(agents[1].subagent_id, "a2");
    assert_eq!(agents[1].agent_type, "plan");
    assert!(!agents[1].done);
}

/// EXP-847: the spawning call's title rides the STARTED edge; a later
/// edge that dropped it must not blank the chip.
#[test]
fn a_subagent_title_is_the_first_one_any_edge_named() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Started,
        detail: None,
        at: None,
        tool_calls: None,
        title: Some("  Audit the shape proxies  ".into()),
        workflow_id: None,
    });
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: SUBAGENT_FALLBACK_TYPE.into(),
        status: SubagentStatus::Completed,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    let agents = feed.subagents();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].title.as_deref(), Some("Audit the shape proxies"));
    // …and the TYPE survives beside it, for the secondary caption.
    assert_eq!(agents[0].agent_type, "explore");
    assert!(agents[0].done);
    // EXP-849: the projection carries what the subagent DID, so the strip
    // captions the same thing the inline group row does. No tool rows in
    // this fixture, so there is nothing to summarize.
    assert_eq!(agents[0].tool_summary, None);
}

// ── EXP-789: the subagent strip (web `visibleSubagentTabs`) ────────────

fn run(subagent_id: &str, done: bool) -> SubagentSummary {
    SubagentSummary {
        subagent_id: subagent_id.to_string(),
        agent_type: "Explore".to_string(),
        done,
        detail: None,
        tool_count: 0,
        title: None,
        tool_summary: None,
        duplicate: false,
        workflow_id: None,
    }
}

/// The web test, case for case: completed runs drop, running ones stay.
#[test]
fn visible_tabs_drop_completed_runs_and_keep_running_ones() {
    let agents = [run("toolu_a", true), run("toolu_b", false)];
    assert_eq!(
        visible_subagent_tabs(&agents, None),
        vec![run("toolu_b", false)]
    );
}

#[test]
fn the_focused_tab_survives_its_own_completion_until_deselected() {
    let agents = [run("toolu_a", true), run("toolu_b", false)];
    assert_eq!(visible_subagent_tabs(&agents, Some("toolu_a")), agents.to_vec());
    assert_eq!(
        visible_subagent_tabs(&agents, Some("toolu_b")),
        vec![run("toolu_b", false)]
    );
}

#[test]
fn all_done_and_main_selected_leaves_the_strip_empty() {
    assert!(visible_subagent_tabs(&[run("toolu_a", true), run("toolu_b", true)], None)
        .is_empty());
}

/// EXP-789: the focused projection keeps ONLY the subagent's own rows —
/// tool calls, prose and turns — with absolute indices, drops its
/// lifecycle markers and everything on the main line, and still collapses
/// its consecutive calls (skipping over foreign rows between them).
#[test]
fn the_focused_projection_keeps_only_the_subagents_own_rows() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("main prose")); // 0
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Started,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    }); // 1
    let scoped_tool = |name: &str, agent: &str| ActivityEvent::Tool {
        name: name.into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some(agent.into()),
        at: None,
    };
    feed.apply(scoped_tool("Grep", "a1")); // 2
    feed.apply(ActivityEvent::tool("Bash", None)); // 3 — main line
    feed.apply(scoped_tool("Read", "a2")); // 4 — another subagent
    feed.apply(scoped_tool("Read", "a1")); // 5
    feed.apply(ActivityEvent::Narration {
        text: "found it".into(),
        before_question_id: None,
        message_id: None,
        subagent_id: Some("a1".into()),
        at: None,
    }); // 6
    feed.apply(scoped_tool("Edit", "a1")); // 7
    // EXP-1324: the lane's reasoning line shows in its tab (another
    // lane's never does).
    feed.apply(ActivityEvent::Thought {
        id: "th-a1".into(),
        state: crate::frames::ThoughtState::Started,
        duration_ms: None,
        subagent_id: Some("a1".into()),
        at: None,
    }); // 8
    feed.apply(ActivityEvent::Thought {
        id: "th-a2".into(),
        state: crate::frames::ThoughtState::Started,
        duration_ms: None,
        subagent_id: Some("a2".into()),
        at: None,
    }); // 9
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Completed,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    }); // 10

    let items = feed.items();
    assert!(matches!(items[8].kind, FeedKind::Thought { .. }));
    let mut rows = Vec::new();
    group_subagent_row_specs_into(items, 0, "a1", &[], &mut rows);
    let indices: Vec<Vec<usize>> = rows.iter().map(|row| row.item_indices().to_vec()).collect();
    assert_eq!(indices, vec![vec![2, 5], vec![6], vec![7], vec![8]]);
    assert!(matches!(rows[0], FeedRowSpec::ToolRun { .. }));
    assert_eq!(rows[0].id(), items[2].id);
    assert!(matches!(rows[3], FeedRowSpec::Single { item: 8, .. }));
    // The window start restricts it exactly like the main projection.
    group_subagent_row_specs_into(items, 6, "a1", &[], &mut rows);
    let indices: Vec<Vec<usize>> = rows.iter().map(|row| row.item_indices().to_vec()).collect();
    assert_eq!(indices, vec![vec![6], vec![7], vec![8]]);
    // A subagent nobody scoped a row to projects nothing.
    group_subagent_row_specs_into(items, 0, "nobody", &[], &mut rows);
    assert!(rows.is_empty());
}

/// EXP-748: the journal evicts a subagent's oldest tool calls long before
/// the main transcript, so a rejoining viewer sees a marker whose count
/// outruns the rows it still has — the caption must follow the count.
#[test]
fn a_reported_tool_call_count_wins_over_the_visible_one() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Started,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    feed.apply(ActivityEvent::Tool {
        name: "Grep".into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some("a1".into()),
        at: None,
    });
    feed.apply(ActivityEvent::Subagent {
        id: "a1".into(),
        agent_type: "explore".into(),
        status: SubagentStatus::Completed,
        detail: None,
        at: None,
        tool_calls: Some(240),
        title: None,
        workflow_id: None,
    });
    assert_eq!(feed.subagents()[0].tool_count, 240);

    // A count that UNDERSTATES what the feed holds never shrinks the row:
    // the rows on screen are the floor.
    feed.apply(ActivityEvent::Subagent {
        id: "a2".into(),
        agent_type: "plan".into(),
        status: SubagentStatus::Started,
        detail: None,
        at: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
    });
    for name in ["Read", "Edit"] {
        feed.apply(ActivityEvent::Tool {
            name: name.into(),
            detail: None,
            id: None,
            tool_kind: None,
            subagent_id: Some("a2".into()),
            at: None,
        });
    }
    feed.apply(ActivityEvent::Subagent {
        id: "a2".into(),
        agent_type: "plan".into(),
        status: SubagentStatus::Completed,
        detail: None,
        at: None,
        tool_calls: Some(1),
        title: None,
        workflow_id: None,
    });
    assert_eq!(feed.subagents()[1].tool_count, 2);
}

#[test]
fn v2_cards_stay_answerable_until_they_are_resolved() {
    let mut feed = SteerFeed::new();
    feed.apply(question("q1", "Which?"));
    feed.apply(ActivityEvent::tool("Read", None));
    feed.apply(ActivityEvent::narration("still thinking"));
    let card_id = feed.items()[0].id;
    // Identity-scoped: whatever flushes in behind it, it stays active.
    assert!(feed.active_question_ids().contains(&card_id));

    feed.apply(ActivityEvent::QuestionResolved {
        id: Some("q1".into()),
        ask_id: None,
        answers: Some(vec!["Yes".into()]),
        dismissed: None,
        at: None,
    });
    assert!(!feed.active_question_ids().contains(&card_id));
}

#[test]
fn a_plan_card_survives_prose_behind_it_until_it_resolves() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::Question {
        text: "The plan".into(),
        options: vec![QuestionOption::new("Approve", "1")],
        multi_select: None,
        plan_mode: Some(true),
        id: "plan-1".into(),
        ask_id: None,
        index: None,
        total: None,
        header: None,
        at: None,
    });
    let plan_id = feed.items()[0].id;
    // The transcript tail lags the live grid: rows flush in BEHIND a
    // picker that is still on screen — and a newer question no longer
    // retires it either, only its own resolution does.
    feed.apply(ActivityEvent::tool("Read", None));
    feed.apply(ActivityEvent::narration("prose"));
    feed.apply(question("q2", "Something else"));
    let newer_id = feed.items().last().unwrap().id;
    let active = feed.active_question_ids();
    assert!(active.contains(&plan_id));
    assert!(active.contains(&newer_id));

    feed.apply(ActivityEvent::QuestionResolved {
        id: Some("plan-1".into()),
        ask_id: None,
        answers: Some(vec!["Approve".into()]),
        dismissed: None,
        at: None,
    });
    assert!(!feed.active_question_ids().contains(&plan_id));
}

// ── EXP-772 / EXP-773: narration fragments and subagent scoping ───────

fn fragment(text: &str, message_id: Option<&str>, subagent_id: Option<&str>) -> ActivityEvent {
    ActivityEvent::Narration {
        text: text.into(),
        before_question_id: None,
        message_id: message_id.map(str::to_string),
        subagent_id: subagent_id.map(str::to_string),
        at: None,
    }
}

/// EXP-772: the ACP coalescer flushes ONE assistant message in several
/// narration events. Same `message_id` behind the same row appends;
/// anything else opens a new bubble.
#[test]
fn narration_fragments_of_one_message_merge_into_one_row() {
    let mut feed = SteerFeed::new();
    feed.apply(fragment("Reading ", Some("msg_1"), None));
    feed.apply(fragment("the file.", Some("msg_1"), None));
    assert_eq!(texts(&feed), vec!["Reading the file."]);
    assert_eq!(feed.len(), 1);

    // A different message is a different bubble.
    feed.apply(fragment("Next thought.", Some("msg_2"), None));
    assert_eq!(texts(&feed), vec!["Reading the file.", "Next thought."]);

    // A row in between blocks the merge — the fragment lands behind it.
    feed.apply(ActivityEvent::tool("Read", None));
    feed.apply(fragment(" More.", Some("msg_2"), None));
    assert_eq!(
        texts(&feed),
        vec!["Reading the file.", "Next thought.", "Read", " More."]
    );

    // An id-less fragment never merges (every legacy publisher).
    let mut plain = SteerFeed::new();
    plain.apply(ActivityEvent::narration("one"));
    plain.apply(ActivityEvent::narration("two"));
    assert_eq!(plain.len(), 2);

    // A fragment stamped for a SUBAGENT is a different bubble even under
    // the same message id.
    let mut scoped = SteerFeed::new();
    scoped.apply(fragment("main", Some("msg_1"), None));
    scoped.apply(fragment("nested", Some("msg_1"), Some("toolu_task")));
    assert_eq!(texts(&scoped), vec!["main", "nested"]);

    // EXP-846: a latest-wins SLOT between two fragments is not a row, so
    // the idle-flush case off a real journal (`Now fil` + `ing the …`,
    // journal/e2a0382f rows 184-185) still merges into one paragraph.
    let mut slotted = SteerFeed::new();
    slotted.apply(fragment("Now fil", Some("msg_5"), None));
    slotted.apply(ActivityEvent::usage(10, 200, None));
    slotted.apply(ActivityEvent::turn(crate::frames::TurnState::Started));
    slotted.apply(fragment("ing the follow-up issue.", Some("msg_5"), None));
    assert_eq!(texts(&slotted), vec!["Now filing the follow-up issue."]);
}

/// EXP-846 (residual) — a SUBAGENT's rows between two fragments of one
/// main-lane message are not rows of that message's lane, so the merge
/// looks back past them. The real shape off a journal: the agent starts a
/// sentence, a subagent it spawned flushes a tool call and that call's
/// `tool_update` lands, then the idle flush delivers the rest of the
/// sentence — ONE paragraph, not two bubbles around a nested card.
#[test]
fn a_subagents_rows_do_not_break_a_main_lane_fragment_merge() {
    let mut feed = SteerFeed::new();
    feed.apply(fragment("Opening the ", Some("msg_7"), None));
    feed.apply(ActivityEvent::Tool {
        name: "Grep".into(),
        detail: None,
        id: Some("tc-sub".into()),
        tool_kind: None,
        subagent_id: Some("toolu_task".into()),
        at: None,
    });
    feed.apply(ActivityEvent::tool_update(
        "tc-sub",
        Some(crate::frames::ToolUpdateStatus::Completed),
        None,
    ));
    feed.apply(fragment("pull request now.", Some("msg_7"), None));
    assert_eq!(
        texts(&feed),
        vec!["Opening the pull request now.", "Grep"],
        "the fragment merged into its own lane's row; the subagent's call keeps its place"
    );
    assert_eq!(feed.len(), 2);

    // A subagent EDGE in between is just as invisible.
    let mut edged = SteerFeed::new();
    edged.apply(fragment("Spawning a ", Some("msg_8"), None));
    edged.apply(ActivityEvent::Subagent {
        id: "toolu_task".into(),
        agent_type: "explorer".into(),
        status: SubagentStatus::Started,
        detail: None,
        tool_calls: None,
        at: None,
        title: None,
        workflow_id: None,
    });
    edged.apply(fragment("helper.", Some("msg_8"), None));
    assert_eq!(texts(&edged), vec!["Spawning a helper.", "toolu_task"]);

    // A MAIN-lane row still breaks it — the look-back changes which rows
    // are in the way, never the rule.
    let mut broken = SteerFeed::new();
    broken.apply(fragment("Reading ", Some("msg_7"), None));
    broken.apply(ActivityEvent::tool("Read", None));
    broken.apply(fragment("the file.", Some("msg_7"), None));
    assert_eq!(texts(&broken), vec!["Reading ", "Read", "the file."]);

    // And a subagent's own fragments merge across MAIN-lane rows the same
    // way — the lanes are independent.
    let mut nested = SteerFeed::new();
    nested.apply(fragment("looking ", Some("msg_9"), Some("toolu_task")));
    nested.apply(ActivityEvent::narration("main line"));
    nested.apply(fragment("around.", Some("msg_9"), Some("toolu_task")));
    assert_eq!(texts(&nested), vec!["looking around.", "main line"]);
}

/// EXP-773: prose and user turns the mapper stamped with a subagent id
/// belong to that subagent's group row, interleaved with its tool calls in
/// feed order — never to the main line.
#[test]
fn a_subagents_prose_and_turns_fold_into_its_group() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("main line"));
    feed.apply(ActivityEvent::Subagent {
        id: "toolu_task".into(),
        agent_type: "explorer".into(),
        status: SubagentStatus::Started,
        detail: None,
        tool_calls: None,
        at: None,
        title: None,
        workflow_id: None,
    });
    feed.apply(fragment("looking around", Some("msg_9"), Some("toolu_task")));
    feed.apply(ActivityEvent::Tool {
        name: "Grep".into(),
        detail: None,
        id: None,
        tool_kind: None,
        subagent_id: Some("toolu_task".into()),
        at: None,
    });
    feed.apply(ActivityEvent::UserMessage {
        text: "keep going".into(),
        subagent_id: Some("toolu_task".into()),
        at: None,
    });
    feed.apply(ActivityEvent::narration("back on the main line"));

    let rows = feed.rows();
    assert_eq!(rows.len(), 3);
    assert!(matches!(rows[0], FeedRow::Single(_)));
    let FeedRow::Subagent { subagent_id, items, .. } = &rows[1] else {
        panic!("the subagent's events group into one row");
    };
    assert_eq!(subagent_id, "toolu_task");
    // The marker, then its prose, its call and its turn — in feed order.
    assert_eq!(
        items
            .iter()
            .map(|item| match &item.kind {
                FeedKind::Subagent { .. } => "marker",
                FeedKind::Narration { .. } => "narration",
                FeedKind::Tool { .. } => "tool",
                FeedKind::UserMessage { .. } => "user",
                _ => "other",
            })
            .collect::<Vec<_>>(),
        vec!["marker", "narration", "tool", "user"]
    );
    assert!(matches!(rows[2], FeedRow::Single(_)));
}

/// EXP-787 — the gap ladder: the space ABOVE a row, chosen from the row
/// before it. All nine (prev, cur) pairs plus the first-row rule. This is
/// the ONE derivation, mirrored on web (`lib/agent-feed.ts`), iOS
/// (`AgentFeed`) and Android (`domain/AgentFeed`) — a change here is a
/// change in all four in the same PR.
#[test]
fn transcript_gap_ladder() {
    use RowClass::{Prose, Tool, Turn};

    // 1. Either side is a sent turn — the loudest seam wins outright,
    //    tool chatter on the other side included.
    assert_eq!(transcript_gap(Turn, Turn), Gap::Turn);
    assert_eq!(transcript_gap(Turn, Prose), Gap::Turn);
    assert_eq!(transcript_gap(Turn, Tool), Gap::Turn);
    assert_eq!(transcript_gap(Prose, Turn), Gap::Turn);
    assert_eq!(transcript_gap(Tool, Turn), Gap::Turn);
    // 2. Two tool rows sit tight against each other.
    assert_eq!(transcript_gap(Tool, Tool), Gap::Default);
    // 3. Exactly one side is tool chatter.
    assert_eq!(transcript_gap(Tool, Prose), Gap::Tool);
    assert_eq!(transcript_gap(Prose, Tool), Gap::Tool);
    // 4. Two prose blocks.
    assert_eq!(transcript_gap(Prose, Prose), Gap::Block);

    // The FIRST row has no row before it, so it takes no space at all.
    // That is the renderer's rule, asserted here so it never grows into a
    // fifth `Gap` variant.
    let classes = [Prose, Tool, Turn];
    let gaps: Vec<Option<Gap>> = classes
        .iter()
        .enumerate()
        .map(|(ix, cur)| (ix > 0).then(|| transcript_gap(classes[ix - 1], *cur)))
        .collect();
    assert_eq!(gaps, vec![None, Some(Gap::Tool), Some(Gap::Turn)]);
}

/// The ladder is only as good as the classes fed to it: every row shape a
/// transcript can render classifies, and a spec classifies exactly like
/// the row it resolves to.
#[test]
fn transcript_gap_ladder_classes_every_row_shape() {
    let mut feed = SteerFeed::new();
    feed.apply(ActivityEvent::narration("thinking"));
    feed.apply(ActivityEvent::UserMessage {
        text: "do the thing".into(),
        subagent_id: None,
        at: None,
    });
    feed.apply(ActivityEvent::tool("Read", None));
    feed.apply(ActivityEvent::tool("Grep", None));
    feed.apply(ActivityEvent::Permission {
        tool: "Bash".into(),
        detail: None,
        at: None,
    });
    feed.apply(ActivityEvent::Subagent {
        id: "toolu_task".into(),
        agent_type: "explorer".into(),
        status: SubagentStatus::Started,
        detail: None,
        tool_calls: None,
        at: None,
        title: None,
        workflow_id: None,
    });
    feed.apply(ActivityEvent::compaction(CompactionPhase::Ended, None));
    feed.apply(ActivityEvent::Question {
        text: "Which one?".into(),
        options: vec![QuestionOption::new("Yes", "1")],
        multi_select: None,
        plan_mode: None,
        id: "q1".into(),
        ask_id: Some("ask1".into()),
        index: Some(1),
        total: Some(1),
        header: None,
        at: None,
    });
    feed.apply(question("q2", "And this?"));

    let rows = feed.rows();
    assert_eq!(
        rows.iter().map(FeedRow::class).collect::<Vec<_>>(),
        vec![
            RowClass::Prose, // narration
            RowClass::Turn,  // the sent message
            RowClass::Tool,  // Read + Grep collapsed into a run
            RowClass::Tool,  // the permission row
            RowClass::Tool,  // the subagent group
            RowClass::Prose, // the compaction divider
            RowClass::Prose, // the ask stepper
            RowClass::Prose, // a lone question card
        ]
    );
    // The owned specs a virtualised renderer keeps say the same thing
    // without resolving the row.
    let items = feed.items();
    assert_eq!(
        feed.row_specs()
            .iter()
            .map(|spec| spec.class(items))
            .collect::<Vec<_>>(),
        rows.iter().map(FeedRow::class).collect::<Vec<_>>()
    );
}
