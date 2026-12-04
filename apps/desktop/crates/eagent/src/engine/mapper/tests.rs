use super::*;
use agent_client_protocol::v1::schema::{
    ContentChunk, PermissionOption, PermissionOptionId, RequestPermissionRequest, SessionId,
    SessionNotification, TextContent, ToolCallId, ToolCallUpdate, ToolCallUpdateFields,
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

fn notify(update: SessionUpdate) -> SessionNotification {
    SessionNotification::new(SessionId::new("acp-1"), update)
}

/// EXP-905: a session title is recorded (normalised) only when it
/// CHANGES; the no-op `_meta` carriers and a `null` title say nothing,
/// and the rate-limit slot still rides the same arm.
#[test]
fn a_session_title_surfaces_once_per_change_and_never_clears() {
    use agent_client_protocol::v1::schema::SessionInfoUpdate;
    let mut mapper = mapper();
    let titled = |title: &str| {
        notify(SessionUpdate::SessionInfoUpdate(
            SessionInfoUpdate::new().title(title.to_string()),
        ))
    };
    let mut out = MapOut::default();
    mapper.on_update(&titled("  Fix the\n flaky test "), &mut out);
    assert_eq!(out.agent_title.as_deref(), Some("Fix the flaky test"));
    assert!(out.wire.is_empty(), "a title is a row fact, not a feed event");

    let mut out = MapOut::default();
    mapper.on_update(&titled("Fix the flaky test"), &mut out);
    assert_eq!(out.agent_title, None, "an identical re-report is no change");

    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::SessionInfoUpdate(
            SessionInfoUpdate::new().title(None::<String>),
        )),
        &mut out,
    );
    mapper.on_update(&notify(SessionUpdate::SessionInfoUpdate(SessionInfoUpdate::new())), &mut out);
    mapper.on_update(&titled("   "), &mut out);
    assert_eq!(out.agent_title, None);

    let mut carrier = notify(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().title("Renamed".to_string()),
    ));
    let mut meta = serde_json::Map::new();
    meta.insert(
        RATE_LIMIT_META_KEY.to_string(),
        json!({ "status": "rejected", "resetsAt": 1_900_000_000_000_i64, "window": "session" }),
    );
    carrier.meta = Some(meta);
    let mut out = MapOut::default();
    mapper.on_update(&carrier, &mut out);
    assert_eq!(out.agent_title.as_deref(), Some("Renamed"));
    assert!(
        out.wire.iter().any(|event| matches!(event, wire::frames::ActivityEvent::RateLimit { .. })),
        "{:?}",
        out.wire
    );
}

/// EXP-969: a fold whose own `ended` edge never came (a manual
/// `/compact` that lands no `compact_boundary`) closes on the turn end —
/// an agent cannot be compacting between turns, and the host's queue
/// gate reads exactly that edge.
#[test]
fn a_turn_end_closes_a_compaction_whose_end_never_came() {
    use agent_client_protocol::v1::schema::{
        CompactionId, CompactionStatus, CompactionUpdate,
    };
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::CompactionUpdate(CompactionUpdate::new(
            CompactionId::new("c-1"),
            CompactionStatus::InProgress,
        ))),
        &mut out,
    );
    assert!(mapper.compacting(), "the fold is open");

    let mut ended = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut ended);
    assert!(!mapper.compacting(), "the turn end closed it");
    assert!(
        ended.wire.iter().any(|event| matches!(
            event,
            ActivityEvent::Compaction { phase: CompactionPhase::Ended, .. }
        )),
        "{:?}",
        ended.wire
    );

    // The next turn end says nothing: the fold is already closed.
    let mut again = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut again);
    assert!(
        !again.wire.iter().any(|event| matches!(event, ActivityEvent::Compaction { .. })),
        "{:?}",
        again.wire
    );
}

fn chunk(text: &str, message_id: Option<&str>) -> ContentChunk {
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(text)));
    match message_id {
        Some(id) => chunk.message_id(agent_client_protocol::v1::schema::MessageId::new(id)),
        None => chunk,
    }
}

/// The host publishes a prompt as the user's message itself, and an
/// agent that replays it (claude) is deduped; one that never echoes
/// (codex) still gets exactly one `user_message`.
#[test]
fn a_prompt_is_the_users_message_once_whether_or_not_the_agent_echoes_it() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_prompt("fix the login bug", &mut out);
    assert_eq!(
        out.wire.iter().filter(|event| matches!(event, ActivityEvent::UserMessage { .. })).count(),
        1
    );
    // claude's replay of the same text: silent.
    let mut echoed = MapOut::default();
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new("fix the login bug")));
    mapper.on_update(&notify(SessionUpdate::UserMessageChunk(chunk)), &mut echoed);
    mapper.on_stop(StopReason::EndTurn, &mut echoed);
    assert!(
        !echoed.wire.iter().any(|event| matches!(event, ActivityEvent::UserMessage { .. })),
        "{:?}",
        echoed.wire
    );
    // A different user message the agent surfaces (a session/load
    // replay) still publishes.
    let mut other = MapOut::default();
    let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new("and the signup page")));
    mapper.on_update(&notify(SessionUpdate::UserMessageChunk(chunk)), &mut other);
    mapper.on_stop(StopReason::EndTurn, &mut other);
    assert_eq!(
        other.wire.iter().filter(|event| matches!(event, ActivityEvent::UserMessage { .. })).count(),
        1
    );
}

/// EXP-1098: an image prompt's replay carries the LOCALIZED text. Armed
/// up front (`on_prompt_with_agent_text`) or once the localization lands
/// (`also_echo`, the `Localize` path), either spelling retires the ONE
/// echo: a single row, the announce, and the other spelling is no
/// longer swallowed afterwards.
#[test]
fn an_image_prompts_localized_replay_is_the_same_echo() {
    let announce = "crop this\n![image](/api/attachments/0f1e2d3c-4b5a-4968-8776-655443322110)";
    let agent = "crop this\n\nImage #1: /wt/.exp-steer-images/a.png";
    let user_rows = |out: &MapOut| {
        out.wire
            .iter()
            .filter(|event| matches!(event, ActivityEvent::UserMessage { .. }))
            .count()
    };
    let replay = |mapper: &mut Mapper, text: &str| {
        let mut out = MapOut::default();
        let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(text)));
        mapper.on_update(&notify(SessionUpdate::UserMessageChunk(chunk)), &mut out);
        mapper.on_stop(StopReason::EndTurn, &mut out);
        out
    };
    for late in [false, true] {
        let mut mapper = mapper();
        let mut out = MapOut::default();
        if late {
            mapper.on_prompt(announce, &mut out);
            mapper.also_echo(announce, agent);
        } else {
            mapper.on_prompt_with_agent_text(announce, agent, &mut out);
        }
        assert_eq!(user_rows(&out), 1);
        assert_eq!(user_rows(&replay(&mut mapper, agent)), 0, "late={late}");
        // EXP-1342: the agent answers, so what follows is not a replay
        // of the row above it.
        let answer = ContentChunk::new(ContentBlock::Text(TextContent::new("Cropped.")));
        mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(answer)), &mut out);
        // The entry retired whole: the announce spelling is a new message.
        assert_eq!(user_rows(&replay(&mut mapper, announce)), 1, "late={late}");
    }
}

/// A replay (or any burst inside one flush window) delivers user,
/// thought and message chunks back to back: the wire keeps that order
/// instead of grouping the three coalescers' contents by kind.
#[test]
fn chunks_of_different_kinds_keep_their_arrival_order() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let user = ContentChunk::new(ContentBlock::Text(TextContent::new("fix the login bug")));
    let thought = ContentChunk::new(ContentBlock::Text(TextContent::new("Planning the fix")));
    let message = ContentChunk::new(ContentBlock::Text(TextContent::new("On it.")));
    mapper.on_update(&notify(SessionUpdate::UserMessageChunk(user)), &mut out);
    mapper.on_update(&notify(SessionUpdate::AgentThoughtChunk(thought)), &mut out);
    mapper.on_update(&notify(SessionUpdate::AgentMessageChunk(message)), &mut out);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    let kinds: Vec<String> = out
        .wire
        .iter()
        .map(|event| serde_json::to_value(event).unwrap()["kind"].as_str().unwrap().to_string())
        .collect();
    // EXP-1324: the thought is its two edges on the wire, in place.
    assert_eq!(
        kinds,
        vec!["user_message", "thought", "thought", "narration"],
        "{:?}",
        out.wire
    );
    let texts: Vec<String> = out
        .wire
        .iter()
        .filter_map(|event| {
            serde_json::to_value(event).unwrap()["text"].as_str().map(str::to_string)
        })
        .collect();
    assert_eq!(texts, vec!["fix the login bug", "On it."]);
    // The chain of thought stays local.
    assert!(out.local.iter().any(|event| matches!(
        event,
        LocalFeedEvent::Thought { text, .. } if text == "Planning the fix"
    )));
}

#[test]
fn message_chunks_coalesce_until_the_turn_ends() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("Hello ", Some("m1")))),
        &mut out,
    );
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("world", Some("m1")))),
        &mut out,
    );
    assert!(out.wire.is_empty(), "a partial message never publishes");
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(out.wire.len(), 1);
    match &out.wire[0] {
        ActivityEvent::Narration { text, .. } => assert_eq!(text, "Hello world"),
        other => panic!("expected one narration, got {other:?}"),
    }
    assert_eq!(out.idle, Some(true));
}

/// #EXP-2100: the tail of a `session/load` replay (a conversation's last
/// message, which nothing follows) is history: the seed flushes it ahead
/// of its own `turn` edge, so nothing of the replay is a live row. Past
/// the seed it was recorded again by a resumed run whose publisher drops
/// the replay up to that edge, doubling the last reply in every client.
#[test]
fn the_seed_flushes_the_replays_last_message_ahead_of_itself() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("alpha beta gamma", Some("m-old")))),
        &mut out,
    );
    assert!(out.wire.is_empty(), "still coalescing");
    mapper.set_turn(wire::frames::TurnState::Ended, true, &mut out);
    let kinds: Vec<String> = out
        .wire
        .iter()
        .map(|event| serde_json::to_value(event).unwrap()["kind"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(kinds, vec!["narration", "turn"], "{:?}", out.wire);
    // Live from here: nothing of the history is left to come out, and it
    // is no part of a reply.
    std::thread::sleep(FLUSH_IDLE);
    let mut later = MapOut::default();
    mapper.flush(&mut later);
    assert!(later.wire.is_empty(), "{:?}", later.wire);
}

#[test]
fn a_new_message_id_flushes_the_previous_message() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("first", Some("m1")))),
        &mut out,
    );
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("second", Some("m2")))),
        &mut out,
    );
    assert_eq!(out.wire.len(), 1);
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(out.wire.len(), 2);
}

#[test]
fn an_empty_thought_chunk_is_dropped() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentThoughtChunk(chunk("   ", None))),
        &mut out,
    );
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(out.wire.is_empty());
}

#[test]
fn a_tool_detail_is_derived_never_the_raw_command() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-1"), "Run tests")
        .kind(ToolKind::Execute)
        .raw_input(json!({"command": "npm test --token expu_supersecretkey"}));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { name, detail, .. } => {
            // The PTY vocabulary for this agent, never the title/command.
            assert_eq!(name, "Bash");
            assert_eq!(detail.as_deref(), Some("npm test"));
        }
        other => panic!("expected a tool event, got {other:?}"),
    }
}

/// EXP-1206: an undescribed command reads as its human head, past `cd`
/// chains, assignments and flags, never its first raw token.
#[test]
fn an_undescribed_command_reads_as_its_head() {
    let cases = [
        ("cd apps/web && bun run typecheck", "bun run typecheck"),
        ("export PATH=\"/opt/node/bin:$PATH\" && cargo test -p engine", "cargo test"),
        ("DATABASE_URL=postgres://x bun run test", "bun run test"),
        ("GW=$(cat x) && curl -s -H \"Authorization: $GW\" https://h/api", "curl"),
        ("git -C x status", "git status"),
        ("cat Cargo.toml", "cat"),
        ("cd apps/web && \\\n  bun run typecheck", "bun run typecheck"),
        ("timeout 30 bun test", "bun test"),
    ];
    for (index, (command, head)) in cases.into_iter().enumerate() {
        let mut mapper = mapper();
        let mut out = MapOut::default();
        let call = ToolCall::new(ToolCallId::new(format!("tc-head-{index}")), command)
            .kind(ToolKind::Execute)
            .raw_input(json!({ "command": command }));
        mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
        match &out.wire[0] {
            ActivityEvent::Tool { name, detail, .. } => {
                assert_eq!(name, "Bash");
                assert_eq!(detail.as_deref(), Some(head), "{command}");
            }
            other => panic!("expected a tool event, got {other:?}"),
        }
    }
}

/// The PTY path publishes the model's description of a command, never
/// the command; the command's head is only the fallback.
#[test]
fn a_command_description_is_the_detail_before_the_head() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-3"), "printf 'smoke %s' one two")
        .kind(ToolKind::Execute)
        .raw_input(json!({"command": "printf 'smoke %s' one two", "description": "Print the smoke lines"}));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { name, detail, .. } => {
            assert_eq!(name, "Bash");
            assert_eq!(detail.as_deref(), Some("Print the smoke lines"));
        }
        other => panic!("expected a tool event, got {other:?}"),
    }
}

/// A title that embeds the detail (`Write smoke.txt`) publishes as the
/// bare verb, so the clients' `name · detail` row reads like the PTY one.
#[test]
fn the_wire_tool_name_drops_the_detail_the_title_embeds() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-4"), "Write smoke.txt")
        .kind(ToolKind::Edit)
        .raw_input(json!({"file_path": "/tmp/worktree/smoke.txt", "content": "hello"}));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { name, detail, .. } => {
            assert_eq!(name, "Write");
            assert_eq!(detail.as_deref(), Some("smoke.txt"));
        }
        other => panic!("expected a tool event, got {other:?}"),
    }
    // codex wraps the command in a login shell: the detail is the
    // command's own head, never the shell.
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-7"), "printf 'smoke %s' one two")
        .kind(ToolKind::Execute)
        .raw_input(json!({"command": "/bin/zsh -lc \"printf 'smoke %s' one two\""}));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { detail, .. } => assert_eq!(detail.as_deref(), Some("printf")),
        other => panic!("expected a tool event, got {other:?}"),
    }
    // codex's command card carries no raw input: the title IS the
    // command and its head is the detail.
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-6"), "printf 'smoke %s' one two").kind(ToolKind::Execute);
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { name, detail, .. } => {
            assert_eq!(name, "Bash");
            assert_eq!(detail.as_deref(), Some("printf"));
        }
        other => panic!("expected a tool event, got {other:?}"),
    }
    // A title with no embedded detail is published as it is.
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-5"), "mcp.exponential.issues_get").kind(ToolKind::Other);
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { name, detail, .. } => {
            assert_eq!(name, "mcp.exponential.issues_get");
            assert_eq!(detail, &None);
        }
        other => panic!("expected a tool event, got {other:?}"),
    }
}

#[test]
fn a_secret_in_a_tool_path_is_redacted() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-2"), "Read")
        .kind(ToolKind::Read)
        .raw_input(json!({"file_path": "/tmp/worktree/expu_supersecretkey.txt"}));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    match &out.wire[0] {
        ActivityEvent::Tool { detail, .. } => {
            let detail = detail.as_deref().unwrap_or_default();
            assert!(!detail.contains("expu_supersecretkey"), "{detail}");
        }
        other => panic!("expected a tool event, got {other:?}"),
    }
}

#[test]
fn a_tool_call_update_never_reaches_the_wire() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let update = ToolCallUpdate::new(
        ToolCallId::new("tc-1"),
        ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
    );
    mapper.on_update(&notify(SessionUpdate::ToolCallUpdate(update)), &mut out);
    assert!(out.wire.is_empty());
    assert!(matches!(
        out.local.first(),
        Some(LocalFeedEvent::ToolCall { .. })
    ));
}

#[test]
fn a_permission_becomes_an_answerable_question_keyed_on_the_tool_call() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let request = RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(
            ToolCallId::new("tc-9"),
            ToolCallUpdateFields::new().title("Write src/main.rs"),
        ),
        vec![
            PermissionOption::new(
                PermissionOptionId::new("reject"),
                "No",
                PermissionOptionKind::RejectOnce,
            ),
            PermissionOption::new(
                PermissionOptionId::new("allow"),
                "Yes",
                PermissionOptionKind::AllowOnce,
            ),
        ],
    );
    let key = mapper.on_permission(&request, &mut out);
    assert_eq!(key.question_id, "tc-9");
    assert_eq!(out.needs_input, Some(true));
    match &out.wire[0] {
        ActivityEvent::Question { id, options, plan_mode, header, .. } => {
            assert_eq!(id, "tc-9");
            // Allow sorts first, reject last.
            assert_eq!(options[0].key, "allow");
            assert_eq!(options[1].key, "reject");
            assert_eq!(*plan_mode, None);
            assert_eq!(header.as_deref(), Some("Write src/main.rs"));
        }
        other => panic!("expected a question, got {other:?}"),
    }

    let answer = wire::activity::RemoteAnswer {
        question_id: "tc-9".to_string(),
        ask_id: None,
        keys: vec!["allow".to_string()],
        text: None,
    };
    let mut answered = MapOut::default();
    let decision = mapper.on_answer(&mapper.ask_key(&answer), &answer, &mut answered);
    assert_eq!(
        decision,
        AnswerDecision::Permission {
            option_id: "allow".to_string()
        }
    );
    assert!(matches!(answered.wire[0], ActivityEvent::AnswerAck { .. }));
    assert!(matches!(
        answered.wire[1],
        ActivityEvent::QuestionResolved { .. }
    ));
    assert_eq!(answered.needs_input, Some(false));

    // EXP-374: a re-tap re-acks and never re-resolves.
    let mut again = MapOut::default();
    assert_eq!(
        mapper.on_answer(&mapper.ask_key(&answer), &answer, &mut again),
        AnswerDecision::ReAck
    );
    assert_eq!(again.wire.len(), 1);
}

/// EXP-788: codex's exec approval carries TWO `allow_always` options (the
/// execpolicy amendment and a network-policy one) next to its allow_once
/// and reject. Every option has an allow/reject kind, so it is a
/// permission — one answerable card, ranked allow-first with the agent's
/// order kept inside a rank — never re-read as the agent's own question.
#[test]
fn a_codex_approval_with_duplicate_allow_kinds_is_a_permission() {
    let options = vec![
        PermissionOption::new(
            PermissionOptionId::new("reject"),
            "No, and tell Codex what to do differently",
            PermissionOptionKind::RejectOnce,
        ),
        PermissionOption::new(
            PermissionOptionId::new("allow_once"),
            "Yes, run it",
            PermissionOptionKind::AllowOnce,
        ),
        PermissionOption::new(
            PermissionOptionId::new("accept_execpolicy_amendment"),
            "Yes, and don't ask again for commands that start with `cargo`",
            PermissionOptionKind::AllowAlways,
        ),
        PermissionOption::new(
            PermissionOptionId::new("apply_network_policy_amendment:0"),
            "Yes, and allow crates.io in the future",
            PermissionOptionKind::AllowAlways,
        ),
    ];
    assert!(!is_user_question(&options));
    assert!(!is_user_question(&[]));

    let mut mapper = mapper();
    let mut out = MapOut::default();
    let request = RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(
            ToolCallId::new("call-7"),
            ToolCallUpdateFields::new().title("cargo build"),
        ),
        options,
    );
    let key = mapper.on_permission(&request, &mut out);
    assert_eq!(key.question_id, "call-7");
    assert_eq!(out.wire.len(), 1);
    match &out.wire[0] {
        ActivityEvent::Question { options, plan_mode, .. } => {
            let keys: Vec<&str> = options.iter().map(|option| option.key.as_str()).collect();
            assert_eq!(
                keys,
                vec![
                    "allow_once",
                    "accept_execpolicy_amendment",
                    "apply_network_policy_amendment:0",
                    "reject",
                ]
            );
            assert!(options.iter().all(|option| option.description.is_none()));
            assert_eq!(*plan_mode, None);
        }
        other => panic!("expected a permission card, got {other:?}"),
    }
    assert_eq!(out.needs_input, Some(true));
}

/// EXP-788: an adapter's option description rides `_meta` and lands on
/// the wire as `QuestionOption.description`; a blank one is dropped.
#[test]
fn an_option_description_in_meta_reaches_the_wire() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let request = RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(ToolCallId::new("call-8"), ToolCallUpdateFields::new()),
        vec![
            PermissionOption::new(
                PermissionOptionId::new("yes"),
                "Yes",
                PermissionOptionKind::AllowAlways,
            )
            .meta(json!({"description": "   "}).as_object().cloned()),
            PermissionOption::new(
                PermissionOptionId::new("no"),
                "No",
                PermissionOptionKind::RejectOnce,
            )
            .meta(json!({"description": "Sends your next message back to planning"}).as_object().cloned()),
        ],
    );
    mapper.on_permission(&request, &mut out);
    match &out.wire[0] {
        ActivityEvent::Question { options, .. } => {
            assert_eq!(options[0].description, None);
            assert_eq!(
                options[1].description.as_deref(),
                Some("Sends your next message back to planning")
            );
        }
        other => panic!("expected a question, got {other:?}"),
    }
}

/// EXP-766: an unattended run answers thousands of permissions; only the
/// last [`ANSWERED_ASKS_MAX`] stay around for a re-ack, and an OPEN card
/// is never evicted.
#[test]
fn answered_permissions_are_bounded_and_open_ones_are_kept() {
    let mut mapper = mapper();
    for n in 0..200 {
        let id = format!("tc-{n}");
        let mut out = MapOut::default();
        let request = RequestPermissionRequest::new(
            SessionId::new("acp-1"),
            ToolCallUpdate::new(
                ToolCallId::new(id.clone()),
                ToolCallUpdateFields::new().title("Write src/main.rs"),
            ),
            vec![PermissionOption::new(
                PermissionOptionId::new("allow"),
                "Yes",
                PermissionOptionKind::AllowOnce,
            )],
        );
        mapper.on_permission(&request, &mut out);
        let answer = wire::activity::RemoteAnswer {
            question_id: id,
            ask_id: None,
            keys: vec!["allow".to_string()],
            text: None,
        };
        let mut answered = MapOut::default();
        mapper.on_answer(&mapper.ask_key(&answer), &answer, &mut answered);
    }
    // One card left OPEN at the end.
    let mut out = MapOut::default();
    let request = RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(
            ToolCallId::new("tc-open"),
            ToolCallUpdateFields::new().title("Write src/main.rs"),
        ),
        vec![PermissionOption::new(
            PermissionOptionId::new("allow"),
            "Yes",
            PermissionOptionKind::AllowOnce,
        )],
    );
    mapper.on_permission(&request, &mut out);

    let answered = mapper
        .permissions
        .values()
        .filter(|ask| ask.answered)
        .count();
    assert!(answered <= ANSWERED_ASKS_MAX, "{answered} answered kept");
    assert_eq!(mapper.pending_asks(), 1);
    assert!(mapper.permissions.contains_key("tc-open"));
    assert!(mapper.questions.contains_key("tc-open"));
    // The oldest answered card is gone with its question registration.
    assert!(!mapper.permissions.contains_key("tc-0"));
    assert!(!mapper.questions.contains_key("tc-0"));
    // The newest answered ones still re-ack.
    assert!(mapper.permissions.contains_key("tc-199"));
}

/// EXP-1280: plan mode is Exponential's (`exponential_plan_propose`
/// posts the plan card), so a `SwitchMode` permission that still
/// arrives is a plain question: no `planMode`, no plan card.
#[test]
fn a_switch_mode_permission_is_a_plain_question() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let request = RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(
            ToolCallId::new("tc-plan"),
            ToolCallUpdateFields::new()
                .kind(ToolKind::SwitchMode)
                .title("Ready to code?")
                .content(vec![ToolCallContent::from(ContentBlock::Text(
                    TextContent::new("## Plan\n\n1. Do the thing"),
                ))]),
        ),
        vec![PermissionOption::new(
            PermissionOptionId::new("approve"),
            "Yes",
            PermissionOptionKind::AllowAlways,
        )],
    );
    mapper.on_permission(&request, &mut out);
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("the question serializes"),
        json!({
            "kind": "question",
            "text": "## Plan\n\n1. Do the thing",
            "options": [{"label": "Yes", "key": "approve"}],
            "header": "Ready to code?",
            "id": "tc-plan"
        })
    );
    assert!(matches!(
        out.replies.as_slice(),
        [Reply { card: Some(ReplyCard::Question { .. }), .. }]
    ));
}

#[test]
fn cancelling_dismisses_every_open_card() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let request = RequestPermissionRequest::new(
        SessionId::new("acp-1"),
        ToolCallUpdate::new(
            ToolCallId::new("tc-3"),
            ToolCallUpdateFields::new().title("Delete everything"),
        ),
        vec![PermissionOption::new(
            PermissionOptionId::new("allow"),
            "Yes",
            PermissionOptionKind::AllowOnce,
        )],
    );
    mapper.on_permission(&request, &mut out);
    let mut cancelled = MapOut::default();
    mapper.on_cancel(&mut cancelled);
    match &cancelled.wire[0] {
        ActivityEvent::QuestionResolved { id, dismissed, .. } => {
            assert_eq!(id.as_deref(), Some("tc-3"));
            assert_eq!(*dismissed, Some(true));
        }
        other => panic!("expected a dismissal, got {other:?}"),
    }
    assert_eq!(cancelled.needs_input, Some(false));
}

/// EXP-746: `session/cancel` asks the agent to stop, it does not stop it.
/// The turn signal only flips when the interrupted prompt actually
/// answers, or an `AfterTurn` kill (EXP-637) tears the run down while the
/// agent is still winding the turn up.
#[test]
fn a_cancel_stays_busy_until_the_cancelled_turn_answers() {
    let mut mapper = mapper();
    let mut cancelled = MapOut::default();
    mapper.on_cancel(&mut cancelled);
    assert_eq!(cancelled.idle, None, "the interrupt has not settled yet");

    let mut stopped = MapOut::default();
    mapper.on_stop(StopReason::Cancelled, &mut stopped);
    assert_eq!(stopped.idle, Some(true));
}

/// EXP-846: the subject out of one of our answers — through the MCP text
/// envelope, through a named wrapper, and `count` for a list. Nothing named
/// means NO preview at all.
#[test]
fn exp_tool_preview_reads_the_subject_out_of_the_answer() {
    // The MCP envelope: a text block whose text IS the JSON.
    let envelope = json!({
        "content": [{
            "type": "text",
            "text": "{\"issue\":{\"id\":\"i1\",\"identifier\":\"EXP-42\",\"title\":\"Fix it\",\"status\":\"in_progress\"}}"
        }]
    });
    let preview = exp_tool_preview(&envelope).expect("a preview");
    assert_eq!(preview.id.as_deref(), Some("i1"));
    assert_eq!(preview.identifier.as_deref(), Some("EXP-42"));
    assert_eq!(preview.title.as_deref(), Some("Fix it"));
    assert_eq!(preview.status.as_deref(), Some("in_progress"));
    assert_eq!(preview.count, None);

    // A PR answer: `prUrl` before `url`.
    let pr = json!({ "prUrl": "https://github.com/a/b/pull/7", "prNumber": 7 });
    assert_eq!(
        exp_tool_preview(&pr).and_then(|preview| preview.url),
        Some("https://github.com/a/b/pull/7".to_string())
    );

    // A list: the array's own length, and a stated total wins over it.
    assert_eq!(
        exp_tool_preview(&json!({ "issues": [{ "id": "a" }, { "id": "b" }] }))
            .and_then(|preview| preview.count),
        Some(2)
    );
    assert_eq!(
        exp_tool_preview(&json!({ "issues": [{ "id": "a" }], "total": 17 }))
            .and_then(|preview| preview.count),
        Some(17)
    );
    assert_eq!(
        exp_tool_preview(&json!([{ "id": "a" }, { "id": "b" }, { "id": "c" }]))
            .and_then(|preview| preview.count),
        Some(3)
    );

    // Nothing we can name: no preview rather than an empty one.
    assert!(exp_tool_preview(&json!({ "ok": true })).is_none());
    assert!(exp_tool_preview(&json!("not json at all")).is_none());
    assert!(exp_tool_preview(&Value::Null).is_none());
}

/// #FEED-231: a show call's preview names the card it posted or edited
/// (its answer's `messageId`, through the MCP envelope), so every
/// transcript anchors that very card after the call.
#[test]
fn a_show_answer_names_its_card() {
    let envelope = json!({
        "content": [{ "type": "text", "text": "{\"messageId\":\"m-1\",\"replaced\":true,\"uploads\":[]}" }]
    });
    assert_eq!(shown_card_id(&envelope).as_deref(), Some("m-1"));
    assert_eq!(shown_card_id(&json!({ "messageId": " " })), None);
    assert_eq!(shown_card_id(&json!({ "ok": true })), None);
    assert_eq!(SHOW_ROW, "show");
}

/// EXP-846: the cap is the producer's job — the relay drops a frame whose
/// preview is wider than the schema allows.
#[test]
fn a_preview_is_clamped_to_the_wire_cap() {
    let long = "x".repeat(wire::frames::TOOL_PREVIEW_TEXT_MAX + 50);
    let preview = exp_tool_preview(&json!({ "title": long, "id": "i1" }))
        .expect("a preview")
        .clamp();
    assert_eq!(
        preview.title.as_deref().map(str::chars).map(Iterator::count),
        Some(wire::frames::TOOL_PREVIEW_TEXT_MAX)
    );
    assert_eq!(preview.id.as_deref(), Some("i1"));
}

/// EXP-1279: codex titles the same tool `mcp.codemode.exec`; with no log
/// filed (an older code mode, a refused script) the source still rides.
#[test]
fn a_codex_codemode_exec_without_a_log_publishes_its_source() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-script-2"), "mcp.codemode.exec")
        .kind(ToolKind::Other)
        .raw_input(json!({ "script": "return 'EXP-1279-b'" }));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    assert!(out.wire.iter().any(|event| matches!(
        event,
        ActivityEvent::Tool { tool_kind: Some(WireToolKind::Script), .. }
    )));
    let mut out = MapOut::default();
    let settle = ToolCallUpdate::new(
        ToolCallId::new("tc-script-2"),
        ToolCallUpdateFields::new().status(ToolCallStatus::Failed),
    );
    mapper.on_update(&notify(SessionUpdate::ToolCallUpdate(settle)), &mut out);
    let script = out.wire.iter().find_map(|event| match event {
        ActivityEvent::ToolUpdate { script, .. } => Some(script.clone()),
        _ => None,
    });
    assert_eq!(
        script,
        Some(Some(wire::frames::ScriptLog {
            source: Some("return 'EXP-1279-b'".into()),
            ..Default::default()
        }))
    );
    // Every other tool's settle carries none.
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-plain"), "mcp__linear__exec")
        .kind(ToolKind::Other)
        .status(ToolCallStatus::Completed)
        .raw_input(json!({ "script": "x" }));
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    assert!(out.wire.iter().all(|event| !matches!(event, ActivityEvent::ToolUpdate { script: Some(_), .. })));
    assert!(out.wire.iter().all(|event| !matches!(
        event,
        ActivityEvent::Tool { tool_kind: Some(WireToolKind::Script), .. }
    )));
}

/// EXP-848: the turn slot's edges — one `started` when the host opens a
/// turn, one `ended` when it settles, nothing for a repeat, and the
/// session-start SEED publishes `ended` even though that is already the
/// default (a late joiner must READ the slot, not infer it).
#[test]
fn the_turn_slot_publishes_one_edge_per_transition() {
    let mut mapper = mapper();
    let turns = |out: &MapOut| -> Vec<wire::frames::TurnState> {
        out.wire
            .iter()
            .filter_map(|event| match event {
                ActivityEvent::Turn { state, .. } => Some(*state),
                _ => None,
            })
            .collect()
    };

    // The seed: forced, even though `ended` is the default.
    let mut seeded = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Ended, true, &mut seeded);
    assert_eq!(turns(&seeded), vec![wire::frames::TurnState::Ended]);
    // A non-seed repeat of the state in force says nothing.
    let mut repeat = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Ended, false, &mut repeat);
    assert!(turns(&repeat).is_empty(), "{:?}", repeat.wire);

    // A turn opens, then ends through `on_stop` — and the local feed gets
    // the same event the wire did (one slot, both sides).
    let mut started = MapOut::default();
    mapper.set_turn(wire::frames::TurnState::Started, false, &mut started);
    assert_eq!(turns(&started), vec![wire::frames::TurnState::Started]);
    assert_eq!(started.local.len(), 1);
    // EXP-1273: the host's prompt path flips the busy signal itself and
    // answers the computer-use Esc there; the mapper's `idle = Some(false)`
    // edge is the AGENT-opened turn's alone (`on_agent_turn`), so a
    // person-seeded start carries none.
    assert_eq!(started.idle, None, "the prompt turn rides no idle edge");
    let mut ended = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut ended);
    assert_eq!(turns(&ended), vec![wire::frames::TurnState::Ended]);
    assert_eq!(ended.idle, Some(true));
    // And a SECOND stop for the same idle run is silent.
    let mut again = MapOut::default();
    mapper.on_stop(StopReason::EndTurn, &mut again);
    assert!(turns(&again).is_empty(), "{:?}", again.wire);
}

#[test]
fn config_state_is_one_clamped_whole_snapshot_carrying_the_model_value() {
    // EXP-877: the snapshot carries modes AND the `model` option the
    // adapters publish — a VALUE with no `values`, because a switch is
    // the `/model <alias>` prompt, not a menu pick. NEW-2: the agent's
    // own commands are parsed and never published.
    use agent_client_protocol::v1::schema::{
        SessionConfigOptionCategory, SessionConfigSelectOption, SessionMode, SessionModeId,
    };
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let modes = SessionModeState::new(
        SessionModeId::new("plan"),
        vec![
            SessionMode::new(SessionModeId::new("plan"), "Plan"),
            SessionMode::new(SessionModeId::new("bypassPermissions"), "Build"),
        ],
    );
    let options = vec![SessionConfigOption::select(
        "model",
        "Model",
        "opus",
        Vec::<SessionConfigSelectOption>::new(),
    )
    .category(SessionConfigOptionCategory::Model)];
    let commands = vec![AvailableCommand::new("compact", "Compact the context")];
    mapper.on_session_state(Some(&modes), &options, &commands, &mut out);
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("config_state serializes"),
        json!({
            "kind": "config_state",
            "options": [{"id": "model", "label": "Model", "category": "model", "value": "opus"}],
            "currentMode": "plan",
            "modes": [
                {"id": "plan", "label": "Plan"},
                {"id": "bypassPermissions", "label": "Build"}
            ]
        })
    );

    // A `session/set_mode` answer carries modes alone — the model must
    // SURVIVE it (an empty list is not a clearing edge).
    let mut after_mode = MapOut::default();
    let building = SessionModeState::new(
        SessionModeId::new("bypassPermissions"),
        vec![
            SessionMode::new(SessionModeId::new("plan"), "Plan"),
            SessionMode::new(SessionModeId::new("bypassPermissions"), "Build"),
        ],
    );
    mapper.on_session_state(Some(&building), &[], &[], &mut after_mode);
    let json = serde_json::to_value(&after_mode.wire[0]).expect("config_state serializes");
    assert_eq!(json["options"][0]["value"], json!("opus"));
    assert_eq!(json["currentMode"], json!("bypassPermissions"));
}

/// EXP-877: the model moves mid-run (`/model`, a refusal fallback), the
/// adapter republishes its options, and THAT re-emit is how a viewer
/// learns. An unchanged republish is still deduped (EXP-758).
#[test]
fn a_config_option_update_republishes_the_model_once() {
    use agent_client_protocol::v1::schema::{
        ConfigOptionUpdate, SessionConfigSelectOption,
    };
    let option = |value: &str| {
        SessionConfigOption::select(
            "model",
            "Model",
            value.to_string(),
            Vec::<SessionConfigSelectOption>::new(),
        )
    };
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(
            vec![option("opus")],
        ))),
        &mut out,
    );
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("config_state serializes")["options"],
        json!([{"id": "model", "label": "Model", "value": "opus"}])
    );

    // The same options again say nothing.
    let mut again = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(
            vec![option("opus")],
        ))),
        &mut again,
    );
    assert!(again.wire.is_empty(), "{:?}", again.wire);

    // A real switch is one frame.
    let mut switched = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(
            vec![option("sonnet")],
        ))),
        &mut switched,
    );
    assert_eq!(switched.wire.len(), 1);
    assert_eq!(
        serde_json::to_value(&switched.wire[0]).expect("config_state serializes")["options"]
            [0]["value"],
        json!("sonnet")
    );
}

#[test]
fn usage_carries_only_a_dollar_cost() {
    use agent_client_protocol::v1::schema::{Cost, UsageUpdate};
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::UsageUpdate(
            UsageUpdate::new(124_000, 200_000).cost(Cost::new(1.24, "USD")),
        )),
        &mut out,
    );
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("usage serializes"),
        json!({"kind": "usage", "contextUsed": 124_000, "contextSize": 200_000, "costUsd": 1.24})
    );
}

/// EXP-927: the agent's task list rides the wire as the `task_list` slot,
/// whole and in order, and an unchanged list is not restated.
#[test]
fn a_plan_update_publishes_the_task_list_slot_once() {
    use agent_client_protocol::v1::schema::{
        Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus,
    };
    let plan = || {
        SessionUpdate::Plan(Plan::new(vec![
            PlanEntry::new("Read the issue", PlanEntryPriority::Medium, PlanEntryStatus::Completed),
            PlanEntry::new(
                "Running the tests with expu_supersecretkey",
                PlanEntryPriority::Medium,
                PlanEntryStatus::InProgress,
            ),
            PlanEntry::new("  ", PlanEntryPriority::Medium, PlanEntryStatus::Pending),
            PlanEntry::new("Open the PR", PlanEntryPriority::Medium, PlanEntryStatus::Pending),
        ]))
    };
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(&notify(plan()), &mut out);
    assert_eq!(out.wire.len(), 1);
    let wire = serde_json::to_value(&out.wire[0]).expect("task_list serializes");
    assert_eq!(wire["kind"], "task_list");
    assert_eq!(
        wire["entries"][0],
        json!({"content": "Read the issue", "status": "completed"})
    );
    assert_eq!(wire["entries"][1]["status"], "in_progress");
    assert!(!wire["entries"][1]["content"].as_str().unwrap().contains("expu_"));
    // The blank entry is dropped, the order kept.
    assert_eq!(wire["entries"][2], json!({"content": "Open the PR", "status": "pending"}));
    assert_eq!(wire["entries"].as_array().unwrap().len(), 3);

    let mut again = MapOut::default();
    mapper.on_update(&notify(plan()), &mut again);
    assert!(again.wire.is_empty(), "an identical list is not republished");
    assert!(matches!(again.local[0], LocalFeedEvent::Plan { .. }));
}

/// EXP-927 (release review R2): an EMPTY plan is a clearing edge — the
/// slot goes out as `entries: []` so a stale list unsticks on every
/// client — and a session (re)start forgets the dedupe, so the first list
/// of the new run is always restated.
#[test]
fn an_empty_plan_clears_the_slot_and_a_session_start_resets_the_dedupe() {
    use agent_client_protocol::v1::schema::{
        Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus, SessionMode, SessionModeId,
    };
    let plan = || {
        SessionUpdate::Plan(Plan::new(vec![PlanEntry::new(
            "Read the issue",
            PlanEntryPriority::Medium,
            PlanEntryStatus::Pending,
        )]))
    };
    let kinds = |out: &MapOut| -> Vec<String> {
        out.wire
            .iter()
            .map(|event| {
                serde_json::to_value(event).unwrap()["kind"].as_str().unwrap().to_string()
            })
            .collect()
    };
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(&notify(plan()), &mut out);
    assert_eq!(kinds(&out), vec!["task_list"]);

    // The clear: an empty list is published once, whole, as empty.
    let mut cleared = MapOut::default();
    mapper.on_update(&notify(SessionUpdate::Plan(Plan::new(Vec::new()))), &mut cleared);
    assert_eq!(kinds(&cleared), vec!["task_list"]);
    let wire = serde_json::to_value(&cleared.wire[0]).expect("task_list serializes");
    assert_eq!(wire["entries"], json!([]));
    assert!(
        matches!(&cleared.local[0], LocalFeedEvent::Plan { entries } if entries.is_empty()),
        "the local lane sees the empty plan too"
    );
    let mut again = MapOut::default();
    mapper.on_update(&notify(SessionUpdate::Plan(Plan::new(Vec::new()))), &mut again);
    assert!(again.wire.is_empty(), "an identical (empty) list is not republished");

    // The session (re)starts: the dedupe forgets, the same list goes out again.
    mapper.on_update(&notify(plan()), &mut MapOut::default());
    let mut deduped = MapOut::default();
    mapper.on_update(&notify(plan()), &mut deduped);
    assert!(deduped.wire.is_empty());
    let modes = SessionModeState::new(
        SessionModeId::new("bypassPermissions"),
        vec![SessionMode::new(SessionModeId::new("bypassPermissions"), "Build")],
    );
    mapper.on_session_state(Some(&modes), &[], &[], &mut MapOut::default());
    let mut restated = MapOut::default();
    mapper.on_update(&notify(plan()), &mut restated);
    assert_eq!(kinds(&restated), vec!["task_list"], "restated after the (re)start");
}

#[test]
fn a_subagent_edge_rides_the_notification_meta() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let edge = SubagentEdge {
        id: "task-1".to_string(),
        agent_type: "explore".to_string(),
        status: SubagentEdgeStatus::Started,
        detail: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
        failed: false,
    };
    let notification = notify(SessionUpdate::AgentMessageChunk(chunk("", None)))
        .meta(edge.to_meta().clone());
    mapper.on_update(&notification, &mut out);
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("subagent serializes"),
        json!({"kind": "subagent", "id": "task-1", "agentType": "explore", "status": "started"})
    );
}

/// EXP-748: the journal drops a subagent's tool rows before anything of
/// the main transcript, so the completed edge has to carry the total the
/// caption falls back on.
#[test]
fn a_completed_subagent_edge_carries_its_tool_call_count() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let start = SubagentEdge {
        id: "task-1".to_string(),
        agent_type: "explore".to_string(),
        status: SubagentEdgeStatus::Started,
        detail: None,
        tool_calls: None,
        title: None,
        workflow_id: None,
        failed: false,
    };
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("", None))).meta(start.to_meta()),
        &mut out,
    );

    let mut owned = serde_json::Map::new();
    owned.insert(
        SUBAGENT_ID_META_KEY.to_string(),
        json!("task-1"),
    );
    for i in 0..3 {
        let call = ToolCall::new(ToolCallId::new(format!("tc-{i}")), "Read file.rs")
            .kind(ToolKind::Read);
        mapper.on_update(
            &notify(SessionUpdate::ToolCall(call)).meta(owned.clone()),
            &mut out,
        );
    }
    // A call of the MAIN line is never attributed to the subagent.
    mapper.on_update(
        &notify(SessionUpdate::ToolCall(
            ToolCall::new(ToolCallId::new("tc-main"), "Read main.rs").kind(ToolKind::Read),
        )),
        &mut out,
    );

    let mut out = MapOut::default();
    mapper.on_subagent(
        &SubagentEdge {
            status: SubagentEdgeStatus::Completed,
            ..start
        },
        &mut out,
    );
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("subagent serializes"),
        json!({
            "kind": "subagent",
            "id": "task-1",
            "agentType": "explore",
            "status": "completed",
            "toolCalls": 3
        })
    );

    // A subagent that ran no tools keeps the key off the wire entirely.
    let mut out = MapOut::default();
    mapper.on_subagent(
        &SubagentEdge {
            id: "task-2".to_string(),
            agent_type: "plan".to_string(),
            status: SubagentEdgeStatus::Completed,
            detail: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
            failed: false,
        },
        &mut out,
    );
    assert_eq!(
        serde_json::to_value(&out.wire[0]).expect("subagent serializes"),
        json!({"kind": "subagent", "id": "task-2", "agentType": "plan", "status": "completed"})
    );
}

/// EXP-772: two flushes of ONE message carry the SAME `messageId`, so a
/// client merges them back into one row.
#[test]
fn every_flush_of_one_message_carries_the_same_message_id() {
    let mut mapper = mapper();
    let mut first = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("Looking", Some("msg-1")))),
        &mut first,
    );
    // A turn end flushes the first half.
    mapper.on_stop(StopReason::EndTurn, &mut first);
    let mut second = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk(" at it.", Some("msg-1")))),
        &mut second,
    );
    mapper.on_stop(StopReason::EndTurn, &mut second);
    let ids: Vec<Option<String>> = first
        .wire
        .iter()
        .chain(second.wire.iter())
        .filter_map(|event| match event {
            ActivityEvent::Narration { message_id, .. } => Some(message_id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, vec![Some("msg-1".to_string()), Some("msg-1".to_string())]);
    // An id-less agent still publishes, without the merge key.
    let mut plain = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("done", None))),
        &mut plain,
    );
    mapper.on_stop(StopReason::EndTurn, &mut plain);
    assert!(matches!(
        &plain.wire[0],
        ActivityEvent::Narration { message_id: None, .. }
    ));
}

/// EXP-1324: a thought is a `thought` lifecycle on the wire — `started`
/// on its first chunk, `ended` with a duration when the answer begins —
/// and NEVER its text. The local item carries the text under the same id,
/// so the desktop's own Reasoning line opens to it.
#[test]
fn a_thought_is_its_edges_on_the_wire_and_its_text_stays_local() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentThoughtChunk(chunk("Weighing ", Some("msg-1")))),
        &mut out,
    );
    mapper.on_update(
        &notify(SessionUpdate::AgentThoughtChunk(chunk("it up", Some("msg-1")))),
        &mut out,
    );
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("Here is the fix.", Some("msg-1")))),
        &mut out,
    );
    mapper.on_stop(StopReason::EndTurn, &mut out);
    let id = thought_message_id("msg-1");
    let thoughts: Vec<&ActivityEvent> = out
        .wire
        .iter()
        .filter(|event| matches!(event, ActivityEvent::Thought { .. }))
        .collect();
    assert_eq!(thoughts.len(), 2, "{:?}", out.wire);
    assert!(matches!(
        thoughts[0],
        ActivityEvent::Thought { id: got, state: wire::frames::ThoughtState::Started, duration_ms: None, .. }
            if *got == id
    ));
    assert!(matches!(
        thoughts[1],
        ActivityEvent::Thought { id: got, state: wire::frames::ThoughtState::Ended, duration_ms: Some(_), .. }
            if *got == id
    ));
    // No thought text rides the wire: the one narration is the answer.
    let narration: Vec<&str> = out
        .wire
        .iter()
        .filter_map(|event| match event {
            ActivityEvent::Narration { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(narration, vec!["Here is the fix."]);
    assert!(!serde_json::to_string(&out.wire).unwrap().contains("Weighing"));
    // The local item carries the text under the wire's id.
    assert!(out.local.iter().any(|event| matches!(
        event,
        LocalFeedEvent::Thought { message_id, text }
            if message_id.as_deref() == Some(id.as_str()) && text == "Weighing it up"
    )));
    // A long id still fits the relay's id cap after the suffix.
    assert!(thought_message_id(&"m".repeat(ID_MAX * 2)).len() <= ID_MAX);
}

/// EXP-1324: a subagent's thought closes in ITS lane only, and a turn end
/// closes every open one.
#[test]
fn thoughts_close_per_lane_and_at_the_turn_end() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentThoughtChunk(chunk("Main lane", Some("m-1")))),
        &mut out,
    );
    let mut sub = notify(SessionUpdate::AgentMessageChunk(chunk("sub says", Some("s-1"))));
    let mut meta = serde_json::Map::new();
    meta.insert(SUBAGENT_ID_META_KEY.to_string(), serde_json::json!("task-1"));
    sub.meta = Some(meta);
    mapper.on_update(&sub, &mut out);
    let ended = |out: &MapOut| {
        out.wire
            .iter()
            .filter(|event| {
                matches!(event, ActivityEvent::Thought { state: wire::frames::ThoughtState::Ended, .. })
            })
            .count()
    };
    assert_eq!(ended(&out), 0, "a subagent's prose must not close the main thought");
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert_eq!(ended(&out), 1);
}

/// EXP-1324: every listed background task carries the engine's first
/// sight of it, kept across re-listings.
#[test]
fn background_tasks_carry_their_first_sight() {
    let mut mapper = mapper();
    let task = |id: &str, description: &str| serde_json::json!({ "id": id, "kind": "shell", "description": description });
    let mut out = MapOut::default();
    mapper.emit_background_tasks(serde_json::json!([task("b1", "one")]), &mut out);
    let first = match out.wire.last() {
        Some(ActivityEvent::BackgroundTasks { tasks, .. }) => tasks[0].started_at,
        other => panic!("{other:?}"),
    };
    assert!(first.is_some());
    let mut out = MapOut::default();
    mapper.emit_background_tasks(
        serde_json::json!([task("b1", "one"), task("b2", "two")]),
        &mut out,
    );
    match out.wire.last() {
        Some(ActivityEvent::BackgroundTasks { tasks, .. }) => {
            assert_eq!(tasks[0].started_at, first);
            assert!(tasks[1].started_at.is_some());
        }
        other => panic!("{other:?}"),
    }
}

/// codex streams a tool call's output PAST its completed status: the
/// settled row is kept, so the trailing content-only update still knows
/// the card's title and kind (an `Execute` card's output is dropped
/// outright when the kind is lost).
#[test]
fn a_settled_tool_calls_trailing_output_still_lands_on_its_card() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let call = ToolCall::new(ToolCallId::new("tc-out"), "ls -la").kind(ToolKind::Execute);
    mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut out);
    let settled = ToolCallUpdate::new(
        ToolCallId::new("tc-out"),
        ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
    );
    mapper.on_update(&notify(SessionUpdate::ToolCallUpdate(settled)), &mut MapOut::default());

    let trailing_update = ToolCallUpdate::new(
        ToolCallId::new("tc-out"),
        ToolCallUpdateFields::new().content(vec![ToolCallContent::from(ContentBlock::Text(
            TextContent::new("total 8"),
        ))]),
    );
    let mut trailing = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::ToolCallUpdate(trailing_update)),
        &mut trailing,
    );
    assert!(
        trailing.local.iter().any(|event| matches!(
            event,
            LocalFeedEvent::Output { tool_call_id, chunk, .. }
                if tool_call_id == "tc-out" && chunk == "total 8"
        )),
        "{:?}",
        trailing.local
    );
    assert!(
        trailing.local.iter().any(|event| matches!(
            event,
            LocalFeedEvent::ToolCall { title, .. } if title == "ls -la"
        )),
        "{:?}",
        trailing.local
    );
}

/// The retained rows are bounded, and an id the agent REUSES for a new
/// call is never evicted by the settle of the old one.
#[test]
fn settled_tool_rows_are_bounded_and_a_reused_id_is_kept() {
    fn start(mapper: &mut Mapper, id: &str) {
        let call = ToolCall::new(ToolCallId::new(id.to_string()), "ls -la").kind(ToolKind::Execute);
        mapper.on_update(&notify(SessionUpdate::ToolCall(call)), &mut MapOut::default());
    }
    fn settle(mapper: &mut Mapper, id: &str) {
        let update = ToolCallUpdate::new(
            ToolCallId::new(id.to_string()),
            ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
        );
        mapper.on_update(&notify(SessionUpdate::ToolCallUpdate(update)), &mut MapOut::default());
    }

    let mut mapper = mapper();
    // Settled once, then live again under the same id.
    start(&mut mapper, "tc-reused");
    settle(&mut mapper, "tc-reused");
    start(&mut mapper, "tc-reused");

    for n in 0..SETTLED_TOOLS_MAX + 8 {
        let id = format!("tc-{n}");
        start(&mut mapper, &id);
        settle(&mut mapper, &id);
    }
    // The oldest settled rows are gone, the newest are kept.
    assert!(!mapper.tools.contains_key("tc-0"));
    assert!(mapper.tools.contains_key(&format!("tc-{}", SETTLED_TOOLS_MAX + 7)));
    assert!(mapper.settled_tools.len() <= SETTLED_TOOLS_MAX);
    // The reused id belongs to the LIVE call, which no eviction touches.
    assert!(mapper.tools.contains_key("tc-reused"));
}

/// EXP-766 eviction is keyed on the ask id, and an agent may reuse one
/// for a NEW card: popping it must not delete an ask that is still open.
#[test]
fn a_reused_ask_id_survives_the_answered_ask_eviction() {
    fn ask(mapper: &mut Mapper, id: &str) {
        let request = RequestPermissionRequest::new(
            SessionId::new("acp-1"),
            ToolCallUpdate::new(
                ToolCallId::new(id.to_string()),
                ToolCallUpdateFields::new().title("Write src/main.rs"),
            ),
            vec![PermissionOption::new(
                PermissionOptionId::new("allow"),
                "Yes",
                PermissionOptionKind::AllowOnce,
            )],
        );
        mapper.on_permission(&request, &mut MapOut::default());
    }
    fn answer(id: &str) -> wire::activity::RemoteAnswer {
        wire::activity::RemoteAnswer {
            question_id: id.to_string(),
            ask_id: None,
            keys: vec!["allow".to_string()],
            text: None,
        }
    }

    let mut mapper = mapper();
    ask(&mut mapper, "tc-reused");
    let answered = answer("tc-reused");
    mapper.on_answer(&mapper.ask_key(&answered), &answered, &mut MapOut::default());
    // The same id, a NEW open card.
    ask(&mut mapper, "tc-reused");
    // Enough answers to pop the retired entry that named it.
    for n in 0..ANSWERED_ASKS_MAX {
        let id = format!("tc-{n}");
        ask(&mut mapper, &id);
        let answered = answer(&id);
        mapper.on_answer(&mapper.ask_key(&answered), &answered, &mut MapOut::default());
    }
    assert!(mapper.permissions.contains_key("tc-reused"));
    assert!(mapper.questions.contains_key("tc-reused"));
    assert_eq!(mapper.pending_asks(), 1);
    // Still answerable, not a dropped card.
    let answered = answer("tc-reused");
    let mut out = MapOut::default();
    assert_eq!(
        mapper.on_answer(&mapper.ask_key(&answered), &answered, &mut out),
        AnswerDecision::Permission {
            option_id: "allow".to_string()
        }
    );
}

/// EXP-773: prose and turns inside a subagent are scoped to it, and the
/// subagent's FIRST user turn (its starting prompt) is dropped.
#[test]
fn subagent_prose_is_scoped_and_its_first_prompt_is_dropped() {
    let mut mapper = mapper();
    let mut meta = serde_json::Map::new();
    meta.insert(SUBAGENT_ID_META_KEY.to_string(), json!("task-1"));

    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::UserMessageChunk(chunk("Explore the repo", Some("u-1"))))
            .meta(meta.clone()),
        &mut out,
    );
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(
        !out.wire.iter().any(|event| matches!(event, ActivityEvent::UserMessage { .. })),
        "the starting prompt is the Task card's own title: {:?}",
        out.wire
    );

    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("Found it.", Some("m-1"))))
            .meta(meta.clone()),
        &mut out,
    );
    mapper.on_update(
        &notify(SessionUpdate::UserMessageChunk(chunk("keep going", Some("u-2"))))
            .meta(meta.clone()),
        &mut out,
    );
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(
        matches!(
            &out.wire[0],
            ActivityEvent::Narration { subagent_id: Some(id), .. } if id == "task-1"
        ),
        "{:?}",
        out.wire
    );
    assert!(
        matches!(
            &out.wire[1],
            ActivityEvent::UserMessage { subagent_id: Some(id), .. } if id == "task-1"
        ),
        "{:?}",
        out.wire
    );

    // The main line stays unscoped.
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("Back on the main thread.", Some("m-2")))),
        &mut out,
    );
    mapper.on_stop(StopReason::EndTurn, &mut out);
    assert!(matches!(
        &out.wire[0],
        ActivityEvent::Narration { subagent_id: None, .. }
    ));
}

#[test]
fn narration_truncates_at_the_relay_cap() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    let long = "x".repeat(NARRATION_MAX + 1024);
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk(&long, None))),
        &mut out,
    );
    mapper.on_stop(StopReason::EndTurn, &mut out);
    match &out.wire[0] {
        ActivityEvent::Narration { text, .. } => {
            assert!(text.len() <= NARRATION_MAX, "{} bytes", text.len())
        }
        other => panic!("expected a narration, got {other:?}"),
    }
}

/// EXP-784: the hook lane A calls — cleaned, deduped, and an empty/`ok`
/// status is the one CLEAR frame.
#[test]
fn emit_rate_limit_dedupes_and_clears_on_ok() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.emit_rate_limit(
        " allowed_warning ",
        Some(1_700_000_000_000),
        Some("  80% of 5h used by expu_supersecretkey  "),
        None,
        &mut out,
    );
    mapper.emit_rate_limit("allowed_warning", Some(1_700_000_000_000), Some("80% of 5h used by expu_supersecretkey"), None, &mut out);
    assert_eq!(out.wire.len(), 1, "an identical re-emit says nothing");
    let first = serde_json::to_value(&out.wire[0]).unwrap();
    assert_eq!(first["kind"], "rate_limit");
    assert_eq!(first["status"], "allowed_warning");
    assert_eq!(first["resetsAt"], 1_700_000_000_000i64);
    let message = first["message"].as_str().unwrap();
    assert!(!message.contains("expu_"), "{message}");
    assert!(message.starts_with("80% of 5h used by"), "{message}");

    mapper.emit_rate_limit("rejected", Some(-5), Some("   "), None, &mut out);
    let second = serde_json::to_value(&out.wire[1]).unwrap();
    assert_eq!(second, json!({"kind": "rate_limit", "status": "rejected"}));

    mapper.emit_rate_limit("ok", Some(1), Some("fine"), None, &mut out);
    mapper.emit_rate_limit("", None, None, None, &mut out);
    assert_eq!(out.wire.len(), 3);
    assert_eq!(
        serde_json::to_value(&out.wire[2]).unwrap(),
        json!({"kind": "rate_limit", "status": ""}),
        "ok and empty are the same clear, sent once"
    );
    // The local feed saw the same three (the emit twin rule).
    let local = out
        .local
        .iter()
        .filter(|event| {
            matches!(
                event,
                LocalFeedEvent::Activity { event: ActivityEvent::RateLimit { .. }, .. }
            )
        })
        .count();
    assert_eq!(local, 3);
}

/// An API failure is a transcript ROW after the prose before it: never
/// the rate-limit slot, never `blocked`, never deduped; a subagent's
/// carries its lane.
#[test]
fn an_api_error_is_an_inline_row_and_never_walls() {
    use agent_client_protocol::v1::schema::SessionInfoUpdate;
    let carrier = |subagent: Option<&str>| {
        let mut note = notify(SessionUpdate::SessionInfoUpdate(SessionInfoUpdate::new()));
        let mut meta = serde_json::Map::new();
        meta.insert(
            API_ERROR_META_KEY.to_string(),
            json!({ "message": "  API Error: No response from API  ", "errorType": "server_error" }),
        );
        if let Some(id) = subagent {
            meta.insert(SUBAGENT_ID_META_KEY.to_string(), json!(id));
        }
        note.meta = Some(meta);
        note
    };
    let mut mapper = mapper();
    let mut out = MapOut::default();
    mapper.on_update(
        &notify(SessionUpdate::AgentMessageChunk(chunk("Looking at the tests.", Some("m1")))),
        &mut out,
    );
    mapper.on_update(&carrier(None), &mut out);
    mapper.on_update(&carrier(None), &mut out);
    mapper.on_update(&carrier(Some("task-1")), &mut out);

    let kinds: Vec<String> = out
        .wire
        .iter()
        .map(|event| serde_json::to_value(event).unwrap()["kind"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kinds, ["narration", "api_error", "api_error", "api_error"], "{:?}", out.wire);
    assert_eq!(out.blocked, None, "an API error never walls the run");
    assert!(!out.wire.iter().any(|event| matches!(event, ActivityEvent::RateLimit { .. })));

    let first = serde_json::to_value(&out.wire[1]).unwrap();
    assert_eq!(
        first,
        json!({ "kind": "api_error", "message": "API Error: No response from API", "errorType": "server_error" })
    );
    assert_eq!(out.wire[1], out.wire[2], "two identical failures are two rows");
    let scoped = serde_json::to_value(&out.wire[3]).unwrap();
    assert_eq!(scoped["subagentId"], "task-1");
}

/// FEED-35/37: the row's `blocked` follows the WALL rule, not the slot.
/// Claude's per-turn `allowed_warning` keeps the slot (the viewer's
/// usage hint) but never walls the row; `rejected` does, naming the
/// window the producer paired with the reset (FEED-34) — and the next
/// non-wall report lifts it.
#[test]
fn blocked_is_set_only_by_a_wall_and_names_its_window() {
    let mut mapper = mapper();
    let mut out = MapOut::default();
    // 2026-09-16T09:00:00Z — the weekly reset FEED-34 measured.
    let weekly_reset = 1_789_549_200_000i64;

    mapper.emit_rate_limit("allowed_warning", Some(weekly_reset), None, Some("weekly"), &mut out);
    assert_eq!(out.blocked, Some(None), "a warning is not a wall");
    assert_eq!(out.wire.len(), 1, "the slot still shows the warning");

    mapper.emit_rate_limit("rejected", Some(weekly_reset), None, Some("weekly"), &mut out);
    let wall = out.blocked.clone().flatten().expect("a rejection walls the row");
    assert_eq!(wall.kind, "rate_limit");
    assert_eq!(wall.window, "weekly", "the window the reset belongs to");
    assert_eq!(wall.resets_at.as_deref(), Some("2026-09-16T09:00:00.000Z"));

    // The five-hour frame: `session` + ITS reset.
    mapper.emit_rate_limit("rejected", Some(1_788_703_200_000), None, Some("session"), &mut out);
    let wall = out.blocked.clone().flatten().unwrap();
    assert_eq!(wall.window, "session");
    assert_eq!(wall.resets_at.as_deref(), Some("2026-09-06T14:00:00.000Z"));

    // A producer that names no window falls back to the 5h credit wall.
    mapper.emit_rate_limit("rejected", None, Some("You've hit your limit"), None, &mut out);
    let wall = out.blocked.clone().flatten().unwrap();
    assert_eq!(wall.window, "session");
    assert_eq!(wall.resets_at, None);

    // A notice on a warning status is still a wall (the agent wrote it).
    mapper.emit_rate_limit("allowed_warning", None, Some("You've hit your weekly limit"), Some("weekly"), &mut out);
    assert_eq!(out.blocked.clone().flatten().map(|wall| wall.window), Some("weekly".to_string()));

    // The warning after the wall lifts the row; the clear does too.
    mapper.emit_rate_limit("allowed_warning", Some(weekly_reset), None, Some("weekly"), &mut out);
    assert_eq!(out.blocked, Some(None), "a warning after a wall lifts it");
    mapper.emit_rate_limit("ok", None, None, None, &mut out);
    assert_eq!(out.blocked, Some(None));
}
