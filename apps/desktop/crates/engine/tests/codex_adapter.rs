//! EXP-746 — the CodexAgent adapter driven end to end against a FAKE
//! app-server. Owned by lane E3.
//!
//! The fake replays `fixtures/codex/*.jsonl` — real frame shapes, recorded
//! from the installed codex 0.144.5 and the schema dump — and answers our
//! requests by id, which is exactly what a shell script replaying a file
//! cannot do. Everything above the fake is the production path: the same
//! `AppServer` router, the same adapter, a real ACP `Client` on the other end.
//!
//! What these tests exist to catch:
//!
//! - a notification that stops becoming a `SessionUpdate` (the whole feed),
//! - an approval that stops reaching the client, or whose answer stops
//!   reaching codex (codex then waits forever with no symptom),
//! - the STALE FENCE regressing: `turn/interrupt` returns `Ok` and late
//!   deltas keep arriving, and they must never reach the feed.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ContentBlock, CreateElicitationRequest,
    CreateElicitationResponse, ElicitationAcceptAction, ElicitationContentValue,
    ElicitationMode, InitializeRequest, LoadSessionRequest, NewSessionRequest,
    PermissionOptionId, PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionConfigKind, SessionConfigOption,
    SessionConfigOptionValue, SessionConfigSelectOptions, SessionId,
    SessionModeId, SessionNotification, SessionUpdate, SetSessionConfigOptionRequest,
    SetSessionModeRequest, StopReason, TextContent, ToolCallContent, ToolKind,
};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::Client;
use agent_client_protocol::v1::ConnectionTo;
use engine::adapters::codex::{CodexAgent, CodexConnection};

/// EXP-877 — the single advertised option's value: `model`, a VALUE with NO
/// menu values (codex has no `/model` prompt, so the composer draws a label).
fn model_value(options: &[SessionConfigOption]) -> Option<String> {
    let option = options.iter().find(|option| option.id.0.as_ref() == "model")?;
    assert_eq!(options.len(), 1, "{options:?}");
    let SessionConfigKind::Select(select) = &option.kind else {
        panic!("the model option is a select: {options:?}");
    };
    assert_eq!(
        select.options,
        SessionConfigSelectOptions::Ungrouped(Vec::new()),
        "the wire carries a value, never a menu"
    );
    Some(select.current_value.0.to_string())
}
use engine::adapters::codex_wire::{AppServer, LineSink};
use serde_json::{json, Value};

const SETTLE: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// The fake app-server
// ---------------------------------------------------------------------------

struct FakeState {
    /// One script per `turn/start`, in order: the notifications that turn
    /// produces once it has been acknowledged.
    turns: VecDeque<Vec<Value>>,
    /// Replayed after `turn/interrupt` — the late frames the spike measured.
    late: Vec<Value>,
    /// Replayed once we answer a server request (codex resumes the turn).
    after_answer: Vec<Value>,
    /// Every method we were sent, in order.
    seen: Vec<String>,
    /// Every request's params, by method, in order.
    params: Vec<(String, Value)>,
    /// `thread/start`s answered so far: the Nth names `thread_N`.
    thread_starts: u32,
    /// Every result the adapter sent back for a server request.
    answers: Vec<Value>,
    turn: u32,
    /// EXP-758: a method the fake answers only when the test says so, i.e. the
    /// slow app-server call a handler must not sit on the dispatch loop for.
    hold: Option<String>,
    /// The answers (and their replay frames) [`FakeServer::release`] owes.
    held: Vec<(Value, Value, Vec<Value>)>,
}

struct FakeServer {
    /// Taken by [`FakeServer::crash`]: this is the app-server's stdout, and
    /// dropping the last sender is exactly what a dead child looks like to the
    /// router.
    lines: Mutex<Option<flume::Sender<String>>>,
    state: Mutex<FakeState>,
}

impl FakeServer {
    fn new(turns: Vec<Vec<Value>>, late: Vec<Value>, after_answer: Vec<Value>) -> (Arc<FakeServer>, CodexConnection) {
        let (lines, incoming) = flume::unbounded();
        let fake = Arc::new(FakeServer {
            lines: Mutex::new(Some(lines)),
            state: Mutex::new(FakeState {
                turns: turns.into(),
                late,
                after_answer,
                seen: Vec::new(),
                params: Vec::new(),
                thread_starts: 0,
                answers: Vec::new(),
                turn: 0,
                hold: None,
                held: Vec::new(),
            }),
        });
        let sink: Arc<dyn LineSink> = fake.clone();
        let (server, notifications, requests) =
            AppServer::attach(incoming, sink).expect("the router starts");
        (
            fake,
            CodexConnection {
                server,
                notifications,
                requests,
                exit: None,
                pid: None,
            },
        )
    }

    /// EXP-758: hold every answer to `method` until [`FakeServer::release`].
    /// Nothing SLEEPS: a blocking fake would stall the single-threaded test
    /// runtime whichever side of the fix the handler is on, and prove
    /// nothing.
    fn hold(&self, method: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.hold = Some(method.to_string());
        }
    }

    /// Answer everything [`FakeServer::hold`] held back.
    fn release(&self) {
        let held = match self.state.lock() {
            Ok(mut state) => {
                state.hold = None;
                std::mem::take(&mut state.held)
            }
            Err(_) => Vec::new(),
        };
        for (id, result, replay) in held {
            self.reply(&id, result);
            for frame in &replay {
                self.push(frame);
            }
        }
    }

    fn saw(&self, method: &str) -> bool {
        self.state
            .lock()
            .map(|state| state.seen.iter().any(|seen| seen == method))
            .unwrap_or(false)
    }

    /// The params of every `method` request, in order.
    fn params_of(&self, method: &str) -> Vec<Value> {
        self.state
            .lock()
            .map(|state| {
                state
                    .params
                    .iter()
                    .filter(|(seen, _)| seen == method)
                    .map(|(_, params)| params.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every method we were sent, in order.
    fn seen(&self) -> Vec<String> {
        self.state.lock().map(|state| state.seen.clone()).unwrap_or_default()
    }

    fn answers(&self) -> Vec<Value> {
        self.state
            .lock()
            .map(|state| state.answers.clone())
            .unwrap_or_default()
    }

    fn push(&self, frame: &Value) {
        if let Ok(lines) = self.lines.lock() {
            if let Some(lines) = lines.as_ref() {
                let _ = lines.send(frame.to_string());
            }
        }
    }

    /// The app-server dies: stdout ends and nothing will ever answer again.
    fn crash(&self) {
        if let Ok(mut lines) = self.lines.lock() {
            lines.take();
        }
    }

    fn reply(&self, id: &Value, result: Value) {
        self.push(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
}

impl LineSink for FakeServer {
    fn write_line(&self, line: &str) -> std::io::Result<()> {
        let frame: Value = serde_json::from_str(line).expect("the adapter writes JSON");
        let id = frame.get("id").cloned();
        let method = frame.get("method").and_then(Value::as_str).map(str::to_string);
        match (id, method) {
            // A response to one of the fake's own server requests.
            (Some(id), None) => {
                let after = {
                    let mut state = self.state.lock().expect("state");
                    state
                        .answers
                        .push(frame.get("result").cloned().unwrap_or(Value::Null));
                    let _ = id;
                    std::mem::take(&mut state.after_answer)
                };
                for frame in &after {
                    self.push(frame);
                }
            }
            // A request from the adapter.
            (Some(id), Some(method)) => {
                let replay = {
                    let mut state = self.state.lock().expect("state");
                    state.seen.push(method.clone());
                    state
                        .params
                        .push((method.clone(), frame.get("params").cloned().unwrap_or(Value::Null)));
                    if method == "thread/start" {
                        state.thread_starts += 1;
                    }
                    match method.as_str() {
                        "turn/start" => {
                            state.turn += 1;
                            state.turns.pop_front().unwrap_or_default()
                        }
                        // `turn/steer` supersedes the live turn with a new id
                        // and takes the next script with it.
                        "turn/steer" => state.turns.pop_front().unwrap_or_default(),
                        "turn/interrupt" => std::mem::take(&mut state.late),
                        // #EXP-2312: a compaction completes the way codex 0.160 reports it.
                        "thread/compact/start" => vec![json!({
                            "jsonrpc": "2.0",
                            "method": "thread/compacted",
                            "params": { "threadId": "thread_1", "turnId": "turn_c" },
                        })],
                        _ => Vec::new(),
                    }
                };
                let turn = self.state.lock().map(|state| state.turn).unwrap_or(1);
                let thread = self
                    .state
                    .lock()
                    .map(|state| state.thread_starts.max(1))
                    .unwrap_or(1);
                let result = match method.as_str() {
                    "initialize" => json!({ "codexHome": "/tmp/codex", "userAgent": "fake" }),
                    "thread/start" => json!({
                        "thread": { "id": format!("thread_{thread}"), "cwd": "/work/tree" },
                        "model": "gpt-5.4-codex",
                        "reasoningEffort": "medium",
                    }),
                    "thread/resume" => json!({
                        "thread": { "id": "thread_1", "cwd": "/work/tree" },
                        "model": "gpt-5.4-codex",
                        "reasoningEffort": "medium",
                    }),
                    "model/list" => json!({
                        "data": [{
                            "id": "gpt-5.4-codex",
                            "model": "gpt-5.4-codex",
                            "displayName": "Codex",
                            "isDefault": true,
                            "defaultReasoningEffort": "medium",
                            "supportedReasoningEfforts": [
                                { "reasoningEffort": "low", "description": "" },
                                { "reasoningEffort": "high", "description": "" },
                            ],
                            "additionalSpeedTiers": ["fast"],
                        }, {
                            // #EXP-2312: a second model the account offers.
                            "id": "gpt-6-luna",
                            "model": "gpt-6-luna",
                            "displayName": "GPT-6-Luna",
                            "isDefault": false,
                            "defaultReasoningEffort": "low",
                            "supportedReasoningEfforts": [
                                { "reasoningEffort": "low", "description": "" },
                                { "reasoningEffort": "max", "description": "" },
                            ],
                        }],
                        "nextCursor": Value::Null,
                    }),
                    "turn/start" => json!({ "turn": { "id": format!("turn_{turn}"), "status": "inProgress" } }),
                    "turn/steer" => json!({ "turnId": format!("turn_{turn}b") }),
                    _ => json!({}),
                };
                let held = self
                    .state
                    .lock()
                    .map(|state| state.hold.as_deref() == Some(method.as_str()))
                    .unwrap_or(false);
                if held {
                    if let Ok(mut state) = self.state.lock() {
                        state.held.push((id, result, replay));
                    }
                    return Ok(());
                }
                self.reply(&id, result);
                for frame in &replay {
                    self.push(frame);
                }
            }
            // A notification from the adapter (`initialized`).
            (None, Some(method)) => {
                if let Ok(mut state) = self.state.lock() {
                    state.seen.push(method);
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
}

fn frames(name: &str) -> Vec<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/codex")
        .join(name);
    let body = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path:?}: {err}"));
    body.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a fixture frame is JSON"))
        .collect()
}

fn spec() -> engine::adapters::AdapterSpec {
    engine::adapters::AdapterSpec {
        kind: engine::adapters::AdapterKind::Codex,
        agent: coding::CodingAgent::Codex,
        spawn: terminal::pty::SpawnSpec::new("codex"),
        options: coding::LaunchOptions {
            agent: coding::CodingAgent::Codex,
            model: String::new(),
            effort: String::new(),
            plan_mode: false,
            subagent_model: String::new(),
            mcp_server_ids: Vec::new(),
            account: None,
            computer_use: None,
            computer_place: Default::default(),
        },
        mcp: coding::AgentMcp::CodexOverrides {
            url: "https://example.test/api/mcp".to_string(),
            session_id: Some("row-1".to_string()),
        },
        servers: Vec::new(),
        cwd: PathBuf::from("/work/tree"),
        session_id: "row-1".to_string(),
        prompt: None,
        resume: None,
        replay: false,
        personal_key: Some("expu_test".to_string()),
        reaper_settings_path: None,
        system_append: coding::skill::system_append(None),
        context_layers: coding::ContextLayers::default(),
        name_conversation: false,
        skills_dir: None,
        aside: false,
        exit: engine::ChildExitLink::new(),
    }
}

/// Everything the client recorded, so an assertion can read the feed the way a
/// viewer would.
#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<Vec<SessionUpdate>>>);

impl Recorded {
    fn push(&self, update: SessionUpdate) {
        if let Ok(mut updates) = self.0.lock() {
            updates.push(update);
        }
    }

    fn all(&self) -> Vec<SessionUpdate> {
        self.0.lock().map(|updates| updates.clone()).unwrap_or_default()
    }

    fn texts(&self) -> Vec<String> {
        self.all()
            .iter()
            .filter_map(|update| match update {
                SessionUpdate::AgentMessageChunk(chunk) | SessionUpdate::AgentThoughtChunk(chunk) => {
                    match &chunk.content {
                        ContentBlock::Text(text) => Some(text.text.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    }
}

async fn settle(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + SETTLE;
    while Instant::now() < deadline {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the fake app-server never got there");
}

fn text(body: &str) -> ContentBlock {
    ContentBlock::Text(TextContent::new(body))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// EXP-754: every `CodexAgent` attaches a session to the PROCESS-GLOBAL live
/// usage registry (`coding::agent_usage::live`), so the tests run one at a
/// time — the session count a test reads is then its own.
static SESSION_LOCK: Mutex<()> = Mutex::new(());

fn one_session_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    match SESSION_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// What this machine's codex account-less sessions have published so
/// far (EXP-909: the registry is keyed by `(agent, profile)`, and every spec
/// here launches account-less).
fn live_usage() -> coding::agent_usage::live::LiveUsage {
    live_usage_on(&coding::profile_id(None))
}

/// The same, for a named account profile.
fn live_usage_on(profile: &str) -> coding::agent_usage::live::LiveUsage {
    coding::agent_usage::live::snapshot(coding::CodingAgent::Codex, profile).unwrap_or_default()
}

#[tokio::test]
async fn a_turn_becomes_tool_calls_narration_a_plan_and_usage() {
    let _session = one_session_at_a_time();
    let (fake, connection) =
        FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    let usage = agent.usage();
    let recorded = Recorded::default();
    let sink = recorded.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                sink.push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            // EXP-772: plan on / plan off is the ONE steerable mode (it rides
            // codex's collaboration setting), and there are no option chips.
            let modes = session.modes.clone().expect("the modes are advertised");
            let ids: Vec<String> =
                modes.available_modes.iter().map(|mode| mode.id.0.to_string()).collect();
            assert_eq!(ids, vec!["plan".to_string(), "bypassPermissions".to_string()]);
            assert_eq!(modes.current_mode_id.0.as_ref(), "bypassPermissions");
            // EXP-877: ONE option, the `model` VALUE with no menu values.
            let options = session.config_options.clone().expect("config options");
            assert_eq!(model_value(&options), Some("gpt-5.4-codex".to_string()));

            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("run the tests")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    let updates = recorded.all();
    let calls: Vec<&SessionUpdate> = updates
        .iter()
        .filter(|update| matches!(update, SessionUpdate::ToolCall(_)))
        .collect();
    let SessionUpdate::ToolCall(call) = calls.first().expect("a tool call") else {
        unreachable!()
    };
    assert_eq!(call.title, "cargo test -p engine");
    assert_eq!(call.kind, ToolKind::Execute);

    // The output rides as CONTENT: the client advertises `terminal: false`.
    let output = updates.iter().any(|update| match update {
        SessionUpdate::ToolCallUpdate(patch) => patch
            .fields
            .content
            .as_ref()
            .is_some_and(|content| matches!(content.first(), Some(ToolCallContent::Content(_)))),
        _ => false,
    });
    assert!(output, "the command output reached the feed");

    assert!(recorded.texts().iter().any(|text| text == "The tests pass."));
    assert!(updates
        .iter()
        .any(|update| matches!(update, SessionUpdate::Plan(plan) if plan.entries.len() == 1)));
    let usage_update = updates.iter().find_map(|update| match update {
        SessionUpdate::UsageUpdate(usage) => Some((usage.used, usage.size)),
        _ => None,
    });
    assert_eq!(usage_update, Some((1200, 200000)));
    // `account/rateLimits/updated` produces no feed event; it feeds the usage
    // sheet's windows instead.
    assert_eq!(usage.windows().len(), 1);
    assert_eq!(usage.windows()[0].percent, 4);
    // `initialized` is mandatory: the app-server answers nothing else until
    // it lands.
    assert!(fake.saw("initialized"));
    assert!(fake.saw("thread/start"));
    // The opt-out list is advisory (a fake ignores it), so the two frames we
    // never read must still produce nothing.
    assert!(recorded
        .texts()
        .iter()
        .all(|text| !text.contains("aGk=") && !text.contains("reverted")));
}

/// A RESUME of an ended ACP run arrives as `session/load`, never
/// `session/new` (`host.rs` routes `ResumeHandle::Acp` there), and it has to
/// come back STEERABLE. Reading the rollout is not enough: without
/// `thread/resume` codex has no live thread, and without the pumps nothing
/// drains its notifications — the first prompt then hangs in `turn/start`
/// forever with no symptom at all.
/// `/new` (contract `steerCommands`): a fresh conversation in the SAME
/// session = a new codex thread. No turn carries the `/new` line; the new
/// thread's id is re-published for the run record (a later resume reopens
/// it), and the next prompt's `turn/start` names it.
#[tokio::test]
async fn a_new_command_starts_a_new_thread_and_the_next_turn_rides_it() {
    let _session = one_session_at_a_time();
    let (fake, connection) =
        FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    let natives: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = natives.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                if let Some(native) = notification
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.get(engine::NATIVE_SESSION_META_KEY))
                    .and_then(Value::as_str)
                {
                    seen.lock().expect("natives").push(native.to_string());
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            assert_eq!(session.session_id.0.as_ref(), "thread_1");
            let cleared = cx
                .send_request(PromptRequest::new(session.session_id.clone(), vec![text(" /new ")]))
                .block_task()
                .await?;
            assert_eq!(cleared.stop_reason, StopReason::EndTurn);
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("run the tests")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    assert_eq!(fake.params_of("thread/start").len(), 2, "the session's start, then /new's");
    let turns = fake.params_of("turn/start");
    assert_eq!(turns.len(), 1, "the /new line is never a turn: {turns:?}");
    assert_eq!(turns[0]["threadId"], "thread_2");
    assert!(!turns[0].to_string().contains("/new"));
    assert_eq!(natives.lock().expect("natives").clone(), vec!["thread_2".to_string()]);
}

#[tokio::test]
async fn a_loaded_thread_resumes_and_its_next_turn_runs() {
    let _session = one_session_at_a_time();
    let (fake, connection) =
        FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    let recorded = Recorded::default();
    let sink = recorded.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                sink.push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let loaded = cx
                .send_request(LoadSessionRequest::new(
                    SessionId::new("thread_1"),
                    PathBuf::from("/work/tree"),
                ))
                .block_task()
                .await?;
            // EXP-877: a resume advertises the same one-value option
            // vocabulary a fresh session does.
            let options = loaded.config_options.clone().expect("config options");
            assert_eq!(model_value(&options), Some("gpt-5.4-codex".to_string()));

            let response = cx
                .send_request(PromptRequest::new(
                    SessionId::new("thread_1"),
                    vec![text("run the tests")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the resumed session runs");

    // History first, then the live thread — and never a NEW one.
    assert!(fake.saw("thread/read"));
    assert!(fake.saw("thread/resume"));
    assert!(!fake.saw("thread/start"), "a resume must not start a new thread");
    // The pumps ran: the turn's notifications became feed updates.
    assert!(recorded.texts().iter().any(|text| text == "The tests pass."));
}

/// EXP-1051: a RESUMED thread's first `thread/tokenUsage/updated` carries the
/// whole replayed transcript as `inputTokens` — no prefix to measure. The bar
/// draws the base the predecessor recorded (`carried_base`, still `measured`:
/// it was, one run earlier), never the transcript minus the estimates.
#[tokio::test]
async fn a_resumed_thread_carries_its_base_instead_of_measuring() {
    let _session = one_session_at_a_time();
    // The fixture's usage frame reports totals only; give it the input halves
    // a real resume reports — the replayed conversation.
    let turn: Vec<Value> = frames("turn.jsonl")
        .into_iter()
        .map(|mut frame| {
            if frame["method"] == "thread/tokenUsage/updated" {
                frame["params"]["tokenUsage"]["last"] =
                    json!({ "inputTokens": 34_000, "cachedInputTokens": 30_000, "outputTokens": 90 });
            }
            frame
        })
        .collect();
    let (fake, connection) = FakeServer::new(vec![turn], Vec::new(), Vec::new());
    let mut spec = spec();
    spec.context_layers = coding::ContextLayers {
        playbook_bytes: 4_000,
        carried_base: Some(coding::CarriedBase {
            tokens: 21_000,
            model: "gpt-5.4-codex".to_string(),
        }),
        ..Default::default()
    };
    let agent = CodexAgent::with_connection(spec, connection);
    let metas: Arc<Mutex<Vec<Value>>> = Arc::default();
    let sink = Arc::clone(&metas);

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                if let Some(frame) = notification
                    .meta
                    .as_ref()
                    .and_then(|meta| meta.get(engine::CONTEXT_LAYOUT_META_KEY))
                {
                    sink.lock().expect("metas").push(frame.clone());
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            cx.send_request(LoadSessionRequest::new(
                SessionId::new("thread_1"),
                PathBuf::from("/work/tree"),
            ))
            .block_task()
            .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    SessionId::new("thread_1"),
                    vec![text("run the tests")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the resumed session runs");

    assert!(fake.saw("thread/resume"));
    let frames = metas.lock().expect("metas").clone();
    assert_eq!(frames.len(), 1, "one context_layout frame per thread");
    let base = &frames[0]["segments"][0];
    assert_eq!(base["key"], "base");
    assert_eq!(base["source"], "measured");
    // The carried 21k, never 34k − 1k off the replayed transcript.
    assert_eq!(base["tokens"], 21_000);
    assert_eq!(frames[0]["segments"][1]["key"], "playbook");
    assert_eq!(frames[0]["segments"][1]["tokens"], 1_000);
}

#[tokio::test]
async fn an_approval_becomes_a_permission_request_and_its_answer_reaches_codex() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(
        vec![frames("approval.jsonl")],
        Vec::new(),
        frames("approval-continued.jsonl"),
    );
    let agent = CodexAgent::with_connection(spec(), connection);
    let asked: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                // The card carries the command as its title and the options
                // carry ACP option ids, never keystrokes (D3).
                if let Ok(mut seen) = seen.lock() {
                    seen.push(request.tool_call.fields.title.clone().unwrap_or_default());
                    seen.extend(
                        request
                            .options
                            .iter()
                            .map(|option| option.option_id.0.to_string()),
                    );
                }
                responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                        PermissionOptionId::new("allow_once"),
                    )),
                ))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("clean the build")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    let asked = asked.lock().expect("the card").clone();
    assert_eq!(asked.first().map(String::as_str), Some("rm -rf build"));
    assert!(asked.contains(&"allow_once".to_string()), "{asked:?}");
    assert!(asked.contains(&"cancel".to_string()), "{asked:?}");
    // The decision has to land on codex, or the turn hangs forever with no
    // symptom at all.
    assert_eq!(fake.answers(), vec![json!({ "decision": "accept" })]);
}

#[tokio::test]
async fn a_cancelled_turn_drops_every_frame_that_arrives_after_it() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(
        vec![frames("interrupt.jsonl"), frames("second-turn.jsonl")],
        frames("interrupt-late.jsonl"),
        Vec::new(),
    );
    let agent = CodexAgent::with_connection(spec(), connection);
    let recorded = Recorded::default();
    let sink = recorded.clone();
    let watcher = recorded.clone();
    let fence = fake.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                sink.push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;

            let prompt = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![text("start something long")],
            ));
            settle(|| watcher.texts().iter().any(|text| text == "before the interrupt")).await;
            cx.send_notification(CancelNotification::new(session.session_id.clone()))?;
            let cancelled = prompt.block_task().await?;
            assert_eq!(cancelled.stop_reason, StopReason::Cancelled);
            settle(|| fence.saw("turn/interrupt")).await;

            // A second turn proves the pump kept running AND, because one pump
            // drains one channel in order, that the late frames were already
            // processed by the time this one's text arrives.
            let second = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("carry on")],
                ))
                .block_task()
                .await?;
            assert_eq!(second.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    let texts = recorded.texts();
    assert!(texts.iter().any(|text| text == "before the interrupt"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "after the fence"), "{texts:?}");
    // THE FENCE: `turn/interrupt` answers `Ok` and codex keeps talking. Three
    // late deltas were measured in the spike; not one may reach the feed.
    assert!(
        texts.iter().all(|text| text != "after the interrupt"),
        "a cancelled turn leaked into the feed: {texts:?}"
    );
}

#[tokio::test]
async fn a_request_for_user_input_becomes_one_elicitation_with_a_property_per_question() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(
        vec![frames("question.jsonl")],
        Vec::new(),
        frames("question-continued.jsonl"),
    );
    let agent = CodexAgent::with_connection(spec(), connection);
    let form: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = form.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, _cx| {
                // ONE elicitation, one property per question: codex sends every
                // question of a request under the same itemId, so a permission
                // request each would collide on the id.
                let ElicitationMode::Form(form) = &request.mode else {
                    panic!("expected a form elicitation");
                };
                if let Ok(mut seen) = seen.lock() {
                    seen.extend(form.requested_schema.properties.keys().cloned());
                }
                let mut content = std::collections::BTreeMap::new();
                content.insert(
                    "q1".to_string(),
                    ElicitationContentValue::String("spaces".to_string()),
                );
                responder.respond(CreateElicitationResponse::new(
                    ElicitationAcceptAction::new().content(content),
                ))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("reformat the file")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    assert_eq!(form.lock().expect("the form").clone(), vec!["q1".to_string()]);
    // The answer goes back keyed by the QUESTION id, in codex's own shape.
    assert_eq!(
        fake.answers(),
        vec![json!({ "answers": { "q1": { "answers": ["spaces"] } } })]
    );
}

#[tokio::test]
async fn steering_supersedes_the_live_turn_and_resolves_both_prompts() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(
        vec![frames("interrupt.jsonl"), frames("steer.jsonl")],
        Vec::new(),
        Vec::new(),
    );
    let agent = CodexAgent::with_connection(spec(), connection);
    let recorded = Recorded::default();
    let sink = recorded.clone();
    let watcher = recorded.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                sink.push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;

            let first = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![text("start something long")],
            ));
            settle(|| watcher.texts().iter().any(|text| text == "before the interrupt")).await;
            // A prompt while a turn is live IS the steer: it rides
            // `turn/steer`, whose expectedTurnId is a precondition.
            let second = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![text("actually, do this instead")],
            ));
            let second = second.block_task().await?;
            assert_eq!(second.stop_reason, StopReason::EndTurn);
            // The prompt parked on the SUPERSEDED turn must resolve too, or a
            // steered session leaks a request that never answers.
            let first = first.block_task().await?;
            assert_eq!(first.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    assert!(fake.saw("turn/steer"));
    assert!(recorded.texts().iter().any(|text| text == "steered mid turn"));
}

#[tokio::test]
async fn the_app_server_going_away_closes_the_connection() {
    let _session = one_session_at_a_time();
    // The crash path: codex is gone (OOM, `kill -9`, the reaper) while the
    // client still holds the connection. Nothing but this close ends the run —
    // the bye, the outbox flush and `coding::end_session` all hang off it, so a
    // connection that stays open is a session that stays "coding now" forever
    // (EXP-746 E1).
    let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    let crashing = fake.clone();

    let driven = Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("run the tests")],
                ))
                .block_task()
                .await?;
            assert_eq!(response.stop_reason, StopReason::EndTurn);
            // Between turns, the way a crash usually lands.
            crashing.crash();
            // The host's own loop: it waits on the adapter and nothing else.
            cx.incoming_closed().await;
            Ok(())
        });

    tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the dead app-server closes the connection")
        .expect("the session runs");
}

/// EXP-754 — a live codex session IS this machine's usage source: every
/// `account/rateLimits/updated` frame publishes into
/// `coding::agent_usage::live` (which is what lets the usage poller skip
/// spawning a second `codex app-server`), and the run's END releases the
/// session slot even though the host still holds the handle — a dead session
/// must stop answering for numbers it can no longer refresh.
#[tokio::test]
async fn a_codex_session_publishes_live_usage_and_detaches_on_end() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    // The handle a host keeps for the whole run: releasing the registry slot
    // is the SESSION's end, not this handle's drop.
    let usage = agent.usage();
    let during = Arc::new(Mutex::new(None));
    let recorded = during.clone();
    let ending = fake.clone();

    let driven = Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![text("run the tests")],
            ))
            .block_task()
            .await?;
            settle(|| !live_usage().windows.is_empty()).await;
            if let Ok(mut slot) = recorded.lock() {
                *slot = Some(live_usage());
            }
            // The session ends the way every run ends: the app-server goes.
            ending.crash();
            cx.incoming_closed().await;
            Ok(())
        });

    tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the session ends")
        .expect("the session runs");

    let during = during
        .lock()
        .expect("the recorded snapshot")
        .clone()
        .expect("a live snapshot");
    assert_eq!(during.windows.first().map(|window| window.percent), Some(4));
    assert_eq!(
        during.windows,
        usage.windows(),
        "the adapter's own slot and the machine registry agree"
    );
    assert!(during.sessions >= 1, "a running session holds a slot");

    // Ended: the slot is back even though `usage` is still alive, and the
    // numbers stay (the collector ages them out by their own stamp).
    settle(|| live_usage().sessions == 0).await;
    assert_eq!(live_usage().windows, usage.windows());
}

/// EXP-909 — a codex run publishes under the LOGIN it spends. The machine's
/// ambient login has its own budget and its own bar, and a turn on a named
/// account must not move it.
#[tokio::test]
async fn a_codex_session_publishes_under_the_account_it_runs_on() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let mut launch = spec();
    launch.options.account = Some("prof-9".to_string());
    let ambient_before = live_usage();
    let agent = CodexAgent::with_connection(launch, connection);
    let during = Arc::new(Mutex::new(None));
    let recorded = during.clone();
    let ending = fake.clone();

    let driven = Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![text("run the tests")],
            ))
            .block_task()
            .await?;
            settle(|| !live_usage_on("prof-9").windows.is_empty()).await;
            if let Ok(mut slot) = recorded.lock() {
                *slot = Some((live_usage_on("prof-9"), live_usage()));
            }
            ending.crash();
            cx.incoming_closed().await;
            Ok(())
        });

    tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the session ends")
        .expect("the session runs");

    let (account, ambient) = during
        .lock()
        .expect("the recorded snapshot")
        .clone()
        .expect("a live snapshot");
    assert!(account.sessions >= 1, "the run's own login holds the slot");
    assert_eq!(account.windows.first().map(|window| window.percent), Some(4));
    assert_eq!(
        ambient.sessions, ambient_before.sessions,
        "the ambient login never knew this run existed"
    );
    assert_eq!(ambient.windows, ambient_before.windows, "nor its numbers");
}

// ---------------------------------------------------------------------------
// EXP-758: handlers off the dispatch loop, the elicitation fence, and what a
// failed turn stops with
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_slow_thread_start_does_not_block_the_dispatch_loop() {
    let _session = one_session_at_a_time();
    // EXP-758: `session/new` is `thread/start` plus up to eight `model/list`
    // pages, each with a 120 s deadline. Run inline it holds the dispatch
    // loop, and a handler on the dispatch loop is a `session/cancel` that
    // cannot be delivered, which is the crate's one hard rule.
    let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    fake.hold("thread/start");
    let agent = CodexAgent::with_connection(spec(), connection);
    let watcher = fake.clone();

    Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let opening = tokio::spawn({
                let cx = cx.clone();
                async move {
                    cx.send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                        .block_task()
                        .await
                }
            });
            settle(|| watcher.saw("thread/start")).await;

            // The app-server has not answered and will not until we say so.
            // Another request has to be dispatched anyway.
            let answered = tokio::time::timeout(
                SETTLE,
                cx.send_request(SetSessionModeRequest::new(
                    SessionId::new("thread_1"),
                    SessionModeId::new("agent"),
                ))
                .block_task(),
            )
            .await;
            assert!(
                answered.is_ok(),
                "a request behind a pending thread/start was never dispatched"
            );
            answered.expect("dispatched").expect("session/set_mode answers");

            watcher.release();
            opening.await.expect("the open task runs").expect("the session opens");
            Ok(())
        })
        .await
        .expect("the session runs");
}

#[tokio::test]
async fn a_cancel_resolves_an_open_question_the_way_it_resolves_an_approval() {
    let _session = one_session_at_a_time();
    // EXP-758: a `requestUserInput` was raised OUTSIDE the cancel fence, so it
    // never entered `in_flight`, so `session/cancel` answered every approval
    // and left this one open, with the app-server waiting on a turn that was
    // already gone.
    let (fake, connection) =
        FakeServer::new(vec![frames("question.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    // A person who never answers: the responder is parked, exactly like an
    // unanswered card on screen.
    let parked: Arc<Mutex<Vec<CreateElicitationRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = parked.clone();
    let watcher = fake.clone();

    let stop = Client
        .v1()
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, _cx| {
                if let Ok(mut seen) = seen.lock() {
                    seen.push(request);
                }
                // Never answered, and never dropped: the fence has to be what
                // resolves this.
                std::mem::forget(responder);
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let prompting = tokio::spawn({
                let cx = cx.clone();
                let session_id = session.session_id.clone();
                async move {
                    cx.send_request(PromptRequest::new(session_id, vec![text("reformat the file")]))
                        .block_task()
                        .await
                }
            });
            settle(|| parked.lock().map(|parked| !parked.is_empty()).unwrap_or(false)).await;
            cx.send_notification(CancelNotification::new(session.session_id.clone()))?;
            // The fence answers the question codex is still waiting on.
            settle(|| !watcher.answers().is_empty()).await;
            let stop = prompting.await.expect("the prompt task runs")?.stop_reason;
            Ok(stop)
        })
        .await
        .expect("the session runs");

    assert_eq!(stop, StopReason::Cancelled);
    // codex's own "no answers" shape, the same one an approval's cancel uses.
    assert_eq!(fake.answers(), vec![json!({ "answers": {} })]);
}

#[tokio::test]
async fn a_failed_turn_stops_terminally_without_claiming_a_refusal() {
    let _session = one_session_at_a_time();
    // EXP-758: `turn/failed` is not the model DECLINING. ACP attaches a
    // behaviour to `Refusal` (the prompt and everything after it leaves the
    // next context) that is simply untrue of a provider error, and codex
    // keeps that history. The error itself already rode the feed.
    let (_fake, connection) =
        FakeServer::new(vec![frames("turn-failed.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    let recorded = Recorded::default();
    let sink = recorded.clone();

    let stop = Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                sink.push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![text("run the tests")],
                ))
                .block_task()
                .await?;
            Ok(response.stop_reason)
        })
        .await
        .expect("the session runs");

    assert_eq!(stop, StopReason::EndTurn);
    assert_ne!(stop, StopReason::Refusal);
    // And the reason is in the feed, which is where it belongs.
    assert!(
        recorded
            .texts()
            .iter()
            .any(|text| text.contains("the model provider returned 500")),
        "{:?}",
        recorded.texts()
    );
}

/// EXP-1280: plan mode is Exponential's flag, never codex's collaboration
/// setting: a mode switch (or the legacy `collaboration_mode` option) moves
/// the published mode and sends NOTHING to the app-server.
#[tokio::test]
async fn plan_mode_is_a_local_flag_never_sent_to_codex() {
    let _session = one_session_at_a_time();
    let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);
    let watcher = fake.clone();
    let modes = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&modes);
    let waited = Arc::clone(&modes);

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                if let SessionUpdate::CurrentModeUpdate(update) = &notification.update {
                    seen.lock().unwrap().push(update.current_mode_id.0.to_string());
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let current = session.modes.as_ref().map(|modes| modes.current_mode_id.0.to_string());
            assert_eq!(current.as_deref(), Some("bypassPermissions"));
            cx.send_request(SetSessionModeRequest::new(session.session_id.clone(), SessionModeId::new("plan")))
                .block_task()
                .await?;
            cx.send_request(SetSessionConfigOptionRequest::new(
                session.session_id.clone(),
                "collaboration_mode",
                SessionConfigOptionValue::value_id("default"),
            ))
            .block_task()
            .await?;
            settle(|| !waited.lock().unwrap().is_empty()).await;
            Ok(())
        })
        .await
        .expect("the connection runs cleanly");

    assert!(!watcher.saw("thread/settings/update"), "plan mode never reaches codex");
    assert_eq!(modes.lock().unwrap().first().map(String::as_str), Some("plan"));
}

/// #EXP-1658: the session's team skills folder reaches codex as ONE extra
/// skills root (`<dir>/.claude/skills`), registered after the handshake and
/// BEFORE `thread/start`; a run without skills never sends the call.
#[tokio::test]
async fn the_skills_folder_is_an_extra_root_before_the_thread_starts() {
    let _session = one_session_at_a_time();
    for skills_dir in [Some(PathBuf::from("/data/skills/row-1")), None] {
        let (fake, connection) = FakeServer::new(Vec::new(), Vec::new(), Vec::new());
        let agent = CodexAgent::with_connection(
            engine::adapters::AdapterSpec { skills_dir: skills_dir.clone(), ..spec() },
            connection,
        );
        Client
            .v1()
            .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
                cx.send_request(
                    InitializeRequest::new(ProtocolVersion::V1)
                        .client_capabilities(ClientCapabilities::new()),
                )
                .block_task()
                .await?;
                cx.send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                    .block_task()
                    .await?;
                Ok(())
            })
            .await
            .expect("the session opens");
        let seen = fake.seen();
        let set = seen.iter().position(|method| method == "skills/extraRoots/set");
        if skills_dir.is_some() {
            let set = set.expect("skills/extraRoots/set sent");
            let start = seen.iter().position(|method| method == "thread/start").expect("thread/start");
            assert!(set < start, "registered before the thread starts: {seen:?}");
            assert_eq!(
                fake.params_of("skills/extraRoots/set"),
                vec![json!({ "extraRoots": ["/data/skills/row-1/.claude/skills"] })]
            );
        } else {
            assert_eq!(set, None, "no skills, no call: {seen:?}");
        }
    }
}

/// #EXP-2312 (EXP-1280's codex half): a prompt asking for a FRESH context (a
/// plan approved "in a fresh context") starts a new thread first, the twin of
/// claude's injected `/clear`, and its turn rides that thread; a plain prompt
/// stays in the running conversation.
#[tokio::test]
async fn a_fresh_context_prompt_starts_a_new_thread_first() {
    let _session = one_session_at_a_time();
    let fresh_turn: Vec<Value> = frames("second-turn.jsonl")
        .into_iter()
        .map(|frame| serde_json::from_str(&frame.to_string().replace("thread_1", "thread_2")).unwrap())
        .collect();
    let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl"), fresh_turn], Vec::new(), Vec::new());
    let agent = CodexAgent::with_connection(spec(), connection);

    Client
        .v1()
        .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(ClientCapabilities::new()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                .block_task()
                .await?;
            let first = cx
                .send_request(PromptRequest::new(session.session_id.clone(), vec![text("plan it")]))
                .block_task()
                .await?;
            assert_eq!(first.stop_reason, StopReason::EndTurn);
            let mut meta = serde_json::Map::new();
            meta.insert(engine::host::FRESH_CONTEXT_META_KEY.to_string(), Value::Bool(true));
            let approved = cx
                .send_request(
                    PromptRequest::new(session.session_id.clone(), vec![text("Plan approved. Go ahead.")])
                        .meta(meta),
                )
                .block_task()
                .await?;
            assert_eq!(approved.stop_reason, StopReason::EndTurn);
            Ok(())
        })
        .await
        .expect("the session runs");

    assert_eq!(fake.params_of("thread/start").len(), 2, "the session's thread, then the fresh one");
    let turns = fake.params_of("turn/start");
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(turns[0]["threadId"], "thread_1");
    assert_eq!(turns[1]["threadId"], "thread_2", "the approved plan runs in the fresh thread");
}

/// #EXP-2312: `/compact <keep>` reaches codex as a developer message injected
/// into the thread right before `thread/compact/start` (which takes no
/// instructions); a bare `/compact` injects nothing. Neither is ever a turn.
#[tokio::test]
async fn compact_instructions_are_injected_before_the_compaction() {
    for (line, injected) in [("/compact keep the open questions", true), (" /compact ", false)] {
        let _session = one_session_at_a_time();
        let (fake, connection) = FakeServer::new(Vec::new(), Vec::new(), Vec::new());
        let agent = CodexAgent::with_connection(spec(), connection);

        Client
            .v1()
            .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
                cx.send_request(
                    InitializeRequest::new(ProtocolVersion::V1)
                        .client_capabilities(ClientCapabilities::new()),
                )
                .block_task()
                .await?;
                let session = cx
                    .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                    .block_task()
                    .await?;
                let done = cx
                    .send_request(PromptRequest::new(session.session_id.clone(), vec![text(line)]))
                    .block_task()
                    .await?;
                assert_eq!(done.stop_reason, StopReason::EndTurn);
                Ok(())
            })
            .await
            .expect("the session runs");

        let seen = fake.seen();
        let compact_at = seen.iter().position(|method| method == "thread/compact/start");
        assert!(compact_at.is_some(), "{seen:?}");
        assert!(!seen.iter().any(|method| method == "turn/start"), "a /compact is never a turn: {seen:?}");
        let injections = fake.params_of("thread/inject_items");
        if injected {
            let inject_at = seen.iter().position(|method| method == "thread/inject_items").unwrap();
            assert!(inject_at < compact_at.unwrap(), "{seen:?}");
            assert_eq!(injections.len(), 1);
            assert_eq!(injections[0]["threadId"], "thread_1");
            assert_eq!(injections[0]["items"][0]["role"], "developer");
            let body = injections[0]["items"][0]["content"][0]["text"].as_str().unwrap_or_default();
            assert!(body.ends_with("keep the open questions"), "{body}");
        } else {
            assert!(injections.is_empty(), "{injections:?}");
        }
    }
}

/// #EXP-2312: the model and effort picked at launch reach codex on the first
/// turn (and the model chip), instead of CODEX_HOME's default. A pick this
/// codex/account does not offer (`model/list`) keeps the thread's model (a
/// ChatGPT account refuses an unlisted one on every turn); an effort the
/// model does not support becomes the model's default; blank keeps the
/// thread's own.
#[tokio::test]
async fn the_launch_model_and_effort_reach_the_first_turn() {
    for (model, effort, want_model, want_effort) in [
        ("gpt-6-luna", "max", "gpt-6-luna", "max"),
        ("gpt-6-luna", "", "gpt-6-luna", "low"),
        ("gpt-5.6-sol", "low", "gpt-5.4-codex", "low"),
        ("gpt-5.4-codex", "minimal", "gpt-5.4-codex", "medium"),
        ("", "", "gpt-5.4-codex", "medium"),
    ] {
        let _session = one_session_at_a_time();
        let (fake, connection) = FakeServer::new(vec![frames("turn.jsonl")], Vec::new(), Vec::new());
        let mut launch = spec();
        launch.options.model = model.to_string();
        launch.options.effort = effort.to_string();
        let agent = CodexAgent::with_connection(launch, connection);
        let chip: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let seen = chip.clone();

        Client
            .v1()
            .connect_with(agent, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
                cx.send_request(
                    InitializeRequest::new(ProtocolVersion::V1)
                        .client_capabilities(ClientCapabilities::new()),
                )
                .block_task()
                .await?;
                let session = cx
                    .send_request(NewSessionRequest::new(PathBuf::from("/work/tree")))
                    .block_task()
                    .await?;
                *seen.lock().unwrap() = session.config_options.as_deref().and_then(model_value);
                cx.send_request(PromptRequest::new(session.session_id.clone(), vec![text("go")]))
                    .block_task()
                    .await?;
                Ok(())
            })
            .await
            .expect("the session runs");

        let turns = fake.params_of("turn/start");
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0]["model"], want_model, "{turns:?}");
        assert_eq!(turns[0]["effort"], want_effort, "{turns:?}");
        assert_eq!(chip.lock().unwrap().as_deref(), Some(want_model));
    }
}
