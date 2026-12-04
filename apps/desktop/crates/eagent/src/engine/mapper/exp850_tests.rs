use super::*;
use agent_client_protocol::v1::schema::{
    SessionId, SessionInfoUpdate, SessionNotification, ToolCall as AcpToolCall, ToolCallId,
};
use serde_json::json;

fn mapper() -> Mapper {
    Mapper::new(MapperConfig {
        redactor: Arc::new(wire::activity::Redactor::new(vec!["expu_supersecretkey".to_string()])),
        cwd: PathBuf::from("/tmp/worktree"),
        agent: wire::activity::SessionAgent::Claude,
        session_seed: "sess-1".to_string(),
        host_tools: Arc::new(super::super::host_tools::NoHostTools),
    })
}

/// The carrier every EXP-850 slot rides: a no-op `session_info_update`
/// with the adapter's `_meta`, exactly like the rate-limit slot.
fn slot(key: &str, value: Value) -> SessionNotification {
    SessionNotification::new(
        SessionId::new("acp-1"),
        SessionUpdate::SessionInfoUpdate(SessionInfoUpdate::new()),
    )
    .meta(json!({ key: value }).as_object().cloned().expect("an object"))
}

/// EXP-850 §2: the strip's slot, clamped and deduped. An identical list
/// says nothing; an EMPTY one closes the strip and is news.
#[test]
fn background_tasks_are_clamped_and_deduped() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let long = "x".repeat(400);
    mapper.on_update(
        &slot(
            BACKGROUND_TASKS_META_KEY,
            json!([
                { "id": "b1", "kind": "shell", "description": long, "toolId": "toolu_1" },
                { "id": "b2", "kind": "agent", "description": "expu_supersecretkey" },
            ]),
        ),
        &mut out,
    );
    let ActivityEvent::BackgroundTasks { tasks, .. } = &out.wire[0] else {
        panic!("expected a background_tasks event, got {:?}", out.wire);
    };
    assert_eq!(tasks.len(), 2);
    assert!(tasks[0].description.chars().count() <= WORKFLOW_TEXT_MAX + 1);
    assert_eq!(tasks[0].tool_id.as_deref(), Some("toolu_1"));
    // The adapter already folded the CLI's `task_type` onto the contract
    // vocabulary (`BackgroundTaskKind::from_task_type`), so an unknown
    // value here is a malformed frame and drops the WHOLE list — the
    // relay's zod does the same. The redactor walked the description.
    assert_eq!(tasks[1].kind, wire::frames::BackgroundTaskKind::Agent);
    assert!(!tasks[1].description.contains("expu_supersecretkey"));
    let mut malformed = MapOut::default();
    mapper.on_update(
        &slot(
            BACKGROUND_TASKS_META_KEY,
            json!([{ "id": "b3", "kind": "quantum", "description": "?" }]),
        ),
        &mut malformed,
    );
    assert!(malformed.wire.is_empty(), "{:?}", malformed.wire);

    // A repeat of the SAME list says nothing.
    let mut repeat = MapOut::default();
    mapper.on_update(
        &slot(
            BACKGROUND_TASKS_META_KEY,
            json!([{ "id": "b1", "kind": "shell", "description": "one" }]),
        ),
        &mut repeat,
    );
    let mut again = MapOut::default();
    mapper.on_update(
        &slot(
            BACKGROUND_TASKS_META_KEY,
            json!([{ "id": "b1", "kind": "shell", "description": "one" }]),
        ),
        &mut again,
    );
    assert_eq!(repeat.wire.len(), 1);
    assert!(again.wire.is_empty(), "{:?}", again.wire);

    // The empty list is a frame, not silence.
    let mut emptied = MapOut::default();
    mapper.on_update(&slot(BACKGROUND_TASKS_META_KEY, json!([])), &mut emptied);
    assert_eq!(emptied.wire.len(), 1);
}

/// EXP-850 §3: the card is clamped, deduped PER ID, and tagged with its
/// own id on the LOCAL feed so the desktop can hang it off the tool row.
#[test]
fn a_workflow_card_is_clamped_and_deduped_per_id() {
    let mut mapper = mapper();
    let card = |id: &str, status: &str| {
        json!({
            "id": id,
            "name": "wire-probe",
            "status": status,
            "phases": [{ "index": 1, "title": "Alpha" }],
            "agents": [{
                "index": 1,
                "label": "alpha:one",
                "phaseIndex": 1,
                "state": "running",
                "resultPreview": "x".repeat(400),
                "error": "expu_supersecretkey leaked",
            }],
        })
    };
    let mut out = MapOut::default();
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-1", "running")), &mut out);
    let ActivityEvent::Workflow(state) = &out.wire[0] else {
        panic!("expected a workflow event, got {:?}", out.wire);
    };
    assert_eq!(state.id, "wf-1");
    assert!(state.agents[0].result_preview.as_ref().is_some_and(
        |preview| preview.chars().count() <= WORKFLOW_TEXT_MAX + 1
    ));
    assert!(!state.agents[0]
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("expu_supersecretkey"));
    // The local twin names the tool row the card patches.
    assert!(matches!(
        &out.local[0],
        LocalFeedEvent::Activity { tool_call_id: Some(id), .. } if id == "wf-1"
    ));

    let mut repeat = MapOut::default();
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-1", "running")), &mut repeat);
    assert!(repeat.wire.is_empty(), "{:?}", repeat.wire);

    // A different id is its own slot; a moved status is news.
    let mut other = MapOut::default();
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-2", "running")), &mut other);
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-1", "completed")), &mut other);
    assert_eq!(other.wire.len(), 2);

    // A malformed card (unknown status, no id) is dropped whole.
    let mut bad = MapOut::default();
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-3", "melting")), &mut bad);
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("", "running")), &mut bad);
    assert!(bad.wire.is_empty(), "{:?}", bad.wire);
}

/// EXP-850 §3 review: the per-id dedupe map is capped like every other
/// fold of this slot. A mapper lives for the whole run, so an uncapped
/// map of whole card payloads is a leak; the OLDEST id goes, and its only
/// cost is that a re-sent identical card for it publishes once more.
#[test]
fn the_workflow_dedupe_map_is_capped_at_the_journal_cap() {
    let mut mapper = mapper();
    let card = |id: &str| json!({ "id": id, "name": "wire-probe", "status": "running", "phases": [], "agents": [] });
    let total = wire::frames::JOURNAL_WORKFLOW_CAP + 4;
    for index in 0..total {
        let mut out = MapOut::default();
        mapper.on_update(&slot(WORKFLOW_META_KEY, card(&format!("wf-{index}"))), &mut out);
        assert_eq!(out.wire.len(), 1);
    }
    assert_eq!(mapper.last_workflows.len(), wire::frames::JOURNAL_WORKFLOW_CAP);
    assert_eq!(
        mapper.last_workflows.first().map(|(id, _)| id.as_str()),
        Some("wf-4")
    );
    // A card still held is still deduped…
    let mut repeat = MapOut::default();
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-4")), &mut repeat);
    assert!(repeat.wire.is_empty(), "{:?}", repeat.wire);
    // …and an evicted one simply publishes again.
    let mut evicted = MapOut::default();
    mapper.on_update(&slot(WORKFLOW_META_KEY, card("wf-0")), &mut evicted);
    assert_eq!(evicted.wire.len(), 1);
}

/// EXP-1501: a streaming tool call rides the turn slot as `writing`;
/// every re-send republishes (the sign of life), the same id keeps its
/// clock, `null` clears it, and a turn edge ends it.
#[test]
fn a_streaming_tool_call_rides_the_turn_slot_as_writing() {
    let writing = |out: &MapOut| match out.wire.last() {
        Some(ActivityEvent::Turn { writing, .. }) => writing.clone(),
        other => panic!("expected a turn event, got {other:?}"),
    };
    let mut mapper = mapper();
    let mut idle = MapOut::default();
    // Not inside a turn: nothing to say.
    mapper.on_update(&slot(TURN_WRITING_META_KEY, json!({ "id": "t-1", "tool": "Write" })), &mut idle);
    assert!(idle.wire.is_empty(), "{:?}", idle.wire);

    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    let mut started = MapOut::default();
    mapper.on_update(
        &slot(TURN_WRITING_META_KEY, json!({ "id": "t-1", "tool": "ExitPlanMode" })),
        &mut started,
    );
    let first = writing(&started).expect("writing is set");
    assert_eq!(first.tool, "ExitPlanMode");

    let mut tick = MapOut::default();
    mapper.on_update(
        &slot(TURN_WRITING_META_KEY, json!({ "id": "t-1", "tool": "ExitPlanMode" })),
        &mut tick,
    );
    assert_eq!(tick.wire.len(), 1, "a re-send is never deduped");
    assert_eq!(writing(&tick), Some(first.clone()), "the same id keeps its clock");

    let mut done = MapOut::default();
    mapper.on_update(&slot(TURN_WRITING_META_KEY, Value::Null), &mut done);
    assert_eq!(writing(&done), None);
    let mut again = MapOut::default();
    mapper.on_update(&slot(TURN_WRITING_META_KEY, Value::Null), &mut again);
    assert!(again.wire.is_empty(), "a second clear says nothing");

    let mut open = MapOut::default();
    mapper.on_update(&slot(TURN_WRITING_META_KEY, json!({ "id": "t-2", "tool": "Edit" })), &mut open);
    let mut ended = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Ended, false, &mut ended);
    assert_eq!(writing(&ended), None, "the turn end clears it");
}

/// EXP-850 §5: the turn slot stamps `startedAt`, counts tokens forward
/// only, and republishes at most once per `steerWorking.tokenTickMs`.
#[test]
fn the_turn_slot_stamps_a_start_and_ticks_its_tokens() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    let ActivityEvent::Turn { started_at, tokens, .. } = &out.wire[0] else {
        panic!("expected a turn event, got {:?}", out.wire);
    };
    assert!(started_at.is_some(), "the turn's start is stamped");
    assert_eq!(*tokens, None, "no tokens yet — the caption omits the group");
    let started = *started_at;

    // The first report publishes at once; a second inside the tick does
    // not, and a LOWER number is never news.
    let mut ticked = MapOut::default();
    mapper.on_update(&slot(TURN_TOKENS_META_KEY, json!(143)), &mut ticked);
    mapper.on_update(&slot(TURN_TOKENS_META_KEY, json!(512)), &mut ticked);
    mapper.on_update(&slot(TURN_TOKENS_META_KEY, json!(7)), &mut ticked);
    assert_eq!(ticked.wire.len(), 1);
    assert!(matches!(
        &ticked.wire[0],
        ActivityEvent::Turn { tokens: Some(143), started_at, .. } if *started_at == started
    ));

    // The turn END carries the final count and the same start.
    let mut ended = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Ended, false, &mut ended);
    assert!(matches!(
        &ended.wire[0],
        ActivityEvent::Turn {
            state: wire::frames::TurnState::Ended,
            tokens: Some(512),
            started_at,
            ..
        } if *started_at == started
    ));

    // A token report between turns says nothing.
    let mut idle = MapOut::default();
    mapper.on_update(&slot(TURN_TOKENS_META_KEY, json!(9_000)), &mut idle);
    assert!(idle.wire.is_empty(), "{:?}", idle.wire);

    // A NEW turn resets the counter.
    let mut next = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut next);
    assert!(matches!(&next.wire[0], ActivityEvent::Turn { tokens: None, .. }));
}

/// EXP-850 §1: ACP v1 cannot express `wait`, so the adapter names the
/// kind AND the human label in `_meta`; both win over the ACP derivation,
/// and the local card gets the same bucket.
#[test]
fn a_wait_row_takes_its_kind_and_detail_from_meta() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = AcpToolCall::new(ToolCallId::new("toolu_1"), "TaskOutput")
        .kind(ToolKind::Other)
        .raw_input(json!({ "task_id": "b4mwz6csc", "block": true }));
    mapper.on_update(
        &SessionNotification::new(
            SessionId::new("acp-1"),
            SessionUpdate::ToolCall(call),
        )
        .meta(
            json!({
                TOOL_KIND_META_KEY: "wait",
                TOOL_DETAIL_META_KEY: "Sleep in the background",
            })
            .as_object()
            .cloned()
            .expect("an object"),
        ),
        &mut out,
    );
    let ActivityEvent::Tool { name, detail, tool_kind, .. } = &out.wire[0] else {
        panic!("expected a tool event, got {:?}", out.wire);
    };
    assert_eq!(name, "TaskOutput");
    assert_eq!(detail.as_deref(), Some("Sleep in the background"));
    assert_eq!(*tool_kind, Some(wire::frames::ToolKind::Wait));
    assert!(matches!(
        &out.local[1],
        LocalFeedEvent::ToolCall { kind: ToolCardKind::Wait, .. }
    ));
}

/// EXP-853 rule 1 (kept): a `config_state` byte-identical to the last one
/// published says nothing. One `set_mode` used to publish three (the
/// request's answer, the engine's mirror, the agent's echo) and every
/// client re-rendered its chips for each.
#[test]
fn an_identical_config_state_is_dropped() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.set_current_mode("plan", &mut out);
    mapper.set_current_mode("plan", &mut out);
    mapper.set_current_mode("plan", &mut out);
    assert_eq!(out.wire.len(), 1, "{:?}", out.wire);
    // A REAL change is news again.
    mapper.set_current_mode("bypassPermissions", &mut out);
    assert_eq!(out.wire.len(), 2, "{:?}", out.wire);
    // ... and going back to the first value is news too (the dedupe is
    // against the LAST frame, never a set of everything ever sent).
    mapper.set_current_mode("plan", &mut out);
    assert_eq!(out.wire.len(), 3, "{:?}", out.wire);
}

/// EXP-856: the duplicate edge passes through with its workflow, its
/// title and its exact detail, and it neither opens nor closes the run
/// (no tool-call total is stamped on it).
#[test]
fn a_duplicate_subagent_edge_passes_through() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let edge = SubagentEdge {
        id: "a55b7012793deae02".to_string(),
        agent_type: "general-purpose".to_string(),
        status: SubagentEdgeStatus::Duplicate,
        detail: Some(
            "Second copy of slowpoke started while the first is still running (resumed by SendMessage)"
                .to_string(),
        ),
        tool_calls: None,
        title: Some("slowpoke".to_string()),
        workflow_id: Some("toolu_017Lh63mYhRJ3MrA4A1PXytt".to_string()),
        failed: false,
    };
    mapper.on_subagent(&edge, &mut out);
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("it serializes"),
        json!({
            "kind": "subagent",
            "id": "a55b7012793deae02",
            "agentType": "general-purpose",
            "status": "duplicate",
            "detail": "Second copy of slowpoke started while the first is still running (resumed by SendMessage)",
            "title": "slowpoke",
            "workflowId": "toolu_017Lh63mYhRJ3MrA4A1PXytt",
        })
    );
}
