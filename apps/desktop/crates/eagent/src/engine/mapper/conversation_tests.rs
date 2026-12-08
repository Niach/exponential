use super::*;
use agent_client_protocol::v1::schema::{
    ContentChunk, ElicitationFormMode, ElicitationSchema, ElicitationSessionScope,
    PermissionOption, PermissionOptionId, RequestPermissionRequest, SessionId,
    StringPropertySchema, TextContent, ToolCallId, ToolCallUpdate, ToolCallUpdateFields,
};
use ReplyCard;
use serde_json::json;

/// A mapper whose session is LIVE (the host seeded the turn slot).
fn live() -> Mapper {
    let mut mapper = Mapper::new(MapperConfig {
        redactor: Arc::new(wire::activity::Redactor::new(vec!["expu_supersecretkey".to_string()])),
        cwd: PathBuf::from("/tmp/worktree"),
        agent: wire::activity::SessionAgent::Claude,
        session_seed: "sess-1".to_string(),
        host_tools: Arc::new(super::super::host_tools::NoHostTools),
    });
    mapper.set_turn(wire::frames::TurnState::Ended, true, &mut MapOut::default());
    mapper
}

fn notify(update: SessionUpdate) -> SessionNotification {
    SessionNotification::new(SessionId::new("acp-1"), update)
}

fn say(mapper: &mut Mapper, text: &str, message_id: &str, out: &mut MapOut) {
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
        .message_id(agent_client_protocol::v1::schema::MessageId::new(message_id));
    mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(chunk)), out);
}

fn read_call(mapper: &mut Mapper, id: &str, out: &mut MapOut) {
    mapper.on_update(
        &notify(SessionUpdate::ToolCall(
            ToolCall::new(ToolCallId::new(id), "Read src/lib.rs").kind(ToolKind::Read),
        )),
        out,
    );
}

fn texts(replies: &[Reply]) -> Vec<String> {
    replies
        .iter()
        .filter(|reply| reply.card.is_none())
        .map(|reply| reply.body.clone())
        .collect()
}

#[test]
fn the_turn_reply_is_its_last_top_level_message() {
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "Looking around.", "m-1", &mut out);
    read_call(&mut mapper, "tc-1", &mut out);
    say(&mut mapper, "All ", "m-2", &mut out);
    mapper.flush_all(&mut out);
    say(&mut mapper, "done.", "m-2", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies), vec!["All done.".to_string()]);

    // The next turn starts clean; a turn that ends on a tool call (no
    // prose after it) has no reply at all.
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "Let me check.", "m-3", &mut out);
    read_call(&mut mapper, "tc-2", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(texts(&out.replies).is_empty(), "{:?}", out.replies);
}

/// #EXP-2069 (`chat-express.json` `failureNoteCases`): a live turn's
/// close hands the host its main-lane messages in order, each one whole
/// however it streamed (pieces of one message id join), never a
/// subagent's text, never a history replay's.
#[test]
fn a_turns_close_carries_its_main_lane_texts() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../../../packages/domain-contract/fixtures/chat-express.json"
    ))
    .expect("chat-express.json");
    let cases = fixture["failureNoteCases"].as_array().expect("failureNoteCases");
    assert!(!cases.is_empty());
    for case in cases {
        let want: Vec<String> = case["texts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|text| text.as_str().unwrap().to_string())
            .collect();
        let mut mapper = live();
        let mut out = MapOut::default();
        mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
        for (index, text) in want.iter().enumerate() {
            let id = format!("m-{index}");
            // Streamed in small pieces, flushed now and then mid-message.
            let chars: Vec<char> = text.chars().collect();
            let mut since_flush = String::new();
            for (n, piece) in chars.chunks(5).enumerate() {
                let piece: String = piece.iter().collect();
                say(&mut mapper, &piece, &id, &mut out);
                since_flush.push_str(&piece);
                if n % 3 == 2 && !since_flush.trim().is_empty() {
                    mapper.flush_all(&mut out);
                    since_flush.clear();
                }
            }
            // A subagent's broken block in between never counts.
            let mut lane = serde_json::Map::new();
            lane.insert(SUBAGENT_ID_META_KEY.to_string(), json!("task-1"));
            let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new("<a2ui>\nroot = Nope()\n</a2ui>")))
                .message_id(agent_client_protocol::v1::schema::MessageId::new("m-sub"));
            mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(chunk)).meta(lane), &mut out);
            read_call(&mut mapper, &format!("tc-{index}"), &mut out);
        }
        let mut out = MapOut::default();
        mapper.on_stop(StopReason::EndTurn, &mut out);
        assert_eq!(out.turn_texts.as_ref(), Some(&want), "{}", case["name"]);
        // The next turn starts with none.
        let mut out = MapOut::default();
        mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
        mapper.on_stop(StopReason::EndTurn, &mut out);
        assert_eq!(out.turn_texts, Some(Vec::new()), "{}", case["name"]);
    }
    // A replay (never live) hands nothing.
    let mut replay = mapper_for_replay();
    let mut out = MapOut::default();
    say(&mut replay, "<a2ui>\nroot = Nope()\n</a2ui>", "m-0", &mut out);
    replay.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(out.turn_texts, None);
}

fn mapper_for_replay() -> Mapper {
    Mapper::new(MapperConfig {
        redactor: Arc::new(wire::activity::Redactor::new(Vec::new())),
        cwd: PathBuf::from("/tmp/worktree"),
        agent: wire::activity::SessionAgent::Claude,
        session_seed: "sess-1".to_string(),
        host_tools: Arc::new(super::super::host_tools::NoHostTools),
    })
}

#[test]
fn a_blank_final_text_is_no_reply() {
    // #FEED-256 / #FEED-254: a turn ending on a lone zero-width space
    // (after the quiet call) or on invisible whitespace posts nothing, and
    // it is no empty turn either (it said something).
    for blank in ["\u{200B}", "\n\u{00A0}\u{FEFF}\n", " \u{200D} "] {
        let mut mapper = live();
        let mut out = MapOut::default();
        mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
        say(&mut mapper, blank, "m-1", &mut out);
        mapper.on_stop(StopReason::EndTurn, &mut out);
        assert!(out.replies.is_empty(), "{blank:?}: {:?}", out.replies);
    }
}

fn quiet_call(mapper: &mut Mapper, id: &str, out: &mut MapOut) {
    mapper.on_update(
        &notify(SessionUpdate::ToolCall(
            ToolCall::new(ToolCallId::new(id), "mcp__exponential__exponential_session_self")
                .kind(ToolKind::Other)
                .raw_input(json!({"op": "quiet"})),
        )),
        out,
    );
}

#[test]
fn prose_after_quiet_is_no_reply() {
    // #FEED-277 (measured, session ef140070): `quiet`, its `{"ok":true}`
    // and then the literal "No text." reached the parent as the child's
    // reply and woke it on every quiet turn.
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "Delivered; waiting for CI.", "m-1", &mut out);
    quiet_call(&mut mapper, "tc-quiet", &mut out);
    say(&mut mapper, "No text.", "m-2", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(texts(&out.replies).is_empty(), "{:?}", out.replies);
    assert!(
        !format!("{:?}", out.wire).contains("without a reply"),
        "a quiet turn is no empty turn: {:?}",
        out.wire
    );

    // Real work after the quiet re-opens the answer: its prose is the reply.
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    quiet_call(&mut mapper, "tc-quiet-2", &mut out);
    read_call(&mut mapper, "tc-read", &mut out);
    say(&mut mapper, "Found the cause.", "m-3", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies), vec!["Found the cause.".to_string()]);

    // A quiet turn does not silence the next one.
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    quiet_call(&mut mapper, "tc-quiet-3", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "PR #12 is open.", "m-4", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies), vec!["PR #12 is open.".to_string()]);
}

/// #EXP-2631 (bus.json): a turn that ends with no text after its last
/// tool call is quiet without the call: no reply, nothing reaches or wakes
/// a listener, no empty-turn line.
#[test]
fn a_silent_turn_end_is_quiet() {
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "Checking CI.", "m-1", &mut out);
    read_call(&mut mapper, "tc-read", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(texts(&out.replies).is_empty(), "{:?}", out.replies);
    assert!(!format!("{:?}", out.wire).contains("without a reply"), "{:?}", out.wire);
}

fn tool_result(mapper: &mut Mapper, id: &str, title: &str, text: &str, out: &mut MapOut) {
    mapper.on_update(
        &notify(SessionUpdate::ToolCall(ToolCall::new(ToolCallId::new(id), title).kind(ToolKind::Other))),
        out,
    );
    mapper.on_update(
        &notify(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(id),
            ToolCallUpdateFields::new()
                .status(ToolCallStatus::Completed)
                .content(vec![ToolCallContent::from(ContentBlock::Text(TextContent::new(text)))]),
        ))),
        out,
    );
}

#[test]
fn a_reply_that_only_echoes_a_tool_result_is_no_reply() {
    // Measured on the Assistant chat: a tool answered `{"ok": true}` and
    // the model wrote it back as its final text, a chat bubble.
    for echo in ["{\"ok\": true}", "{\"ok\":true}", "```json\n{\n  \"ok\": true\n}\n```"] {
        let mut mapper = live();
        let mut out = MapOut::default();
        mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
        tool_result(&mut mapper, "tc-1", "mcp__exponential__exponential_issues_write", "{\n  \"ok\": true\n}", &mut out);
        say(&mut mapper, echo, "m-1", &mut out);
        mapper.on_stop(StopReason::EndTurn, &mut out);
        assert!(texts(&out.replies).is_empty(), "{echo:?}: {:?}", out.replies);
    }
    // Real words about the result are the reply; a stale result from an
    // earlier turn echoes nothing.
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    tool_result(&mut mapper, "tc-2", "mcp__exponential__exponential_issues_write", "{\"ok\": true}", &mut out);
    say(&mut mapper, "Filed #EXP-12.", "m-2", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies), vec!["Filed #EXP-12.".to_string()]);
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "{\"ok\": true}", "m-3", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies).len(), 1, "{:?}", out.replies);
    // A command's output is no echo: a person may ask to see it.
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    mapper.on_update(
        &notify(SessionUpdate::ToolCall(ToolCall::new(ToolCallId::new("tc-3"), "cat VERSION").kind(ToolKind::Execute))),
        &mut out,
    );
    mapper.on_update(
        &notify(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("tc-3"),
            ToolCallUpdateFields::new()
                .status(ToolCallStatus::Completed)
                .content(vec![ToolCallContent::from(ContentBlock::Text(TextContent::new("0.14.187")))]),
        ))),
        &mut out,
    );
    say(&mut mapper, "0.14.187", "m-4", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies), vec!["0.14.187".to_string()]);
}

#[test]
fn a_host_prompt_is_no_users_message_and_its_replay_is_swallowed() {
    // A device note the host hands the agent is nobody's message: every
    // client drew a `user_message` as the member's own bubble.
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.on_host_prompt("Note from Exponential: this device interrupted your last step.", &mut out);
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(
        "Note from Exponential: this device interrupted your last step.",
    )));
    mapper.on_update(&notify(SessionUpdate::UserMessageChunk(chunk)), &mut out);
    mapper.flush_all(&mut out);
    assert!(
        !out.wire.iter().any(|event| matches!(event, ActivityEvent::UserMessage { .. })),
        "{:?}",
        out.wire
    );
}

#[test]
fn a_br_only_reply_is_no_reply() {
    // #FEED-294 (measured, session 764ec9ce): a turn ending on "<br>"
    // reached the parent as the child's message on every quiet turn.
    for body in ["<br>", "<br/>", " <BR /> \n<br>", "\u{200B}<br>&nbsp;"] {
        let mut mapper = live();
        let mut out = MapOut::default();
        mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
        say(&mut mapper, body, "m-1", &mut out);
        mapper.on_stop(StopReason::EndTurn, &mut out);
        assert!(texts(&out.replies).is_empty(), "{body:?}: {:?}", out.replies);
    }
    assert!(is_empty_reply(""));
    assert!(!is_empty_reply("Done.<br>"));
    assert!(!is_empty_reply("<b>"));
    assert!(!is_empty_reply("<brx>"));
    assert!(!is_empty_reply("a < b"));

    // Real prose around a line break is still the reply.
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "PR open.<br>CI next.", "m-2", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(texts(&out.replies).len(), 1, "{:?}", out.replies);
}

#[test]
fn another_session_self_op_is_no_quiet() {
    assert!(is_quiet_call("mcp__exponential__exponential_session_self", Some(&json!({"op": "quiet"}))));
    assert!(is_quiet_call("mcp.exponential.exponential_session_self", Some(&json!({"op": "quiet"}))));
    assert!(is_quiet_call("mcp__exponential__exponential_session_self_quiet", None));
    assert!(!is_quiet_call("mcp__exponential__exponential_session_self", Some(&json!({"op": "suggest"}))));
    assert!(!is_quiet_call("mcp__exponential__exponential_show", Some(&json!({"op": "quiet"}))));
}

#[test]
fn a_new_message_id_replaces_the_reply_and_a_subagents_prose_never_counts() {
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    say(&mut mapper, "First thought.", "m-1", &mut out);
    mapper.flush_all(&mut out);
    say(&mut mapper, "Final answer with expu_supersecretkey inside.", "m-2", &mut out);
    mapper.flush_all(&mut out);
    let mut lane = serde_json::Map::new();
    lane.insert(SUBAGENT_ID_META_KEY.to_string(), json!("task-1"));
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new("subagent words")))
        .message_id(agent_client_protocol::v1::schema::MessageId::new("m-sub"));
    mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(chunk)).meta(lane), &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    let replies = texts(&out.replies);
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert!(replies[0].starts_with("Final answer with "), "{replies:?}");
    assert!(!replies[0].contains("expu_supersecretkey"), "redacted: {replies:?}");
}

fn narrations(out: &MapOut) -> Vec<String> {
    out.wire
        .iter()
        .filter_map(|event| match event {
            ActivityEvent::Narration { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// S-3: a turn that said, thought and did nothing leaves ONE neutral
/// line naming its stopReason (session-chat.json `copy.emptyTurn`);
/// a turn that only worked (a tool call), was Stopped or (#EXP-2631)
/// ended plainly (`end_turn`) leaves none.
#[test]
fn an_empty_turn_leaves_the_empty_turn_notice() {
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    mapper.on_stop(StopReason::Refusal, &mut out);
    assert_eq!(
        narrations(&out),
        vec!["The agent ended its turn without a reply (stop: refusal)".to_string()]
    );
    assert!(out.replies.is_empty(), "{:?}", out.replies);

    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    read_call(&mut mapper, "tc-1", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(narrations(&out).is_empty(), "{:?}", out.wire);

    // #EXP-2631: a plain `end_turn` with nothing in it is the quiet answer:
    // no line, no reply.
    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(narrations(&out).is_empty(), "{:?}", out.wire);
    assert!(out.replies.is_empty(), "{:?}", out.replies);

    let mut out = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut out);
    mapper.on_stop(StopReason::Cancelled, &mut out);
    assert!(narrations(&out).is_empty(), "{:?}", out.wire);
}

/// History streamed before the session is live (a `session/load`) is
/// never a reply.
#[test]
fn history_before_the_session_is_live_is_no_reply() {
    let mut mapper = Mapper::new(MapperConfig {
        redactor: Arc::new(wire::activity::Redactor::new(Vec::new())),
        cwd: PathBuf::from("/tmp/worktree"),
        agent: wire::activity::SessionAgent::Claude,
        session_seed: "sess-1".to_string(),
        host_tools: Arc::new(super::super::host_tools::NoHostTools),
    });
    let mut out = MapOut::default();
    say(&mut mapper, "old words", "m-old", &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(out.replies.is_empty(), "{:?}", out.replies);
}

fn permission(id: &str, kind: Option<ToolKind>, body: Option<&str>) -> RequestPermissionRequest {
    let mut fields = ToolCallUpdateFields::new().title("Write src/main.rs");
    if let Some(kind) = kind {
        fields = fields.kind(kind);
    }
    if let Some(body) = body {
        fields = fields.content(vec![ToolCallContent::from(ContentBlock::Text(
            TextContent::new(body),
        ))]);
    }
    RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(ToolCallId::new(id), fields),
        vec![
            PermissionOption::new(
                PermissionOptionId::new("reject"),
                "No, keep planning",
                PermissionOptionKind::RejectOnce,
            ),
            PermissionOption::new(
                PermissionOptionId::new("allow"),
                "Yes",
                PermissionOptionKind::AllowOnce,
            ),
        ],
    )
}

#[test]
fn card_options_carry_descriptions_and_drop_the_free_text_row() {
    use ReplyOption;
    let options = vec![
        QuestionOption {
            description: Some("~90ms more".into()),
            ..QuestionOption::new("Lazy-load", "1")
        },
        QuestionOption::new("Open the PR", "2"),
        QuestionOption {
            free_text: true,
            ..QuestionOption::new("Type something.", "3")
        },
    ];
    assert_eq!(
        card_options(&options),
        vec![
            ReplyOption::Described {
                label: "Lazy-load".into(),
                description: "~90ms more".into(),
            },
            ReplyOption::Label("Open the PR".into()),
        ]
    );
    // The wire pair (EXP-1322 sidecar): labels in `options`, descriptions
    // in the parallel `optionDescriptions` (null = none).
    assert_eq!(
        serde_json::to_value(ReplyCard::Question {
            question: "Which?".into(),
            options: card_options(&options),
            question_id: "q-1".into(),
        })
        .unwrap(),
        json!({
            "kind": "question",
            "question": "Which?",
            "options": ["Lazy-load", "Open the PR"],
            "optionDescriptions": ["~90ms more", null],
            "questionId": "q-1",
        })
    );
    // No description anywhere = no sidecar key at all.
    assert_eq!(
        serde_json::to_value(ReplyCard::Question {
            question: "Which?".into(),
            options: card_options(&options[1..]),
            question_id: "q-2".into(),
        })
        .unwrap(),
        json!({
            "kind": "question",
            "question": "Which?",
            "options": ["Open the PR"],
            "questionId": "q-2",
        })
    );
}

#[test]
fn a_permission_is_a_question_card_and_its_answer_maps_by_label() {
    let mut mapper = live();
    let mut out = MapOut::default();
    say(&mut mapper, "I need to write.", "m-1", &mut out);
    mapper.on_permission(&permission("tc-perm", None, None), &mut out);
    assert_eq!(
        out.replies,
        vec![Reply {
            body: String::new(),
            card: Some(ReplyCard::Question {
                question: "Write src/main.rs".into(),
                options: vec!["Yes".into(), "No, keep planning".into()],
                question_id: "tc-perm".into(),
            }),
        }]
    );
    assert_eq!(mapper.turn_reply(), "", "the prose before the card is not the reply");

    let mapped = mapper
        .card_answer("tc-perm", &json!({"kind": "question", "answer": " yes "}))
        .expect("the label matches");
    assert_eq!(mapped.answer.keys, vec!["allow".to_string()]);
    assert_eq!(mapped.answer.question_id, "tc-perm");
    assert!(mapper
        .card_answer("tc-perm", &json!({"kind": "question", "answer": "maybe"}))
        .is_none());
    assert!(mapper
        .card_answer("tc-unknown", &json!({"kind": "question", "answer": "Yes"}))
        .is_none());
    // Release train 2026-10-23 (C1): `answers` first, `answer` the fallback.
    let answers_only = mapper
        .card_answer("tc-perm", &json!({"kind": "question", "answers": ["No, keep planning"]}))
        .expect("the label in `answers` matches");
    assert_eq!(answers_only.answer.keys, vec!["reject".to_string()]);
    let disagree = mapper
        .card_answer(
            "tc-perm",
            &json!({"kind": "question", "answers": ["Yes"], "answer": "No, keep planning"}),
        )
        .expect("`answers` wins");
    assert_eq!(disagree.answer.keys, vec!["allow".to_string()]);
    let empty = mapper
        .card_answer("tc-perm", &json!({"kind": "question", "answers": [], "answer": "Yes"}))
        .expect("an empty `answers` falls back to `answer`");
    assert_eq!(empty.answer.keys, vec!["allow".to_string()]);
}

/// #EXP-1561: a DISMISSED card declines the engine's ask: a permission
/// picks its reject option whatever the card says, an elicitation step
/// with free text types the dismissed line, one without is declined
/// whole ([`Mapper::card_declines`]).
#[test]
fn a_dismissed_card_declines_the_engine_ask() {
    let mut mapper = live();
    let mut out = MapOut::default();
    mapper.on_permission(&permission("tc-perm", None, None), &mut out);
    let card = json!({"kind": "question", "question": "Write src/main.rs", "dismissed": true});
    let mapped = mapper.card_answer("tc-perm", &card).expect("the reject option");
    assert_eq!(mapped.answer.keys, vec!["reject".to_string()]);
    assert_eq!(mapped.answer.text, None);
    assert_eq!(mapper.card_declines("tc-perm", &card), None, "a permission is answered, not withdrawn");

    let request = CreateElicitationRequest::new(
        ElicitationFormMode::new(
            ElicitationSessionScope::new(SessionId::new("acp-1")),
            ElicitationSchema::new()
                .property(
                    "approach",
                    ElicitationPropertySchema::String(
                        StringPropertySchema::new()
                            .title("Which approach?")
                            .enum_values(vec!["rewrite".into(), "patch".into()]),
                    ),
                    false,
                )
                .property(
                    "why",
                    ElicitationPropertySchema::String(StringPropertySchema::new().title("Why?")),
                    false,
                ),
        ),
        "Two questions",
    );
    mapper.on_elicitation("ask-1", &request, &mut out);
    let choice = json!({"kind": "question", "question": "Which approach?", "dismissed": true});
    assert!(mapper.card_answer("ask-1#0", &choice).is_none(), "no free text to type it in");
    assert_eq!(mapper.card_declines("ask-1#0", &choice).as_deref(), Some("ask-1"));
    assert_eq!(mapper.card_declines("ask-1#0", &json!({"kind": "question", "answer": "patch"})), None);

    // A step with free text takes the dismissed line as its answer.
    let first = mapper.card_answer("ask-1#0", &json!({"answer": "patch"})).unwrap();
    let key = mapper.ask_key(&first.answer);
    mapper.on_answer(&key, &first.answer, &mut MapOut::default());
    let why = json!({"kind": "question", "question": "Why?", "dismissed": true});
    let typed = mapper.card_answer("ask-1#1", &why).expect("free text");
    assert_eq!(typed.answer.keys, vec![FREE_TEXT_KEY.to_string()]);
    assert_eq!(
        typed.answer.text.as_deref(),
        Some("Dismissed: \"Why?\" no longer needs an answer. Don't wait for it; carry on.")
    );
    assert_eq!(mapper.card_declines("ask-1#1", &why), None);
}

/// #EXP-1561: the inlined dismissed line IS plan-card.json's.
#[test]
fn the_dismissed_answer_matches_the_fixture() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../../../packages/domain-contract/fixtures/plan-card.json"
    ))
    .unwrap();
    assert_eq!(fixture["answerText"]["dismissedQuestion"], DISMISSED_QUESTION_ANSWER);
}

/// Release train 2026-10-23 (compat cleanup round 37, C1): a multi-select
/// step reads `answers` first, so a label with a comma stays whole; the
/// joined `answer` is the fallback for older servers.
#[test]
fn a_multi_select_card_answer_reads_answers_first() {
    use agent_client_protocol::v1::schema::{EnumOption, MultiSelectPropertySchema};
    let mut mapper = live();
    let mut out = MapOut::default();
    let request = CreateElicitationRequest::new(
        ElicitationFormMode::new(
            ElicitationSessionScope::new(SessionId::new("acp-1")),
            ElicitationSchema::new().property(
                "steps",
                ElicitationPropertySchema::Array(
                    MultiSelectPropertySchema::titled(vec![
                        EnumOption::new("tests", "Tests, then docs"),
                        EnumOption::new("lint", "Lint"),
                        EnumOption::new("docs", "Docs"),
                    ])
                    .title("Which steps?"),
                ),
                false,
            ),
        ),
        "One question",
    );
    mapper.on_elicitation("ask-m", &request, &mut out);
    let keys = |card: Value| mapper.card_answer("ask-m#0", &card).map(|mapped| mapped.answer);

    let answers_only = keys(json!({"answers": ["Tests, then docs", "Lint"]})).expect("answers");
    assert_eq!(answers_only.keys, vec!["tests".to_string(), "lint".to_string()]);
    assert_eq!(answers_only.text, None);

    let disagree = keys(json!({"answers": ["Docs"], "answer": "Lint"})).expect("answers wins");
    assert_eq!(disagree.keys, vec!["docs".to_string()]);

    let comma = keys(json!({"answers": ["Tests, then docs"], "answer": "Tests, then docs"}))
        .expect("a comma inside one label");
    assert_eq!(comma.keys, vec!["tests".to_string()]);

    let fallback = keys(json!({"answer": "Lint, Docs"})).expect("the joined legacy answer");
    assert_eq!(fallback.keys, vec!["lint".to_string(), "docs".to_string()]);
    assert_eq!(fallback.text, None);
}

/// #NEW-79: a withdrawn card (expired, replaced) is dismissed once and
/// its responder handed back; an unknown or answered one is not.
#[test]
fn a_withdrawn_elicitation_is_dismissed_once() {
    let mut mapper = live();
    let mut out = MapOut::default();
    let request = CreateElicitationRequest::new(
        ElicitationFormMode::new(
            ElicitationSessionScope::new(SessionId::new("acp-1")),
            ElicitationSchema::new().property(
                "decision",
                ElicitationPropertySchema::String(
                    StringPropertySchema::new()
                        .title("Allow this?")
                        .enum_values(vec!["Allow".into(), "Deny".into()]),
                ),
                false,
            ),
        ),
        "Issue · update NEW-12 — priority: high.",
    );
    mapper.on_elicitation("toolu_9", &request, &mut out);
    assert_eq!(mapper.pending_asks(), 1);
    let mut withdrawn = MapOut::default();
    assert_eq!(mapper.withdraw_ask("toolu_9", &mut withdrawn).as_deref(), Some("toolu_9"));
    assert_eq!(mapper.pending_asks(), 0);
    assert_eq!(withdrawn.needs_input, Some(false));
    assert!(withdrawn.wire.iter().any(|event| matches!(
        event,
        ActivityEvent::QuestionResolved { id: Some(id), dismissed: Some(true), .. } if id == "toolu_9#0"
    )));
    assert_eq!(mapper.withdraw_ask("toolu_9", &mut MapOut::default()), None);
    assert_eq!(mapper.withdraw_ask("nope", &mut MapOut::default()), None);
}

#[test]
fn every_elicitation_step_is_a_card_and_the_last_answer_owes_the_submit() {
    let mut mapper = live();
    let mut out = MapOut::default();
    let request = CreateElicitationRequest::new(
        ElicitationFormMode::new(
            ElicitationSessionScope::new(SessionId::new("acp-1")),
            ElicitationSchema::new()
                .property(
                    "approach",
                    ElicitationPropertySchema::String(
                        StringPropertySchema::new()
                            .title("Which approach?")
                            .enum_values(vec!["rewrite".into(), "patch".into()]),
                    ),
                    false,
                )
                .property(
                    "why",
                    ElicitationPropertySchema::String(StringPropertySchema::new().title("Why?")),
                    false,
                ),
        ),
        "Two questions",
    );
    mapper.on_elicitation("ask-1", &request, &mut out);
    assert_eq!(
        out.replies,
        vec![Reply {
            body: String::new(),
            card: Some(ReplyCard::Question {
                question: "Which approach?".into(),
                options: vec!["rewrite".into(), "patch".into()],
                question_id: "ask-1#0".into(),
            }),
        }]
    );
    let first = mapper
        .card_answer("ask-1#0", &json!({"answer": "Patch"}))
        .expect("an option matches");
    assert_eq!(first.answer.keys, vec!["patch".to_string()]);
    assert_eq!(first.answer.ask_id.as_deref(), Some("ask-1"));
    let mut step = MapOut::default();
    let key = mapper.ask_key(&first.answer);
    mapper.on_answer(&key, &first.answer, &mut step);
    assert!(mapper.pending_submit("ask-1#0").is_none(), "a step is still open");
    // The second step is a card of its own; its free text is the answer.
    assert!(matches!(
        &step.replies[..],
        [Reply { card: Some(ReplyCard::Question { question_id, options, .. }), .. }]
            if question_id == "ask-1#1" && options.is_empty()
    ), "{:?}", step.replies);
    let second = mapper
        .card_answer("ask-1#1", &json!({"answer": "It is smaller"}))
        .expect("free text");
    assert_eq!(second.answer.text.as_deref(), Some("It is smaller"));
    let mut done = MapOut::default();
    let key = mapper.ask_key(&second.answer);
    mapper.on_answer(&key, &second.answer, &mut done);
    assert!(done.replies.is_empty(), "the submit marker is no card: {:?}", done.replies);
    let submit = mapper.pending_submit("ask-1#1").expect("the form waits for its submit");
    assert_eq!(submit.question_id, "ask-1#submit");
    let key = mapper.ask_key(&submit);
    assert!(matches!(
        mapper.on_answer(&key, &submit, &mut MapOut::default()),
        AnswerDecision::Elicitation { submit: true, .. }
    ));
    assert!(mapper.pending_submit("ask-1#1").is_none());
}

#[test]
fn elicitation_from_a_named_server_is_the_elicitation_card_and_never_auto_accepts() {
    use super::super::elicitation_card::{ElicitationReply, ORDER_META_KEY, SERVER_META_KEY};
    use agent_client_protocol::v1::schema::{BooleanPropertySchema, ElicitationUrlMode};
    let mut mapper = live();
    let form = |ask: &str| {
        let mut meta = serde_json::Map::new();
        meta.insert(SERVER_META_KEY.into(), json!("linear"));
        meta.insert(ORDER_META_KEY.into(), json!(["title", "notify"]));
        let _ = ask;
        CreateElicitationRequest::new(
            ElicitationFormMode::new(
                ElicitationSessionScope::new(SessionId::new("acp-1")),
                ElicitationSchema::new()
                    .property("title", ElicitationPropertySchema::String(StringPropertySchema::new().title("Title")), true)
                    .property("notify", ElicitationPropertySchema::Boolean(BooleanPropertySchema::new()), false),
            ),
            "Where should the issue go?",
        )
        .meta(meta)
    };
    let mut out = MapOut::default();
    let key = mapper.on_elicitation("mcp-1", &form("mcp-1"), &mut out);
    assert_eq!(key.question_id, "mcp-1#submit");
    assert_eq!(out.needs_input, Some(true));
    let [Reply { card: Some(ReplyCard::Elicitation { question_id, card }), .. }] = &out.replies[..] else {
        panic!("{:?}", out.replies)
    };
    assert_eq!(question_id, "mcp-1#submit");
    let posted = serde_json::to_value(ReplyCard::Elicitation { question_id: question_id.clone(), card: card.clone() }).unwrap();
    assert_eq!(posted["kind"], "question");
    assert_eq!(posted["questionId"], "mcp-1#submit");
    assert_eq!(posted["options"], json!(["Submit", "Decline", "Cancel"]));
    assert_eq!(posted["custom"], json!(false));
    assert_eq!(posted["elicitation"], json!({ "server": "linear", "mode": "form", "required": ["title"], "url": null }));
    assert_eq!(posted["surface"]["root"]["children"][0]["id"], "f_title");
    assert!(out.wire.iter().any(|event| matches!(event, ActivityEvent::Question { id, header: Some(h), .. } if id == "mcp-1#submit" && h == "linear")));

    // The stepper's card answer never takes it; an invalid submit leaves it waiting.
    assert!(mapper.card_answer("mcp-1#submit", &json!({ "answers": ["Submit"] })).is_none());
    assert!(mapper.pending_submit("mcp-1#submit").is_none());
    let mut none = MapOut::default();
    assert!(mapper
        .answer_elicitation_card("mcp-1#submit", &json!({ "answers": ["Submit"], "surfaceData": { "form": { "title": " " } } }), &mut none)
        .is_none());
    let mut done = MapOut::default();
    let (responder, reply) = mapper
        .answer_elicitation_card(
            "mcp-1#submit",
            &json!({ "answers": ["Submit"], "surfaceData": { "form": { "title": " Crash ", "notify": true } } }),
            &mut done,
        )
        .expect("a valid submit");
    assert_eq!(responder, "mcp-1");
    assert_eq!(reply, ElicitationReply::Accept(Some(serde_json::from_value(json!({ "title": "Crash", "notify": true })).unwrap())));
    assert_eq!(done.needs_input, Some(false));
    assert!(mapper.answer_elicitation_card("mcp-1#submit", &json!({ "answers": ["Decline"] }), &mut MapOut::default()).is_none());

    // Decline, the × (cancel), and a relay answer by key.
    mapper.on_elicitation("mcp-2", &form("mcp-2"), &mut MapOut::default());
    let (_, reply) = mapper.answer_elicitation_card("mcp-2#submit", &json!({ "answers": ["Decline"] }), &mut MapOut::default()).unwrap();
    assert_eq!(reply, ElicitationReply::Decline);
    mapper.on_elicitation("mcp-3", &form("mcp-3"), &mut MapOut::default());
    let (_, reply) =
        mapper.answer_elicitation_card("mcp-3#submit", &json!({ "answers": ["Submit"], "dismissed": true }), &mut MapOut::default()).unwrap();
    assert_eq!(reply, ElicitationReply::Cancel);
    let key = mapper.on_elicitation("mcp-4", &form("mcp-4"), &mut MapOut::default());
    let answer = wire::activity::RemoteAnswer { question_id: key.question_id.clone(), ask_id: Some("mcp-4".into()), keys: vec!["cancel".into()], text: None };
    assert_eq!(mapper.on_answer(&key, &answer, &mut MapOut::default()), AnswerDecision::ElicitationCard(ElicitationReply::Cancel));

    // A url is the card without a server named, its accept carries nothing.
    let url = CreateElicitationRequest::new(
        ElicitationUrlMode::new(ElicitationSessionScope::new(SessionId::new("acp-1")), "e-1", "https://github.com/login"),
        "Sign in",
    );
    let mut out = MapOut::default();
    mapper.on_elicitation("mcp-5", &url, &mut out);
    assert!(matches!(&out.replies[..], [Reply { card: Some(ReplyCard::Elicitation { .. }), .. }]));
    let (_, reply) = mapper.answer_elicitation_card("mcp-5#submit", &json!({ "answers": ["I'm done"] }), &mut MapOut::default()).unwrap();
    assert_eq!(reply, ElicitationReply::Accept(None));
}

#[test]
fn a_subagent_is_one_card_at_its_completion() {
    let mut mapper = live();
    let edge = |status| SubagentEdge {
        id: "task-1".to_string(),
        agent_type: "explore".to_string(),
        status,
        detail: Some("Found 3 call sites".to_string()),
        tool_calls: None,
        title: Some("Find the callers".to_string()),
        workflow_id: None,
        failed: false,
    };
    let mut out = MapOut::default();
    mapper.on_subagent(&edge(SubagentEdgeStatus::Started), &mut out);
    assert!(out.replies.is_empty(), "no card at the start");
    mapper.on_subagent(&edge(SubagentEdgeStatus::Completed), &mut out);
    mapper.on_subagent(&edge(SubagentEdgeStatus::Completed), &mut out);
    assert_eq!(
        out.replies,
        vec![Reply {
            body: String::new(),
            card: Some(ReplyCard::Subagent {
                title: "Find the callers".into(),
                status: "completed".into(),
                summary: Some("Found 3 call sites".into()),
            }),
        }]
    );
}

/// EXP-1731: each edge of a live session is its child row's edge, in
/// order: started = running, duplicate = progress, completed = ended
/// with the summary; the title falls back on the agent type.
#[test]
fn subagent_edges_are_child_row_edges() {
    let mut mapper = live();
    let edge = |status, title: Option<&str>, failed| SubagentEdge {
        id: "task-1".to_string(),
        agent_type: "explore".to_string(),
        status,
        detail: Some("Found 3 call sites".to_string()),
        tool_calls: None,
        title: title.map(str::to_string),
        workflow_id: None,
        failed,
    };
    let mut out = MapOut::default();
    mapper.on_subagent(&edge(SubagentEdgeStatus::Started, Some("Find the callers"), false), &mut out);
    mapper.on_subagent(&edge(SubagentEdgeStatus::Duplicate, None, false), &mut out);
    mapper.on_subagent(&edge(SubagentEdgeStatus::Completed, Some("Find the callers"), true), &mut out);
    assert_eq!(
        out.subagents,
        vec![
            SubagentRow {
                key: "task-1".into(),
                status: SubagentRowStatus::Running,
                title: Some("Find the callers".into()),
                summary: None,
                failed: false,
            },
            SubagentRow {
                key: "task-1".into(),
                status: SubagentRowStatus::Running,
                title: Some("explore".into()),
                summary: None,
                failed: false,
            },
            SubagentRow {
                key: "task-1".into(),
                status: SubagentRowStatus::Ended,
                title: Some("Find the callers".into()),
                summary: Some("Found 3 call sites".into()),
                failed: true,
            },
        ]
    );
}

/// EXP-1731: a history replay (before the host seeds the turn slot)
/// re-streams ended subagents; it writes no row.
#[test]
fn a_replayed_subagent_edge_writes_no_row() {
    let mut mapper = Mapper::new(MapperConfig {
        redactor: Arc::new(wire::activity::Redactor::new(vec!["expu_supersecretkey".to_string()])),
        cwd: PathBuf::from("/tmp/worktree"),
        agent: wire::activity::SessionAgent::Claude,
        session_seed: "sess-1".to_string(),
        host_tools: Arc::new(super::super::host_tools::NoHostTools),
    });
    let mut out = MapOut::default();
    mapper.on_subagent(
        &SubagentEdge {
            id: "task-1".to_string(),
            agent_type: "explore".to_string(),
            status: SubagentEdgeStatus::Started,
            detail: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
            failed: false,
        },
        &mut out,
    );
    assert!(out.subagents.is_empty(), "{:?}", out.subagents);
    assert_eq!(out.wire.len(), 1, "the live layer still shows it");
}
