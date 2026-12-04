use super::*;
use agent_client_protocol::v1::schema::{
    SessionId, SessionInfoUpdate, SessionNotification, TextContent, ToolCall as AcpToolCall,
    ToolCallId, UsageUpdate,
};
use serde_json::json;

fn mapper_for(agent: wire::activity::SessionAgent) -> Mapper {
    Mapper::new(MapperConfig {
        redactor: Arc::new(wire::activity::Redactor::new(Vec::new())),
        cwd: PathBuf::from("/tmp/worktree"),
        agent,
        session_seed: "sess-1".to_string(),
        host_tools: Arc::new(super::super::host_tools::NoHostTools),
    })
}

/// A LIVE claude session: the host seeded the slot, as `host.rs` does
/// once `session/new` answered.
fn live() -> Mapper {
    let mut mapper = mapper_for(wire::activity::SessionAgent::Claude);
    mapper.set_turn(wire::frames::TurnState::Ended, true, &mut MapOut::default());
    mapper
}

fn notify(update: SessionUpdate) -> SessionNotification {
    SessionNotification::new(SessionId::new("acp-1"), update)
}

fn slot(key: &str, value: Value) -> SessionNotification {
    notify(SessionUpdate::SessionInfoUpdate(SessionInfoUpdate::new()))
        .meta(json!({ key: value }).as_object().cloned().expect("an object"))
}

fn agent_turn(state: &str) -> SessionNotification {
    slot(TURN_META_KEY, json!({ "state": state }))
}

fn text(text: &str) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
}

fn turns(out: &MapOut) -> Vec<wire::frames::TurnState> {
    out.wire
        .iter()
        .filter_map(|event| match event {
            ActivityEvent::Turn { state, .. } => Some(*state),
            _ => None,
        })
        .collect()
}

/// A prompted turn that has already answered: the slot reads `ended`.
fn after_a_prompt() -> Mapper {
    let mut mapper = live();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut MapOut::default());
    mapper.on_stop(StopReason::EndTurn, &mut MapOut::default());
    mapper
}

#[test]
fn the_agents_own_turn_opens_and_closes_the_slot() {
    let mut mapper = after_a_prompt();
    let mut started = MapOut::default();
    mapper.on_update(&agent_turn("started"), &mut started);
    assert_eq!(turns(&started), vec![wire::frames::TurnState::Started]);
    assert_eq!(started.idle, Some(false), "the run is busy again");

    let mut ended = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut ended);
    assert_eq!(turns(&ended), vec![wire::frames::TurnState::Ended]);
    assert_eq!(ended.idle, Some(true));
    // A second end says nothing.
    let mut again = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut again);
    assert!(turns(&again).is_empty(), "{:?}", again.wire);
    assert_eq!(again.idle, None);
}

/// (C) narration while the slot reads `ended` re-opens it — main lane
/// and subagent lane alike.
#[test]
fn narration_while_ended_reopens_the_turn() {
    let mut mapper = after_a_prompt();
    let mut out = MapOut::default();
    mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(text("still here"))), &mut out);
    assert_eq!(turns(&out), vec![wire::frames::TurnState::Started]);
    assert_eq!(out.idle, Some(false));
    // The turn edge goes out BEFORE the row that re-opened it.
    assert!(matches!(out.wire.first(), Some(ActivityEvent::Turn { .. })), "{:?}", out.wire);
    // The adapter's next turn end closes it.
    let mut ended = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut ended);
    assert_eq!(turns(&ended), vec![wire::frames::TurnState::Ended]);

    // A subagent's narration counts too.
    let mut lane = MapOut::default();
    let scoped = notify(SessionUpdate::AgentMessageChunk(text("lane work"))).meta(
        json!({ SUBAGENT_ID_META_KEY: "toolu_agent" }).as_object().cloned().expect("meta"),
    );
    mapper.on_update(&scoped, &mut lane);
    assert_eq!(turns(&lane), vec![wire::frames::TurnState::Started]);
}

/// (C) thinking tokens and a tool call are model output too.
#[test]
fn thinking_tokens_and_tool_calls_while_ended_reopen_the_turn() {
    let mut mapper = after_a_prompt();
    let mut out = MapOut::default();
    mapper.on_update(&slot(TURN_TOKENS_META_KEY, json!(50)), &mut out);
    assert_eq!(turns(&out).first(), Some(&wire::frames::TurnState::Started), "{:?}", out.wire);
    assert_eq!(out.idle, Some(false));

    let mut mapper = after_a_prompt();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::ToolCall(AcpToolCall::new(ToolCallId::new("t1"), "Read"))),
        &mut out,
    );
    assert_eq!(turns(&out), vec![wire::frames::TurnState::Started]);
}

/// (C) state slots are NOT output: usage, the rate-limit slot, the
/// background-task strip and the user's own echo leave it ended.
#[test]
fn usage_and_state_slots_while_ended_do_not_reopen() {
    let mut mapper = after_a_prompt();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::UsageUpdate(UsageUpdate::new(1_000, 200_000))),
        &mut out,
    );
    mapper.on_update(
        &slot(RATE_LIMIT_META_KEY, json!({ "status": "allowed_warning", "resetsAt": 1 })),
        &mut out,
    );
    mapper.on_update(&slot(BACKGROUND_TASKS_META_KEY, json!([])), &mut out);
    mapper.on_update(&notify(SessionUpdate::UserMessageChunk(text("echo"))), &mut out);
    // An empty thought (a signature-only block) is no output either.
    mapper.on_update(&notify(SessionUpdate::AgentThoughtChunk(text(" "))), &mut out);
    assert!(turns(&out).is_empty(), "{:?}", out.wire);
    assert_ne!(out.idle, Some(false));
}

/// (B) the continuation opened after the prompt's `result` but BEFORE the
/// prompt's answer reached the host: the prompt's completion must not
/// end the turn the agent is still running.
#[test]
fn a_prompt_done_after_a_continuation_opened_keeps_the_turn() {
    let mut mapper = live();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut MapOut::default());
    let mut opened = MapOut::default();
    mapper.on_update(&agent_turn("started"), &mut opened);
    assert!(turns(&opened).is_empty(), "already started: {:?}", opened.wire);

    let mut done = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut done);
    assert!(turns(&done).is_empty(), "the prompt's end is not the turn's: {:?}", done.wire);
    assert_eq!(done.idle, None, "the run stays busy");

    let mut ended = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut ended);
    assert_eq!(turns(&ended), vec![wire::frames::TurnState::Ended]);
    assert_eq!(ended.idle, Some(true));
}

/// A prompt the host sent during a continuation holds the slot past the
/// continuation's own end.
#[test]
fn a_prompt_sent_during_a_continuation_outlives_its_end() {
    let mut mapper = after_a_prompt();
    mapper.on_update(&agent_turn("started"), &mut MapOut::default());
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut MapOut::default());
    let mut ended = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut ended);
    assert!(turns(&ended).is_empty(), "{:?}", ended.wire);
    let mut done = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut done);
    assert_eq!(turns(&done), vec![wire::frames::TurnState::Ended]);
}

/// EXP-1224 review: a turn the mapper re-opened off output (C) that a
/// prompt is then sent into closes at the adapter's `ended` once the
/// prompt is done — whichever of the two reaches the mapper first. And
/// that `ended` never ends a prompt that is still running.
#[test]
fn a_prompt_sent_into_a_reopened_turn_ends_with_the_adapters_ended() {
    let reopened_with_a_prompt = || {
        let mut mapper = after_a_prompt();
        let mut out = MapOut::default();
        mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(text("late"))), &mut out);
        assert_eq!(turns(&out), vec![wire::frames::TurnState::Started]);
        mapper.set_turn(wire::frames::TurnState::Started, false, &mut MapOut::default());
        mapper
    };

    // The prompt's answer first: the reopened slot outlives it…
    let mut mapper = reopened_with_a_prompt();
    let mut done = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut done);
    assert!(turns(&done).is_empty(), "{:?}", done.wire);
    // …until the adapter's `ended`.
    let mut ended = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut ended);
    assert_eq!(turns(&ended), vec![wire::frames::TurnState::Ended]);
    assert_eq!(ended.idle, Some(true));

    // The adapter's `ended` first: the live prompt keeps the slot, and
    // its own answer closes it.
    let mut mapper = reopened_with_a_prompt();
    let mut early = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut early);
    assert!(turns(&early).is_empty(), "never ends a live prompt: {:?}", early.wire);
    assert_eq!(early.idle, None);
    let mut done = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut done);
    assert_eq!(turns(&done), vec![wire::frames::TurnState::Ended]);
}

/// The agent's `ended` with nothing of its own open is a no-op, prompt
/// running or not: the adapter publishes one after every settled prompt.
#[test]
fn an_agent_ended_with_no_continuation_open_is_a_no_op() {
    let mut mapper = live();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut MapOut::default());
    let mut out = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut out);
    assert!(turns(&out).is_empty(), "{:?}", out.wire);
    assert_eq!(out.idle, None);
    let mut done = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut done);
    assert_eq!(turns(&done), vec![wire::frames::TurnState::Ended]);
    let mut after = MapOut::default();
    mapper.on_update(&agent_turn("ended"), &mut after);
    assert!(turns(&after).is_empty(), "{:?}", after.wire);
    assert_eq!(after.idle, None);
}

/// A Stop ends the continuation with the prompt: the interrupt kills
/// both.
#[test]
fn a_stop_ends_the_continuation_too() {
    let mut mapper = live();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut MapOut::default());
    mapper.on_update(&agent_turn("started"), &mut MapOut::default());
    let mut stopped = MapOut::default();
    mapper.on_stop(StopReason::Cancelled, &mut stopped);
    assert_eq!(turns(&stopped), vec![wire::frames::TurnState::Ended]);
    assert_eq!(stopped.idle, Some(true));
}

/// History never moves the slot: before the seed every update is a
/// `session/load` replay.
#[test]
fn a_replay_never_reopens_the_turn() {
    let mut mapper = mapper_for(wire::activity::SessionAgent::Claude);
    let mut out = MapOut::default();
    mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(text("history"))), &mut out);
    mapper.on_update(&slot(TURN_TOKENS_META_KEY, json!(50)), &mut out);
    assert!(turns(&out).is_empty(), "{:?}", out.wire);
    assert_eq!(out.idle, None);
}

/// Only claude continues on its own; a codex turn ends at
/// `turn/completed` and nothing would ever close a re-opened one.
#[test]
fn a_codex_session_never_reopens_on_output() {
    let mut mapper = mapper_for(wire::activity::SessionAgent::Codex);
    mapper.set_turn(wire::frames::TurnState::Ended, true, &mut MapOut::default());
    let mut out = MapOut::default();
    mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(text("late"))), &mut out);
    assert!(turns(&out).is_empty(), "{:?}", out.wire);
}
