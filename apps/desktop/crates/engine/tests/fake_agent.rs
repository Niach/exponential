//! EXP-746 — the engine core against a scripted ACP agent.
//!
//! `FakeAgent` is a real `ConnectTo<Client>` over the SDK's own in-process
//! channel, so these tests drive the REAL `host.rs` + `session.rs` +
//! `lifecycle.rs` — the same code path a claude/codex adapter takes,
//! minus the child process. What it guards:
//!
//! - a turn's updates reach the relay sink AND the local feed;
//! - a permission becomes an answerable card keyed on the tool-call id, and
//!   answering it resolves the ACP request;
//! - **a cancel during a live turn reaches the adapter** — the regression
//!   test for the dispatch-loop deadlock (a handler that forgot to spawn
//!   hangs here and nowhere else);
//! - `set_config`/`set_mode` re-emit `config_state`, which IS the
//!   confirmation (D4);
//! - the child going away ends the run exactly once, with `exit:<code>`;
//! - an error response does not tear the connection down;
//! - EXP-1991: a `terminal/create` (the client advertises no terminals)
//!   is refused and runs nothing;
//! - `start` never touches the launch hold the host took (EXP-478);
//! - EXP-1292: a delivered `messages` row is consumed the moment the agent
//!   has it, a turn's last message and the cards reach the Conversation in
//!   order, and a card answered there resolves the agent's ask.
//!
//! No network: `publish: false` with a recording sink in its place, and a
//! recording Conversation in place of `sessions.reply`/`sessions.consume`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    AvailableCommand, AvailableCommandsUpdate, CompactionId, CompactionStatus, CompactionUpdate,
    ContentBlock, ContentChunk, CreateElicitationRequest, CreateTerminalRequest, ElicitationAction, ElicitationContentValue,
    ElicitationFormMode, ElicitationPropertySchema, ElicitationSchema, ElicitationSessionScope,
    InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse,
    NewSessionRequest, NewSessionResponse, PermissionOption, PermissionOptionId,
    PermissionOptionKind, PromptRequest, PromptResponse, ReadTextFileRequest,
    RequestPermissionOutcome, RequestPermissionRequest,
    SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOption, SessionId,
    SessionInfoUpdate,
    SessionMode, SessionModeId, SessionModeState, SessionNotification, SessionUpdate,
    SetSessionConfigOptionRequest, SetSessionConfigOptionResponse, SetSessionModeRequest,
    SetSessionModeResponse, StopReason, StringPropertySchema,
    TextContent, ToolCall, ToolCallId, ToolKind, UsageUpdate,
};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::{
    on_receive_notification, on_receive_request, Agent, Client, ConnectTo, Error,
};
use engine::{
    ChildExitLink, EngineExit, EngineHost, EngineParts, EngineSession, EngineStart, EventSink,
    KillFeed, LocalFeedEvent, RecordingSink,
};

const BUDGET: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------------------
// The scripted agent
// ---------------------------------------------------------------------------

/// What the fake did, readable from the test thread.
#[derive(Default)]
struct FakeState {
    prompts: Mutex<Vec<String>>,
    /// The prompts the fake has ANSWERED, in the order it answered them.
    answered: Mutex<Vec<String>>,
    /// Lets the test end the turn that waits on it.
    released: AtomicBool,
    /// EXP-873: lets the test end the compaction the "compact" turn holds open.
    fold_released: AtomicBool,
    /// EXP-873: while set, the fake does NOT replay a prompt's text on
    /// receipt — the replay waits until the gate clears, the way claude
    /// takes a mid-turn message in at its next tool boundary. Clear (the
    /// default) = replay at once.
    replay_gate: AtomicBool,
    /// The permission option the client picked.
    chosen: Mutex<Option<String>>,
    /// The form field the client sent back for the elicitation.
    elicited: Mutex<Option<String>>,
    /// The cancel notification arrived (the deadlock guard).
    cancelled: AtomicBool,
    /// The client answered `fs/read_text_file` with an error.
    read_failed: AtomicBool,
    config_set: Mutex<Option<(String, String)>>,
    mode_set: Mutex<Option<String>>,
    /// EXP-1991: what the client answered `terminal/create` with: `Some(true)`
    /// = an error (it runs no terminals).
    terminal_refused: Mutex<Option<bool>>,
    /// FEED-153: how many `fail-*` prompts the fake has refused so far.
    failures: AtomicUsize,
}

struct FakeAgent {
    state: Arc<FakeState>,
    child_exit: ChildExitLink,
    quit: (flume::Sender<()>, flume::Receiver<()>),
    cancel: (flume::Sender<()>, flume::Receiver<()>),
}

impl FakeAgent {
    fn new(state: Arc<FakeState>, child_exit: ChildExitLink) -> FakeAgent {
        FakeAgent {
            state,
            child_exit,
            quit: flume::unbounded(),
            cancel: flume::unbounded(),
        }
    }
}

fn modes() -> SessionModeState {
    SessionModeState::new(
        SessionModeId::new("default"),
        vec![
            SessionMode::new(SessionModeId::new("default"), "Default"),
            SessionMode::new(SessionModeId::new("plan"), "Plan"),
        ],
    )
}

fn config_options(current: &str) -> Vec<SessionConfigOption> {
    vec![SessionConfigOption::select(
        "model",
        "Model",
        current.to_string(),
        vec![
            SessionConfigSelectOption::new("opus", "Opus"),
            SessionConfigSelectOption::new("sonnet", "Sonnet"),
        ],
    )
    .category(SessionConfigOptionCategory::Model)]
}

impl ConnectTo<Client> for FakeAgent {
    fn connect_to(
        self,
        client: impl ConnectTo<Agent>,
    ) -> impl std::future::Future<Output = Result<(), Error>> + Send {
        async move {
            let FakeAgent {
                state,
                child_exit,
                quit,
                cancel,
            } = self;
            let (quit_tx, quit_rx) = quit;
            let (cancel_tx, cancel_rx) = cancel;
            let prompt_state = state.clone();
            let cancel_state = state.clone();
            let config_state = state.clone();
            let mode_state = state.clone();

            Agent
                .v1()
                .name("fake-agent")
                .on_receive_request(
                    async move |_request: InitializeRequest, responder, _cx| {
                        responder.respond(InitializeResponse::new(ProtocolVersion::V1))
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |_request: NewSessionRequest, responder, _cx| {
                        responder.respond(
                            NewSessionResponse::new(SessionId::new("fake-session"))
                                .modes(modes())
                                .config_options(config_options("opus"))
                                .meta(native_id_meta("agent-native-1")),
                        )
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |_request: LoadSessionRequest, responder, _cx| {
                        responder.respond(LoadSessionResponse::new().modes(modes()))
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: SetSessionConfigOptionRequest, responder, _cx| {
                        let value = request
                            .value
                            .as_value_id()
                            .map(|id| id.0.to_string())
                            .unwrap_or_default();
                        *config_state
                            .config_set
                            .lock()
                            .expect("the config slot is not poisoned") =
                            Some((request.config_id.0.to_string(), value.clone()));
                        responder.respond(SetSessionConfigOptionResponse::new(config_options(
                            &value,
                        )))
                    },
                    on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: SetSessionModeRequest, responder, _cx| {
                        *mode_state.mode_set.lock().expect("the mode slot is not poisoned") =
                            Some(request.mode_id.0.to_string());
                        responder.respond(SetSessionModeResponse::new())
                    },
                    on_receive_request!(),
                )
                .on_receive_notification(
                    async move |_notification: agent_client_protocol::v1::schema::CancelNotification,
                                _cx| {
                        cancel_state.cancelled.store(true, Ordering::SeqCst);
                        let _ = cancel_tx.send(());
                        Ok(())
                    },
                    on_receive_notification!(),
                )
                .on_receive_request(
                    async move |request: PromptRequest, responder, cx| {
                        let text = prompt_text(&request);
                        prompt_state
                            .prompts
                            .lock()
                            .expect("the prompt log is not poisoned")
                            .push(text.clone());
                        // FEED-153: `fail-once` refuses its FIRST send
                        // (an adapter erroring on a prompt it never ran),
                        // `fail-always` every one.
                        if text == "fail-always"
                            || (text == "fail-once" && prompt_state.failures.load(Ordering::SeqCst) == 0)
                        {
                            prompt_state.failures.fetch_add(1, Ordering::SeqCst);
                            let _ = responder.respond_with_error(
                                Error::internal_error().data(serde_json::Value::String("overloaded".to_string())),
                            );
                            return Ok(());
                        }
                        // EXP-873: claude replays every user message the
                        // moment it takes it in (`--replay-user-messages`);
                        // so does the fake — at once, or once the test's gate
                        // clears. "silent" is a message the agent folded in
                        // WITHOUT echoing it.
                        if text != "silent" {
                            let replay_cx = cx.clone();
                            let replay_state = prompt_state.clone();
                            let replay_session = request.session_id.clone();
                            let replay_text = text.clone();
                            cx.spawn(async move {
                                let deadline = Instant::now() + BUDGET;
                                while Instant::now() < deadline
                                    && replay_state.replay_gate.load(Ordering::SeqCst)
                                {
                                    tokio::time::sleep(Duration::from_millis(10)).await;
                                }
                                if !replay_state.replay_gate.load(Ordering::SeqCst) {
                                    let _ = replay_cx.send_notification(SessionNotification::new(
                                        replay_session,
                                        SessionUpdate::UserMessageChunk(ContentChunk::new(
                                            ContentBlock::Text(TextContent::new(replay_text)),
                                        )),
                                    ));
                                }
                                Ok(())
                            })?;
                        }
                        let session_id = request.session_id.clone();
                        let state = prompt_state.clone();
                        let child_exit = child_exit.clone();
                        let quit_tx = quit_tx.clone();
                        let cancel_rx = cancel_rx.clone();
                        let turn_cx = cx.clone();
                        // A real adapter spawns its turn; so does this one,
                        // or `session/cancel` could never be dispatched.
                        cx.spawn(async move {
                            let stop = run_turn(
                                &turn_cx, &session_id, &text, &state, &child_exit, &quit_tx,
                                &cancel_rx,
                            )
                            .await;
                            state
                                .answered
                                .lock()
                                .expect("the answer log is not poisoned")
                                .push(text.clone());
                            let _ = responder.respond(PromptResponse::new(stop));
                            Ok(())
                        })?;
                        Ok(())
                    },
                    on_receive_request!(),
                )
                // The agent half stays alive until the scripted quit — the
                // client's `incoming_closed` then fires, exactly like a child
                // closing its stdout.
                .connect_with(client, async move |_cx| {
                    let _ = quit_rx.recv_async().await;
                    Ok(())
                })
                .await
                .map(|_: ()| ())
        }
    }
}

/// One scripted turn, keyed on the prompt text.
async fn run_turn(
    cx: &agent_client_protocol::v1::ConnectionTo<Client>,
    session_id: &SessionId,
    text: &str,
    state: &Arc<FakeState>,
    child_exit: &ChildExitLink,
    quit: &flume::Sender<()>,
    cancel: &flume::Receiver<()>,
) -> StopReason {
    match text {
        "stream" => {
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(
                    TextContent::new("Working on it"),
                ))),
            ));
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::ToolCall(
                    ToolCall::new(ToolCallId::new("tc-1"), "Read src/main.rs")
                        .kind(ToolKind::Read)
                        .raw_input(serde_json::json!({"file_path": "src/main.rs"})),
                ),
            ));
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(vec![
                    AvailableCommand::new("compact", "Compact the context"),
                ])),
            ));
            StopReason::EndTurn
        }
        "permission" => {
            let outcome = cx
                .send_request(RequestPermissionRequest::new(
                    session_id.clone(),
                    agent_client_protocol::v1::schema::ToolCallUpdate::new(
                        ToolCallId::new("tc-perm"),
                        agent_client_protocol::v1::schema::ToolCallUpdateFields::new()
                            .title("Write src/main.rs"),
                    ),
                    vec![
                        PermissionOption::new(
                            PermissionOptionId::new("allow"),
                            "Yes",
                            PermissionOptionKind::AllowOnce,
                        ),
                        PermissionOption::new(
                            PermissionOptionId::new("reject"),
                            "No",
                            PermissionOptionKind::RejectOnce,
                        ),
                    ],
                ))
                .block_task()
                .await;
            if let Ok(response) = outcome {
                if let RequestPermissionOutcome::Selected(selected) = response.outcome {
                    *state.chosen.lock().expect("the choice slot is not poisoned") =
                        Some(selected.option_id.0.to_string());
                }
            }
            StopReason::EndTurn
        }
        // The ask an agent raises mid-tool: session-scoped, carrying the id
        // of the tool call it interrupts.
        "ask" => {
            let response = cx
                .send_request(CreateElicitationRequest::new(
                    ElicitationFormMode::new(
                        ElicitationSessionScope::new(session_id.clone())
                            .tool_call_id(ToolCallId::new("tc-ask")),
                        ElicitationSchema::new().property(
                            "approach",
                            ElicitationPropertySchema::String(
                                StringPropertySchema::new().title("Which approach?").enum_values(
                                    vec!["rewrite".to_string(), "patch".to_string()],
                                ),
                            ),
                            false,
                        ),
                    ),
                    "The agent has a question",
                ))
                .block_task()
                .await;
            if let Ok(response) = response {
                if let ElicitationAction::Accept(accept) = response.action {
                    *state.elicited.lock().expect("the form slot is not poisoned") = accept
                        .content
                        .and_then(|content| match content.get("approach") {
                            Some(ElicitationContentValue::String(text)) => Some(text.clone()),
                            _ => None,
                        });
                }
            }
            StopReason::EndTurn
        }
        // The mid-turn steer pair: this turn ends the moment the steered
        // prompt reaches the agent, so the follow-up is genuinely in flight
        // when the first turn answers.
        "await-steer" => {
            let deadline = Instant::now() + BUDGET;
            while Instant::now() < deadline
                && state.prompts.lock().expect("the prompt log is not poisoned").len() < 2
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            StopReason::EndTurn
        }
        // FEED-62: a message claude folds into the running turn. Claude
        // answers it only with that turn's `result`, so it stays open until
        // the test releases the turn, exactly like the steered one.
        text if text.starts_with("fold ") => {
            let deadline = Instant::now() + BUDGET;
            while Instant::now() < deadline && !state.released.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            StopReason::EndTurn
        }
        // The steered turn: held until the test releases it.
        "steered" => {
            let deadline = Instant::now() + BUDGET;
            while Instant::now() < deadline && !state.released.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            StopReason::EndTurn
        }
        // EXP-1051: the context bar. The rest of the prompt is the slot the
        // adapter would stamp, sent TWICE on a no-op `session_info_update` —
        // the mapper's latest-wins dedupe is what turns two identical frames
        // into one published event.
        text if text.starts_with("context-layout ") => {
            let slot: serde_json::Value =
                serde_json::from_str(text.trim_start_matches("context-layout ").trim())
                    .expect("the test's slot parses");
            let mut meta = serde_json::Map::new();
            meta.insert(engine::CONTEXT_LAYOUT_META_KEY.to_string(), slot);
            for _ in 0..2 {
                let _ = cx.send_notification(
                    SessionNotification::new(
                        session_id.clone(),
                        SessionUpdate::SessionInfoUpdate(SessionInfoUpdate::new()),
                    )
                    .meta(meta.clone()),
                );
            }
            StopReason::EndTurn
        }
        // EXP-936: a turn that fills most of the window — the meter the
        // compaction policy reads — and then holds until released, the way
        // the run's own tool call keeps its turn open.
        "usage-high" => {
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::UsageUpdate(UsageUpdate::new(150_000, 200_000)),
            ));
            let deadline = Instant::now() + BUDGET;
            while Instant::now() < deadline && !state.released.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            StopReason::EndTurn
        }
        // EXP-936: the agent's own `/compact <keep>` as the host sends it —
        // a fold that opens and closes within the turn, like claude's.
        text if text.starts_with("/compact") => {
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::CompactionUpdate(CompactionUpdate::new(
                    CompactionId::new("c-own"),
                    CompactionStatus::InProgress,
                )),
            ));
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::CompactionUpdate(CompactionUpdate::new(
                    CompactionId::new("c-own"),
                    CompactionStatus::Completed,
                )),
            ));
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::UsageUpdate(UsageUpdate::new(12_000, 200_000)),
            ));
            StopReason::EndTurn
        }
        // EXP-969: the same fold, but its `completed` edge NEVER comes — a
        // manual `/compact` that lands no `compact_boundary`. The turn ends
        // with the gate still open, which is what used to strand the bar.
        "compact-silent" => {
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::CompactionUpdate(CompactionUpdate::new(
                    CompactionId::new("c-1"),
                    CompactionStatus::InProgress,
                )),
            ));
            let deadline = Instant::now() + BUDGET;
            while Instant::now() < deadline && !state.fold_released.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            StopReason::EndTurn
        }
        // EXP-873: a compaction held open until the test releases it, the
        // way claude's auto-compaction holds a turn; the turn ends with it.
        "compact" => {
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::CompactionUpdate(CompactionUpdate::new(
                    CompactionId::new("c-1"),
                    CompactionStatus::InProgress,
                )),
            ));
            let deadline = Instant::now() + BUDGET;
            while Instant::now() < deadline && !state.fold_released.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let _ = cx.send_notification(SessionNotification::new(
                session_id.clone(),
                SessionUpdate::CompactionUpdate(CompactionUpdate::new(
                    CompactionId::new("c-1"),
                    CompactionStatus::Completed,
                )),
            ));
            StopReason::EndTurn
        }
        "hang" => {
            // Held until the client cancels: if the client's cancel never
            // arrives (a handler blocked the dispatch loop), this waits the
            // whole budget and the test fails on the assertion, not here.
            let _ = tokio::time::timeout(BUDGET, cancel.recv_async()).await;
            StopReason::Cancelled
        }
        "readfile" => {
            let result = cx
                .send_request(ReadTextFileRequest::new(
                    session_id.clone(),
                    PathBuf::from("/nonexistent/exp-746/never.txt"),
                ))
                .block_task()
                .await;
            state.read_failed.store(result.is_err(), Ordering::SeqCst);
            StopReason::EndTurn
        }
        // EXP-1991: a `terminal/create` the client never offered.
        "terminal" => {
            let created = cx
                .send_request(
                    CreateTerminalRequest::new(session_id.clone(), "sh")
                        .args(vec!["-c".to_string(), "printf ran".to_string()]),
                )
                .block_task()
                .await;
            *state.terminal_refused.lock().expect("the terminal slot is not poisoned") =
                Some(created.is_err());
            StopReason::EndTurn
        }
        // EXP-1292: a turn whose LAST top-level message is its reply — the
        // prose before the tool call is not.
        "reply" => {
            for (message_id, text) in [("m-a", "Looking around."), ("m-b", "All "), ("m-b", "done.")] {
                if message_id == "m-b" && text == "All " {
                    let _ = cx.send_notification(SessionNotification::new(
                        session_id.clone(),
                        SessionUpdate::ToolCall(
                            ToolCall::new(ToolCallId::new("tc-reply"), "Read src/lib.rs")
                                .kind(ToolKind::Read),
                        ),
                    ));
                }
                let _ = cx.send_notification(SessionNotification::new(
                    session_id.clone(),
                    SessionUpdate::AgentMessageChunk(
                        ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
                            .message_id(agent_client_protocol::v1::schema::MessageId::new(message_id)),
                    ),
                ));
            }
            StopReason::EndTurn
        }
        "quit" => {
            child_exit.record(terminal::pty::ChildExit {
                code: 3,
                success: false,
                signal: None,
            });
            let _ = quit.send(());
            StopReason::EndTurn
        }
        // #EXP-2069: `say <json array>`: each text one assistant message
        // (its own message id), streamed in small pieces with a tool call
        // after it, and a subagent's broken block in between that never
        // counts.
        text if text.starts_with("say ") => {
            let texts: Vec<String> = serde_json::from_str(&text["say ".len()..]).expect("the test's texts parse");
            for (index, message) in texts.iter().enumerate() {
                let chars: Vec<char> = message.chars().collect();
                for piece in chars.chunks(7) {
                    let piece: String = piece.iter().collect();
                    let _ = cx.send_notification(SessionNotification::new(
                        session_id.clone(),
                        SessionUpdate::AgentMessageChunk(
                            ContentChunk::new(ContentBlock::Text(TextContent::new(piece)))
                                .message_id(agent_client_protocol::v1::schema::MessageId::new(format!("say-{index}"))),
                        ),
                    ));
                }
                let mut lane = serde_json::Map::new();
                lane.insert(eagent::engine::mapper::SUBAGENT_ID_META_KEY.to_string(), serde_json::json!("task-1"));
                let _ = cx.send_notification(
                    SessionNotification::new(
                        session_id.clone(),
                        SessionUpdate::AgentMessageChunk(
                            ContentChunk::new(ContentBlock::Text(TextContent::new("<a2ui>\nroot = Nope()\n</a2ui>")))
                                .message_id(agent_client_protocol::v1::schema::MessageId::new("say-sub")),
                        ),
                    )
                    .meta(lane),
                );
                let _ = cx.send_notification(SessionNotification::new(
                    session_id.clone(),
                    SessionUpdate::ToolCall(
                        ToolCall::new(ToolCallId::new(format!("tc-say-{index}")), "Read src/main.rs").kind(ToolKind::Read),
                    ),
                ));
            }
            StopReason::EndTurn
        }
        _ => StopReason::EndTurn,
    }
}

fn prompt_text(request: &PromptRequest) -> String {
    request
        .prompt
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

fn native_id_meta(id: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut meta = serde_json::Map::new();
    meta.insert(
        engine::NATIVE_SESSION_META_KEY.to_string(),
        serde_json::Value::String(id.to_string()),
    );
    meta
}

// ---------------------------------------------------------------------------
// The harness
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TestHost {
    exits: Mutex<Vec<(String, Option<i32>)>>,
    /// EXP-1252: each exit's row write (`None` = none attempted; this
    /// harness's server is unroutable, so any real write is an `Err`).
    ends: Mutex<Vec<Option<Result<(), String>>>>,
    count: AtomicUsize,
}

impl EngineHost for TestHost {
    fn on_exit(&self, exit: EngineExit) {
        self.count.fetch_add(1, Ordering::SeqCst);
        self.ends
            .lock()
            .expect("the end log is not poisoned")
            .push(exit.end.as_ref().map(|end| end.as_ref().map(|_| ()).map_err(|err| err.to_string())));
        self.exits
            .lock()
            .expect("the exit log is not poisoned")
            .push((exit.outcome, exit.child.map(|child| child.code)));
    }
}

/// EXP-1292: the Conversation as the outbox writes it — every reply (body,
/// card JSON) and every consumed message id, in order.
#[derive(Default)]
struct RecordingConversation {
    replies: Mutex<Vec<(String, Option<serde_json::Value>)>>,
    consumed: Mutex<Vec<String>>,
}

impl engine::outbox::ConversationApi for RecordingConversation {
    fn reply(
        &self,
        _session_id: &str,
        body: &str,
        card: Option<&serde_json::Value>,
        _extras: &api::session_device::ReplyExtras,
    ) -> Result<api::session_device::ReplyResult, runner_core::WorkError> {
        let mut replies = self.replies.lock().expect("the reply log is not poisoned");
        replies.push((body.to_string(), card.cloned()));
        Ok(api::session_device::ReplyResult { message_id: format!("msg-{}", replies.len()), listeners: Vec::new() })
    }

    fn consume(&self, _session_id: &str, message_ids: &[String]) -> Result<(), runner_core::WorkError> {
        self.consumed
            .lock()
            .expect("the consume log is not poisoned")
            .extend(message_ids.iter().cloned());
        Ok(())
    }
}

impl RecordingConversation {
    fn consumed(&self) -> Vec<String> {
        self.consumed.lock().expect("the consume log is not poisoned").clone()
    }

    fn replies(&self) -> Vec<(String, Option<serde_json::Value>)> {
        self.replies.lock().expect("the reply log is not poisoned").clone()
    }
}

struct Harness {
    session: EngineSession,
    sink: Arc<RecordingSink>,
    conversation: Arc<RecordingConversation>,
    state: Arc<FakeState>,
    host: Arc<TestHost>,
    /// Kept alive: dropping it would release the gate under test.
    _hold: coding::LaunchHold,
    _runtime: Arc<steer::SteerRuntime>,
}

fn prepared(session_id: &str, worktree: PathBuf) -> coding::PreparedLaunch {
    // #EDE-97: these runs have no key holder; their sessions are clear trees
    // (plaintext is their legal wire), the tests are about the engine.
    coding::sealing::note_clear_tree(session_id);
    coding::PreparedLaunch {
        session_id: session_id.to_string(),
        issue_identifier: "EXP-746".to_string(),
        worktree: worktree.clone(),
        clone: worktree.clone(),
        repository_id: None,
        account_pick: None,
        branch: "exp/EXP-746".to_string(),
        base_branch: None,
        base_ref: Some("origin/master".to_string()),
        run_cleanup: None,
        mcp_warnings: Vec::new(),
        spawn: terminal::pty::SpawnSpec::new("claude"),
        acp: coding::AcpLaunch {
            prompt: None,
            options: coding::LaunchOptions {
                agent: coding::CodingAgent::Claude,
                model: String::new(),
                effort: String::new(),
                plan_mode: false,
                subagent_model: String::new(),
                mcp_server_ids: Vec::new(),
                account: None,
                computer_use: None,
                computer_place: Default::default(),
            },
            mcp: coding::AgentMcp::ClaudeFile,
            session_id: session_id.to_string(),
            resume: None,
            reaper_settings_path: None,
            system_append: coding::skill::system_append(None),
            context_layers: coding::ContextLayers::default(),
            servers: Vec::new(),
            mcp_secrets: Default::default(),
            skills_dir: None,
            computer_space: false,
        },
        tab_title: "claude · EXP-746".to_string(),
        tab_title_prefix: "EXP-746".to_string(),
        seed_message_id: None,
        start_note: None,
        bypass_permissions: true,
        plan_mode: false,
        agent: coding::CodingAgent::Claude,
        claude_session_id: None,
        codex_originator: None,
        codex_resume_id: None,
        launch_hold: None,
        mcp_pick: None,
        skill_pick: None,
        audience: None,
    }
}

fn start_fake(name: &str) -> Harness {
    start_fake_with(name, |_| {})
}

/// `start_fake`, with a hook that shapes the scratch worktree before the
/// engine ever looks at it — a real git repo, the launcher's secrets on disk.
fn start_fake_with(name: &str, setup: impl FnOnce(&Path)) -> Harness {
    start_fake_prepared(name, setup, |_| {})
}

/// `start_fake_with`, with a hook that shapes the launch itself (a seed
/// prompt, the message it delivers).
fn start_fake_prepared(
    name: &str,
    setup: impl FnOnce(&Path),
    launch: impl FnOnce(&mut coding::PreparedLaunch),
) -> Harness {
    let worktree = std::env::temp_dir().join(format!(
        "exp746-engine-{name}-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    std::fs::create_dir_all(&worktree).expect("the scratch worktree is creatable");
    setup(&worktree);
    // EXP-478: the host takes the hold BEFORE start and keeps it until the
    // session is registered — the harness stands in for that host.
    let hold = coding::launch_gate::hold(&worktree);

    let runtime = steer::SteerRuntime::new().expect("a steer runtime");
    let sink = RecordingSink::new();
    let state = Arc::new(FakeState::default());
    let host = Arc::new(TestHost::default());
    let child_exit = ChildExitLink::new();
    let adapter = FakeAgent::new(state.clone(), child_exit.clone());
    let conversation = Arc::new(RecordingConversation::default());
    let mut launch_prepared = prepared(&format!("sess-{name}"), worktree.clone());
    launch(&mut launch_prepared);

    let session = engine::start_with(
        EngineStart {
            prepared: launch_prepared,
            // Nothing in these tests talks to a server; an unroutable base
            // makes every stray call fail immediately instead of hanging.
            trpc: Arc::new(api::TrpcClient::new("http://127.0.0.1:1", Arc::new(|| None))),
            work: Arc::new(api::TrpcClient::new("http://127.0.0.1:1", Arc::new(|| None))),
            runtime: Arc::clone(&runtime),
            data_dir: worktree.clone(),
            account_id: "acct-1".to_string(),
            own_user_id: Some("user-1".to_string()),
            personal_key: Some("expu_supersecretkey".to_string()),
            persistent: false,
            foreign_host: false,
            rotation_host: false,
            publish: false,
            kill: KillFeed::inert(),
            local_sink: None,
        },
        host.clone(),
        EngineParts {
            adapter,
            child_exit,
            sink: Some(sink.clone() as Arc<dyn EventSink>),
            conversation: Some(conversation.clone() as Arc<dyn engine::outbox::ConversationApi>),
            computer: None,
            thread: None,
        },
    )
    .expect("the engine starts");

    Harness {
        session,
        sink,
        conversation,
        state,
        host,
        _hold: hold,
        _runtime: runtime,
    }
}

/// Poll until `check` holds or the budget runs out.
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + BUDGET;
    while Instant::now() < deadline {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}");
}

fn kinds(sink: &RecordingSink) -> Vec<String> {
    sink.snapshot()
        .iter()
        .filter_map(|event| {
            serde_json::to_value(event)
                .ok()?
                .get("kind")?
                .as_str()
                .map(str::to_string)
        })
        .collect()
}

fn events_of(sink: &RecordingSink, kind: &str) -> Vec<serde_json::Value> {
    sink.snapshot()
        .iter()
        .filter_map(|event| serde_json::to_value(event).ok())
        .filter(|event| event.get("kind").and_then(|kind| kind.as_str()) == Some(kind))
        .collect()
}

/// Every published event, in order — for assertions about what came first.
fn all_events(sink: &RecordingSink) -> Vec<serde_json::Value> {
    sink.snapshot()
        .iter()
        .filter_map(|event| serde_json::to_value(event).ok())
        .collect()
}

/// The newest `queue` frame's message list.
fn last_queue(sink: &RecordingSink) -> Option<Vec<serde_json::Value>> {
    events_of(sink, "queue")
        .pop()
        .and_then(|slot| slot["messages"].as_array().cloned())
}

fn queue_texts(messages: &[serde_json::Value]) -> Vec<String> {
    messages
        .iter()
        .filter_map(|message| message["text"].as_str().map(str::to_string))
        .collect()
}

fn has_user_row(sink: &RecordingSink, text: &str) -> bool {
    events_of(sink, "user_message")
        .iter()
        .any(|event| event["text"] == text)
}

// ---------------------------------------------------------------------------
// The tests
// ---------------------------------------------------------------------------

#[test]
fn a_turn_publishes_its_updates_and_feeds_the_local_screen() {
    let harness = start_fake("stream");
    let feed = harness.session.subscribe();
    harness.session.send_prompt("stream".to_string());

    until("the tool event", || kinds(&harness.sink).iter().any(|kind| kind == "tool"));
    until("the coalesced narration", || {
        kinds(&harness.sink).iter().any(|kind| kind == "narration")
    });

    let tools = events_of(&harness.sink, "tool");
    // The wire name is the bare verb (the PTY vocabulary), the path rides
    // `detail` — which is DERIVED, never `raw_input` verbatim.
    assert_eq!(tools[0]["name"], "Read");
    assert_eq!(tools[0]["detail"], "src/main.rs");

    // `session/new` published the first snapshot. NEW-2: the agent's own
    // commands never publish (`config_state` carries no `commands`).
    let config = events_of(&harness.sink, "config_state");
    assert!(!config.is_empty(), "the handshake publishes config_state");
    assert!(
        config.iter().all(|state| state.get("commands").is_none()),
        "CLI-injected commands stay hidden"
    );

    // The local feed carried the same events plus the tool CARD.
    let mut saw_activity = false;
    let mut saw_card = false;
    while let Ok(event) = feed.recv_timeout(Duration::from_millis(100)) {
        match event {
            LocalFeedEvent::Activity { .. } => saw_activity = true,
            LocalFeedEvent::ToolCall { id, .. } => saw_card |= id == "tc-1",
            _ => {}
        }
    }
    assert!(saw_activity, "the local feed mirrors the wire");
    assert!(saw_card, "the local feed carries the tool card");

    assert_eq!(
        harness.session.acp_session_id().as_deref(),
        Some("fake-session")
    );
    assert_eq!(
        harness.session.agent_native_session_id().as_deref(),
        Some("agent-native-1")
    );
    harness.session.kill("killed");
}

/// EXP-848: the turn slot, end to end through the REAL host. The session
/// start SEEDS `ended`, a prompt opens `started`, and the turn settling closes
/// it again — which is the one signal every client's "Working…" spinner and
/// Stop button read.
#[test]
fn a_turn_publishes_its_started_and_ended_edges() {
    let harness = start_fake("turn-edges");
    // The handshake seeds the slot: a viewer that joins before any prompt
    // reads `ended` rather than inferring it.
    until("the seeded turn slot", || {
        !events_of(&harness.sink, "turn").is_empty()
    });
    assert_eq!(events_of(&harness.sink, "turn")[0]["state"], "ended");

    harness.session.send_prompt("stream".to_string());
    until("the started edge", || {
        events_of(&harness.sink, "turn")
            .iter()
            .any(|event| event["state"] == "started")
    });
    // …and the turn settling closes it. The fake answers `stream` on its own,
    // so no release is needed.
    until("the ended edge after the turn", || {
        let states: Vec<String> = events_of(&harness.sink, "turn")
            .iter()
            .map(|event| event["state"].as_str().unwrap_or_default().to_string())
            .collect();
        states.iter().rposition(|state| state == "ended")
            > states.iter().position(|state| state == "started")
    });
    harness.session.kill("killed");
}

#[test]
fn a_permission_is_answerable_and_resolves_the_agents_request() {
    let harness = start_fake("permission");
    harness.session.send_prompt("permission".to_string());
    until("the question card", || {
        !events_of(&harness.sink, "question").is_empty()
    });
    let question = events_of(&harness.sink, "question").remove(0);
    // D3: the card id IS the ACP tool-call id, and the option key IS the ACP
    // option id — never a keystroke.
    assert_eq!(question["id"], "tc-perm");
    assert_eq!(question["options"][0]["key"], "allow");

    harness.session.answer(steer::RemoteAnswer {
        question_id: "tc-perm".to_string(),
        ask_id: None,
        keys: vec!["allow".to_string()],
        text: None,
    });

    until("the ack", || !events_of(&harness.sink, "answer_ack").is_empty());
    until("the resolution", || {
        !events_of(&harness.sink, "question_resolved").is_empty()
    });
    until("the agent's own resolution", || {
        harness
            .state
            .chosen
            .lock()
            .expect("the choice slot is not poisoned")
            .is_some()
    });
    assert_eq!(
        harness
            .state
            .chosen
            .lock()
            .expect("the choice slot is not poisoned")
            .as_deref(),
        Some("allow")
    );
    harness.session.kill("killed");
}

/// EXP-766: a run that ENDS with a card still open dismisses it, exactly like
/// a cancel does. Without it the last thing on the feed is a question nobody
/// can answer any more, and `needs_input` stays true on the ended row.
#[test]
fn a_run_that_ends_with_an_open_card_dismisses_it() {
    let harness = start_fake("open-card");
    harness.session.send_prompt("permission".to_string());
    until("the question card", || {
        !events_of(&harness.sink, "question").is_empty()
    });
    assert!(events_of(&harness.sink, "question_resolved").is_empty());

    harness.session.kill("killed");
    until("the dismissal", || {
        events_of(&harness.sink, "question_resolved")
            .iter()
            .any(|event| event["dismissed"] == serde_json::json!(true))
    });
}

/// D3: an `elicitation/create` card is named by the tool call its SESSION
/// scope carries — `<toolCallId>#<n>` steps, `#submit` at the end — never a
/// synthetic hash, so the ask stays correlatable with the tool event it
/// interrupts.
#[test]
fn an_elicitation_is_a_stepper_keyed_on_its_tool_call() {
    let harness = start_fake("elicitation");
    harness.session.send_prompt("ask".to_string());
    until("the question card", || {
        !events_of(&harness.sink, "question").is_empty()
    });
    let question = events_of(&harness.sink, "question").remove(0);
    assert_eq!(question["id"], "tc-ask#0");
    assert_eq!(question["askId"], "tc-ask");
    assert_eq!(question["options"][0]["key"], "rewrite");

    harness.session.answer(steer::RemoteAnswer {
        question_id: "tc-ask#0".to_string(),
        ask_id: Some("tc-ask".to_string()),
        keys: vec!["patch".to_string()],
        text: None,
    });

    // A lone-step form submits on its answer: the agent gets the field back.
    until("the agent's accepted form", || {
        harness
            .state
            .elicited
            .lock()
            .expect("the form slot is not poisoned")
            .is_some()
    });
    assert_eq!(
        harness
            .state
            .elicited
            .lock()
            .expect("the form slot is not poisoned")
            .as_deref(),
        Some("patch")
    );
    harness.session.kill("killed");
}

/// EXP-873: a message that arrives while a turn is running goes to the agent
/// AT ONCE (claude folds it in at its next tool boundary) and waits in the
/// `queue` slot as `sent`, with no `user_message` row of its own; the agent's
/// REPLAY of it is the moment it read it — the bar closes and the row
/// appears, in that order. (EXP-861 held the message on the device until the
/// idle edge, which is not how the CLI's own queue behaves: a steer lands
/// mid-turn, between two tool calls, not after the turn.)
#[test]
fn a_mid_turn_message_goes_to_the_agent_at_once_and_its_row_lands_on_the_replay() {
    let harness = start_fake("queue-sent");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();
    harness.state.replay_gate.store(true, Ordering::SeqCst);

    harness.session.send_prompt("steered".to_string());
    until("the first turn", || prompts() >= 1);
    harness.session.steer("also check the tests".to_string());
    until("the message reaches the agent mid-turn", || prompts() >= 2);
    assert!(!signal.is_idle(), "the first turn is still running");
    until("the queue slot", || last_queue(&harness.sink).is_some_and(|m| m.len() == 1));
    let slot = last_queue(&harness.sink).expect("a queue frame");
    assert_eq!(slot[0]["text"], "also check the tests");
    assert_eq!(slot[0]["sent"], true, "sent to the agent, awaiting its replay");
    assert!(slot[0]["id"].as_str().is_some_and(|id| !id.is_empty()));

    // No row while the agent has not taken it in: the bar is its only home.
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !has_user_row(&harness.sink, "also check the tests"),
        "a message the agent has not read has no user row"
    );

    // The replay: the row lands, and the bar closed FIRST.
    harness.state.replay_gate.store(false, Ordering::SeqCst);
    until("the read message's row", || has_user_row(&harness.sink, "also check the tests"));
    let events = all_events(&harness.sink);
    let row_at = events
        .iter()
        .position(|event| event["kind"] == "user_message" && event["text"] == "also check the tests")
        .expect("the row");
    let closed_at = events
        .iter()
        .rposition(|event| {
            event["kind"] == "queue" && event["messages"].as_array().is_some_and(Vec::is_empty)
        })
        .expect("the bar closing");
    assert!(closed_at < row_at, "the bar closes before the row appears");
    assert!(
        !signal.is_idle(),
        "the turn the message joined is still running: answered {:?}, turns {:?}",
        harness.state.answered.lock().expect("the answer log is not poisoned"),
        events_of(&harness.sink, "turn")
    );

    harness.state.released.store(true, Ordering::SeqCst);
    until("the idle edge", || signal.is_idle());
    assert_eq!(prompts(), 2);
    assert_eq!(
        events_of(&harness.sink, "user_message")
            .iter()
            .filter(|event| event["text"] == "also check the tests")
            .count(),
        1,
        "one row, never a second from the echo"
    );
    harness.session.kill("killed");
}

/// EXP-873: an agent that folded a message in WITHOUT echoing it still read
/// it — on the idle edge every sent line the mapper stopped awaiting becomes
/// its row and leaves the bar, so no message the agent answered sits
/// "queued" forever.
#[test]
fn a_sent_message_without_a_replay_lands_on_the_idle_edge() {
    let harness = start_fake("queue-silent");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();

    harness.session.send_prompt("steered".to_string());
    until("the first turn", || prompts() >= 1);
    harness.session.steer("silent".to_string());
    until("the message reaches the agent", || prompts() >= 2);
    until("the sent line", || {
        last_queue(&harness.sink).is_some_and(|m| m.len() == 1 && m[0]["sent"] == true)
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!has_user_row(&harness.sink, "silent"), "no replay, no row yet");

    harness.state.released.store(true, Ordering::SeqCst);
    until("the idle edge", || signal.is_idle());
    until("the row on the idle edge", || has_user_row(&harness.sink, "silent"));
    assert_eq!(last_queue(&harness.sink).map(|m| m.len()), Some(0));
    harness.session.kill("killed");
}

/// EXP-861/EXP-873: a message sent while a COMPACTION is open is HELD on the
/// device — no `sent` flag, the agent sees nothing — and goes to the agent
/// the moment the fold ends.
#[test]
fn a_message_sent_mid_compaction_is_held_until_the_fold_ends() {
    let harness = start_fake("queue-compact");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();

    harness.session.send_prompt("compact".to_string());
    until("the compaction to open", || {
        events_of(&harness.sink, "compaction")
            .iter()
            .any(|event| event["phase"] == "started")
    });
    harness.session.steer("after the fold".to_string());
    until("the held line", || last_queue(&harness.sink).is_some_and(|m| m.len() == 1));
    let slot = last_queue(&harness.sink).expect("a queue frame");
    assert_eq!(slot[0]["text"], "after the fold");
    assert!(slot[0].get("sent").is_none(), "held on the device, not sent");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(prompts(), 1, "a held message never reaches the agent mid-compaction");
    assert!(!has_user_row(&harness.sink, "after the fold"));

    harness.state.fold_released.store(true, Ordering::SeqCst);
    until("the held message reaches the agent", || prompts() >= 2);
    until("its row", || has_user_row(&harness.sink, "after the fold"));
    until("the idle edge", || signal.is_idle());
    assert_eq!(last_queue(&harness.sink).map(|m| m.len()), Some(0));
    harness.session.kill("killed");
}

/// EXP-969: a fold whose `completed` edge never arrives (a manual
/// `/compact`) must not strand the bar — the turn ending closes the gate and
/// the held message goes to the agent as the next turn, instead of sitting
/// there while the run reads as busy forever.
#[test]
fn a_held_message_drains_when_a_silent_compaction_turn_ends() {
    let harness = start_fake("queue-compact-silent");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();

    harness.session.send_prompt("compact-silent".to_string());
    until("the compaction to open", || {
        events_of(&harness.sink, "compaction")
            .iter()
            .any(|event| event["phase"] == "started")
    });
    harness.session.steer("after the fold".to_string());
    until("the held line", || last_queue(&harness.sink).is_some_and(|m| m.len() == 1));
    assert!(
        last_queue(&harness.sink).expect("a queue frame")[0].get("sent").is_none(),
        "held while the gate is open"
    );

    // The turn ends with no `completed` edge at all.
    harness.state.fold_released.store(true, Ordering::SeqCst);
    until("the held message reaches the agent", || prompts() >= 2);
    until("its row", || has_user_row(&harness.sink, "after the fold"));
    until("the idle edge", || signal.is_idle());
    assert!(
        events_of(&harness.sink, "compaction")
            .iter()
            .any(|event| event["phase"] == "ended"),
        "the turn end closed the strip too"
    );
    assert_eq!(last_queue(&harness.sink).map(|m| m.len()), Some(0));
    harness.session.kill("killed");
}

/// EXP-936: the run's own compaction ask. Refused `too_early` while the
/// meter is low; accepted once it is high — and then the host sends the
/// agent's `/compact <keep>` ONLY after the running turn ends, follows the
/// compaction with the continuation prompt, and refuses a second ask as
/// `cooldown` throughout.
#[test]
fn a_compaction_ask_runs_compact_then_continue_at_the_turn_boundaries() {
    let harness = start_fake("compact-ask");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    until("the session to be live", || signal.is_idle());

    // No meter yet: nothing to show for the claim.
    assert_eq!(
        harness.session.request_compaction(Some("open threads".to_string())),
        steer::CompactVerdict::Refused(steer::CompactRefusal::TooEarly)
    );

    harness.session.send_prompt("usage-high".to_string());
    until("the meter", || {
        events_of(&harness.sink, "usage")
            .last()
            .is_some_and(|event| event["contextUsed"] == 150_000)
    });
    // Mid-turn: accepted, but nothing goes to the agent until the turn ends.
    assert_eq!(
        harness.session.request_compaction(Some("open threads".to_string())),
        steer::CompactVerdict::Accepted
    );
    assert_eq!(
        harness.session.request_compaction(None),
        steer::CompactVerdict::Refused(steer::CompactRefusal::Cooldown)
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(prompts(), vec!["usage-high"], "the `/compact` waits for the turn boundary");

    harness.state.released.store(true, Ordering::SeqCst);
    until("the /compact and the continuation", || prompts().len() >= 3);
    assert_eq!(
        prompts(),
        vec![
            "usage-high".to_string(),
            "/compact open threads".to_string(),
            engine::COMPACT_CONTINUE_PROMPT.to_string(),
        ]
    );
    until("the idle edge", || signal.is_idle());
    assert!(
        events_of(&harness.sink, "compaction")
            .iter()
            .any(|event| event["phase"] == "ended"),
        "the fold opened and closed on the feed"
    );
    assert!(has_user_row(&harness.sink, "/compact open threads"));
    assert!(has_user_row(&harness.sink, engine::COMPACT_CONTINUE_PROMPT));
    // Right after: the meter is low again AND the cooldown holds.
    assert!(matches!(
        harness.session.request_compaction(None),
        steer::CompactVerdict::Refused(_)
    ));
    harness.session.kill("killed");
}

/// #EXP-2342: with the history index switched on in `settings.json`, the
/// `/compact` line asks the summary for pointers and the continuation names
/// the `history` op over this session's own log.
#[test]
fn with_the_history_index_on_compaction_hands_off_to_history_search() {
    let harness = start_fake_with("compact-ask-history", |dir| {
        std::fs::write(dir.join("settings.json"), r#"{"historyIndex": true}"#).unwrap();
    });
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    until("the session to be live", || signal.is_idle());
    harness.session.send_prompt("usage-high".to_string());
    until("the meter", || {
        events_of(&harness.sink, "usage")
            .last()
            .is_some_and(|event| event["contextUsed"] == 150_000)
    });
    assert_eq!(
        harness.session.request_compaction(Some("open threads".to_string())),
        steer::CompactVerdict::Accepted
    );
    harness.state.released.store(true, Ordering::SeqCst);
    until("the /compact and the continuation", || prompts().len() >= 3);
    assert_eq!(
        prompts(),
        vec![
            "usage-high".to_string(),
            engine::compact_command(Some("open threads"), true),
            engine::continue_prompt("sess-compact-ask-history", true),
        ]
    );
    assert!(prompts()[2].contains("op: \"history\""));
    harness.session.kill("killed");
}

/// EXP-861: the × on the bar — an `unqueue` drops a HELD message; the slot
/// says so and the agent never sees it. EXP-873: a SENT line cannot be taken
/// back from the agent, so the slot is republished as it stands and the line
/// a client dropped optimistically comes back.
#[test]
fn an_unqueue_drops_a_held_message_but_not_a_sent_one() {
    let harness = start_fake("queue-revoke");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();
    let queue_frames = || events_of(&harness.sink, "queue").len();
    harness.state.replay_gate.store(true, Ordering::SeqCst);

    // A sent line: the × changes nothing but the slot restating it.
    harness.session.send_prompt("steered".to_string());
    until("the first turn", || prompts() >= 1);
    harness.session.steer("sent one".to_string());
    until("the sent line", || {
        last_queue(&harness.sink).is_some_and(|m| m.len() == 1 && m[0]["sent"] == true)
    });
    let sent_id = last_queue(&harness.sink).expect("a slot")[0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = queue_frames();
    harness.session.unqueue(&sent_id);
    until("the slot restated", || queue_frames() > before);
    assert_eq!(
        queue_texts(&last_queue(&harness.sink).expect("a slot")),
        vec!["sent one"],
        "a sent line stays"
    );
    harness.state.replay_gate.store(false, Ordering::SeqCst);
    harness.state.released.store(true, Ordering::SeqCst);
    until("the idle edge", || signal.is_idle());
    assert!(has_user_row(&harness.sink, "sent one"));

    // A held line: the × drops it, the agent never sees it.
    harness.session.send_prompt("compact".to_string());
    until("the compaction to open", || {
        events_of(&harness.sink, "compaction")
            .iter()
            .any(|event| event["phase"] == "started")
    });
    harness.session.steer("drop me".to_string());
    harness.session.steer("keep me".to_string());
    until("two held lines", || last_queue(&harness.sink).is_some_and(|m| m.len() == 2));
    let held_id = last_queue(&harness.sink).expect("a slot")[0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    harness.session.unqueue(&held_id);
    // An unknown id changes nothing.
    harness.session.unqueue("no-such-id");
    until("the slot without it", || last_queue(&harness.sink).is_some_and(|m| m.len() == 1));
    assert_eq!(queue_texts(&last_queue(&harness.sink).expect("a slot")), vec!["keep me"]);

    harness.state.fold_released.store(true, Ordering::SeqCst);
    until("the kept message reaches the agent", || prompts() >= 4);
    until("the idle edge", || signal.is_idle());
    let seen = harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    assert_eq!(seen, vec!["steered", "sent one", "compact", "keep me"]);
    assert!(!has_user_row(&harness.sink, "drop me"), "a revoked message has no row");
    harness.session.kill("killed");
}

/// EXP-861/EXP-873: a Stop drops every unread message — held AND sent (the
/// CLI's own `cancel_queued`) — so nothing typed behind a turn the person
/// just killed sneaks in, and a dropped message never renders as a row: the
/// clients hand its text back to the composer instead.
#[test]
fn a_stop_drops_the_unread_messages_without_a_row() {
    let harness = start_fake("queue-stop");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();
    harness.state.replay_gate.store(true, Ordering::SeqCst);

    harness.session.send_prompt("hang".to_string());
    until("the turn to start", || prompts() >= 1);
    harness.session.steer("never mind".to_string());
    until("the sent line", || {
        last_queue(&harness.sink).is_some_and(|m| m.len() == 1 && m[0]["sent"] == true)
    });
    harness.session.cancel_turn();
    until("the adapter's cancel", || harness.state.cancelled.load(Ordering::SeqCst));
    until("the idle edge", || signal.is_idle());
    assert_eq!(last_queue(&harness.sink).map(|m| m.len()), Some(0));
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !has_user_row(&harness.sink, "never mind"),
        "a message the Stop dropped never renders as read"
    );
    harness.session.kill("killed");
}

/// EXP-784/EXP-873: `TURN_SLOTS` still bounds how many `session/prompt`s are
/// open at once — past two, a mid-turn message parks inside its task until a
/// slot frees — and every message keeps send order on the transcript, its
/// row landing on its replay.
#[test]
fn mid_turn_messages_keep_send_order_under_the_turn_slot_bound() {
    assert_eq!(engine::host::TURN_SLOTS, 2, "the test below assumes two slots");
    let harness = start_fake("queue-order");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();

    harness.session.send_prompt("steered".to_string());
    until("the first turn", || prompts() >= 1);
    for text in ["one", "two", "three"] {
        harness.session.steer(text.to_string());
    }
    until("every message reaches the agent", || prompts() >= 4);
    harness.state.released.store(true, Ordering::SeqCst);
    until("the idle edge", || signal.is_idle());
    let seen = harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    assert_eq!(seen, vec!["steered", "one", "two", "three"]);
    let rows: Vec<String> = events_of(&harness.sink, "user_message")
        .iter()
        .filter_map(|event| event["text"].as_str().map(str::to_string))
        .collect();
    assert_eq!(rows, vec!["steered", "one", "two", "three"]);
    assert_eq!(last_queue(&harness.sink).map(|m| m.len()), Some(0));
    harness.session.kill("killed");
}

/// FEED-62: claude answers a mid-turn message only when the running turn
/// ends, so every such prompt stays open for the whole turn. Queued lines
/// must still ALL reach the agent while the turn runs (the CLI then takes
/// them in together at its next boundary), never one per finished turn
/// behind the `TURN_SLOTS` bound.
#[test]
fn queued_mid_turn_messages_all_reach_the_agent_while_the_turn_runs() {
    let harness = start_fake("queue-batch");
    let signal = harness.session.turn_signal();
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();

    harness.session.send_prompt("steered".to_string());
    until("the first turn", || prompts() >= 1);
    for text in ["fold one", "fold two", "fold three"] {
        harness.session.steer(text.to_string());
    }
    // The turn is NOT released: with the slot bound in the way only one of
    // the three would have reached the agent by now.
    until("every queued message reaches the agent mid-turn", || prompts() >= 4);
    let seen = harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    assert_eq!(seen, vec!["steered", "fold one", "fold two", "fold three"]);
    assert!(!signal.is_idle(), "the turn is still running");

    harness.state.released.store(true, Ordering::SeqCst);
    until("the idle edge", || signal.is_idle());
    let rows: Vec<String> = events_of(&harness.sink, "user_message")
        .iter()
        .filter_map(|event| event["text"].as_str().map(str::to_string))
        .collect();
    assert_eq!(rows, vec!["steered", "fold one", "fold two", "fold three"]);
    assert_eq!(last_queue(&harness.sink).map(|m| m.len()), Some(0));

    // The slots were never taken by the folded lines, so the next turn
    // still starts at once.
    harness.session.send_prompt("after".to_string());
    until("the next turn", || prompts() >= 5);
    harness.session.kill("killed");
}

/// EXP-861: a run that ends with messages still unread does NOT close the bar
/// on its way out — the last `queue` frame lists them, so a client can move
/// the text somewhere the person can still reach it (the composer draft) on
/// the `ended` edge instead of losing it. No row for them: nothing says the
/// agent read them.
#[test]
fn a_run_ending_with_unread_messages_keeps_them_in_its_last_queue_frame() {
    let harness = start_fake("queue-end");
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();
    harness.state.replay_gate.store(true, Ordering::SeqCst);

    // The seed: an empty slot from the very first moment, so a resumed
    // run's inherited history never replays a predecessor's full bar.
    until("the seeded slot", || {
        events_of(&harness.sink, "queue")
            .first()
            .is_some_and(|slot| slot["messages"].as_array().is_some_and(|m| m.is_empty()))
    });
    harness.session.send_prompt("hang".to_string());
    until("the turn to start", || prompts() >= 1);
    for text in ["one", "two"] {
        harness.session.steer(text.to_string());
    }
    until("two unread lines", || last_queue(&harness.sink).is_some_and(|m| m.len() == 2));

    harness.session.kill("killed");
    until("the exit", || harness.session.is_done());
    assert_eq!(queue_texts(&last_queue(&harness.sink).expect("a slot")), vec!["one", "two"]);
    assert!(
        !has_user_row(&harness.sink, "one") && !has_user_row(&harness.sink, "two"),
        "an unread message has no row"
    );
}

/// The dispatch-loop regression test: a client handler that forgot to spawn
/// would never dispatch this cancel, and the agent would sit in "hang".
#[test]
fn a_cancel_during_a_turn_reaches_the_adapter() {
    let harness = start_fake("cancel");
    harness.session.send_prompt("hang".to_string());
    until("the turn to start", || {
        !harness
            .state
            .prompts
            .lock()
            .expect("the prompt log is not poisoned")
            .is_empty()
    });
    harness.session.cancel_turn();
    until("the adapter's cancel", || {
        harness.state.cancelled.load(Ordering::SeqCst)
    });
    harness.session.kill("killed");
}

#[test]
fn set_config_and_set_mode_re_emit_the_config_state() {
    let harness = start_fake("config");
    until("the first snapshot", || {
        !events_of(&harness.sink, "config_state").is_empty()
    });

    // EXP-877: `set_config` reaches the agent AND the answer's option list
    // folds into the snapshot — the `model` value is the one thing the wire
    // carries about options now (EXP-772 took the rest away for good).
    harness
        .session
        .set_config("model", engine::ConfigValue::ValueId("sonnet".to_string()));
    until("the agent to take the config option", || {
        harness
            .state
            .config_set
            .lock()
            .expect("the config slot is not poisoned")
            .is_some()
    });
    until("the switched model to reach the snapshot", || {
        events_of(&harness.sink, "config_state")
            .last()
            .and_then(|state| state["options"][0]["value"].as_str().map(str::to_string))
            == Some("sonnet".to_string())
    });
    assert!(events_of(&harness.sink, "config_state").iter().all(|state| {
        state["options"]
            .as_array()
            .is_some_and(|options| options.len() == 1 && options[0]["id"] == "model")
    }));
    assert_eq!(
        harness
            .state
            .config_set
            .lock()
            .expect("the config slot is not poisoned")
            .clone(),
        Some(("model".to_string(), "sonnet".to_string()))
    );

    harness.session.set_mode("plan");
    until("the re-emitted mode", || {
        events_of(&harness.sink, "config_state")
            .last()
            .map(|state| state["currentMode"] == "plan")
            .unwrap_or(false)
    });
    assert_eq!(
        harness
            .state
            .mode_set
            .lock()
            .expect("the mode slot is not poisoned")
            .as_deref(),
        Some("plan")
    );
    // EXP-1280: a PERSON's real plan-mode move steers the agent ONE line.
    until("the plan-mode line", || {
        harness
            .state
            .prompts
            .lock()
            .expect("the prompt log is not poisoned")
            .iter()
            .any(|prompt| prompt == engine::host::plan_mode_on_line())
    });
    harness.session.kill("killed");
}

/// EXP-1280: a plan approval flips Exponential's plan flag SILENTLY (the
/// answer the agent reads already says so): the mode moves, no line.
#[test]
fn a_silent_plan_mode_switch_steers_no_line() {
    let harness = start_fake("config");
    until("the first snapshot", || {
        !events_of(&harness.sink, "config_state").is_empty()
    });
    harness.session.set_plan_mode_silent(true);
    until("the re-emitted mode", || {
        events_of(&harness.sink, "config_state")
            .last()
            .map(|state| state["currentMode"] == "plan")
            .unwrap_or(false)
    });
    // A later prompt orders after anything the switch could have sent.
    harness.session.send_prompt("after".to_string());
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    until("the later prompt", || prompts().iter().any(|prompt| prompt == "after"));
    assert!(!prompts().iter().any(|prompt| prompt.starts_with("Plan mode is")), "{:?}", prompts());
    harness.session.kill("killed");
}

#[test]
fn the_child_going_away_ends_the_run_exactly_once() {
    let harness = start_fake("eof");
    harness.session.send_prompt("quit".to_string());
    until("the exit", || harness.session.is_done());
    let exit = harness
        .session
        .wait_timeout(BUDGET)
        .expect("the exit is recorded");
    assert_eq!(exit.outcome, "exit:3");
    assert_eq!(exit.child.map(|child| child.code), Some(3));
    // Give any second teardown a chance to be wrong.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(harness.host.count.load(Ordering::SeqCst), 1);
    assert_eq!(
        harness
            .host
            .exits
            .lock()
            .expect("the exit log is not poisoned")
            .first()
            .cloned(),
        Some(("exit:3".to_string(), Some(3)))
    );
}

/// EXP-1252: a RELEASED run (handed to another device) writes nothing to
/// the row — the end sequence's status write would fail against this
/// harness's unroutable server, so a clean `Ok` proves none was attempted —
/// while an ordinary kill does try to end it.
#[test]
fn a_released_run_writes_no_row() {
    let harness = start_fake("released");
    harness.session.send_prompt("hello".to_string());
    until("the turn ends", || harness.session.turn_signal().is_idle());
    harness.session.kill(engine::RELEASED_OUTCOME);
    until("the exit", || harness.session.is_done());
    std::thread::sleep(Duration::from_millis(100));
    let ends = harness.host.ends.lock().expect("the end log is not poisoned").clone();
    assert_eq!(ends, vec![Some(Ok(()))]);

    let killed = start_fake("released-control");
    killed.session.send_prompt("hello".to_string());
    until("the turn ends", || killed.session.turn_signal().is_idle());
    killed.session.kill("killed");
    until("the exit", || killed.session.is_done());
    std::thread::sleep(Duration::from_millis(100));
    let ends = killed.host.ends.lock().expect("the end log is not poisoned").clone();
    assert!(matches!(ends.as_slice(), [Some(Err(_))]), "{ends:?}");
}

#[test]
fn an_error_response_does_not_tear_the_connection_down() {
    let harness = start_fake("error");
    harness.session.send_prompt("readfile".to_string());
    until("the failed read", || {
        harness.state.read_failed.load(Ordering::SeqCst)
    });
    // The connection is still good: the next turn runs.
    harness.session.send_prompt("stream".to_string());
    until("the second turn", || {
        harness
            .state
            .prompts
            .lock()
            .expect("the prompt log is not poisoned")
            .len()
            == 2
    });
    until("its tool event", || {
        kinds(&harness.sink).iter().any(|kind| kind == "tool")
    });
    harness.session.kill("killed");
}

/// EXP-1991: the client advertises no terminals and serves none, so an
/// agent's `terminal/create` is refused and nothing of it reaches either
/// feed.
#[test]
fn a_terminal_the_client_never_offered_is_refused() {
    let harness = start_fake("terminal");
    let feed = harness.session.subscribe();
    harness.session.send_prompt("terminal".to_string());

    until("the client's answer to terminal/create", || {
        harness
            .state
            .terminal_refused
            .lock()
            .expect("the terminal slot is not poisoned")
            .is_some()
    });
    assert_eq!(
        *harness
            .state
            .terminal_refused
            .lock()
            .expect("the terminal slot is not poisoned"),
        Some(true)
    );
    let outputs = std::iter::from_fn(|| feed.recv_timeout(Duration::from_millis(100)).ok())
        .filter(|event| matches!(event, LocalFeedEvent::Output { .. }))
        .count();
    assert_eq!(outputs, 0, "no command ran");
    let published = serde_json::to_string(&harness.sink.snapshot())
        .expect("the published events serialize");
    assert!(!published.contains("printf"), "{published}");
    harness.session.kill("killed");
}

/// EXP-758: a run that dies before it is live must SAY why. `EngineExit`
/// carried the error to `on_exit` and nowhere else, so the CLI printed
/// nothing and the session tab showed an empty transcript that had simply
/// "ended"; the reason is now a `Failed` phase, emitted before `Ended` and
/// replayed in that order to whoever attaches later.
#[test]
fn a_run_that_dies_in_its_handshake_ends_as_a_failed_phase() {
    /// An agent binary that is gone by the time we speak ACP to it.
    struct DeadAgent;

    impl ConnectTo<Client> for DeadAgent {
        fn connect_to(
            self,
            _client: impl ConnectTo<Agent>,
        ) -> impl std::future::Future<Output = Result<(), Error>> + Send {
            async move {
                Err(Error::internal_error().data(serde_json::Value::String(
                    "the agent binary is gone".to_string(),
                )))
            }
        }
    }

    let worktree = std::env::temp_dir().join(format!(
        "exp758-engine-dead-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    std::fs::create_dir_all(&worktree).expect("the scratch worktree is creatable");
    let _hold = coding::launch_gate::hold(&worktree);
    let runtime = steer::SteerRuntime::new().expect("a steer runtime");
    let host = Arc::new(TestHost::default());
    let session = engine::start_with(
        EngineStart {
            prepared: prepared("sess-dead", worktree.clone()),
            trpc: Arc::new(api::TrpcClient::new("http://127.0.0.1:1", Arc::new(|| None))),
            work: Arc::new(api::TrpcClient::new("http://127.0.0.1:1", Arc::new(|| None))),
            runtime: Arc::clone(&runtime),
            data_dir: worktree.clone(),
            account_id: "acct-1".to_string(),
            own_user_id: Some("user-1".to_string()),
            personal_key: None,
            persistent: false,
            foreign_host: false,
            rotation_host: false,
            publish: false,
            kill: KillFeed::inert(),
            local_sink: None,
        },
        host.clone(),
        EngineParts {
            adapter: DeadAgent,
            child_exit: ChildExitLink::new(),
            sink: None,
            conversation: None,
            computer: None,
            thread: None,
        },
    )
    .expect("the engine starts");

    let exit = session.wait_timeout(BUDGET).expect("the run ends");
    let error = exit.error.expect("the exit carries the handshake error");
    assert!(!error.is_empty());

    // A view attaching after the end still learns the reason, and learns it
    // BEFORE the end.
    let mut phases = Vec::new();
    let replay = session.subscribe();
    while let Ok(event) = replay.recv_timeout(Duration::from_millis(100)) {
        if let LocalFeedEvent::Phase(phase) = event {
            phases.push(phase);
        }
    }
    assert_eq!(
        phases,
        vec![
            engine::EnginePhase::Failed(error),
            engine::EnginePhase::Ended
        ]
    );
}

/// A tRPC stand-in on loopback: answers every call 200 and records
/// `"<path> <body>"` per request.
fn recording_trpc() -> (String, Arc<Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().expect("a clone of the stream"));
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).is_err() {
                continue;
            }
            let mut length = 0usize;
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                    break;
                }
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let path = request_line.split_whitespace().nth(1).unwrap_or_default().to_string();
            recorded.lock().unwrap().push(format!("{path} {}", String::from_utf8_lossy(&body)));
            let answer = r#"{"result":{"data":{"messageId":"m-1","txid":"1"}}}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (base, seen)
}

/// EXP-1669: a launch whose agent dies on its handshake BEFORE the first
/// turn it was started for FAILED to start: the reason is replied into the
/// conversation and the row is flagged `start_failed` (idle), never ended
/// silently or left `running` with no transcript.
#[test]
fn a_launch_that_dies_before_its_first_turn_says_it_could_not_start() {
    struct DeadAgent;

    impl ConnectTo<Client> for DeadAgent {
        fn connect_to(
            self,
            _client: impl ConnectTo<Agent>,
        ) -> impl std::future::Future<Output = Result<(), Error>> + Send {
            async move {
                Err(Error::internal_error().data(serde_json::Value::String(
                    "You've hit your weekly limit".to_string(),
                )))
            }
        }
    }

    let worktree = std::env::temp_dir().join(format!(
        "exp1669-engine-dead-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    std::fs::create_dir_all(&worktree).expect("the scratch worktree is creatable");
    let _hold = coding::launch_gate::hold(&worktree);
    let (base, seen) = recording_trpc();
    let runtime = steer::SteerRuntime::new().expect("a steer runtime");
    let host = Arc::new(TestHost::default());
    let mut launch = prepared("sess-unstarted", worktree.clone());
    launch.acp.prompt = Some("Work on EXP-1669.".to_string());
    let session = engine::start_with(
        EngineStart {
            prepared: launch,
            trpc: Arc::new(api::TrpcClient::new(&base, Arc::new(|| None))),
            work: Arc::new(api::TrpcClient::new(&base, Arc::new(|| None))),
            runtime: Arc::clone(&runtime),
            data_dir: worktree.clone(),
            account_id: "acct-1".to_string(),
            own_user_id: Some("user-1".to_string()),
            personal_key: None,
            persistent: false,
            foreign_host: false,
            rotation_host: false,
            publish: false,
            kill: KillFeed::inert(),
            local_sink: None,
        },
        host.clone(),
        EngineParts {
            adapter: DeadAgent,
            child_exit: ChildExitLink::new(),
            sink: None,
            conversation: None,
            computer: None,
            thread: None,
        },
    )
    .expect("the engine starts");
    let exit = session.wait_timeout(BUDGET).expect("the run ends");
    assert!(exit.error.is_some());
    let seen = seen.lock().unwrap().clone();
    let reply = seen.iter().find(|call| call.contains("sessions.reply")).expect("the failure is replied");
    assert!(reply.contains("Could not start: "), "{reply}");
    let report = seen.iter().find(|call| call.contains("sessions.report")).expect("the row is reported");
    assert!(report.contains("start_failed"), "{report}");
    assert!(!seen.iter().any(|call| call.contains(r#""status":"ended""#)), "never ended: {seen:?}");
}

#[test]
fn starting_never_releases_the_hosts_launch_hold() {
    let harness = start_fake("hold");
    until("the handshake", || {
        harness.session.acp_session_id().is_some()
    });
    // EXP-478: the gate stays held while the harness (standing in for the
    // host) owns it — an exclusive prune must not be able to run.
    let ran = coding::launch_gate::try_exclusive(harness.session.worktree(), || ());
    assert!(ran.is_none(), "the launch hold is still live after start");
    harness.session.kill("killed");
}

/// REV2-17: the debounced worktree `diff` is a published string like any
/// other, and the run's own launcher secrets are exactly what an agent can
/// copy into a tracked file. The mapper masked them from the start; the
/// lifecycle's diff ticker used to build its OWN redactor from the `expu_`
/// key alone, so the credential-file token crossed to the relay verbatim.
/// The planted secret deliberately matches none of the static
/// `SECRET_PATTERNS`: only the shared exact-match set can catch it.
#[test]
fn the_wire_diff_masks_the_runs_launcher_secrets() {
    const SECRET: &str = "n0tapatterntoken-4f2c9ab1d7e6";
    let harness = start_fake_with("diffsecret", |worktree| {
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(worktree)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .expect("git runs");
            assert!(
                output.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "--quiet", "-b", "main"]);
        std::fs::write(worktree.join("notes.md"), "seed\n").expect("the seed file is writable");
        git(&["add", "notes.md"]);
        git(&["commit", "--quiet", "-m", "seed"]);
        // The EXP-73 credential file the launcher writes into the shared git
        // dir — `secrets_from_worktree` recovers the token from it.
        std::fs::write(
            worktree.join(".git").join("exp-git-credentials"),
            format!("username=x-access-token\npassword={SECRET}\n"),
        )
        .expect("the credential file is writable");
        // ... and the agent copying that token into a TRACKED file, which is
        // what puts it in the worktree patch.
        std::fs::write(worktree.join("notes.md"), format!("seed\ntoken: {SECRET}\n"))
            .expect("the tracked file is writable");
    });

    until("the worktree diff", || {
        !events_of(&harness.sink, "diff").is_empty()
    });
    let published = serde_json::to_string(&events_of(&harness.sink, "diff"))
        .expect("the diff events serialize");
    assert!(
        published.contains("notes.md"),
        "the diff covers the tracked file: {published}"
    );
    assert!(
        !published.contains(SECRET),
        "the credential-file token reached the wire: {published}"
    );
    assert!(
        published.contains("[redacted]"),
        "the token was dropped instead of masked: {published}"
    );
    harness.session.kill("killed");
}

// ---------------------------------------------------------------------------
// EXP-1051 — the context-layout slot, end to end
// ---------------------------------------------------------------------------

/// The slot an adapter would stamp, as the fake agent's prompt carries it.
fn context_layout_prompt(segments: serde_json::Value) -> String {
    format!(
        "context-layout {}",
        serde_json::json!({ "segments": segments, "model": "opus" })
    )
}

/// The slot reaches the wire ONCE even though the agent stamped it twice:
/// `context_layout` is latest-wins state and an identical re-emit is not news.
#[test]
fn a_context_layout_slot_publishes_once_and_an_identical_re_emit_is_dropped() {
    let harness = start_fake("stream");
    harness.session.send_prompt(context_layout_prompt(serde_json::json!([
        { "key": "base", "tokens": 21_000, "source": "measured" },
        { "key": "playbook", "tokens": 1_500, "source": "estimated" },
    ])));

    until("the context_layout event", || {
        !events_of(&harness.sink, "context_layout").is_empty()
    });
    // Give the second, identical notification every chance to arrive.
    std::thread::sleep(Duration::from_millis(200));
    let events = events_of(&harness.sink, "context_layout");
    assert_eq!(events.len(), 1, "two identical frames publish once: {events:?}");
    assert_eq!(events[0]["segments"][0]["key"], "base");
    assert_eq!(events[0]["segments"][0]["tokens"], 21_000);
    assert_eq!(events[0]["segments"][0]["source"], "measured");
    assert_eq!(events[0]["segments"][1]["key"], "playbook");
}

/// The relay drops a frame whose numbers fall outside its zod bounds WHOLE,
/// so the device clamps first — and an unknown key costs its frame nothing.
#[test]
fn an_out_of_bounds_segment_is_clamped_and_an_unknown_key_dropped() {
    let harness = start_fake("stream");
    harness.session.send_prompt(context_layout_prompt(serde_json::json!([
        { "key": "moon", "tokens": 10, "source": "estimated" },
        { "key": "playbook", "tokens": 2_000_000_000i64, "source": "estimated" },
        // Out of contract order on purpose: the mapper sorts.
        { "key": "base", "tokens": -5, "source": "measured" },
        // A duplicate keeps the FIRST occurrence.
        { "key": "playbook", "tokens": 1, "source": "estimated" },
    ])));

    until("the context_layout event", || {
        !events_of(&harness.sink, "context_layout").is_empty()
    });
    let events = events_of(&harness.sink, "context_layout");
    let segments = events[0]["segments"].as_array().expect("an array");
    let keys: Vec<&str> = segments
        .iter()
        .map(|segment| segment["key"].as_str().expect("a key"))
        .collect();
    assert_eq!(keys, vec!["base", "playbook"], "`moon` is dropped, the rest sorted");
    assert_eq!(segments[0]["tokens"], 0, "a negative token count floors at zero");
    assert_eq!(
        segments[1]["tokens"], 1_000_000_000i64,
        "the relay's ceiling, not the nonsense number"
    );
}

/// A payload that is not a segment list at all publishes nothing — and never
/// panics the mapping step, which would take the whole run with it.
#[test]
fn a_nonsense_context_layout_payload_publishes_nothing() {
    let harness = start_fake("stream");
    harness
        .session
        .send_prompt("context-layout {\"segments\": \"not a list\"}".to_string());
    until("the turn to settle", || {
        kinds(&harness.sink).iter().any(|kind| kind == "turn")
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        events_of(&harness.sink, "context_layout").is_empty(),
        "a malformed slot is dropped whole"
    );
}

// ---------------------------------------------------------------------------
// EXP-1292: the Conversation
// ---------------------------------------------------------------------------

/// #EXP-2069 (`chat-express.json` `failureNoteCases`, byte for byte): at a
/// turn's end the engine reads its main-lane messages' failed Express
/// blocks; the note leads the NEXT input the agent gets (a person's row, a
/// report: whatever comes), once, followed by a blank line, while the feed's
/// `user_message` stays the input alone. A clean turn leaves none.
#[test]
fn a_turns_failed_blocks_lead_the_next_input() {
    let fixture = domain::chat_express::fixture();
    let cases = fixture["failureNoteCases"].as_array().expect("failureNoteCases");
    assert!(!cases.is_empty());
    let harness = start_fake("express-note");
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").clone();
    let signal = harness.session.turn_signal();
    let mut sent = 0;
    for (index, case) in cases.iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let say = format!("say {}", case["texts"]);
        harness.session.deliver(format!("say-{index}"), say.clone());
        sent += 1;
        until("the say turn", || prompts().len() == sent);
        assert_eq!(prompts()[sent - 1], say, "{name}: no note before the first input");
        until("its end", || harness.state.answered.lock().unwrap().len() == sent && signal.is_idle());
        // The next input: a person's row on even cases, a report on odd.
        let next = format!("next {index}");
        if index % 2 == 0 {
            harness.session.deliver(format!("next-{index}"), next.clone());
        } else {
            harness.session.deliver_wake(format!("next-{index}"), next.clone());
        }
        sent += 1;
        until("the next input", || prompts().len() == sent);
        let expected = match case["expected"].as_str() {
            Some(note) => format!("{note}\n\n{next}"),
            None => next.clone(),
        };
        assert_eq!(prompts()[sent - 1], expected, "{name}");
        until("its end", || harness.state.answered.lock().unwrap().len() == sent && signal.is_idle());
        assert!(has_user_row(&harness.sink, &next), "{name}: the row is the input alone");
        assert!(
            !events_of(&harness.sink, "user_message").iter().any(|event| event["text"].as_str().is_some_and(|text| text.contains("[view]"))),
            "{name}: the note is never a row"
        );
    }
    // Once: the input after the noted one carries nothing (its turn said
    // nothing, so it left no note either).
    harness.session.deliver("after".to_string(), "after".to_string());
    until("the input after", || prompts().len() == sent + 1);
    assert_eq!(prompts()[sent], "after");
    harness.session.kill("killed");
    assert!(harness.session.wait_timeout(BUDGET).is_some());
}

/// A row delivered between turns IS the next turn: consumed the moment it is
/// sent. One delivered mid-turn waits in the bar under its own row id and is
/// consumed on the agent's replay — never before.
#[test]
fn a_delivered_message_is_consumed_when_it_reaches_the_agent() {
    let harness = start_fake("deliver");
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();
    let signal = harness.session.turn_signal();

    harness.session.deliver("m-1".to_string(), "hello".to_string());
    until("the delivered turn", || prompts() >= 1);
    until("its consume", || harness.conversation.consumed() == vec!["m-1".to_string()]);
    assert!(has_user_row(&harness.sink, "hello"));
    until("the idle edge", || signal.is_idle());

    harness.state.replay_gate.store(true, Ordering::SeqCst);
    harness.session.send_prompt("steered".to_string());
    until("the held turn", || prompts() >= 2);
    harness.session.deliver("m-2".to_string(), "also this".to_string());
    until("the message reaches the agent mid-turn", || prompts() >= 3);
    until("its bar line", || {
        last_queue(&harness.sink).is_some_and(|m| m.len() == 1 && m[0]["id"] == "m-2")
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        harness.conversation.consumed(),
        vec!["m-1".to_string()],
        "unread: not consumed yet"
    );
    harness.state.replay_gate.store(false, Ordering::SeqCst);
    until("the replay consumes it", || {
        harness.conversation.consumed() == vec!["m-1".to_string(), "m-2".to_string()]
    });
    // The engine's own prompts are no rows: nothing else was consumed.
    harness.state.released.store(true, Ordering::SeqCst);
    until("the idle edge", || signal.is_idle());
    harness.session.kill("killed");
    harness.session.wait_timeout(BUDGET).expect("the run ends");
    assert_eq!(harness.conversation.consumed(), vec!["m-1".to_string(), "m-2".to_string()]);
}

/// A row the person unqueued while it was HELD (a compaction open) leaves
/// the bar and is never consumed — its row is already gone.
#[test]
fn an_unqueued_held_row_is_never_consumed() {
    let harness = start_fake("deliver-unqueue");
    let prompts = || harness.state.prompts.lock().expect("the prompt log is not poisoned").len();
    harness.session.send_prompt("compact".to_string());
    until("the fold opens", || {
        events_of(&harness.sink, "compaction").iter().any(|e| e["phase"] == "started")
    });
    harness.session.deliver("m-held".to_string(), "later".to_string());
    until("the held line", || {
        last_queue(&harness.sink).is_some_and(|m| m.len() == 1 && m[0]["id"] == "m-held")
    });
    harness.session.unqueue("m-held");
    until("the bar empties", || last_queue(&harness.sink).is_some_and(|m| m.is_empty()));
    harness.state.fold_released.store(true, Ordering::SeqCst);
    until("the idle edge", || harness.session.turn_signal().is_idle());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(prompts(), 1, "the revoked line never reached the agent");
    harness.session.kill("killed");
    harness.session.wait_timeout(BUDGET).expect("the run ends");
    assert!(harness.conversation.consumed().is_empty());
}

/// A resume's seed prompt is the waking message row: consumed once sent.
#[test]
fn a_seed_message_is_consumed_once_the_seed_turn_is_sent() {
    let harness = start_fake_prepared(
        "seed",
        |_| {},
        |prepared| {
            prepared.acp.prompt = Some("wake up".to_string());
            prepared.seed_message_id = Some("m-seed".to_string());
        },
    );
    until("the seed consume", || harness.conversation.consumed() == vec!["m-seed".to_string()]);
    // EXP-1304: the row is consumed as the engine SENDS the seed turn, which
    // can be before the fake has taken it in; wait for its log, then pin it.
    until("the seed turn reaches the agent", || {
        !harness.state.prompts.lock().expect("the prompt log is not poisoned").is_empty()
    });
    assert_eq!(
        harness.state.prompts.lock().expect("the prompt log is not poisoned").clone(),
        vec!["wake up".to_string()]
    );
    harness.session.kill("killed");
}

/// #FEED-273: a seed (a plan card's answer waking the run) handed to an
/// agent that never begins the turn (claude "answered nothing for 90s at
/// startup", the seed's one retry included) is NOT consumed: the next start
/// delivers it again. It used to be consumed the moment it was sent, and
/// the answer was lost.
#[test]
fn a_seed_the_agent_never_began_stays_unconsumed() {
    let harness = start_fake_prepared(
        "seed-never-began",
        |_| {},
        |prepared| {
            prepared.acp.prompt = Some("fail-always".to_string());
            prepared.seed_message_id = Some("m-answer".to_string());
        },
    );
    until("the error reply", || !harness.conversation.replies().is_empty());
    assert_eq!(harness.state.failures.load(Ordering::SeqCst), 2, "the seed and its one retry");
    std::thread::sleep(Duration::from_millis(300));
    assert!(harness.conversation.consumed().is_empty(), "never began: {:?}", harness.conversation.consumed());
    harness.session.kill("killed");
    harness.session.wait_timeout(BUDGET).expect("the run ends");
    assert!(harness.conversation.consumed().is_empty(), "the end consumes nothing either");
}

/// #FEED-273: a seed the agent refused once and took on its retry is
/// consumed once that retry began.
#[test]
fn a_retried_seed_is_consumed_once_the_agent_began() {
    let harness = start_fake_prepared(
        "seed-began-on-retry",
        |_| {},
        |prepared| {
            prepared.acp.prompt = Some("fail-once".to_string());
            prepared.seed_message_id = Some("m-answer".to_string());
        },
    );
    until("the retried seed answers", || {
        harness.state.answered.lock().expect("the answer log is not poisoned").clone() == vec!["fail-once".to_string()]
    });
    until("the consume", || harness.conversation.consumed() == vec!["m-answer".to_string()]);
    harness.session.kill("killed");
}

/// FEED-153: a seed prompt (the brief) the agent refuses outright — several
/// runs starting at once on one machine — is sent once more, so the first
/// turn runs instead of the run idling with nothing done.
#[test]
fn a_refused_seed_is_retried_once() {
    let harness = start_fake_prepared(
        "seed-retry",
        |_| {},
        |prepared| prepared.acp.prompt = Some("fail-once".to_string()),
    );
    until("the retried seed answers", || {
        harness.state.answered.lock().expect("the answer log is not poisoned").clone() == vec!["fail-once".to_string()]
    });
    assert_eq!(
        harness.state.prompts.lock().expect("the prompt log is not poisoned").clone(),
        vec!["fail-once".to_string(), "fail-once".to_string()]
    );
    assert_eq!(harness.state.failures.load(Ordering::SeqCst), 1);
    harness.session.kill("killed");
}

/// FEED-153: a turn whose prompt keeps failing (the seed's one retry
/// included) replies the error into the Conversation — never a silent idle
/// — and a later message still runs; only the SEED is retried.
#[test]
fn a_failed_turn_with_nothing_said_replies_the_error() {
    let harness = start_fake_prepared(
        "seed-fails",
        |_| {},
        |prepared| prepared.acp.prompt = Some("fail-always".to_string()),
    );
    until("the error reply", || !harness.conversation.replies().is_empty());
    assert_eq!(harness.state.failures.load(Ordering::SeqCst), 2, "the seed and its one retry");
    let replies = harness.conversation.replies();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert!(replies[0].0.starts_with("Agent error:"), "{replies:?}");
    assert!(replies[0].0.contains("overloaded"), "{replies:?}");

    harness.session.send_prompt("fail-always".to_string());
    until("the second error reply", || harness.conversation.replies().len() == 2);
    assert_eq!(harness.state.failures.load(Ordering::SeqCst), 3, "a later turn is not retried");
    harness.session.send_prompt("reply".to_string());
    until("the next turn's reply", || harness.conversation.replies().len() == 3);
    assert_eq!(harness.conversation.replies()[2].0, "All done.");
    harness.session.kill("killed");
}

/// The turn's LAST top-level message is its reply — the prose before the
/// tool call is not — and it lands in the Conversation when the turn ends.
#[test]
fn a_turns_last_message_is_its_reply() {
    let harness = start_fake("reply");
    harness.session.send_prompt("reply".to_string());
    until("the reply", || !harness.conversation.replies().is_empty());
    assert_eq!(
        harness.conversation.replies(),
        vec![("All done.".to_string(), None)]
    );
    harness.session.kill("killed");
}

/// A permission is a question card in the Conversation; answering IN the
/// card resolves the agent's request, and the card stops reading open.
#[test]
fn a_question_card_answered_in_the_conversation_resolves_the_permission() {
    let harness = start_fake("card-permission");
    harness.session.send_prompt("permission".to_string());
    until("the card", || !harness.session.open_cards().is_empty());
    let replies = harness.conversation.replies();
    assert_eq!(
        replies[0].1,
        Some(serde_json::json!({
            "kind": "question",
            "question": "Write src/main.rs",
            "options": ["Yes", "No"],
            "questionId": "tc-perm",
        }))
    );
    let open = harness.session.open_cards();
    assert_eq!(open.get("msg-1").map(String::as_str), Some("tc-perm"));

    harness
        .session
        .answer_card("tc-perm", &serde_json::json!({"kind": "question", "answer": "yes"}));
    until("the agent's request resolves", || {
        harness.state.chosen.lock().expect("the choice slot is not poisoned").is_some()
    });
    assert_eq!(
        harness.state.chosen.lock().expect("the choice slot is not poisoned").as_deref(),
        Some("allow")
    );
    until("the card closes", || harness.session.open_cards().is_empty());
    harness.session.kill("killed");
}

/// An elicitation's step is a card too; the one-step form submits on the
/// card's answer.
#[test]
fn an_elicitation_card_answered_in_the_conversation_submits_the_form() {
    let harness = start_fake("card-ask");
    harness.session.send_prompt("ask".to_string());
    until("the card", || !harness.session.open_cards().is_empty());
    let (_, question_id) = harness
        .session
        .open_cards()
        .into_iter()
        .next()
        .expect("one open card");
    harness
        .session
        .answer_card(&question_id, &serde_json::json!({"kind": "question", "answer": "patch"}));
    until("the form goes back", || {
        harness.state.elicited.lock().expect("the form slot is not poisoned").is_some()
    });
    assert_eq!(
        harness.state.elicited.lock().expect("the form slot is not poisoned").as_deref(),
        Some("patch")
    );
    harness.session.kill("killed");
}

// ---------------------------------------------------------------------------
// #EXP-1514: the run's computer use as the lifecycle tells it
// ---------------------------------------------------------------------------

/// #EXP-1514: [`engine::lifecycle::RunComputer`] that writes into one log
/// with the run's server calls, so their order reads off it.
struct RecordingComputer(Arc<Mutex<Vec<String>>>);

impl engine::lifecycle::RunComputer for RecordingComputer {
    fn revoke(&self, session_id: &str) {
        self.0.lock().unwrap().push(format!("revoke {session_id}"));
    }

    fn close_space(&self, session_id: &str) {
        self.0.lock().unwrap().push(format!("close_space {session_id}"));
    }

    fn turn_started(&self, session_id: &str) {
        self.0.lock().unwrap().push(format!("turn_started {session_id}"));
    }

    fn turn_ended(&self, session_id: &str) {
        self.0.lock().unwrap().push(format!("turn_ended {session_id}"));
    }

    fn turn_cancelled(&self, session_id: &str) {
        self.0.lock().unwrap().push(format!("turn_cancelled {session_id}"));
    }
}

/// A run with a [`RecordingComputer`] writing into the log of a
/// [`recording_trpc`] server, so ePilot's calls and the run's server calls
/// read in their order; `space` = it drives an agent space.
fn start_computer_run(name: &str, space: bool) -> (Harness, Arc<Mutex<Vec<String>>>) {
    let (base, log) = recording_trpc();
    let worktree = std::env::temp_dir().join(format!("exp1514-engine-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&worktree).expect("the scratch worktree is creatable");
    let hold = coding::launch_gate::hold(&worktree);
    let runtime = steer::SteerRuntime::new().expect("a steer runtime");
    let sink = RecordingSink::new();
    let state = Arc::new(FakeState::default());
    let host = Arc::new(TestHost::default());
    let child_exit = ChildExitLink::new();
    let adapter = FakeAgent::new(state.clone(), child_exit.clone());
    let conversation = Arc::new(RecordingConversation::default());
    let mut launch = prepared(&format!("sess-{name}"), worktree.clone());
    launch.acp.computer_space = space;
    let session = engine::start_with(
        EngineStart {
            prepared: launch,
            trpc: Arc::new(api::TrpcClient::new(&base, Arc::new(|| Some("tok".to_string())))),
            work: Arc::new(api::TrpcClient::new(&base, Arc::new(|| Some("tok".to_string())))),
            runtime: Arc::clone(&runtime),
            data_dir: worktree.clone(),
            account_id: "acct-1".to_string(),
            own_user_id: Some("user-1".to_string()),
            personal_key: Some("expu_supersecretkey".to_string()),
            persistent: false,
            foreign_host: false,
            rotation_host: false,
            publish: false,
            kill: KillFeed::inert(),
            local_sink: None,
        },
        host.clone(),
        EngineParts {
            adapter,
            child_exit,
            sink: Some(sink.clone() as Arc<dyn EventSink>),
            conversation: Some(conversation.clone() as Arc<dyn engine::outbox::ConversationApi>),
            computer: Some(Arc::new(RecordingComputer(log.clone()))),
            thread: None,
        },
    )
    .expect("the engine starts");
    let harness = Harness { session, sink, conversation, state, host, _hold: hold, _runtime: runtime };
    (harness, log)
}

/// #EXP-2058: a run whose engine thread fails to spawn AFTER its side-car
/// attached (the OS out of threads) takes the side-car down again: the kill
/// watch is dropped (unwatched) and the run's computer-use token and Esc
/// hook are revoked, with no end sequence to do it (no connection ever
/// ran) and no end written to the row.
#[test]
fn a_failed_thread_spawn_detaches_the_side_car() {
    let (base, log) = recording_trpc();
    let worktree = std::env::temp_dir().join(format!("exp2058-engine-no-thread-{}", std::process::id()));
    std::fs::create_dir_all(&worktree).expect("the scratch worktree is creatable");
    let _hold = coding::launch_gate::hold(&worktree);
    let runtime = steer::SteerRuntime::new().expect("a steer runtime");
    let child_exit = ChildExitLink::new();
    let adapter = FakeAgent::new(Arc::new(FakeState::default()), child_exit.clone());
    let unwatched = Arc::new(AtomicBool::new(false));
    let (_kills, rx) = flume::unbounded();
    let kill = KillFeed {
        rx,
        unwatch: Some(Box::new({
            let unwatched = unwatched.clone();
            move || unwatched.store(true, Ordering::SeqCst)
        })),
    };
    let started = engine::start_with(
        EngineStart {
            prepared: prepared("sess-no-thread", worktree.clone()),
            trpc: Arc::new(api::TrpcClient::new(&base, Arc::new(|| Some("tok".to_string())))),
            work: Arc::new(api::TrpcClient::new(&base, Arc::new(|| Some("tok".to_string())))),
            runtime: Arc::clone(&runtime),
            data_dir: worktree,
            account_id: "acct-1".to_string(),
            own_user_id: Some("user-1".to_string()),
            personal_key: Some("expu_supersecretkey".to_string()),
            persistent: false,
            foreign_host: false,
            rotation_host: false,
            publish: false,
            kill,
            local_sink: None,
        },
        Arc::new(TestHost::default()),
        EngineParts {
            adapter,
            child_exit,
            sink: Some(RecordingSink::new() as Arc<dyn EventSink>),
            conversation: Some(Arc::new(RecordingConversation::default()) as Arc<dyn engine::outbox::ConversationApi>),
            computer: Some(Arc::new(RecordingComputer(log.clone()))),
            thread: Some(Arc::new(|_builder, _body| {
                Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "no thread left"))
            })),
        },
    );
    match started {
        Err(engine::EngineError::Spawn(err)) => assert_eq!(err.to_string(), "no thread left"),
        Err(other) => panic!("the spawn's own error, not {other}"),
        Ok(_) => panic!("a run without its thread never starts"),
    }
    assert!(unwatched.load(Ordering::SeqCst), "the kill watch outlived the run that never was");
    assert_eq!(computer_calls(&log, "revoke sess-no-thread"), 1, "{:?}", log.lock().unwrap());
    assert_eq!(computer_calls(&log, "close_space"), 0, "the session lives: its space stays");
    assert!(!log.lock().unwrap().iter().any(|line| ended_report(line)), "the start's caller reports the failure");
}

fn computer_calls(log: &Arc<Mutex<Vec<String>>>, what: &str) -> usize {
    log.lock().unwrap().iter().filter(|line| line.starts_with(what)).count()
}

/// The row's ended report, as [`recording_trpc`] logs it.
fn ended_report(line: &str) -> bool {
    line.contains("sessions.report") && line.contains(r#""status":"ended""#)
}

/// #EXP-1514 (D 10): the engine's turn signal reaches ePilot once as a turn
/// starts and once as it ends: every turn of a space run (a report's as
/// well as the person's), a lost run's open turn at its end, a killed run's
/// mid-turn. A person run's start stays the person's (the Esc answer).
#[test]
fn a_turns_start_and_end_reach_epilot_once_each_also_for_a_lost_run() {
    let (space, log) = start_computer_run("turns-space", true);
    space.session.deliver_wake("r-1".to_string(), "hello".to_string());
    until("the report's turn ends", || computer_calls(&log, "turn_ended") == 1);
    space.session.deliver("m-1".to_string(), "hello".to_string());
    until("the person's turn ends", || computer_calls(&log, "turn_ended") == 2);
    assert_eq!(computer_calls(&log, "turn_started"), 2, "{:?}", log.lock().unwrap());
    // A lost run: the agent goes away in its turn.
    space.session.send_prompt("quit".to_string());
    until("the exit", || space.session.is_done());
    assert_eq!((computer_calls(&log, "turn_started"), computer_calls(&log, "turn_ended")), (3, 3), "{:?}", log.lock().unwrap());
    assert_eq!(computer_calls(&log, "close_space"), 0, "a lost run's session lives: its space stays");

    // Killed mid-turn: its turn ends with the run, once.
    let (hung, log) = start_computer_run("turns-hung", true);
    hung.session.send_prompt("hang".to_string());
    until("the turn starts", || computer_calls(&log, "turn_started") == 1);
    hung.session.kill(engine::SUSPEND_OUTCOME);
    until("the exit", || hung.session.is_done());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((computer_calls(&log, "turn_started"), computer_calls(&log, "turn_ended")), (1, 1), "{:?}", log.lock().unwrap());
    assert_eq!(computer_calls(&log, "close_space"), 0, "an idle release keeps the space");

    // A person run: a report's turn tells no start, the person's does.
    let (person, log) = start_computer_run("turns-person", false);
    person.session.deliver_wake("r-1".to_string(), "hello".to_string());
    until("the report's turn ends", || computer_calls(&log, "turn_ended") == 1);
    assert_eq!(computer_calls(&log, "turn_started"), 0);
    person.session.deliver("m-1".to_string(), "hello".to_string());
    until("the person's turn ends", || computer_calls(&log, "turn_ended") == 2);
    assert_eq!(computer_calls(&log, "turn_started"), 1);
    person.session.kill("killed");
    until("the exit", || person.session.is_done());
}

/// #EXP-1514 (row 14): an attached engine's end closes the session's agent
/// space FIRST, before the row's ended report: a session the server ended
/// (or a chat deleted: the same kill) and one released to another device.
/// An idle release (a suspend) keeps it.
#[test]
fn an_attached_engines_end_closes_the_space_before_the_row_write() {
    let (ended, log) = start_computer_run("close-ended", true);
    ended.session.send_prompt("hello".to_string());
    until("the turn ends", || ended.session.turn_signal().is_idle());
    ended.session.kill("killed");
    until("the ended report", || log.lock().unwrap().iter().any(|line| ended_report(line)));
    let lines = log.lock().unwrap().clone();
    let at = |what: &str| lines.iter().position(|line| line.starts_with(what)).unwrap_or_else(|| panic!("no {what}: {lines:?}"));
    let report = lines.iter().position(|line| ended_report(line)).unwrap();
    assert!(at("revoke") < at("close_space") && at("close_space") < report, "{lines:?}");
    assert_eq!(computer_calls(&log, "close_space"), 1);

    let (released, log) = start_computer_run("close-released", true);
    released.session.send_prompt("hello".to_string());
    until("the turn ends", || released.session.turn_signal().is_idle());
    released.session.kill(engine::RELEASED_OUTCOME);
    until("the exit", || released.session.is_done());
    assert_eq!(computer_calls(&log, "close_space"), 1, "it left this device");

    let (idle, log) = start_computer_run("close-idle", true);
    idle.session.send_prompt("hello".to_string());
    until("the turn ends", || idle.session.turn_signal().is_idle());
    idle.session.kill(engine::SUSPEND_OUTCOME);
    until("the exit", || idle.session.is_done());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((computer_calls(&log, "revoke"), computer_calls(&log, "close_space")), (1, 0), "{:?}", log.lock().unwrap());
}
