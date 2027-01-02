//! EXP-746 E2 — the claude adapter driven end to end against a FAKE claude.
//!
//! `tests/fixtures/claude/fake-claude.sh` replays recorded stream-json frames
//! (scrubbed captures from the phase-1 spike) and answers control requests, so
//! these tests exercise the real adapter over the real wire: the argv it
//! spawns, the `session/update` notifications it produces, the permission and
//! elicitation requests it raises, and the control responses it writes back.
//!
//! Everything the adapter WROTE to the CLI is asserted from the fake's stdin
//! log, because the answer that never reaches claude is the failure mode that
//! looks fine from the client side.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CompactionStatus, ContentBlock, CreateElicitationRequest, CreateElicitationResponse,
    ElicitationAcceptAction,
    ElicitationAction, ElicitationContentValue, ElicitationMode, InitializeRequest,
    CancelNotification, ListSessionsRequest, LoadSessionRequest, NewSessionRequest,
    NewSessionResponse, PromptRequest, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionConfigId, SessionConfigKind, SessionConfigOptionValue, SessionConfigSelectOptions,
    SessionModeId,
    SessionNotification, SessionUpdate, SetSessionConfigOptionRequest, SetSessionModeRequest,
    StopReason, TextContent,
};
use agent_client_protocol::{
    on_receive_notification, on_receive_request, Client, Error,
};
use agent_client_protocol::v1::ConnectionTo;
use engine::adapters::claude::ClaudeAgent;
use engine::adapters::{AdapterKind, AdapterSpec};
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");

/// A whole run: what the client saw and what the CLI was told.
struct Run {
    stop_reason: StopReason,
    session: NewSessionResponse,
    updates: Vec<SessionNotification>,
    permissions: Vec<RequestPermissionRequest>,
    elicitations: Vec<CreateElicitationRequest>,
    argv: Vec<String>,
    /// Every line the adapter wrote to claude's stdin, parsed.
    stdin: Vec<Value>,
    /// How many notifications the client had already taken when the
    /// `session/prompt` resolved: anything the adapter published BEFORE the
    /// settle has an index below this, anything after does not.
    updates_at_settle: usize,
}

impl Run {
    /// One short label per notification, so a test asserts the whole stream in
    /// one readable vector instead of index arithmetic.
    fn shape(&self) -> Vec<String> {
        self.updates
            .iter()
            // EXP-784: the native-id / rate-limit `_meta` carriers are not
            // feed rows; `rate_limits()` and `native_ids()` read those.
            .filter(|notification| {
                !matches!(notification.update, SessionUpdate::SessionInfoUpdate(_))
            })
            .map(|notification| shape(&notification.update))
            .collect()
    }

    /// EXP-784: the rate-limit slots the adapter published, in order.
    fn rate_limits(&self) -> Vec<Value> {
        self.updates
            .iter()
            .filter_map(|notification| {
                notification.meta.as_ref()?.get(engine::mapper::RATE_LIMIT_META_KEY).cloned()
            })
            .collect()
    }

    /// The inline API-error rows the adapter published, in order.
    fn api_errors(&self) -> Vec<Value> {
        self.updates
            .iter()
            .filter_map(|notification| {
                notification.meta.as_ref()?.get(engine::mapper::API_ERROR_META_KEY).cloned()
            })
            .collect()
    }

    /// EXP-784: the native session ids re-published mid-run, in order.
    fn native_ids(&self) -> Vec<String> {
        self.updates
            .iter()
            .filter_map(|notification| {
                notification
                    .meta
                    .as_ref()?
                    .get(engine::NATIVE_SESSION_META_KEY)?
                    .as_str()
                    .map(str::to_string)
            })
            .collect()
    }

    /// The adapter's notifications through the ONE mapper: what the relay
    /// would have seen.
    fn wire(&self) -> Vec<Value> {
        let mut mapper = engine::Mapper::new(engine::MapperConfig {
            redactor: Arc::new(steer::Redactor::new(Vec::new())),
            cwd: PathBuf::from("/tmp/worktree"),
            agent: steer::SessionAgent::Claude,
            session_seed: "sess-1".to_string(),
        });
        let mut out = engine::MapOut::default();
        for notification in &self.updates {
            mapper.on_update(notification, &mut out);
        }
        mapper.on_stop(StopReason::EndTurn, &mut out);
        out.wire
            .iter()
            .map(|event| serde_json::to_value(event).expect("an activity event serializes"))
            .collect()
    }

    /// FEED-35: every `blocked` edge the mapper produced for the synced row
    /// (`None` = lifted), in order — one entry per notification that moved
    /// it, as `(window, resetsAt)`.
    fn blocked_edges(&self) -> Vec<Option<(String, Option<String>)>> {
        let mut mapper = engine::Mapper::new(engine::MapperConfig {
            redactor: Arc::new(steer::Redactor::new(Vec::new())),
            cwd: PathBuf::from("/tmp/worktree"),
            agent: steer::SessionAgent::Claude,
            session_seed: "sess-1".to_string(),
        });
        let mut edges = Vec::new();
        for notification in &self.updates {
            let mut out = engine::MapOut::default();
            mapper.on_update(notification, &mut out);
            if let Some(edge) = out.blocked {
                edges.push(edge.map(|wall| (wall.window, wall.resets_at)));
            }
        }
        edges
    }

    fn argv_value(&self, flag: &str) -> Option<&str> {
        let at = self.argv.iter().position(|arg| arg == flag)?;
        self.argv.get(at + 1).map(String::as_str)
    }

    /// The subagent edges the adapter stamped on its no-op tool-call patches,
    /// as `(spawning tool call, status)` in the order the client saw them.
    fn subagent_edges(&self) -> Vec<(String, String)> {
        self.updates
            .iter()
            .filter_map(|notification| {
                let edge = notification.meta.as_ref()?.get("exponentialSubagent")?;
                Some((
                    edge.get("id")?.as_str()?.to_string(),
                    edge.get("status")?.as_str()?.to_string(),
                ))
            })
            .collect()
    }

    /// Where in the stream the client saw the edge reporting `status` for the
    /// tool call `id` — the index the settle is compared against.
    fn subagent_edge_at(&self, id: &str, status: &str) -> Option<usize> {
        self.updates.iter().position(|notification| {
            let Some(edge) =
                notification.meta.as_ref().and_then(|meta| meta.get("exponentialSubagent"))
            else {
                return false;
            };
            edge.get("id").and_then(Value::as_str) == Some(id)
                && edge.get("status").and_then(Value::as_str) == Some(status)
        })
    }

    /// EXP-850 §3: every workflow card the adapter published, in order.
    fn workflow_cards(&self) -> Vec<Value> {
        self.updates
            .iter()
            .filter_map(|notification| {
                notification.meta.as_ref()?.get(engine::WORKFLOW_META_KEY).cloned()
            })
            .collect()
    }

    /// EXP-850 §2: every background-task list the adapter published.
    fn background_task_lists(&self) -> Vec<Value> {
        self.updates
            .iter()
            .filter_map(|notification| {
                notification.meta.as_ref()?.get(engine::BACKGROUND_TASKS_META_KEY).cloned()
            })
            .collect()
    }

    /// EXP-850 §5: the turn-token reports, in order.
    fn turn_tokens(&self) -> Vec<u64> {
        self.updates
            .iter()
            .filter_map(|notification| {
                notification.meta.as_ref()?.get(engine::TURN_TOKENS_META_KEY)?.as_u64()
            })
            .collect()
    }

    /// The control responses the adapter wrote back to claude.
    fn control_responses(&self) -> Vec<&Value> {
        self.stdin
            .iter()
            .filter(|line| line.get("type").and_then(Value::as_str) == Some("control_response"))
            .collect()
    }
}

fn shape(update: &SessionUpdate) -> String {
    match update {
        SessionUpdate::AvailableCommandsUpdate(update) => {
            format!("commands:{}", update.available_commands.len())
        }
        SessionUpdate::ConfigOptionUpdate(update) => {
            format!("config:{}", update.config_options.len())
        }
        SessionUpdate::CurrentModeUpdate(update) => format!("mode:{}", update.current_mode_id.0),
        SessionUpdate::UserMessageChunk(chunk) => format!("user:{}", chunk_text(chunk)),
        SessionUpdate::AgentMessageChunk(chunk) => format!("agent:{}", chunk_text(chunk)),
        SessionUpdate::AgentThoughtChunk(chunk) => format!("thought:{}", chunk_text(chunk)),
        SessionUpdate::ToolCall(call) => format!("tool:{}", call.title),
        SessionUpdate::ToolCallUpdate(update) => match &update.fields.status {
            Some(status) => format!("tool_update:{status:?}"),
            None => "tool_update".to_string(),
        },
        SessionUpdate::UsageUpdate(usage) => format!("usage:{}/{}", usage.used, usage.size),
        SessionUpdate::Plan(plan) => format!("plan:{}", plan.entries.len()),
        other => format!("{other:?}"),
    }
}

fn chunk_text(chunk: &agent_client_protocol::v1::schema::ContentChunk) -> String {
    match &chunk.content {
        ContentBlock::Text(text) => text.text.clone(),
        other => format!("{other:?}"),
    }
}

type PermissionAnswer =
    Arc<dyn Fn(&RequestPermissionRequest) -> RequestPermissionOutcome + Send + Sync>;
type ElicitationAnswer =
    Arc<dyn Fn(&CreateElicitationRequest) -> ElicitationAction + Send + Sync>;

/// Reject every permission unless a test says otherwise.
fn reject_all() -> PermissionAnswer {
    Arc::new(|_request| {
        RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new("reject"))
    })
}

fn pick(option: &'static str) -> PermissionAnswer {
    Arc::new(move |_request| {
        RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option))
    })
}

fn cancel_elicitations() -> ElicitationAnswer {
    Arc::new(|_request| ElicitationAction::Cancel)
}

/// EXP-819: every `ClaudeSession` attaches to the PROCESS-GLOBAL live usage
/// registry (`coding::agent_usage::live`) and most recordings carry a
/// `rate_limit_event` that publishes into it, so the tests run one at a
/// time (as the codex suite does): the session count and the windows a test
/// reads are then its own.
static SESSION_LOCK: Mutex<()> = Mutex::new(());

fn one_session_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    match SESSION_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// What this machine's claude account-less sessions have published
/// so far (EXP-909: the registry is keyed by `(agent, profile)`, and every
/// spec here launches account-less).
fn live_usage() -> coding::agent_usage::live::LiveUsage {
    live_usage_on(&coding::profile_id(None))
}

/// The same, for a named account profile.
fn live_usage_on(profile: &str) -> coding::agent_usage::live::LiveUsage {
    coding::agent_usage::live::snapshot(coding::CodingAgent::Claude, profile).unwrap_or_default()
}

/// Poll `ready` until it holds or the budget is gone.
async fn settle(mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the live usage registry never got there");
}

struct Workdir(PathBuf);

impl Drop for Workdir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A scenario the spike never recorded: frames written into the run's own
/// scratch tree and replayed by the same fake, for an edge the CLI only
/// produces under conditions a capture cannot be coaxed into.
fn synthetic(work: &Path, turn1: &[&str], after_answer: &[&str]) -> PathBuf {
    let dir = work.join("synthetic");
    std::fs::create_dir_all(&dir).expect("a synthetic scenario directory");
    std::fs::copy(Path::new(FIXTURES).join("initialize.jsonl"), dir.join("initialize.jsonl"))
        .expect("the shared initialize response");
    std::fs::write(dir.join("turn1.jsonl"), format!("{}\n", turn1.join("\n")))
        .expect("the turn frames");
    std::fs::write(dir.join("after-answer.jsonl"), format!("{}\n", after_answer.join("\n")))
        .expect("the frames that follow the permission answer");
    dir
}

fn workdir(scenario: &str) -> Workdir {
    let path = std::env::temp_dir()
        .join(format!("exp746-claude-{scenario}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&path).expect("a scratch directory");
    Workdir(path)
}

/// Make sure the fake is executable even in a checkout that lost the bit.
fn fake_claude() -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = Path::new(FIXTURES).join("fake-claude.sh");
    if let Ok(metadata) = std::fs::metadata(&path) {
        let mut permissions = metadata.permissions();
        if permissions.mode() & 0o111 == 0 {
            permissions.set_mode(0o755);
            let _ = std::fs::set_permissions(&path, permissions);
        }
    }
    path
}

fn spec(scenario: &str, work: &Path, plan_mode: bool) -> AdapterSpec {
    spec_at(&Path::new(FIXTURES).join(scenario), work, plan_mode)
}

/// The same launch against an arbitrary scenario directory, so a test can
/// hand the fake SYNTHETIC frames it wrote itself for an edge no recording
/// holds (it must carry its own `initialize.jsonl`: the fake's fallback to
/// `../initialize.jsonl` only reaches inside the fixture tree).
fn spec_at(scenario_dir: &Path, work: &Path, plan_mode: bool) -> AdapterSpec {
    spec_env(scenario_dir, work, plan_mode, &[])
}

/// [`spec_at`] with extra RUN-scoped environment (the adapter reads it off
/// its OWN spawn env, so one test can never change another's).
fn spec_env(
    scenario_dir: &Path,
    work: &Path,
    plan_mode: bool,
    extra: &[(&str, &str)],
) -> AdapterSpec {
    let mut spawn = terminal::pty::SpawnSpec::new(fake_claude().display().to_string())
        .cwd(work)
        // Transcripts are looked up in the CHILD's config dir, so `session/list`
        // and `session/load` read the run's own scratch tree, never the
        // developer's real ~/.claude.
        .env("CLAUDE_CONFIG_DIR", work.join("claude-config").display().to_string())
        .env("EXP_FAKE_CLAUDE_DIR", scenario_dir.display().to_string())
        .env("EXP_FAKE_CLAUDE_ARGV", work.join("argv.txt").display().to_string())
        .env("EXP_FAKE_CLAUDE_STDIN", work.join("stdin.jsonl").display().to_string())
        // The key the inline --mcp-config resolves through `${EXP_MCP_TOKEN}`.
        .env(coding::MCP_TOKEN_ENV, "expu_test-key");
    for (key, value) in extra {
        spawn = spawn.env(*key, *value);
    }
    AdapterSpec {
        kind: AdapterKind::Claude,
        agent: coding::CodingAgent::Claude,
        spawn,
        options: coding::LaunchOptions {
            agent: coding::CodingAgent::Claude,
            model: "opus".to_string(),
            effort: String::new(),
            plan_mode,
            subagent_model: String::new(),
            mcp_server_ids: Vec::new(),
            account: None,
            computer_use: None,
            computer_place: Default::default(),
        },
        mcp: coding::AgentMcp::ClaudeInline {
            url: "https://app.example/api/mcp".to_string(),
            session_id: Some("row-1".to_string()),
        },
        servers: Vec::new(),
        cwd: work.to_path_buf(),
        session_id: "row-1".to_string(),
        prompt: None,
        resume: None,
        replay: false,
        personal_key: Some("expu_test-key".to_string()),
        reaper_settings_path: Some(work.join("claude-hooks/1/row-1.settings.json")),
        system_append: coding::skill::system_append(None),
        context_layers: coding::ContextLayers::default(),
        name_conversation: false,
        skills_dir: None,
        aside: false,
        exit: engine::ChildExitLink::new(),
    }
}

/// [`drive`] over several sequential prompts (`turn1.jsonl`, `turn2.jsonl`,
/// …); `stop_reason` and `updates_at_settle` are the LAST turn's.
async fn drive_turns(
    scenario: &str,
    work: &Path,
    prompts: &[&str],
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
) -> Run {
    drive_turns_with(scenario, work, prompts, permission, elicitation, |_| {}).await
}

/// [`drive_turns`] with the run's [`AdapterSpec`] tweaked first — the seam
/// EXP-1051 uses to hand the adapter a known set of context layers, since the
/// bar's `base` is only meaningful against what the launcher put there.
async fn drive_turns_with(
    scenario: &str,
    work: &Path,
    prompts: &[&str],
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
    tweak: impl FnOnce(&mut AdapterSpec),
) -> Run {
    let scenario_dir = Path::new(FIXTURES).join(scenario);
    let mut spec = spec_at(&scenario_dir, work, false);
    tweak(&mut spec);
    let adapter = ClaudeAgent::new(spec).expect("the adapter builds");
    let updates: Arc<Mutex<Vec<SessionNotification>>> = Arc::new(Mutex::new(Vec::new()));
    let permissions: Arc<Mutex<Vec<RequestPermissionRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let elicitations: Arc<Mutex<Vec<CreateElicitationRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_updates = updates.clone();
    let seen_permissions = permissions.clone();
    let seen_elicitations = elicitations.clone();
    let settled_at: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let counted_updates = updates.clone();
    let count_at_settle = settled_at.clone();
    let prompts: Vec<String> = prompts.iter().map(|prompt| prompt.to_string()).collect();

    let driven = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                seen_updates.lock().expect("updates").push(notification);
                Ok(())
            },
            on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                seen_permissions.lock().expect("permissions").push(request.clone());
                let outcome = permission(&request);
                responder.respond(RequestPermissionResponse::new(outcome))
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, _cx| {
                seen_elicitations.lock().expect("elicitations").push(request.clone());
                let action = elicitation(&request);
                responder.respond(CreateElicitationResponse::new(action))
            },
            on_receive_request!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let mut stop_reason = StopReason::EndTurn;
            for prompt in prompts {
                let response = cx
                    .send_request(PromptRequest::new(
                        session.session_id.clone(),
                        vec![ContentBlock::Text(TextContent::new(prompt))],
                    ))
                    .block_task()
                    .await?;
                stop_reason = response.stop_reason;
            }
            *count_at_settle.lock().expect("the settle count") =
                counted_updates.lock().expect("updates").len();
            Ok::<_, Error>((session, stop_reason))
        });
    let (session, stop_reason) = tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the turns settle inside the budget")
        .expect("the connection runs cleanly");
    let argv = std::fs::read_to_string(work.join("argv.txt"))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default();
    let stdin = std::fs::read_to_string(work.join("stdin.jsonl"))
        .map(|text| text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
        .unwrap_or_default();
    let updates = updates.lock().expect("updates").clone();
    let permissions = permissions.lock().expect("permissions").clone();
    let elicitations = elicitations.lock().expect("elicitations").clone();
    let updates_at_settle = *settled_at.lock().expect("the settle count");
    Run {
        stop_reason,
        session,
        updates,
        permissions,
        elicitations,
        argv,
        stdin,
        updates_at_settle,
    }
}

async fn drive(
    scenario: &str,
    work: &Path,
    prompt: &str,
    plan_mode: bool,
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
) -> Run {
    drive_at(&Path::new(FIXTURES).join(scenario), work, prompt, plan_mode, permission, elicitation)
        .await
}

async fn drive_at(
    scenario_dir: &Path,
    work: &Path,
    prompt: &str,
    plan_mode: bool,
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
) -> Run {
    drive_env(scenario_dir, work, prompt, plan_mode, &[], permission, elicitation).await
}

/// #EXP-2884: a pressure reader that sees none. The default reads the HOST's
/// cgroups, and on a loaded runner (mint's expbg.slice near its cap) a failed
/// silent start then names the memory pressure instead of the silent CLI.
/// Only the memory-pressure test reads a (fake) cgroup tree of its own.
fn no_pressure() -> engine::adapters::claude::PressureReader {
    Arc::new(|_pid| None)
}

async fn drive_env(
    scenario_dir: &Path,
    work: &Path,
    prompt: &str,
    plan_mode: bool,
    env: &[(&str, &str)],
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
) -> Run {
    drive_spec(spec_env(scenario_dir, work, plan_mode, env), work, prompt, permission, elicitation)
        .await
}

/// [`drive_env`] over a ready-made spec, for a test that needs a field the
/// spec builders do not take (FEED-73: the team MCP `servers`).
async fn drive_spec(
    spec: AdapterSpec,
    work: &Path,
    prompt: &str,
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
) -> Run {
    drive_spec_until(spec, work, prompt, permission, elicitation, |_| true).await
}

/// The fake's stdin log, parsed (blank and partial lines skipped).
fn logged_stdin(work: &Path) -> Vec<Value> {
    std::fs::read_to_string(work.join("stdin.jsonl"))
        .map(|text| {
            text.lines()
                .filter(|line| !line.trim().is_empty())
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// [`drive_spec`] that, once the prompt resolves, holds the connection (and
/// with it the fake) open until the fake's stdin log satisfies `logged`.
///
/// EXP-1304: a write the adapter makes from a SPAWNED task (the plan
/// approval's `set_permission_mode`) can land after the turn settles; the
/// teardown then closes stdin and SIGTERMs the fake before it reads the line,
/// so a log read at teardown missed it on a loaded runner. The run's own
/// 30 s budget is the safety net.
async fn drive_spec_until(
    spec: AdapterSpec,
    work: &Path,
    prompt: &str,
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
    logged: fn(&[Value]) -> bool,
) -> Run {
    drive_spec_meta(spec, work, prompt, None, permission, elicitation, logged).await
}

/// [`drive_spec_until`] whose prompt carries a `_meta` (#EXP-2631).
async fn drive_spec_meta(
    spec: AdapterSpec,
    work: &Path,
    prompt: &str,
    meta: Option<serde_json::Map<String, Value>>,
    permission: PermissionAnswer,
    elicitation: ElicitationAnswer,
    logged: fn(&[Value]) -> bool,
) -> Run {
    let log_dir = work.to_path_buf();
    let adapter = ClaudeAgent::new(spec).expect("the adapter builds").with_pressure_reader(no_pressure());
    let updates: Arc<Mutex<Vec<SessionNotification>>> = Arc::new(Mutex::new(Vec::new()));
    let permissions: Arc<Mutex<Vec<RequestPermissionRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let elicitations: Arc<Mutex<Vec<CreateElicitationRequest>>> = Arc::new(Mutex::new(Vec::new()));

    let seen_updates = updates.clone();
    let seen_permissions = permissions.clone();
    let seen_elicitations = elicitations.clone();
    // Read the moment the prompt resolves, so a test can tell an update the
    // adapter published BEFORE the settle from one it published after.
    let settled_at: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let counted_updates = updates.clone();
    let count_at_settle = settled_at.clone();
    let prompt = prompt.to_string();

    let driven = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                seen_updates.lock().expect("updates").push(notification);
                Ok(())
            },
            on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                seen_permissions.lock().expect("permissions").push(request.clone());
                let outcome = permission(&request);
                responder.respond(RequestPermissionResponse::new(outcome))
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, _cx| {
                seen_elicitations.lock().expect("elicitations").push(request.clone());
                let action = elicitation(&request);
                responder.respond(CreateElicitationResponse::new(action))
            },
            on_receive_request!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let request = PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new(prompt))],
            );
            let request = match meta {
                Some(meta) => request.meta(meta),
                None => request,
            };
            let response = cx.send_request(request).block_task().await?;
            *count_at_settle.lock().expect("the settle count") =
                counted_updates.lock().expect("updates").len();
            while !logged(&logged_stdin(&log_dir)) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Ok::<_, Error>((session, response))
        });

    let (session, response) = tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the run finishes inside the budget")
        .expect("the connection runs cleanly");

    let argv = std::fs::read_to_string(work.join("argv.txt"))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default();
    let stdin = logged_stdin(work);

    let updates_at_settle = *settled_at.lock().expect("the settle count");
    let updates = std::mem::take(&mut *updates.lock().expect("updates"));

    Run {
        stop_reason: response.stop_reason,
        session,
        updates,
        permissions: Arc::try_unwrap(permissions)
            .expect("one owner")
            .into_inner()
            .expect("permissions"),
        elicitations: Arc::try_unwrap(elicitations)
            .expect("one owner")
            .into_inner()
            .expect("elicitations"),
        argv,
        stdin,
        updates_at_settle,
    }
}

#[tokio::test]
async fn a_plain_turn_streams_once_and_settles_on_end_turn() {
    let _session = one_session_at_a_time();
    let work = workdir("basic");
    let run = drive(
        "basic",
        &work.0,
        "Reply with the single word ok.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    // The consolidated `assistant` message repeats the text that already
    // streamed as deltas: it is diffed against what streamed and only the
    // remainder is forwarded, so "ok" appears exactly once.
    assert_eq!(
        run.shape(),
        vec![
            "commands:2".to_string(),
            // EXP-877: exactly ONE option, the `model` VALUE (EXP-772 took
            // effort / fast / agent away and they stay away).
            "config:1".to_string(),
            // No mode event: the init frame reports the CLI's own spelling
            // (`auto`), which clamps to the `bypassPermissions` this run
            // already started in. Only the two modes `available_modes`
            // advertises are ever announced.
            "user:Reply with the single word ok.".to_string(),
            "usage:18201/1000000".to_string(),
            "agent:ok".to_string(),
            "usage:18201/1000000".to_string(),
            "usage:18201/1000000".to_string(),
        ]
    );
    // The catalog is filtered twice over: `doctor` is terminal-only (the init
    // frame says so, which is why the catalog is re-filtered when it lands)
    // and `clear` is on the hard-coded unsupported list.
    // EXP-784: the init frame's session id differs from the pinned one in a
    // replayed capture, so a native-id re-record (a no-op
    // `session_info_update`) may precede the catalog.
    let first_catalog = run
        .updates
        .iter()
        .find(|notification| !matches!(notification.update, SessionUpdate::SessionInfoUpdate(_)))
        .expect("an update past the id re-record");
    match &first_catalog.update {
        SessionUpdate::AvailableCommandsUpdate(update) => {
            let names: Vec<&str> = update
                .available_commands
                .iter()
                .map(|command| command.name.as_str())
                .collect();
            assert_eq!(names, vec!["compact", "context"]);
        }
        other => panic!("expected the command list, got {other:?}"),
    }
}

/// FEED-35/37 (the 2026-09-10 incident): claude files `allowed_warning`
/// on a turn that works fine — here on the WEEKLY window, with that window's
/// reset (FEED-34's measured pair). The slot shows it (the viewer's usage
/// hint); the synced row is NEVER walled by it, so no teammate's list, no
/// parent agent and no `sessions_get` reads a healthy run as blocked.
#[tokio::test]
async fn a_usage_warning_never_walls_the_row() {
    let _session = one_session_at_a_time();
    let work = workdir("rate-limit-warning");
    let run = drive(
        "rate-limit-warning",
        &work.0,
        "Reply with the single word ok.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert_eq!(run.stop_reason, StopReason::EndTurn);
    assert_eq!(
        run.rate_limits(),
        vec![serde_json::json!({
            "status": "allowed_warning",
            "resetsAt": 1_789_549_200_000i64,
            "window": "weekly"
        })],
        "the slot carries the warning and the window its reset belongs to"
    );
    assert!(
        run.blocked_edges().iter().all(Option::is_none),
        "a warning is never a wall: {:?}",
        run.blocked_edges()
    );
    // And the plain `allowed` frame of an ordinary turn never touches it.
    let plain = workdir("basic");
    let run = drive("basic", &plain.0, "Reply with the single word ok.", false, reject_all(), cancel_elicitations()).await;
    assert!(run.blocked_edges().iter().all(Option::is_none), "{:?}", run.blocked_edges());
}

/// #EXP-1658: the session's team skills folder rides the argv as an
/// `--add-dir` (claude loads its `.claude/skills/*` unprefixed); a run
/// without skills carries no `--add-dir` at all.
#[tokio::test]
async fn the_skills_folder_rides_the_argv_as_an_add_dir() {
    let _session = one_session_at_a_time();
    let work = workdir("argv-skills");
    let skills = work.0.join("skills-row-1");
    let spec = AdapterSpec { skills_dir: Some(skills.clone()), ..spec("basic", &work.0, false) };
    let run = drive_spec(spec, &work.0, "Reply with the single word ok.", reject_all(), cancel_elicitations()).await;
    assert_eq!(run.argv_value("--add-dir"), Some(skills.display().to_string().as_str()));
    assert!(!run.argv.iter().any(|arg| arg == "--plugin-dir"));

    let bare = workdir("argv-no-skills");
    let run = drive(
        "basic",
        &bare.0,
        "Reply with the single word ok.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert!(!run.argv.iter().any(|arg| arg == "--add-dir"));
}

#[tokio::test]
async fn the_argv_pins_the_permission_mode_and_the_reaper_anchor() {
    let _session = one_session_at_a_time();
    let work = workdir("argv");
    let run = drive(
        "basic",
        &work.0,
        "Reply with the single word ok.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    // The SDK base array, in the SDK's own order.
    assert_eq!(run.argv[0], "-p");
    assert_eq!(run.argv_value("--output-format"), Some("stream-json"));
    assert_eq!(run.argv_value("--input-format"), Some("stream-json"));
    assert!(run.argv.iter().any(|arg| arg == "--include-partial-messages"));
    assert!(run.argv.iter().any(|arg| arg == "--replay-user-messages"));
    // Without this the CLI never sends can_use_tool and the whole permission
    // surface dies silently.
    assert_eq!(run.argv_value("--permission-prompt-tool"), Some("stdio"));
    // ALWAYS pinned: absent, the user's own settings default wins and an
    // `auto` machine never asks (measured in the spike).
    assert_eq!(run.argv_value("--permission-mode"), Some("bypassPermissions"));
    assert!(run.argv.iter().any(|arg| arg == "--allow-dangerously-skip-permissions"));
    // The reaper's only process-selection anchor (EXP-300).
    assert!(run
        .argv_value("--settings")
        .is_some_and(|path| path.contains("claude-hooks/1/row-1.settings.json")));
    // #FEED-308: the MCP document rides a FILE beside the settings file
    // (never argv: Windows' command line ends at 32,767 characters), with
    // the key left as an env reference.
    let mcp_file = run.argv_value("--mcp-config").expect("--mcp-config is emitted");
    assert!(mcp_file.contains("claude-hooks/1/mcp-") && mcp_file.ends_with(".json"), "{mcp_file}");
    let mcp = std::fs::read_to_string(mcp_file).expect("the MCP document is written");
    assert!(mcp.contains("${EXP_MCP_TOKEN}"), "the key must not land on disk: {mcp}");
    assert!(mcp.contains("X-Exp-Session-Id"));
    assert!(!mcp.contains("expu_test-key"));
    assert!(run.argv.iter().any(|arg| arg == "--strict-mcp-config"));
    // EXP-763: the run playbook, appended to the system prompt, as a file
    // too (#FEED-308).
    let prompt_file = run.argv_value("--append-system-prompt-file").expect("--append-system-prompt-file is emitted");
    assert!(prompt_file.contains("claude-hooks/1/prompt-") && prompt_file.ends_with(".md"), "{prompt_file}");
    assert!(std::fs::read_to_string(prompt_file).expect("the append is written").starts_with(coding::skill::RUN_SKILL.lines().next().unwrap()));
    assert!(!run.argv.iter().any(|arg| arg == "--append-system-prompt"));
    assert!(run.argv.iter().all(|arg| arg.len() < 1024), "no text rides the argv: {:?}", run.argv);
    // EXP-784: the `--session-id` pin is claude's OWN uuid, decoupled from
    // the ACP session id (a `/clear` moves the former, never the latter);
    // it reaches the run record through the response's `_meta`.
    let pinned = run
        .argv
        .iter()
        .find_map(|arg| arg.strip_prefix("--session-id="))
        .expect("--session-id= is pinned");
    assert_ne!(pinned, run.session.session_id.0.as_ref());
    assert!(uuid::Uuid::parse_str(pinned).is_ok(), "{pinned}");
    assert_eq!(
        run.session.meta.as_ref().and_then(|meta| meta.get(engine::NATIVE_SESSION_META_KEY)),
        Some(&serde_json::json!(pinned))
    );
    // EXP-784: subagent prose reaches stdout only with this flag.
    assert!(run.argv.iter().any(|arg| arg == "--forward-subagent-text"));
    // Env: the session-state backstop on, the entrypoint label never claimed.
    assert!(run.argv.iter().any(|arg| arg == "env:CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS=1"));
    // #FEED-227: a turn that called session_self (quiet) or show may end silently.
    assert!(run.argv.iter().any(|arg| arg
        == "env:CLAUDE_CODE_TERMINAL_MCP_TOOLS=mcp__exponential__exponential_session_self,mcp__exponential__exponential_show"));
    // #EXP-1828: Claude Code's silent-turn reminder is off (it looped a quiet
    // team agent 17 times).
    assert!(run.argv.iter().any(|arg| arg == "env:CLAUDE_CODE_SILENT_TURN_REMINDER=0"));
    // Never SET by the adapter (the SDK claims `sdk-ts`; we do not): whatever
    // the child reports is what it inherited from this process.
    let inherited = std::env::var("CLAUDE_CODE_ENTRYPOINT").unwrap_or_default();
    assert!(run
        .argv
        .iter()
        .any(|arg| arg == &format!("env:CLAUDE_CODE_ENTRYPOINT={inherited}")));
    assert!(run.argv.iter().any(|arg| arg == "env:EXP_MCP_TOKEN=expu_test-key"));
}

#[tokio::test]
async fn the_new_session_response_carries_the_modes_and_the_config_options() {
    let _session = one_session_at_a_time();
    let work = workdir("config");
    let run = drive(
        "basic",
        &work.0,
        "Reply with the single word ok.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    let modes = run.session.modes.as_ref().expect("modes are advertised");
    let ids: Vec<String> =
        modes.available_modes.iter().map(|mode| mode.id.0.to_string()).collect();
    // EXP-772: plan on, plan off, and nothing else.
    assert_eq!(ids, vec!["plan".to_string(), "bypassPermissions".to_string()]);
    assert_eq!(modes.current_mode_id.0.as_ref(), "bypassPermissions");

    // …and exactly ONE option chip: the `model` VALUE, with NO menu values
    // (EXP-877 — a switch is `/model <alias>` typed as a message; effort /
    // fast / agent left the mid-session steering UI for good in EXP-772).
    let options = run.session.config_options.as_ref().expect("config options");
    assert_eq!(options.len(), 1, "{options:?}");
    assert_eq!(options[0].id.0.as_ref(), "model");
    let SessionConfigKind::Select(select) = &options[0].kind else {
        panic!("the model option is a select: {options:?}");
    };
    // The fixture's CLI reports `claude-opus-4-6`, which folds onto the alias
    // the composer offers.
    assert_eq!(select.current_value.0.as_ref(), "opus");
    assert_eq!(
        select.options,
        SessionConfigSelectOptions::Ungrouped(Vec::new()),
        "the wire carries a value, never a menu"
    );
}

#[tokio::test]
async fn a_permission_reaches_the_client_and_its_answer_reaches_the_cli() {
    let _session = one_session_at_a_time();
    let work = workdir("permission");
    let run = drive(
        "permission",
        &work.0,
        "Run exactly this shell command and nothing else",
        false,
        pick("allow-once"),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    // EXP-772: permissions are bypassed in every mode, so an ordinary tool is
    // allowed HERE — no card ever reaches the client.
    assert!(run.permissions.is_empty(), "{:?}", run.permissions);
    let answer = run.control_responses().first().copied().expect("an answer went back");
    let payload = &answer["response"]["response"];
    assert_eq!(payload["behavior"], serde_json::json!("allow"));
    assert_eq!(payload["decisionClassification"], serde_json::json!("user_temporary"));
    assert_eq!(payload["toolUseID"], serde_json::json!("toolu_01U7SzXzR2hsSy8k3Yuei2Dq"));
    // The input goes back verbatim: nothing rewrote what the model asked for.
    assert_eq!(payload["updatedInput"]["command"], serde_json::json!("rm -f /work/tree/x"));
}

/// EXP-772: the CLI replays MACHINERY as `user` entries — system reminders,
/// hook and task notifications, local-command echoes, the summary a
/// compaction hands the fresh context. None of it may reach a feed as the
/// human's own words; a real turn beside them still does.
#[tokio::test]
async fn replayed_machinery_never_becomes_a_user_message() {
    let _session = one_session_at_a_time();
    let work = workdir("user-filter");
    let scenario = synthetic(
        &work.0,
        &[
            r#"{"type":"system","subtype":"init","cwd":"/work/tree","session_id":"11111111-2222-3333-4444-555555555555","tools":["Bash"],"model":"claude-opus-5[1m]","permissionMode":"bypassPermissions","slash_commands":["compact"],"agents":[],"uuid":"00000000-0000-4000-8000-000000000001"}"#,
            r#"{"type":"user","isMeta":true,"message":{"content":[{"type":"text","text":"The user opened a file."}]},"session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000002"}"#,
            r#"{"type":"user","isCompactSummary":true,"message":{"content":[{"type":"text","text":"Summary of the conversation so far."}]},"session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000003"}"#,
            r#"{"type":"user","message":{"content":[{"type":"text","text":"<system-reminder>Never do that.</system-reminder>"},{"type":"text","text":"and now the migration"}]},"session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000004"}"#,
            r#"{"type":"user","message":{"content":[{"type":"text","text":"<task-notification>agent finished</task-notification>"}]},"session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000005"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Done.","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000006","queued_turn_count":0}"#,
        ],
        &[],
    );
    let run = drive_at(
        &scenario,
        &work.0,
        "Start the migration.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    let users: Vec<String> = run
        .updates
        .iter()
        .map(|notification| shape(&notification.update))
        .filter(|shape| shape.starts_with("user:"))
        .collect();
    assert_eq!(users, vec!["user:and now the migration".to_string()], "{users:?}");
}

/// FEED-73: a call against a team MCP server carries whose connection it
/// acts as (`as Chris` for the shared `linear_as_chris` entry, `as Danny`
/// for the launcher's own) into the tool row's detail; `exponential` and
/// built-in tools carry none.
#[tokio::test]
async fn a_team_mcp_call_names_the_member_it_acts_as() {
    let _session = one_session_at_a_time();
    let work = workdir("mcp-actor");
    let tool_use = |id: &str, name: &str| {
        format!(
            r#"{{"type":"assistant","message":{{"model":"claude-opus-5","id":"msg_{id}","type":"message","role":"assistant","content":[{{"type":"tool_use","id":"{id}","name":"{name}","input":{{"title":"x"}}}}],"stop_reason":null,"usage":{{"input_tokens":2,"output_tokens":4}}}},"parent_tool_use_id":null,"session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-0000000000{}"}}"#,
            &id[id.len() - 2..]
        )
    };
    let frames = [
        r#"{"type":"system","subtype":"init","cwd":"/work/tree","session_id":"11111111-2222-3333-4444-555555555555","tools":["Bash"],"model":"claude-opus-5[1m]","permissionMode":"bypassPermissions","slash_commands":["compact"],"agents":[],"uuid":"00000000-0000-4000-8000-000000000001"}"#.to_string(),
        tool_use("toolu_11", "mcp__linear_as_chris__create_comment"),
        tool_use("toolu_12", "mcp__linear__create_comment"),
        tool_use("toolu_13", "mcp__exponential__exponential_issues_get"),
        r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Done.","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000099","queued_turn_count":0}"#.to_string(),
    ];
    let frames: Vec<&str> = frames.iter().map(String::as_str).collect();
    let scenario = synthetic(&work.0, &frames, &[]);
    let server = |name: &str, actor: &str, shared: bool| coding::McpServerWire {
        id: "s-lin".to_string(),
        name: name.to_string(),
        transport: coding::McpWireTransport::Http { url: "https://l/mcp".to_string() },
        headers: Vec::new(),
        token_env: None,
        env: Vec::new(),
        actor: Some(api::mcp_servers::McpActor {
            user_id: format!("u-{actor}"),
            name: actor.to_string(),
            shared,
        }),
    };
    let mut spec = spec_at(&scenario, &work.0, false);
    spec.servers = vec![server("linear", "Danny", false), server("linear_as_chris", "Chris", true)];
    let run = drive_spec(spec, &work.0, "Comment.", reject_all(), cancel_elicitations()).await;

    let wire = run.wire();
    let detail = |id: &str| {
        wire.iter()
            .find(|event| event["kind"] == "tool" && event["id"] == id)
            .unwrap_or_else(|| panic!("a tool row for {id}: {wire:?}"))["detail"]
            .clone()
    };
    assert_eq!(detail("toolu_11"), serde_json::json!("as Chris"));
    assert_eq!(detail("toolu_12"), serde_json::json!("as Danny"));
    assert_ne!(detail("toolu_13"), serde_json::json!("as Danny"));
    assert_ne!(detail("toolu_13"), serde_json::json!("as Chris"));
}

/// EXP-772: even in PLAN mode an ordinary tool is allowed right here — the
/// only two dialogs left are the plan approval and a question. `reject_all`
/// would refuse a card if one were raised, and the CLI would see a deny.
#[tokio::test]
async fn a_tool_in_plan_mode_is_auto_allowed_without_a_card() {
    let _session = one_session_at_a_time();
    let work = workdir("plan-auto-allow");
    let scenario = synthetic(
        &work.0,
        &[
            r#"{"type":"system","subtype":"init","cwd":"/work/tree","session_id":"11111111-2222-3333-4444-555555555555","tools":["Bash"],"model":"claude-opus-5[1m]","permissionMode":"plan","slash_commands":["compact"],"agents":[],"uuid":"00000000-0000-4000-8000-000000000001"}"#,
            r#"{"type":"control_request","request_id":"0f1c2d3e-4a5b-6c7d-8e9f-000000000009","request":{"subtype":"can_use_tool","tool_name":"Bash","display_name":"Bash","input":{"command":"rg todo","description":"Search for todos"},"description":"Search for todos","tool_use_id":"toolu_theplanmodebash"}}"#,
        ],
        &[
            r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Searched.","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000004","queued_turn_count":0}"#,
        ],
    );
    let run = drive_at(
        &scenario,
        &work.0,
        "Look for todos, then plan.",
        true,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    assert!(run.permissions.is_empty(), "{:?}", run.permissions);
    let answer = run.control_responses().first().copied().expect("an answer went back");
    let payload = &answer["response"]["response"];
    assert_eq!(payload["behavior"], serde_json::json!("allow"));
    assert_eq!(payload["toolUseID"], serde_json::json!("toolu_theplanmodebash"));
}

/// EXP-1280: plan mode is Exponential's (the runbook + the server's
/// `pr_open` gate): a plan launch runs the CLI in `bypassPermissions` with
/// the dangerous flag, and an `ExitPlanMode` the model still calls is a
/// plain allow: no card, no mode switch on the CLI.
#[tokio::test]
async fn a_plan_launch_runs_full_access_and_exit_plan_mode_is_a_plain_allow() {
    let _session = one_session_at_a_time();
    let work = workdir("plan-argv");
    let run = drive(
        "plan",
        &work.0,
        "Append world to note.txt. Plan first.",
        true,
        pick("reject"),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.argv_value("--permission-mode"), Some("bypassPermissions"));
    assert!(run.argv.iter().any(|arg| arg == "--allow-dangerously-skip-permissions"));
    assert!(run.permissions.is_empty(), "no plan card from the CLI");
    let answer = run.control_responses().first().copied().expect("an answer went back");
    assert_eq!(answer["response"]["response"]["behavior"], serde_json::json!("allow"));
}

/// EXP-1501: a tool_use block's input streaming (`input_json_delta`) is the
/// agent working — the adapter publishes `writing` when the block opens and
/// clears it when the block closes, so a 54 s plan card is never silence.
#[tokio::test]
async fn a_streaming_tool_input_publishes_writing_until_its_block_closes() {
    let _session = one_session_at_a_time();
    let work = workdir("writing");
    let sid = "11111111-2222-3333-4444-555555555555";
    let stream = |n: u32, event: &str| {
        format!(
            r#"{{"type":"stream_event","event":{event},"parent_tool_use_id":null,"session_id":"{sid}","uuid":"00000000-0000-4000-8000-0000000001{n:02}"}}"#
        )
    };
    let lines = [
        format!(
            r#"{{"type":"system","subtype":"init","cwd":"/work/tree","session_id":"{sid}","tools":["Write"],"model":"claude-opus-5[1m]","permissionMode":"bypassPermissions","slash_commands":[],"agents":[],"uuid":"00000000-0000-4000-8000-000000000001"}}"#
        ),
        stream(1, r#"{"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5","usage":{"input_tokens":1,"output_tokens":1}}}"#),
        stream(2, r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_w1","name":"Write","input":{}}}"#),
        stream(3, r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"file_path\":"}}"#),
        stream(4, r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"a.txt\"}"}}"#),
        stream(5, r#"{"type":"content_block_stop","index":0}"#),
        format!(
            r#"{{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Done.","session_id":"{sid}","uuid":"00000000-0000-4000-8000-000000000009","queued_turn_count":0}}"#
        ),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let scenario = synthetic(&work.0, &lines, &[]);
    let run = drive_at(&scenario, &work.0, "Write a.txt.", false, reject_all(), cancel_elicitations())
        .await;

    let writing: Vec<Value> = run
        .updates
        .iter()
        .filter_map(|notification| {
            notification.meta.as_ref()?.get(engine::TURN_WRITING_META_KEY).cloned()
        })
        .collect();
    assert_eq!(
        writing,
        vec![serde_json::json!({ "id": "toolu_w1", "tool": "Write" }), Value::Null],
        "opened once (the deltas fall inside the tick), cleared on the block's stop"
    );
}

/// EXP-969: a manual `/compact` does not always land a `compact_boundary` —
/// the status frame simply stops saying "compacting". That edge CLOSES the
/// fold, or the host's queue gate stays shut and every message typed behind
/// it is held for the rest of the run.
#[tokio::test]
async fn a_status_frame_that_stops_compacting_closes_the_fold() {
    let _session = one_session_at_a_time();
    let work = workdir("compact-status");
    let scenario = synthetic(
        &work.0,
        &[
            r#"{"type":"system","subtype":"init","cwd":"/work/tree","session_id":"11111111-2222-3333-4444-555555555555","tools":["Bash"],"model":"claude-opus-5[1m]","permissionMode":"bypassPermissions","slash_commands":["compact"],"agents":[],"uuid":"00000000-0000-4000-8000-000000000001"}"#,
            r#"{"type":"system","subtype":"status","status":"compacting","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000002"}"#,
            r#"{"type":"system","subtype":"status","status":"requesting","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000003"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Compacted.","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000004","queued_turn_count":0}"#,
        ],
        &[],
    );
    let run =
        drive_at(&scenario, &work.0, "/compact", false, reject_all(), cancel_elicitations()).await;

    let edges: Vec<CompactionStatus> = run
        .updates
        .iter()
        .filter_map(|notification| match &notification.update {
            SessionUpdate::CompactionUpdate(update) => Some(update.status.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        edges,
        vec![CompactionStatus::InProgress, CompactionStatus::Completed],
        "the adapter itself closed the fold, no boundary frame needed"
    );
}

#[tokio::test]
async fn a_question_becomes_an_elicitation_answered_by_the_question_text() {
    let _session = one_session_at_a_time();
    let work = workdir("ask");
    let run = drive(
        "ask",
        &work.0,
        "Ask me whether to use tabs or spaces.",
        false,
        reject_all(),
        Arc::new(|_request| {
            let mut content = std::collections::BTreeMap::new();
            content.insert(
                "question_0".to_string(),
                ElicitationContentValue::String("Spaces".to_string()),
            );
            ElicitationAction::Accept(ElicitationAcceptAction::new().content(content))
        }),
    )
    .await;

    let request = run.elicitations.first().expect("one elicitation");
    let schema = match &request.mode {
        ElicitationMode::Form(form) => &form.requested_schema,
        other => panic!("expected a form, got {other:?}"),
    };
    assert!(schema.properties.contains_key("question_0"));
    // The free-text sibling every question gets, so a user can answer off-menu.
    assert!(schema.properties.contains_key("question_0_custom"));
    assert_eq!(request.message, "Should indentation use tabs or spaces?");

    // Answers go back keyed by the question TEXT, not by the field key.
    let answer = run.control_responses().first().copied().expect("an answer went back");
    let payload = &answer["response"]["response"];
    assert_eq!(payload["behavior"], serde_json::json!("allow"));
    assert_eq!(
        payload["updatedInput"]["answers"],
        serde_json::json!({ "Should indentation use tabs or spaces?": "Spaces" })
    );
    assert!(run.permissions.is_empty(), "a question is never a permission card");
}

#[tokio::test]
async fn an_unknown_user_dialog_is_answered_with_silence() {
    let _session = one_session_at_a_time();
    let work = workdir("dialog");
    let run = drive(
        "dialog",
        &work.0,
        "Do something the model refuses.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    // The CLI fails closed on a dialog kind no client declared and degrades on
    // its own; a synthesized cancel would kill the flow instead.
    assert!(run.control_responses().is_empty(), "{:?}", run.control_responses());
    assert_eq!(run.stop_reason, StopReason::EndTurn);
    assert!(run.permissions.is_empty());
    assert!(run.elicitations.is_empty());
}

/// One recorded transcript in the child's own `CLAUDE_CONFIG_DIR`, in the
/// shape the CLI persists (`type` + `message`, with the project directory
/// munged from the cwd).
fn record_transcript(work: &Path, session_id: &str, cwd: &Path) {
    let munged = cwd.display().to_string().replace(['/', '.'], "-");
    let dir = work.join("claude-config").join("projects").join(munged);
    std::fs::create_dir_all(&dir).expect("a project directory");
    let cwd = cwd.display().to_string();
    let lines = [
        serde_json::json!({
            "type": "user",
            "cwd": cwd,
            "sessionId": session_id,
            "message": { "role": "user", "content": [{ "type": "text", "text": "hello there" }] },
            "uuid": "00000000-0000-4000-8000-000000000021",
        }),
        serde_json::json!({ "type": "ai-title", "aiTitle": "A recorded run", "sessionId": session_id }),
        serde_json::json!({
            "type": "assistant",
            "cwd": cwd,
            "sessionId": session_id,
            "message": {
                "id": "msg_recorded_1",
                "role": "assistant",
                "content": [{ "type": "text", "text": "hi back" }],
            },
            "uuid": "00000000-0000-4000-8000-000000000022",
        }),
        // A transcript entry type the adapter has no business rendering.
        serde_json::json!({ "type": "file-history-snapshot", "messageId": "x" }),
    ];
    let text = lines
        .iter()
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join(format!("{session_id}.jsonl")), text + "\n")
        .expect("the transcript is written");
}

#[tokio::test]
async fn a_recorded_transcript_lists_and_replays_without_spawning_the_cli() {
    let _session = one_session_at_a_time();
    let work = workdir("history");
    let session_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    record_transcript(&work.0, session_id, &work.0);

    let adapter = ClaudeAgent::new(spec("basic", &work.0, false)).expect("the adapter builds");
    let updates: Arc<Mutex<Vec<SessionNotification>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = updates.clone();
    let listed = work.0.clone();
    // EXP-905: the load's title read is SCHEDULED on the blocking thread (a
    // resumed transcript can be megabytes, and the pump must not parse it), so
    // the name lands a moment AFTER `LoadSessionResponse` — the client waits
    // for it while the connection is still up, as a real one does.
    let titled = updates.clone();
    let sessions = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                seen.lock().expect("updates").push(notification);
                Ok(())
            },
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let sessions = cx
                .send_request(ListSessionsRequest::new().cwd(listed.clone()))
                .block_task()
                .await?;
            cx.send_request(LoadSessionRequest::new(
                sessions.sessions[0].session_id.clone(),
                listed,
            ))
            .block_task()
            .await?;
            settle(|| {
                titled.lock().expect("updates").iter().any(|notification| {
                    matches!(
                        &notification.update,
                        SessionUpdate::SessionInfoUpdate(info)
                            if matches!(
                                &info.title,
                                agent_client_protocol::schema::MaybeUndefined::Value(_)
                            )
                    )
                })
            })
            .await;
            Ok::<_, Error>(sessions)
        })
        .await
        .expect("the connection runs cleanly");

    let row = sessions.sessions.first().expect("the recorded run lists");
    assert_eq!(row.session_id.0.as_ref(), session_id);
    assert_eq!(row.title.as_deref(), Some("A recorded run"));

    // The replay runs through the SAME frame path a live session takes, with
    // no child process: a Past tab renders the run, it does not restart it.
    let shapes: Vec<String> = updates
        .lock()
        .expect("updates")
        .iter()
        .filter(|notification| !matches!(notification.update, SessionUpdate::SessionInfoUpdate(_)))
        .map(|notification| shape(&notification.update))
        .collect();
    assert_eq!(shapes, vec!["user:hello there".to_string(), "agent:hi back".to_string()]);
    // EXP-905: a LIVE load (not a read-only replay) names the run off the
    // transcript's `ai-title` line, as a `session_info_update` title.
    let titles: Vec<String> = updates
        .lock()
        .expect("updates")
        .iter()
        .filter_map(|notification| match &notification.update {
            SessionUpdate::SessionInfoUpdate(info) => match &info.title {
                agent_client_protocol::schema::MaybeUndefined::Value(title) => Some(title.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(titles, vec!["A recorded run".to_string()]);
    assert!(
        !work.0.join("argv.txt").exists(),
        "a transcript replay must not spawn claude"
    );
}

#[tokio::test]
async fn a_cancel_interrupts_the_running_turn_and_settles_it_cancelled() {
    let _session = one_session_at_a_time();
    let work = workdir("cancel");
    let adapter = ClaudeAgent::new(spec("cancel", &work.0, false)).expect("the adapter builds");
    let stop_reason = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            // The turn's fixture carries no `result`: it is still running when
            // the cancel arrives, which is the case the interrupt exists for.
            let turn = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Work on something long."))],
            ));
            cx.send_notification(CancelNotification::new(session.session_id.clone()))?;
            let response = turn.block_task().await?;
            Ok::<_, Error>(response.stop_reason)
        })
        .await
        .expect("the connection runs cleanly");

    // The CLI's own `result` still says `end_turn`; a cancelled session is the
    // adapter's fact, and it outranks the subtype.
    assert_eq!(stop_reason, StopReason::Cancelled);
    let stdin: Vec<Value> = std::fs::read_to_string(work.0.join("stdin.jsonl"))
        .expect("the fake logged stdin")
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let interrupt = stdin
        .iter()
        .find(|line| line["request"]["subtype"] == serde_json::json!("interrupt"))
        .expect("the interrupt reached the CLI");
    // `cancel_queued` is what makes one Stop halt the whole session rather
    // than only the turn in flight.
    assert_eq!(interrupt["request"]["cancel_queued"], serde_json::json!(true));
}

/// #EXP-1828 regression (FEED-240, and Danny's "the harness wakes you up
/// until you talk"): a team agent answered a tick with `quiet`, took the
/// bare `{"ok": true}` as "carry on" and said `quiet` again and again, until
/// the device's loop guard interrupted it (the CLI words that as "the user
/// doesn't want to proceed"), a device note landed as the member's message
/// and the CLI's "no visible output" nudge got a filler reply. Quiet now
/// ends the turn in code: the `PostToolUse` hook answers the first `quiet`
/// with `continue: false` and the CLI stops right after its result. The
/// fixture's model keeps calling `quiet` (then gets nudged into filler) if
/// the hook lets it go on (`after-answer1.jsonl`); the stopped branch
/// (`after-stop1.jsonl`) is the real CLI 2.1.308's, captured 2026-11-28:
/// `terminal_reason: hook_stopped`.
#[tokio::test]
async fn quiet_ends_the_turn_after_its_result_with_no_loop_nudge_or_interrupt() {
    let _session = one_session_at_a_time();
    let work = workdir("quiet-loop");
    let run = drive(
        "quiet-loop",
        &work.0,
        "Schedule `*/30 * * * *` fired.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert_eq!(run.stop_reason, StopReason::EndTurn);
    let hook_answers: Vec<&Value> = run
        .stdin
        .iter()
        .filter(|line| {
            line["type"] == serde_json::json!("control_response")
                && line["response"]["request_id"] == serde_json::json!("hook-1")
        })
        .collect();
    assert_eq!(hook_answers.len(), 1, "the quiet hook is answered once: {:?}", run.stdin);
    assert_eq!(hook_answers[0]["response"]["response"]["continue"], serde_json::json!(false));
    let interrupts =
        run.stdin.iter().filter(|line| line["request"]["subtype"] == serde_json::json!("interrupt")).count();
    assert_eq!(interrupts, 0, "the device never interrupts a quiet turn");
    let shape = run.shape();
    let quiet_calls = shape.iter().filter(|row| row.starts_with("tool:")).count();
    assert_eq!(quiet_calls, 1, "one quiet, no loop: {shape:?}");
    assert!(!shape.iter().any(|row| row.starts_with("agent:")), "no text at all: {shape:?}");
    assert!(!shape.iter().any(|row| row.starts_with("user:")), "no injected line: {shape:?}");
}

/// Any other tool's `PostToolUse` lets the turn go on.
#[tokio::test]
async fn another_tools_hook_lets_the_turn_continue() {
    let _session = one_session_at_a_time();
    let work = workdir("hook-other");
    let scenario = work.0.join("scenario");
    std::fs::create_dir_all(&scenario).expect("the scenario dir");
    let fixture = Path::new(FIXTURES).join("quiet-loop");
    let swap = |name: &str| {
        let text = std::fs::read_to_string(fixture.join(name)).expect("the fixture");
        std::fs::write(scenario.join(name), text.replace(r#""tool_input":{"op":"quiet"}"#, r#""tool_input":{"op":"suggest"}"#))
            .expect("the copy");
    };
    swap("turn1.jsonl");
    swap("after-stop1.jsonl");
    swap("after-answer1.jsonl");
    std::fs::copy(Path::new(FIXTURES).join("initialize.jsonl"), work.0.join("initialize.jsonl"))
        .expect("the initialize answer");
    let run = drive_at(&scenario, &work.0, "Schedule `*/30 * * * *` fired.", false, reject_all(), cancel_elicitations()).await;
    let answer = run
        .stdin
        .iter()
        .find(|line| line["response"]["request_id"] == serde_json::json!("hook-1"))
        .expect("the hook was answered");
    assert_eq!(answer["response"]["response"]["continue"], serde_json::json!(true));
}

/// Claude Code nudges a turn that ended with no text ("[Your previous
/// response had no visible output. Please continue and produce a
/// user-visible response.]"). On a team agent's tick silence IS the answer:
/// the filler the nudge forces ("Nothing new since the last update.") never
/// reaches the chat. A person's own message keeps whatever follows.
#[tokio::test]
async fn the_nudged_filler_of_a_tick_stays_off_the_chat() {
    let _session = one_session_at_a_time();
    let work = workdir("tick-nudge");
    let run = drive("tick-nudge", &work.0, "Schedule `*/30 * * * *` fired.", false, reject_all(), cancel_elicitations()).await;
    let shape = run.shape();
    assert!(!shape.iter().any(|row| row.starts_with("agent:")), "no filler on a tick: {shape:?}");
    assert!(!shape.iter().any(|row| row.contains("no visible output")), "the nudge is no row: {shape:?}");

    let person = workdir("tick-nudge-person");
    let run = drive("tick-nudge", &person.0, "How is the build going?", false, reject_all(), cancel_elicitations()).await;
    assert!(
        run.shape().iter().any(|row| row == "agent:Nothing new since the last update."),
        "a person's turn keeps its reply: {:?}",
        run.shape()
    );
}

/// #EXP-2631 (eagent bus.json, A SILENT TURN END IS QUIET): any input
/// that is not the person's own (the host marks it
/// `exponentialMayEndSilent`: a child's report, a CI wake) may end with no
/// text, so the nudge's filler stays off the chat like a tick's.
#[tokio::test]
async fn the_nudged_filler_of_a_non_person_input_stays_off_the_chat() {
    let _session = one_session_at_a_time();
    let work = workdir("bus-nudge");
    let mut meta = serde_json::Map::new();
    meta.insert(eagent::engine::launch::MAY_END_SILENT_META_KEY.to_string(), Value::Bool(true));
    let spec = spec_env(&Path::new(FIXTURES).join("tick-nudge"), &work.0, false, &[]);
    let run = drive_spec_meta(spec, &work.0, "PR #12: CI passed.", Some(meta), reject_all(), cancel_elicitations(), |_| true).await;
    let shape = run.shape();
    assert!(!shape.iter().any(|row| row.starts_with("agent:")), "no filler: {shape:?}");
}

/// #FEED-274 regression, measured on a worker moved to another device
/// (b29c6c92): it said `quiet` twice in a row (a second after the first) and
/// the guard interrupted that call. The CLI answered the model "The user
/// doesn't want to proceed with this tool use … STOP what you are doing and
/// wait for the user", and its next turn opened "I've stopped as you asked".
/// A double quiet ends the turn by itself: the device sends no interrupt.
#[tokio::test]
async fn a_double_quiet_is_no_loop_and_never_interrupts() {
    let _session = one_session_at_a_time();
    let work = workdir("quiet-twice");
    let adapter = ClaudeAgent::new(spec("quiet-twice", &work.0, false)).expect("the adapter builds");
    let stop_reason = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new("Dismissed: the ask card."))],
                ))
                .block_task()
                .await?;
            Ok::<_, Error>(response.stop_reason)
        })
        .await
        .expect("the connection runs cleanly");
    assert_eq!(stop_reason, StopReason::EndTurn);
    let stdin: Vec<Value> = std::fs::read_to_string(work.0.join("stdin.jsonl"))
        .expect("the fake logged stdin")
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let interrupts: Vec<&Value> = stdin
        .iter()
        .filter(|line| line["request"]["subtype"] == serde_json::json!("interrupt"))
        .collect();
    assert!(interrupts.is_empty(), "a double quiet is no loop: no interrupt the model reads as a stop: {interrupts:?}");
}

/// #FEED-253 regression: the CLI wedged at startup (no answer to
/// `initialize`, not one stdout line). The adapter used to keep it and write
/// the prompt into it, so the run sat silent until the stall watchdog ended
/// it 45 minutes later. It now stops that child and spawns a fresh one,
/// which runs the turn.
///
/// #EXP-2053: the first child never answers, whatever its window, so 1.5 s
/// is enough to see it silent; the restart gets 20 s of its own (inside the
/// run's 30 s budget). With 1.5 s for both, a restarted fake that a loaded
/// runner had not let answer yet failed the start ("2 times in a row").
#[tokio::test]
async fn a_cli_silent_at_startup_is_restarted_and_runs_the_turn() {
    let _session = one_session_at_a_time();
    let work = workdir("silent-start");
    let spawns = work.0.join("spawns.txt");
    let spawns_env = spawns.display().to_string();
    let run = drive_env(
        &Path::new(FIXTURES).join("basic"),
        &work.0,
        "Reply with the single word ok.",
        false,
        &[
            ("EXP_FAKE_CLAUDE_HANGS", "1"),
            ("EXP_FAKE_CLAUDE_SPAWNS", spawns_env.as_str()),
            (engine::adapters::claude::START_TIMEOUT_ENV, "1500,20000"),
            (engine::adapters::claude::START_BACKOFF_ENV, "0"),
        ],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert_eq!(run.stop_reason, StopReason::EndTurn);
    let count = std::fs::read_to_string(&spawns).expect("the fake counted its spawns").lines().count();
    assert_eq!(count, 2, "the silent child was replaced once");
}

/// #FEED-296 regression: on a briefly choked machine claude answered
/// nothing at startup twice in a row, and the start failed outright. A
/// third spawn (after a backoff) now runs the turn.
#[tokio::test]
async fn a_cli_silent_twice_at_startup_gets_a_third_spawn_after_a_backoff() {
    let _session = one_session_at_a_time();
    let work = workdir("silent-start-twice-then-up");
    let spawns = work.0.join("spawns.txt");
    let spawns_env = spawns.display().to_string();
    let started = std::time::Instant::now();
    let run = drive_env(
        &Path::new(FIXTURES).join("basic"),
        &work.0,
        "Reply with the single word ok.",
        false,
        &[
            ("EXP_FAKE_CLAUDE_HANGS", "2"),
            ("EXP_FAKE_CLAUDE_SPAWNS", spawns_env.as_str()),
            (engine::adapters::claude::START_TIMEOUT_ENV, "1000,1000,20000"),
            (engine::adapters::claude::START_BACKOFF_ENV, "300,600"),
        ],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert_eq!(run.stop_reason, StopReason::EndTurn);
    let count = std::fs::read_to_string(&spawns).expect("the fake counted its spawns").lines().count();
    assert_eq!(count, 3, "two silent children, then one that runs the turn");
    assert!(started.elapsed() >= std::time::Duration::from_millis(2900), "two windows and both backoffs were waited");
}

/// #FEED-253: a CLI that stays silent at startup on the retry too fails the
/// START with the reason (EXP-1669's `Could not start` path tells the
/// parent), never a run that hangs for 45 minutes and ends unexplained.
#[tokio::test]
async fn a_cli_silent_twice_fails_the_start_with_the_reason() {
    let _session = one_session_at_a_time();
    let work = workdir("silent-twice");
    let spawns = work.0.join("spawns.txt");
    let spawns_env = spawns.display().to_string();
    let spec = spec_env(
        &Path::new(FIXTURES).join("basic"),
        &work.0,
        false,
        &[
            ("EXP_FAKE_CLAUDE_HANGS", "5"),
            ("EXP_FAKE_CLAUDE_SPAWNS", spawns_env.as_str()),
            (engine::adapters::claude::START_TIMEOUT_ENV, "1000"),
            (engine::adapters::claude::START_BACKOFF_ENV, "0"),
        ],
    );
    let adapter = ClaudeAgent::new(spec).expect("the adapter builds").with_pressure_reader(no_pressure());
    let error = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let started = cx.send_request(NewSessionRequest::new(std::env::temp_dir())).block_task().await;
            Ok::<_, Error>(started.err().map(|error| format!("{error:?}")))
        })
        .await
        .expect("the connection runs cleanly")
        .expect("the start fails");
    assert!(error.contains("claude did not start: it answered nothing for 1s at startup, 3 times in a row"), "{error}");
    let count = std::fs::read_to_string(&spawns).expect("the fake counted its spawns").lines().count();
    assert_eq!(count, 3, "two restarts, then the failure");
}

/// #FEED-306 regression: on 2026-11-24 mint's expbg.slice sat over its
/// memory.high for four hours (a runaway build held 12.6 GB of it), and
/// every failed start said only "answered nothing for 90s". A start that
/// fails while its cgroups are under memory pressure names the slice, its
/// use against its cap and the scope holding the most. The child runs in a
/// run scope of its own on a systemd host, so the fake cgroup tree is built
/// around the cgroup the child is IN, when the adapter asks (#EXP-2103: the
/// fake claude used to build it itself, within its start window).
#[tokio::test]
async fn a_silent_start_under_memory_pressure_names_the_slice_and_its_biggest_scope() {
    if std::fs::read_to_string("/proc/self/cgroup").map_or(true, |text| !text.lines().any(|line| line.starts_with("0::"))) {
        eprintln!("no cgroup v2 here: nothing to check");
        return;
    }
    let _session = one_session_at_a_time();
    let work = workdir("silent-pressure");
    let root = work.0.join("cgroup");
    let spawns = work.0.join("spawns.txt").display().to_string();
    let spec = spec_env(
        &Path::new(FIXTURES).join("basic"),
        &work.0,
        false,
        &[
            ("EXP_FAKE_CLAUDE_HANGS", "5"),
            ("EXP_FAKE_CLAUDE_SPAWNS", spawns.as_str()),
            (engine::adapters::claude::START_TIMEOUT_ENV, "500"),
            (engine::adapters::claude::START_BACKOFF_ENV, "0"),
        ],
    );
    // Each reading: the child's slice's name, `None` without a parent slice.
    let readings: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let read = readings.clone();
    let reader: engine::adapters::claude::PressureReader = Arc::new(move |pid| {
        let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).expect("the silent child still runs");
        let own = cgroup.lines().find_map(|line| line.strip_prefix("0::")).expect("cgroup v2").to_string();
        let slice = own.rsplit_once('/').map(|(slice, _)| slice).filter(|slice| !slice.is_empty());
        read.lock().unwrap().push(slice.and_then(|slice| slice.rsplit('/').next()).map(str::to_string));
        let slice = slice?;
        for (dir, current, high) in [
            (slice, "17609365913", "17179869184"),
            (own.as_str(), "52428800", "max"),
            (&format!("{slice}/run-exp-hog.scope"), "13529146982", "max"),
        ] {
            let dir = root.join(dir.trim_start_matches('/'));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("memory.current"), current).unwrap();
            std::fs::write(dir.join("memory.high"), high).unwrap();
        }
        engine::starved::device_pressure_under(&root, &own)
    });
    let adapter = ClaudeAgent::new(spec).expect("the adapter builds").with_pressure_reader(reader);
    let error = Client
        .v1()
        .name("feed306-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let started = cx.send_request(NewSessionRequest::new(std::env::temp_dir())).block_task().await;
            Ok::<_, Error>(started.err().map(|error| format!("{error:?}")))
        })
        .await
        .expect("the connection runs cleanly")
        .expect("the start fails");
    let readings = readings.lock().unwrap().clone();
    assert_eq!(readings.len(), 3, "every silent attempt is read while its child lives: {readings:?}");
    let Some(Some(slice_name)) = readings.last() else {
        eprintln!("the fake claude's cgroup has no parent slice: nothing to check");
        return;
    };
    let wall = format!(
        "Device is under memory pressure ({slice_name} 16.4 GB of 16.0 GB; run-exp-hog.scope holds 12.6 GB): claude did not start, it answered nothing at startup, 3 times in a row"
    );
    assert!(error.contains(&wall), "{error}");
}

/// #FEED-305 regression: on 2026-11-24 a suspended session on mint got two
/// handed messages while every claude start on the machine was silent. The
/// first prompt's lazy start failed with its reason; the second had found
/// the still-starting child, skipped the wait and queued its turn on a
/// process that was then retired, so it never settled: the session read
/// busy with no process for 25 minutes, until the stall watchdog ended it
/// as "The agent stopped responding". Every prompt that met the failed
/// start fails with the start's reason, at once, and no extra spawns.
#[tokio::test]
async fn a_prompt_that_meets_a_failing_start_fails_with_its_reason_too() {
    let _session = one_session_at_a_time();
    let work = workdir("silent-start-second-prompt");
    let session_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    record_transcript(&work.0, session_id, &work.0);
    let spawns = work.0.join("spawns.txt");
    let spawns_env = spawns.display().to_string();
    let spec = spec_env(
        &Path::new(FIXTURES).join("basic"),
        &work.0,
        false,
        &[
            ("EXP_FAKE_CLAUDE_HANGS", "99"),
            ("EXP_FAKE_CLAUDE_SPAWNS", spawns_env.as_str()),
            (engine::adapters::claude::START_TIMEOUT_ENV, "1000"),
            (engine::adapters::claude::START_BACKOFF_ENV, "0"),
        ],
    );
    let adapter = ClaudeAgent::new(spec).expect("the adapter builds").with_pressure_reader(no_pressure());
    let listed = work.0.clone();
    let (first, second) = Client
        .v1()
        .name("feed305-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let sessions = cx
                .send_request(ListSessionsRequest::new().cwd(listed.clone()))
                .block_task()
                .await?;
            let loaded = sessions.sessions[0].session_id.clone();
            cx.send_request(LoadSessionRequest::new(loaded.clone(), listed)).block_task().await?;
            let prompt = |text: &str| {
                PromptRequest::new(loaded.clone(), vec![ContentBlock::Text(TextContent::new(text))])
            };
            let first = cx.send_request(prompt("First handed message."));
            // The second arrives while the first's start is under way.
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let second = cx.send_request(prompt("Second handed message."));
            let first = first.block_task().await.err().map(|error| format!("{error:?}"));
            let second = tokio::time::timeout(std::time::Duration::from_secs(20), second.block_task())
                .await
                .map(|answer| answer.err().map(|error| format!("{error:?}")));
            Ok::<_, Error>((first, second))
        })
        .await
        .expect("the connection runs cleanly");
    let reason = "claude did not start: it answered nothing for 1s at startup, 3 times in a row";
    let first = first.expect("the first prompt fails");
    assert!(first.contains(reason), "{first}");
    let second = second
        .expect("the second prompt settles: it never hangs on the retired child")
        .expect("the second prompt fails");
    assert!(second.contains(reason), "{second}");
    let count = std::fs::read_to_string(&spawns).expect("the fake counted its spawns").lines().count();
    assert_eq!(count, 3, "one failed start for both, never a second round of spawns");
}

/// #FEED-246 regression: a worker said `quiet` after one step, kept working
/// (a Bash call) and said `quiet` again. That is no loop: the turn runs to
/// its own end and the CLI never sees an interrupt (it used to, and the
/// agent then reported "I've stopped as you asked" mid-work).
#[tokio::test]
async fn work_between_two_quiets_never_interrupts_the_turn() {
    let _session = one_session_at_a_time();
    let work = workdir("quiet-then-work");
    let adapter = ClaudeAgent::new(spec("quiet-then-work", &work.0, false)).expect("the adapter builds");
    let stop_reason = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new("Fix the failing test."))],
                ))
                .block_task()
                .await?;
            Ok::<_, Error>(response.stop_reason)
        })
        .await
        .expect("the connection runs cleanly");
    assert_eq!(stop_reason, StopReason::EndTurn);
    let stdin = std::fs::read_to_string(work.0.join("stdin.jsonl")).expect("the fake logged stdin");
    let interrupts = stdin
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["request"]["subtype"] == serde_json::json!("interrupt"))
        .count();
    assert_eq!(interrupts, 0, "work re-arms the quiet guard: no interrupt");
}

/// #FEED-274 regression: a worker answered `quiet`, its turn ended, a
/// background build finished and the CLI woke the model for the completion
/// notification (no prompt from anyone), which it answered `quiet` again.
/// The guard counted that as a loop and interrupted, and the CLI told the
/// model "the user" had stopped it. A task notification is a new inbound
/// message: it re-arms the guard, and the CLI never sees an interrupt.
#[tokio::test]
async fn a_quiet_answer_to_a_task_notification_never_interrupts() {
    let _session = one_session_at_a_time();
    let work = workdir("quiet-after-notification");
    let adapter =
        ClaudeAgent::new(spec("quiet-after-notification", &work.0, false)).expect("the adapter builds");
    let stop_reason = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let response = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new("Build it in the background."))],
                ))
                .block_task()
                .await?;
            // The continuation the notification opens runs after the
            // prompt's own `result`.
            tokio::time::sleep(Duration::from_millis(600)).await;
            Ok::<_, Error>(response.stop_reason)
        })
        .await
        .expect("the connection runs cleanly");
    assert_eq!(stop_reason, StopReason::EndTurn);
    let stdin = std::fs::read_to_string(work.0.join("stdin.jsonl")).expect("the fake logged stdin");
    let interrupts = stdin
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["request"]["subtype"] == serde_json::json!("interrupt"))
        .count();
    assert_eq!(interrupts, 0, "a task notification re-arms the quiet guard: no interrupt");
}

/// EXP-784: the stall watchdog's interrupt says `cancel_queued: false` on
/// the notification, and that reaches the CLI's `interrupt` verbatim — the
/// steers queued behind the wedged turn are what it is rescuing.
#[tokio::test]
async fn a_stall_interrupt_keeps_the_queued_steers() {
    let _session = one_session_at_a_time();
    let work = workdir("stall");
    let adapter = ClaudeAgent::new(spec("cancel", &work.0, false)).expect("the adapter builds");
    let stop_reason = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let turn = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Work on something long."))],
            ));
            let mut meta = serde_json::Map::new();
            meta.insert(
                engine::host::CANCEL_QUEUED_META_KEY.to_string(),
                serde_json::json!(false),
            );
            cx.send_notification(CancelNotification::new(session.session_id.clone()).meta(meta))?;
            let response = turn.block_task().await?;
            Ok::<_, Error>(response.stop_reason)
        })
        .await
        .expect("the connection runs cleanly");
    assert_eq!(stop_reason, StopReason::Cancelled);
    let stdin: Vec<Value> = std::fs::read_to_string(work.0.join("stdin.jsonl"))
        .expect("the fake logged stdin")
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let interrupt = stdin
        .iter()
        .find(|line| line["request"]["subtype"] == serde_json::json!("interrupt"))
        .expect("the interrupt reached the CLI");
    assert_eq!(interrupt["request"]["cancel_queued"], serde_json::json!(false));
}

/// EXP-784: claude's rate-limit notice is STATE, not prose. The recorded
/// shape: a `rate_limit_event` (`rejected`), then the CLI's `<synthetic>`
/// assistant frame repeated per request (`You've hit your session limit ·
/// resets 12:10pm (Europe/Berlin)`), then a `result` that repeats it once
/// more — which used to be three identical bubbles. Now: ONE slot with the
/// message, ZERO narration rows, and the next real answer clears it.
#[tokio::test]
async fn a_rate_limit_notice_is_a_slot_and_never_a_bubble() {
    let _session = one_session_at_a_time();
    let work = workdir("rate-limit");
    let run = drive_turns(
        "rate-limit",
        &work.0,
        &["Do the thing.", "Try again."],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    let notice = "You've hit your session limit · resets 12:10pm (Europe/Berlin)";

    let narrations: Vec<&String> = run.shape().into_iter().collect::<Vec<_>>().leak().iter()
        .filter(|shape| shape.starts_with("agent:"))
        .collect();
    assert_eq!(narrations, vec!["agent:Back to work."], "no bubble for the notice");

    assert_eq!(
        run.rate_limits(),
        vec![
            serde_json::json!({"status": "rejected", "resetsAt": 1_788_703_200_000i64, "window": "session"}),
            serde_json::json!({"status": "rejected", "resetsAt": 1_788_703_200_000i64, "message": notice, "window": "session"}),
            serde_json::json!({"status": "ok"}),
        ],
        "the event, the notice once, the clear on the next real answer"
    );

    // FEED-34/35: the synced row's `blocked` — a real wall, naming the
    // window the frame's reset belongs to (`five_hour` → `session`), lifted
    // by the next real answer.
    let session_wall = Some(("session".to_string(), Some("2026-09-06T14:00:00.000Z".to_string())));
    assert_eq!(
        run.blocked_edges(),
        vec![session_wall.clone(), session_wall, None],
        "the event walls the row, the notice re-affirms it, the answer lifts it"
    );

    // On the wire: exactly one `rate_limit` with the message, then the clear.
    let wire: Vec<Value> =
        run.wire().into_iter().filter(|event| event["kind"] == "rate_limit").collect();
    assert_eq!(wire.len(), 3, "{wire:?}");
    assert_eq!(wire[1]["message"], serde_json::json!(notice));
    assert_eq!(wire[1]["status"], serde_json::json!("rejected"));
    assert_eq!(wire[2], serde_json::json!({"kind": "rate_limit", "status": ""}));
    let with_message = wire.iter().filter(|event| event.get("message").is_some()).count();
    assert_eq!(with_message, 1);
}

/// Claude's transient API failures are `<synthetic>` frames too (measured:
/// `error:"server_error"`, `is_api_error_message:true`) and every one used to
/// be read as a rate-limit wall: the run walled and rotated its account. Now
/// the failure is ONE inline row, the `result` repeating it is swallowed, and
/// the next turn's `No response requested.` filler says nothing at all.
#[tokio::test]
async fn an_api_error_is_an_inline_row_and_never_a_wall() {
    let _session = one_session_at_a_time();
    let work = workdir("api-error");
    let run = drive_turns(
        "api-error",
        &work.0,
        &["Do the thing.", "Try again."],
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    let errors = run.api_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["errorType"], serde_json::json!("server_error"));
    assert!(
        errors[0]["message"].as_str().unwrap().starts_with("API Error: No response from API"),
        "{errors:?}"
    );
    assert!(run.rate_limits().is_empty(), "{:?}", run.rate_limits());
    assert!(run.blocked_edges().is_empty(), "{:?}", run.blocked_edges());
    let narrations: Vec<String> =
        run.shape().into_iter().filter(|shape| shape.starts_with("agent:")).collect();
    assert!(narrations.is_empty(), "no bubble for the error or the filler: {narrations:?}");

    let wire = run.wire();
    let api_errors: Vec<&Value> = wire.iter().filter(|event| event["kind"] == "api_error").collect();
    assert_eq!(api_errors.len(), 1, "{wire:?}");
    assert_eq!(api_errors[0]["errorType"], serde_json::json!("server_error"));
    assert_eq!(wire.iter().filter(|event| event["kind"] == "rate_limit").count(), 0, "{wire:?}");
}

/// EXP-831 — a tool call is as much an answer as text. The wall's reset is
/// far in the future (so the clock never lifts it) and the next turn comes
/// back with a `Read` and no narration at all: the notice used to stay on
/// the slot (and the row's `blocked`) until the agent next narrated; now the
/// tool call clears both.
#[tokio::test]
async fn a_tool_call_after_a_notice_clears_the_wall() {
    let _session = one_session_at_a_time();
    let work = workdir("rate-limit-tools");
    let run = drive_turns(
        "rate-limit-tools",
        &work.0,
        &["Do the thing.", "Try again."],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    let notice = "You've hit your session limit · resets 12:10pm (Europe/Berlin)";
    let shapes = run.shape();
    assert!(
        !shapes.iter().any(|shape| shape.starts_with("agent:")),
        "no narration anywhere in the run: {shapes:?}"
    );
    assert!(shapes.iter().any(|shape| shape.starts_with("tool:")), "{shapes:?}");
    assert_eq!(
        run.rate_limits(),
        vec![
            serde_json::json!({"status": "rejected", "resetsAt": 4_102_444_800_000i64, "window": "session"}),
            serde_json::json!({"status": "rejected", "resetsAt": 4_102_444_800_000i64, "message": notice, "window": "session"}),
            serde_json::json!({"status": "ok"}),
        ],
        "the event, the notice once, the clear on the tool call"
    );
    let session_wall = Some(("session".to_string(), Some("2100-01-01T00:00:00.000Z".to_string())));
    assert_eq!(
        run.blocked_edges(),
        vec![session_wall.clone(), session_wall, None],
        "the row's wall lifts with the tool call"
    );
}

/// EXP-831 — the notice named when its window reopens; past that stamp the
/// per-turn `allowed` event IS the reopening. The recorded reset
/// (2026-09-06) is in the past and the second turn carries nothing but the
/// event and an empty result: the slot clears on the event alone. (Inside
/// the window the same event is the pre-429 request check and keeps the
/// wall — `a_tool_call_after_a_notice_clears_the_wall` pins that half with
/// its future reset: there the `allowed` event precedes the tool call and
/// the clear still comes exactly once.)
#[tokio::test]
async fn an_allowed_event_past_the_reset_clears_the_wall() {
    let _session = one_session_at_a_time();
    let work = workdir("rate-limit-expired");
    let run = drive_turns(
        "rate-limit-expired",
        &work.0,
        &["Do the thing.", "Try again."],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    let statuses: Vec<Value> =
        run.rate_limits().into_iter().map(|slot| slot["status"].clone()).collect();
    assert_eq!(
        statuses,
        vec![
            serde_json::json!("rejected"),
            serde_json::json!("rejected"),
            serde_json::json!("ok"),
        ],
        "the clear comes from the allowed event, no assistant frame needed"
    );
    assert_eq!(run.blocked_edges().last(), Some(&None), "the row's wall lifts too");
}

/// EXP-819 — a live claude session IS this machine's usage source: every
/// `rate_limit_event`'s `unifiedWindows` publishes into
/// `coding::agent_usage::live` in the usage sheet's shape (the recorded
/// fractions become percents, the unix-second resets become ISO stamps), a
/// later frame that carries only its limiting window keeps the other one,
/// and the run's END releases the session slot — a dead session must stop
/// answering for numbers it can no longer refresh.
#[tokio::test]
async fn a_claude_session_publishes_live_usage_and_detaches_on_end() {
    let _session = one_session_at_a_time();
    let work = workdir("live-usage");
    let adapter = ClaudeAgent::new(spec("rate-limit", &work.0, false)).expect("the adapter builds");
    let during = Arc::new(Mutex::new(None));
    let recorded = during.clone();
    let permission = reject_all();
    let elicitation = cancel_elicitations();

    let driven = Client
        .v1()
        .name("exp819-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                responder.respond(RequestPermissionResponse::new(permission(&request)))
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, _cx| {
                responder.respond(CreateElicitationResponse::new(elicitation(&request)))
            },
            on_receive_request!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            for prompt in ["Do the thing.", "Try again."] {
                cx.send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new(prompt))],
                ))
                .block_task()
                .await?;
            }
            if let Ok(mut slot) = recorded.lock() {
                *slot = Some(live_usage());
            }
            Ok::<_, Error>(())
        });
    tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the turns settle inside the budget")
        .expect("the connection runs cleanly");

    let during = during
        .lock()
        .expect("the recorded snapshot")
        .clone()
        .expect("a live snapshot");
    let window = |key: &str, label: &str, percent: u8, resets: &str| coding::agent_usage::UsageWindow {
        key: key.to_string(),
        label: label.to_string(),
        percent,
        resets_at: Some(resets.to_string()),
    };
    assert_eq!(
        during.windows,
        vec![
            // turn2's frame: five_hour 0.02 @ 1788721200 …
            window("session", "5h", 2, "2026-09-06T19:00:00.000Z"),
            // … over turn1's, which alone named the week (0.62 @ 1789066800).
            window("weekly", "Week", 62, "2026-09-10T19:00:00.000Z"),
        ],
        "the frames accumulate per key, fractions become percents"
    );
    assert!(during.sessions >= 1, "a running session holds a slot");

    // Ended: the slot is back, the numbers stay (the collector ages them
    // out by their own stamp).
    settle(|| live_usage().sessions == 0).await;
    assert_eq!(live_usage().windows, during.windows);
}

/// EXP-909 — a run publishes under the LOGIN it spends, not under "claude".
/// The machine's ambient login must not move because a run on a named
/// account had a turn: they are different accounts with different budgets,
/// and the bar the user reads is per login.
#[tokio::test]
async fn a_claude_session_publishes_under_the_account_it_runs_on() {
    let _session = one_session_at_a_time();
    let work = workdir("live-usage-account");
    let mut launch = spec("rate-limit", &work.0, false);
    launch.options.account = Some("prof-9".to_string());
    // The previous test's run may still be giving its ambient slot back
    // (the release trails the turn's end): wait for it, or the baseline
    // counts a session that ends while this one runs.
    settle(|| live_usage().sessions == 0).await;
    let ambient_before = live_usage();
    let adapter = ClaudeAgent::new(launch).expect("the adapter builds");
    let during = Arc::new(Mutex::new(None));
    let recorded = during.clone();
    let permission = reject_all();
    let elicitation = cancel_elicitations();

    let driven = Client
        .v1()
        .name("exp909-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                responder.respond(RequestPermissionResponse::new(permission(&request)))
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, _cx| {
                responder.respond(CreateElicitationResponse::new(elicitation(&request)))
            },
            on_receive_request!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Do the thing."))],
            ))
            .block_task()
            .await?;
            if let Ok(mut slot) = recorded.lock() {
                *slot = Some((live_usage_on("prof-9"), live_usage()));
            }
            Ok::<_, Error>(())
        });
    tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the turn settles inside the budget")
        .expect("the connection runs cleanly");

    let (account, ambient) = during
        .lock()
        .expect("the recorded snapshot")
        .clone()
        .expect("a live snapshot");
    assert!(account.sessions >= 1, "the run's own login holds the slot");
    assert!(!account.windows.is_empty(), "and its frames land there");
    assert_eq!(
        ambient.sessions, ambient_before.sessions,
        "the ambient login never knew this run existed"
    );
    assert_eq!(ambient.windows, ambient_before.windows, "nor its numbers");
}

/// EXP-909 — a transcript REPLAY reads history off disk: no child, no turns,
/// nothing spent. It used to take a live-usage slot anyway and hold it for as
/// long as the viewer stayed open, which pinned the machine's numbers "live"
/// on a run that had ended hours ago.
#[tokio::test]
async fn a_transcript_replay_never_holds_a_live_usage_slot() {
    let _session = one_session_at_a_time();
    let work = workdir("replay-no-slot");
    let session_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    record_transcript(&work.0, session_id, &work.0);

    let mut launch = spec("basic", &work.0, false);
    launch.replay = true;
    // The previous test's run may still hold its slot (a title read on the
    // blocking pool keeps the session alive past the test's end): wait for
    // it, or the baseline counts a session that is gone during the replay.
    settle(|| live_usage().sessions == 0).await;
    let before = live_usage().sessions;
    let adapter = ClaudeAgent::new(launch).expect("the adapter builds");
    let listed = work.0.clone();
    let during = Arc::new(Mutex::new(None));
    let recorded = during.clone();
    Client
        .v1()
        .name("exp909-replay-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let sessions = cx
                .send_request(ListSessionsRequest::new().cwd(listed.clone()))
                .block_task()
                .await?;
            cx.send_request(LoadSessionRequest::new(
                sessions.sessions[0].session_id.clone(),
                listed,
            ))
            .block_task()
            .await?;
            // Read WHILE the replayed session is loaded — the bug was a slot
            // held for the life of the viewer, not a leak at teardown.
            if let Ok(mut slot) = recorded.lock() {
                *slot = Some(live_usage().sessions);
            }
            Ok::<_, Error>(())
        })
        .await
        .expect("the connection runs cleanly");

    assert_eq!(
        during.lock().expect("the recorded count").expect("a count"),
        before,
        "a replay holds no live session"
    );
}

/// EXP-784: the ACP session id is the host's STABLE handle; claude's own
/// moves. Two `system/init`s (a `/clear` re-inits under a fresh uuid): the
/// ACP id on every notification stays put, the `--session-id` pin was a
/// different uuid to begin with, and each init that reports a NEW native id
/// re-publishes it so `runs.json` follows the live conversation.
#[tokio::test]
async fn a_clear_moves_the_native_id_but_never_the_acp_id() {
    let _session = one_session_at_a_time();
    let work = workdir("clear-reset");
    let run = drive_turns(
        "clear-reset",
        &work.0,
        &["First.", "/clear then second."],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    let acp = run.session.session_id.0.to_string();
    assert!(run.updates.iter().all(|notification| notification.session_id.0.as_ref() == acp));
    let pinned = run
        .argv
        .iter()
        .find_map(|arg| arg.strip_prefix("--session-id="))
        .expect("--session-id= is pinned");
    assert_ne!(pinned, acp);
    assert_eq!(
        run.native_ids(),
        vec![
            "11111111-2222-3333-4444-555555555555".to_string(),
            "22222222-3333-4444-5555-666666666666".to_string(),
        ]
    );
    assert_eq!(
        run.shape().iter().filter(|shape| shape.starts_with("agent:")).count(),
        2,
        "{:?}",
        run.shape()
    );
}

/// EXP-746: a mid-turn steer is a second `session/prompt`, and the CLI may
/// FOLD it into the running turn instead of queueing it — one `result` for
/// both, `queued_turn_count: 0`. The fixture answers only after both user
/// messages arrived, so both prompts must settle on that one `result`: a
/// stranded one hangs forever and leaves every later turn settling the
/// channel in front of it, which pins the run's `idle` at false for good.
#[tokio::test]
async fn a_steer_the_cli_folds_into_the_running_turn_settles_with_it() {
    let _session = one_session_at_a_time();
    let work = workdir("foldin");
    let adapter =
        ClaudeAgent::new(spec("steer-foldin", &work.0, false)).expect("the adapter builds");
    let driven = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let turn = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Reply with the single word ok."))],
            ));
            // The steer: sent while the first turn is still streaming, which
            // is what the fixture's missing `result` stands for.
            let steered = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Make it two words."))],
            ));
            let turn = turn.block_task().await?;
            let steered = steered.block_task().await?;
            Ok::<_, Error>((turn.stop_reason, steered.stop_reason))
        });

    let (turn, steered) = tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("both prompts settle inside the budget")
        .expect("the connection runs cleanly");
    assert_eq!(turn, StopReason::EndTurn);
    assert_eq!(steered, StopReason::EndTurn);
}

/// #FEED-229: a turn plus a steer sent into it (the prod race: a waking
/// message one second before the turn's `result`), against `scenario`.
/// Returns both stop reasons (`None` = still open after `budget`) and every
/// `user` line the adapter wrote to the CLI's stdin.
async fn turn_and_steer(scenario: &str, budget: Duration) -> (Option<(StopReason, StopReason)>, Vec<String>) {
    let _session = one_session_at_a_time();
    let work = workdir(scenario);
    let adapter = ClaudeAgent::new(spec(scenario, &work.0, false)).expect("the adapter builds");
    let driven = Client
        .v1()
        .name("feed229-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let turn = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Reply with the single word ok."))],
            ));
            let steered = cx.send_request(PromptRequest::new(
                session.session_id.clone(),
                vec![ContentBlock::Text(TextContent::new("Make it two words."))],
            ));
            let turn = turn.block_task().await?;
            let steered = steered.block_task().await?;
            Ok::<_, Error>((turn.stop_reason, steered.stop_reason))
        });
    let settled = tokio::time::timeout(budget, driven)
        .await
        .ok()
        .map(|run| run.expect("the connection runs cleanly"));
    let stdin = std::fs::read_to_string(work.0.join("stdin.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["type"] == "user")
        .map(|line| line["message"]["content"][0]["text"].as_str().unwrap_or_default().to_string())
        .collect();
    (settled, stdin)
}

/// #FEED-229 (prod: session 0b59be03, a message at 12:50:55 read only at
/// 18:42:59): the CLI READ the steer (it replayed it) but its `result` says
/// nothing about a fold (`queued_turn_count` absent), then goes `idle`. No
/// further `result` will ever come, so the steer's `session/prompt` hung,
/// the host's turn stayed open, and the person's message sat unconsumed
/// until the next one. The idle now settles it — and resends nothing.
#[tokio::test]
async fn a_steer_the_cli_read_without_a_fold_count_settles_on_idle() {
    let (settled, stdin) = turn_and_steer("steer-stranded-read", Duration::from_secs(20)).await;
    assert_eq!(
        settled,
        Some((StopReason::EndTurn, StopReason::EndTurn)),
        "the steer the CLI read settles once the CLI is idle"
    );
    assert_eq!(stdin, vec!["Reply with the single word ok.", "Make it two words."], "a read steer is never resent");
}

/// #FEED-229: the CLI DROPPED the steer — its `result` and `idle` came with
/// no replay of it. The idle resends it once; the idle CLI runs it as a turn
/// of its own, whose `result` settles it.
#[tokio::test]
async fn a_steer_the_cli_dropped_is_resent_once_on_idle() {
    let (settled, stdin) = turn_and_steer("steer-stranded-dropped", Duration::from_secs(20)).await;
    assert_eq!(settled, Some((StopReason::EndTurn, StopReason::EndTurn)));
    assert_eq!(
        stdin,
        vec!["Reply with the single word ok.", "Make it two words.", "Make it two words."],
        "the dropped steer goes in exactly once more"
    );
}

/// EXP-1280: a prompt asking for a FRESH context (a plan approved "in a
/// fresh context", `FRESH_CONTEXT_META_KEY`) clears the conversation first:
/// `/clear` goes in ahead of the prompt, its own zero-token `result` never
/// settles the turn, and the prompt's turn runs in the new conversation.
#[tokio::test]
async fn a_fresh_context_prompt_clears_the_conversation_first() {
    let _session = one_session_at_a_time();
    let work = workdir("fresh-context");
    let adapter = ClaudeAgent::new(spec("fresh-context", &work.0, false)).expect("the adapter builds");
    let updates: Arc<Mutex<Vec<SessionNotification>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = updates.clone();
    let driven = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                seen.lock().expect("updates").push(notification);
                Ok(())
            },
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            let mut meta = serde_json::Map::new();
            meta.insert(engine::host::FRESH_CONTEXT_META_KEY.to_string(), Value::Bool(true));
            let turn = cx
                .send_request(
                    PromptRequest::new(
                        session.session_id.clone(),
                        vec![ContentBlock::Text(TextContent::new(
                            "Plan approved. Implement the following plan:\n\n1. One",
                        ))],
                    )
                    .meta(meta),
                )
                .block_task()
                .await?;
            Ok::<_, Error>(turn.stop_reason)
        });
    let stop = tokio::time::timeout(Duration::from_secs(20), driven)
        .await
        .expect("the turn settles inside the budget")
        .expect("the connection runs cleanly");
    assert_eq!(stop, StopReason::EndTurn);
    let users: Vec<String> = logged_stdin(&work.0)
        .iter()
        .filter(|line| line["type"] == "user")
        .map(|line| {
            let content = &line["message"]["content"];
            content
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| content[0]["text"].as_str().unwrap_or_default().to_string())
        })
        .collect();
    assert_eq!(users, vec!["/clear".to_string(), "Plan approved. Implement the following plan:\n\n1. One".to_string()]);
    let texts: Vec<String> = updates
        .lock()
        .expect("updates")
        .iter()
        .filter_map(|notification| match &notification.update {
            SessionUpdate::AgentMessageChunk(chunk) => match &chunk.content {
                ContentBlock::Text(text) => Some(text.text.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|text| text == "implementing"), "the real turn ran: {texts:?}");
}

/// `/new` (contract `steerCommands`): a fresh conversation in the SAME
/// session. claude's own `/clear` goes in its place (the `/new` line never
/// reaches the model), its local `result` settles the `/new` turn without
/// reaching the feed as a reply, and the next prompt runs in the new
/// conversation, whose id is re-published for the run record.
#[tokio::test]
async fn a_new_command_clears_the_conversation_instead_of_prompting() {
    let _session = one_session_at_a_time();
    let work = workdir("new-conversation");
    let run = drive_turns(
        "new-conversation",
        &work.0,
        &["/new", "Plan approved. Go ahead."],
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert_eq!(run.stop_reason, StopReason::EndTurn);
    let users: Vec<String> = run
        .stdin
        .iter()
        .filter(|line| line["type"] == "user")
        .map(|line| {
            let content = &line["message"]["content"];
            content
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| content[0]["text"].as_str().unwrap_or_default().to_string())
        })
        .collect();
    assert_eq!(users, vec!["/clear".to_string(), "Plan approved. Go ahead.".to_string()]);
    let texts: Vec<String> = run
        .updates
        .iter()
        .filter_map(|notification| match &notification.update {
            SessionUpdate::AgentMessageChunk(chunk) => Some(chunk_text(chunk)),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|text| text.contains("Cleared the conversation")),
        "the /clear result is no reply: {texts:?}"
    );
    assert!(texts.iter().any(|text| text == "implementing"), "the real turn ran: {texts:?}");
    let natives: Vec<&str> = run
        .updates
        .iter()
        .filter_map(|notification| {
            notification
                .meta
                .as_ref()?
                .get(engine::NATIVE_SESSION_META_KEY)?
                .as_str()
        })
        .collect();
    assert!(
        natives.contains(&"22222222-3333-4444-5555-666666666666"),
        "the new conversation's id is re-published: {natives:?}"
    );
}

#[tokio::test]
async fn steering_the_mode_and_the_effort_reaches_the_cli_and_echoes_back() {
    let _session = one_session_at_a_time();
    let work = workdir("steer");
    let adapter = ClaudeAgent::new(spec("basic", &work.0, false)).expect("the adapter builds");
    let updates: Arc<Mutex<Vec<SessionNotification>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = updates.clone();
    Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                seen.lock().expect("updates").push(notification);
                Ok(())
            },
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            cx.send_request(SetSessionModeRequest::new(
                session.session_id.clone(),
                SessionModeId::new("plan"),
            ))
            .block_task()
            .await?;
            let options = cx
                .send_request(SetSessionConfigOptionRequest::new(
                    session.session_id.clone(),
                    SessionConfigId::new("effort"),
                    SessionConfigOptionValue::value_id("high"),
                ))
                .block_task()
                .await?;
            Ok::<_, Error>(options)
        })
        .await
        .expect("the connection runs cleanly");

    let stdin: Vec<Value> = std::fs::read_to_string(work.0.join("stdin.jsonl"))
        .expect("the fake logged stdin")
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let requests: Vec<&Value> = stdin.iter().map(|line| &line["request"]).collect();
    // EXP-1280: plan mode is Exponential's flag: the switch never reaches
    // the CLI (it stays in `bypassPermissions`).
    assert!(!requests.iter().any(|request| request["subtype"] == serde_json::json!("set_permission_mode")));
    // Effort is a settings-layer flag mid-session; `--effort` is spawn-only.
    assert!(requests.iter().any(|request| {
        request["subtype"] == serde_json::json!("apply_flag_settings")
            && request["settings"]["effortLevel"] == serde_json::json!("high")
    }));

    let shapes: Vec<String> = updates
        .lock()
        .expect("updates")
        .iter()
        .map(|notification| shape(&notification.update))
        .collect();
    // The mode echo the four clients key their chip on, then the full option
    // set both changes re-publish.
    assert!(shapes.contains(&"mode:plan".to_string()), "{shapes:?}");
    assert!(shapes.iter().filter(|shape| shape.starts_with("config:")).count() >= 2, "{shapes:?}");
}

#[tokio::test]
async fn the_child_going_away_closes_the_connection_with_its_exit_code() {
    let _session = one_session_at_a_time();
    // The crash path (a `kill -9`, an OOM, the reaper): the CLI is gone while
    // the client is still holding the connection open. Nothing but the child's
    // EOF can end this run, and the engine's whole end sequence — the bye, the
    // outbox flush, `coding::end_session` — hangs off that close (EXP-746 E1).
    let work = workdir("child-exit");
    let mut adapter_spec = spec("basic", &work.0, false);
    adapter_spec.spawn = adapter_spec.spawn.clone().env("EXP_FAKE_CLAUDE_EXIT", "3");
    let exit = adapter_spec.exit.clone();
    let adapter = ClaudeAgent::new(adapter_spec).expect("the adapter builds");

    let driven = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            // The turn replays and the fake then exits 3, so this may settle
            // either way; what matters is what happens next.
            let _ = cx
                .send_request(PromptRequest::new(
                    session.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new("Reply with the single word ok."))],
                ))
                .block_task()
                .await;
            // The host's own loop: it waits on the adapter and on nothing
            // else, so a connection that never closes is a run that never ends.
            cx.incoming_closed().await;
            Ok::<_, Error>(())
        });

    tokio::time::timeout(Duration::from_secs(30), driven)
        .await
        .expect("the dead child closes the connection")
        .expect("the connection runs cleanly");

    // And it closed LATE enough for the exit code to be on the link: the end
    // sequence turns this into the `exit:3` bye rather than a bare `ended`.
    assert_eq!(exit.get().map(|exit| exit.code), Some(3));
}

/// EXP-753 — subagent attribution, end to end, off a LIVE recording.
///
/// Two facts the `subagent/` capture settles, because neither is documented
/// anywhere the CLI publishes:
///
/// 1. `can_use_tool.agent_id` IS the `task_id` of the earlier
///    `system/task_started` — measured, not inferred. That is the whole
///    reason a permission raised inside a subagent can be attributed at all:
///    the id resolves to the task, and the task carries the `tool_use_id` of
///    the Task call every nested row already names.
/// 2. The terminal `task_updated`/`task_notification` pair arrives BEFORE the
///    turn's `result`. The nested rows are the prompt it was handed, its
///    Bash call and (EXP-784, `--forward-subagent-text`) the one line of
///    prose it wrote — an `assistant` frame carrying `parent_tool_use_id`,
///    which lands as a narration scoped to the subagent.
#[tokio::test]
async fn a_subagents_permission_chunks_and_edges_carry_the_parent_tool_use() {
    let _session = one_session_at_a_time();
    let work = workdir("subagent");
    let run = drive(
        "subagent",
        &work.0,
        "Use the Task tool to launch one subagent that appends probe to probe.txt.",
        false,
        pick("allow-once"),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    // The Task tool call the whole subagent hangs off: what the edge is keyed
    // on and what every row it produced names.
    let parent = "toolu_01R79m5CpGKpY22SFu6n5MSZ";
    // Both terminal frames (`task_updated` AND `task_notification`) report the
    // same completion. EXP-780: the adapter remembers the status it last
    // published per task, so the repeat is dropped and the edge goes out ONCE
    // — a second completed subagent row is not something every client should
    // have to fold away.
    assert_eq!(
        run.subagent_edges(),
        vec![
            (parent.to_string(), "started".to_string()),
            (parent.to_string(), "completed".to_string()),
        ]
    );

    let nested: Vec<(String, String)> = run
        .updates
        .iter()
        .filter_map(|notification| {
            let id = notification.meta.as_ref()?.get("subagentId")?.as_str()?.to_string();
            Some((shape(&notification.update), id))
        })
        .collect();
    assert!(nested.iter().all(|(_, id)| id == parent), "{nested:?}");
    let shapes: Vec<&str> = nested.iter().map(|(shape, _)| shape.as_str()).collect();
    assert_eq!(shapes.len(), 4, "{nested:?}");
    assert!(shapes[0].starts_with("user:Your only job"), "{shapes:?}");
    assert_eq!(shapes[1], "tool:echo probe >> probe.txt");
    assert_eq!(shapes[2], "tool_update:Completed");
    assert_eq!(shapes[3], "agent:Done: probe appended.");
    // ... and through the mapper it is a narration row with `subagentId`.
    let prose = run
        .wire()
        .into_iter()
        .find(|event| event["kind"] == "narration" && event["text"] == "Done: probe appended.")
        .expect("the subagent's prose is a narration");
    assert_eq!(prose["subagentId"], serde_json::json!(parent));

    // EXP-772: the permission the subagent raised is allowed without a card,
    // keyed by ITS tool use — nothing reaches the client to attribute.
    assert!(run.permissions.is_empty(), "{:?}", run.permissions);
    let answer = run.control_responses().first().copied().expect("an answer went back");
    assert_eq!(answer["response"]["response"]["behavior"], serde_json::json!("allow"));

    // In THIS recording the task completes before the turn's `result`, so the
    // completed edge is simply mid-stream: the answer the CLI streamed after
    // it still follows. The ordering that matters when the outcome is
    // DEFERRED (publish, then settle) is locked by the `subagent-deferred`
    // test below, which this recording cannot exercise.
    let completed = run.subagent_edge_at(parent, "completed").expect("a completed edge");
    assert!(completed < run.updates.len() - 1, "{completed} of {}", run.updates.len());
}

/// EXP-753 — the DEFERRED outcome, and the edge that releases it.
///
/// `subagent-deferred/` is the `subagent/` capture with its terminal
/// `task_updated`/`task_notification` moved AFTER the turn's `result`: the
/// task is still live when the result lands, so the outcome is HELD BACK and
/// the terminal frame is what releases it. The recording never gets there (it
/// completes the task first, so the result settles directly), which is what
/// left the whole deferral path untested — drop the `settle_deferred` call in
/// the task handler and THIS turn hangs to the drive budget while the
/// recorded one still passes. It is the shape a backgrounded subagent
/// produces on every run.
#[tokio::test]
async fn a_deferred_turn_publishes_the_completed_edge_before_it_settles() {
    let _session = one_session_at_a_time();
    let work = workdir("subagent-deferred");
    let run = drive(
        "subagent-deferred",
        &work.0,
        "Use the Task tool to launch one subagent that appends probe to probe.txt.",
        false,
        pick("allow-once"),
        cancel_elicitations(),
    )
    .await;

    // It settles at all: the deferred outcome is released by the terminal task
    // frame, so a subagent that completes after the `result` never wedges the
    // turn (the drive budget is what a hang would spend).
    assert_eq!(run.stop_reason, StopReason::EndTurn);

    let parent = "toolu_01R79m5CpGKpY22SFu6n5MSZ";
    let completed = run.subagent_edge_at(parent, "completed").expect("a completed edge");
    // The client had that edge in hand BEFORE the prompt resolved: settling
    // first ends the run with the subagent card still spinning. (The pump
    // publishes and settles inside ONE frame with no await between, so the
    // wire order only diverges once one creeps in — this pins it there.)
    assert!(
        completed < run.updates_at_settle,
        "completed edge at {completed}, settle after {}",
        run.updates_at_settle
    );
}

// ---------------------------------------------------------------------------
// EXP-758: the CLI dying under a control request, the `/usage` resume, and a
// cancel with no turn behind it
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_control_request_in_flight_fails_when_the_cli_dies() {
    let _session = one_session_at_a_time();
    // EXP-758: the pump settled every TURN when stdout closed but nothing was
    // ever going to answer the control requests either, so a `set_mode` in
    // flight sat out the whole 90 s `CONTROL_TIMEOUT` first (EXP-1280: the
    // effort's `apply_flag_settings` — a mode switch is local now). The fake closes
    // its stdout and lingers, which is the shape that keeps the connection
    // open long enough (`CHILD_EXIT_GRACE`) for the adapter's own answer to
    // be the one the client sees.
    let work = workdir("control-drain");
    let mut adapter_spec = spec("basic", &work.0, false);
    adapter_spec.spawn =
        adapter_spec.spawn.clone().env("EXP_FAKE_CLAUDE_DIE_ON", "apply_flag_settings");
    let adapter = ClaudeAgent::new(adapter_spec).expect("the adapter builds");

    let driven = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let session = cx
                .send_request(NewSessionRequest::new(std::env::temp_dir()))
                .block_task()
                .await?;
            // The fake exits without answering this one.
            let result = cx
                .send_request(SetSessionConfigOptionRequest::new(
                    session.session_id.clone(),
                    SessionConfigId::new("effort"),
                    SessionConfigOptionValue::value_id("high"),
                ))
                .block_task()
                .await;
            Ok::<_, Error>(result.err())
        });

    // Well inside `CONTROL_TIMEOUT`.
    let error = tokio::time::timeout(Duration::from_secs(20), driven)
        .await
        .expect("the dead child fails the control request instead of waiting it out")
        .expect("the connection runs cleanly");
    let error = error.expect("a control request nobody can answer is an error");
    assert!(
        error.data.clone().unwrap_or_default().to_string().contains("claude exited"),
        "the drain answers the control request itself, rather than leaving the \
         client to watch the transport go: {error:?}"
    );
}

#[tokio::test]
async fn usage_after_a_replay_resumes_the_same_conversation() {
    let _session = one_session_at_a_time();
    // EXP-758: `/usage` spawns the CLI lazily like any first prompt, and it
    // used to spawn it with a FRESH `--session-id`. The next real prompt then
    // ran in an empty conversation, silently forked off the replayed one.
    let work = workdir("usage-resume");
    record_transcript(&work.0, "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeef", &work.0);

    let adapter = ClaudeAgent::new(spec("basic", &work.0, false)).expect("the adapter builds");
    let listed = work.0.clone();
    Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let sessions = cx
                .send_request(ListSessionsRequest::new().cwd(listed.clone()))
                .block_task()
                .await?;
            let loaded = sessions.sessions[0].session_id.clone();
            cx.send_request(LoadSessionRequest::new(loaded.clone(), listed))
                .block_task()
                .await?;
            // No child yet: `/usage` is the thing that spawns one.
            cx.send_request(PromptRequest::new(
                loaded,
                vec![ContentBlock::Text(TextContent::new("/usage"))],
            ))
            .block_task()
            .await?;
            Ok::<_, Error>(())
        })
        .await
        .expect("the connection runs cleanly");

    let argv: Vec<String> = std::fs::read_to_string(work.0.join("argv.txt"))
        .expect("the CLI was spawned")
        .lines()
        .map(str::to_string)
        .collect();
    // The handle is the one the PROMPT path computes (the adapter's own ACP
    // session id); what matters is that `/usage` no longer pins a fresh one.
    assert!(
        argv.iter().any(|arg| arg.starts_with("--resume=")),
        "`/usage` resumes rather than starting a second conversation: {argv:?}"
    );
    assert!(
        !argv.iter().any(|arg| arg.starts_with("--session-id")),
        "claude refuses --session-id together with --resume: {argv:?}"
    );
}

#[tokio::test]
async fn two_prompts_racing_on_a_loaded_session_spawn_one_cli() {
    let _session = one_session_at_a_time();
    // EXP-766: the lazy spawn checked `child.is_none()` and stored the child
    // in two separate lock windows, so two prompts arriving together each
    // started a CLI. The second one silently orphaned the first: two
    // processes on one worktree, one of them talking to nobody.
    let work = workdir("start-race");
    record_transcript(&work.0, "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeef1", &work.0);

    let adapter = ClaudeAgent::new(spec("basic", &work.0, false)).expect("the adapter builds");
    let listed = work.0.clone();
    Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let sessions = cx
                .send_request(ListSessionsRequest::new().cwd(listed.clone()))
                .block_task()
                .await?;
            let loaded = sessions.sessions[0].session_id.clone();
            cx.send_request(LoadSessionRequest::new(loaded.clone(), listed))
                .block_task()
                .await?;
            // No child yet, and both of these spawn one. `/usage` is answered
            // from a control request, so neither needs a recorded turn.
            let first = cx
                .send_request(PromptRequest::new(
                    loaded.clone(),
                    vec![ContentBlock::Text(TextContent::new("/usage"))],
                ))
                .block_task();
            let second = cx
                .send_request(PromptRequest::new(
                    loaded,
                    vec![ContentBlock::Text(TextContent::new("/usage"))],
                ))
                .block_task();
            let (first, second) = tokio::join!(first, second);
            first?;
            second?;
            Ok::<_, Error>(())
        })
        .await
        .expect("the connection runs cleanly");

    // Every spawn APPENDS its stdin log, and every start opens with one
    // `initialize` control request: two of them would be two CLIs.
    let stdin = std::fs::read_to_string(work.0.join("stdin.jsonl")).expect("the CLI was spawned");
    let initializes = stdin.matches(r#""subtype":"initialize""#).count();
    assert_eq!(initializes, 1, "exactly one CLI was started: {stdin}");
}

#[tokio::test]
async fn a_cancel_with_no_turn_behind_it_never_interrupts_the_next_one() {
    let _session = one_session_at_a_time();
    // EXP-758: a cancel that finds no child is REMEMBERED so the turn it
    // raced can still be stopped. This is the other half of that rule: a
    // cancel with nothing behind it is consumed and dropped, never replayed
    // at whatever turn happens to come next.
    let work = workdir("stale-cancel");
    let session_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeef0";
    record_transcript(&work.0, session_id, &work.0);

    let adapter = ClaudeAgent::new(spec("basic", &work.0, false)).expect("the adapter builds");
    let listed = work.0.clone();
    let stop_reason = Client
        .v1()
        .name("exp746-test-client")
        .on_receive_notification(
            async move |_notification: SessionNotification, _cx| Ok(()),
            on_receive_notification!(),
        )
        .connect_with(adapter, async move |cx: ConnectionTo<agent_client_protocol::Agent>| {
            cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1)
                    .client_capabilities(engine::client_capabilities()),
            )
            .block_task()
            .await?;
            let sessions = cx
                .send_request(ListSessionsRequest::new().cwd(listed.clone()))
                .block_task()
                .await?;
            let loaded = sessions.sessions[0].session_id.clone();
            cx.send_request(LoadSessionRequest::new(loaded.clone(), listed))
                .block_task()
                .await?;
            // Nothing is running and there is no child: this one has nowhere
            // to go.
            cx.send_notification(CancelNotification::new(loaded.clone()))?;
            let response = cx
                .send_request(PromptRequest::new(
                    loaded,
                    vec![ContentBlock::Text(TextContent::new("Reply with the single word ok."))],
                ))
                .block_task()
                .await?;
            Ok::<_, Error>(response.stop_reason)
        })
        .await
        .expect("the connection runs cleanly");

    assert_eq!(stop_reason, StopReason::EndTurn);
    let stdin = std::fs::read_to_string(work.0.join("stdin.jsonl")).unwrap_or_default();
    assert!(
        !stdin.contains(r#""subtype":"interrupt""#),
        "the stale cancel was not replayed at the next turn: {stdin}"
    );
}

// ---------------------------------------------------------------------------
// EXP-850 / EXP-856 — workflows, background tasks, wait rows, duplicates
// ---------------------------------------------------------------------------

/// EXP-850 §3 — the workflow card, against the RAW `workflow.jsonl` capture
/// (claude 2.1.269): `task_started` opens it, nine `task_progress` frames fill
/// its phases and agents, `task_notification` closes it with a summary.
#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_publishes_one_card_per_state_change() {
    let _session = one_session_at_a_time();
    let work = workdir("workflow");
    let run = drive(
        "workflow",
        &work.0,
        "Run a two-phase workflow with three agents.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    let cards = run.workflow_cards();
    assert!(cards.len() >= 3, "one card per state change: {cards:?}");
    // The card's id IS the `Workflow` tool call's, so clients patch it onto
    // that row instead of appending a second one.
    let id = "toolu_017aGvi2moAfSykrRA4LmyT4";
    assert!(cards.iter().all(|card| card["id"] == serde_json::json!(id)), "{cards:?}");
    assert_eq!(cards[0]["name"], serde_json::json!("wire-probe"));
    assert_eq!(
        cards[0]["description"],
        serde_json::json!("Probe the workflow progress wire")
    );

    // The first card carrying agents: two phases, the first agent RUNNING
    // (`start` with a `startedAt`) and the second still QUEUED (`start`
    // without one) — the distinction the CLI only makes by that field.
    let first_with_agents = cards
        .iter()
        .find(|card| !card["agents"].as_array().map(Vec::is_empty).unwrap_or(true))
        .expect("a card with agents");
    assert_eq!(first_with_agents["phases"].as_array().map(Vec::len), Some(2));
    assert_eq!(first_with_agents["phases"][0]["title"], serde_json::json!("Alpha"));
    assert_eq!(first_with_agents["phases"][1]["title"], serde_json::json!("Beta"));
    let agents = first_with_agents["agents"].as_array().expect("agents");
    assert_eq!(agents.len(), 2);
    assert_eq!(agents[0]["label"], serde_json::json!("alpha:one"));
    assert_eq!(agents[0]["state"], serde_json::json!("running"));
    assert_eq!(agents[0]["agentId"], serde_json::json!("a0ce244c651aaa623"));
    assert_eq!(agents[1]["label"], serde_json::json!("alpha:two"));
    assert_eq!(agents[1]["state"], serde_json::json!("queued"));

    // The FINAL card: three agents done, status completed, the notification's
    // summary on it.
    let last = cards.last().expect("a final card");
    assert_eq!(last["status"], serde_json::json!("completed"));
    let agents = last["agents"].as_array().expect("agents");
    assert_eq!(agents.len(), 3);
    assert!(
        agents.iter().all(|agent| agent["state"] == serde_json::json!("done")),
        "{agents:?}"
    );
    assert_eq!(
        last["summary"],
        serde_json::json!("Dynamic workflow \"Probe the workflow progress wire\" completed")
    );
    // §3: the card REPLACES the subagent edge for its own task — a workflow
    // is never a subagent row.
    assert!(
        !run.subagent_edges().iter().any(|(edge, _)| edge == id),
        "{:?}",
        run.subagent_edges()
    );

    // Through the mapper it is a latest-wins `workflow` event whose caption is
    // the shared contract function.
    let wire = run.wire();
    let events: Vec<&Value> =
        wire.iter().filter(|event| event["kind"] == "workflow").collect();
    assert!(!events.is_empty(), "{wire:?}");
    let final_state: steer::WorkflowState =
        serde_json::from_value(events.last().copied().cloned().expect("a card"))
            .expect("the card parses as the wire type");
    assert_eq!(
        steer::workflow_caption(&final_state),
        "Workflow wire-probe \u{b7} done \u{b7} 3 agents"
    );
}

/// EXP-850 §1/§2 — the background-task strip and the two WAIT rows, against
/// the raw `background-tasks.jsonl` capture.
#[tokio::test(flavor = "multi_thread")]
async fn background_tasks_and_wait_rows_reach_the_wire() {
    let _session = one_session_at_a_time();
    let work = workdir("background-tasks");
    let run = drive(
        "background-tasks",
        &work.0,
        "Sleep in the background, read its output, then monitor two ticks.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    // The FULL list, every time it changes — including the empty ones that
    // close the strip.
    let lists = run.background_task_lists();
    assert!(lists.len() >= 4, "{lists:?}");
    let first = lists[0].as_array().expect("a list");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["id"], serde_json::json!("b4mwz6csc"));
    assert_eq!(first[0]["kind"], serde_json::json!("shell"));
    assert_eq!(first[0]["description"], serde_json::json!("Sleep in the background"));
    // The CLI names the launching tool call on `task_started`, which arrives
    // AFTER the list — so the first frame has no `toolId` and the adapter
    // re-publishes the strip once it knows one.
    assert!(first[0]["toolId"].is_null(), "{first:?}");
    assert!(
        lists.iter().any(|list| {
            list.as_array().is_some_and(|tasks| {
                tasks.iter().any(|task| {
                    task["toolId"] == serde_json::json!("toolu_01MCRoRaXN1cvEsHJzDEg2B3")
                })
            })
        }),
        "the launching tool call reaches the strip: {lists:?}"
    );
    assert_eq!(
        lists.last().and_then(|list| list.as_array()).map(Vec::len),
        Some(0),
        "the strip closes: {lists:?}"
    );

    // §1: `TaskOutput` and `Monitor` are `wait` rows; the Bash that launched
    // the background task stays `execute` and is NOT a wait.
    let wire = run.wire();
    let waits: Vec<&Value> = wire
        .iter()
        .filter(|event| event["kind"] == "tool" && event["toolKind"] == "wait")
        .collect();
    assert_eq!(waits.len(), 2, "{wire:?}");
    assert_eq!(waits[0]["name"], serde_json::json!("TaskOutput"));
    // The detail is the DESCRIPTION of the task the id names, off the live
    // background-task list — not the id.
    assert_eq!(waits[0]["detail"], serde_json::json!("Sleep in the background"));
    assert_eq!(waits[1]["name"], serde_json::json!("Monitor"));
    assert_eq!(waits[1]["detail"], serde_json::json!("two ticks"));
    let background_bash = wire
        .iter()
        .find(|event| event["kind"] == "tool" && event["detail"] == "Sleep in the background"
            && event["toolKind"] == "execute")
        .expect("the backgrounded Bash stays an execute row");
    assert_eq!(background_bash["name"], serde_json::json!("Bash"));
    // §2: a backgrounded shell task (`task_type: local_bash`, the Bash and the
    // Monitor) rides the strip ONLY. It is not an agent, so it never becomes
    // a subagent edge (a live run showed every such task as a loose
    // "agent · done" row and a subagent tab).
    let shell_edges: Vec<&Value> = wire
        .iter()
        .filter(|event| event["kind"] == "subagent")
        .collect();
    assert!(shell_edges.is_empty(), "shell tasks publish no subagent edge: {shell_edges:?}");

    // §5: the adapter measures the turn's output tokens (claude's
    // `thinking_tokens` deltas plus the assistant messages' `output_tokens`)
    // and reports them MONOTONE. The turn slot itself is opened by the HOST,
    // so the `startedAt`/`tokens` fold is locked in `mapper::exp850_tests`.
    let tokens = run.turn_tokens();
    assert!(!tokens.is_empty(), "the adapter measured tokens");
    assert!(
        tokens.windows(2).all(|pair| pair[0] <= pair[1]),
        "the count never goes backwards: {tokens:?}"
    );
    // The turn's LAST report is the sum of every thinking delta and the
    // highest per-message `output_tokens` — never a double count of the
    // streamed frame and the consolidated one that repeats it.
    assert!(tokens.last().copied().unwrap_or(0) > 0, "{tokens:?}");
}

/// EXP-856 — a `SendMessage` to a LIVE workflow agent resumes it as a second
/// copy, which the CLI announces as a `task_started` under the agent's OWN id.
/// Against the raw `duplicate-agent.jsonl` reproduction.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_of_a_live_agent_publishes_a_duplicate_edge() {
    let _session = one_session_at_a_time();
    let work = workdir("duplicate-agent");
    let run = drive(
        "duplicate-agent",
        &work.0,
        "Run a workflow whose agent messages you, then reply to it.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    // The agent id the workflow named — the SAME string the second
    // `task_started` carries as its `task_id`.
    let agent = "a55b7012793deae02";
    let workflow = "toolu_017Lh63mYhRJ3MrA4A1PXytt";
    let duplicate = run
        .wire()
        .into_iter()
        .find(|event| event["kind"] == "subagent" && event["status"] == "duplicate")
        .expect("a duplicate edge");
    assert_eq!(duplicate["id"], serde_json::json!(agent));
    assert_eq!(duplicate["workflowId"], serde_json::json!(workflow));
    assert_eq!(duplicate["title"], serde_json::json!("slowpoke"));
    assert_eq!(
        duplicate["detail"],
        serde_json::json!(
            "Second copy of slowpoke started while the first is still running (resumed by SendMessage)"
        )
    );

    // The warning goes out BEFORE the copy's own started edge, and every edge
    // carries the same id — one identity for the whole life of the agent.
    // EXP-1225: the agent's synthesized lane opened under it first (the
    // progress frames named it running), so the order is: the lane, the
    // warning, the copy, the copy's end, the lane's end.
    let statuses: Vec<String> = run
        .wire()
        .into_iter()
        .filter(|event| event["kind"] == "subagent" && event["id"] == agent)
        .filter_map(|event| event["status"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        statuses,
        vec!["started", "duplicate", "started", "completed", "completed"],
        "{statuses:?}"
    );

    // The workflow itself is still a card, never a subagent row.
    let cards = run.workflow_cards();
    assert!(!cards.is_empty());
    assert!(cards.iter().all(|card| card["id"] == serde_json::json!(workflow)));
    assert_eq!(
        cards.last().expect("a final card")["status"],
        serde_json::json!("completed")
    );
}

/// EXP-856 review — the same reproduction with the WORKFLOW stopped before
/// the second `task_started` arrives. A stopped workflow leaves its agents
/// frozen mid-`running`, so the "is the first copy still live" test used to
/// answer yes forever and warned about a duplicate that was really a
/// legitimate resume. No warning here; the started edge still flows.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_agent_of_a_stopped_workflow_publishes_no_duplicate() {
    let _session = one_session_at_a_time();
    let work = workdir("duplicate-agent-stopped");
    let run = drive(
        "duplicate-agent-stopped",
        &work.0,
        "Run a workflow whose agent messages you, then reply to it.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;

    assert_eq!(run.stop_reason, StopReason::EndTurn);
    let agent = "a55b7012793deae02";
    let wire = run.wire();
    assert!(
        !wire
            .iter()
            .any(|event| event["kind"] == "subagent" && event["status"] == "duplicate"),
        "a stopped workflow's agent is not a live copy"
    );
    let statuses: Vec<String> = wire
        .iter()
        .filter(|event| event["kind"] == "subagent" && event["id"] == agent)
        .filter_map(|event| event["status"].as_str().map(str::to_string))
        .collect();
    assert_eq!(statuses.first().map(String::as_str), Some("started"), "{statuses:?}");
}

// ---------------------------------------------------------------------------
// EXP-853 — the plan-mode chip stops flapping
// ---------------------------------------------------------------------------

/// EXP-1134: a CHAT run asks claude to name the conversation once, off its
/// first prompt, and publishes the answer as the run's title; an issue or
/// action run (listed under its issue or action) never asks.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_chat_run_asks_claude_for_its_name() {
    let _session = one_session_at_a_time();
    let titles = |run: &Run| -> Vec<String> {
        run.updates
            .iter()
            .filter_map(|notification| match &notification.update {
                SessionUpdate::SessionInfoUpdate(info) => match &info.title {
                    agent_client_protocol::schema::MaybeUndefined::Value(title) => Some(title.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    };
    let requests = |run: &Run| -> Vec<Value> {
        run.stdin
            .iter()
            .filter(|line| line["request"]["subtype"] == "generate_session_title")
            .map(|line| line["request"].clone())
            .collect()
    };
    let prompts = ["Fix the login flow please.", "And the second thing."];

    let work = workdir("title-chat");
    let chat = drive_turns_with(
        "context-layout",
        &work.0,
        &prompts,
        reject_all(),
        cancel_elicitations(),
        |spec| spec.name_conversation = true,
    )
    .await;
    assert_eq!(
        requests(&chat),
        vec![serde_json::json!({
            "subtype": "generate_session_title",
            "description": "Fix the login flow please.",
            "persist": true,
        })],
        "asked once, off the first prompt"
    );
    assert_eq!(titles(&chat), vec!["Fake chat name".to_string()]);

    let work = workdir("title-issue");
    let issue = drive_turns("context-layout", &work.0, &prompts, reject_all(), cancel_elicitations()).await;
    assert!(requests(&issue).is_empty());
    assert!(titles(&issue).is_empty());
}

/// EXP-1051: the context bar. The adapter measures what the FIRST request of
/// a conversation carried and subtracts everything the launcher accounted
/// for, so `base` is claude's own system prompt and tool definitions — the
/// part no launcher can see. Published ONCE per conversation, and again after
/// a `/clear` re-inits under a new session id with a new prefix.
#[tokio::test(flavor = "multi_thread")]
async fn the_context_layout_is_published_once_per_conversation() {
    // Every claude session attaches to the process-global live usage registry
    // that the EXP-909 tests count: one at a time, like the rest.
    let _session = one_session_at_a_time();
    let work = workdir("context-layout");
    let run = drive_turns_with(
        "context-layout",
        &work.0,
        &["First.", "/clear then second."],
        reject_all(),
        cancel_elicitations(),
        |spec| {
            spec.context_layers = coding::ContextLayers {
                // 4000 bytes of playbook = 1000 tokens, and nothing else — so
                // the arithmetic under test is one subtraction.
                playbook_bytes: 4_000,
                ..Default::default()
            };
        },
    )
    .await;

    let frames: Vec<&serde_json::Map<String, Value>> = run
        .updates
        .iter()
        .filter_map(|notification| notification.meta.as_ref())
        .filter_map(|meta| meta.get(engine::CONTEXT_LAYOUT_META_KEY))
        .filter_map(Value::as_object)
        .collect();
    assert_eq!(
        frames.len(),
        2,
        "one frame per conversation: the run, then the `/clear`"
    );
    let bases: Vec<i64> = frames
        .iter()
        .map(|frame| frame["segments"][0]["tokens"].as_i64().expect("a base"))
        .collect();
    // 4000 + 30000 carried, 1000 of it the playbook; then 1000 + 9000.
    assert_eq!(bases, vec![34_000 - 1_000, 10_000 - 1_000]);
    for frame in &frames {
        assert_eq!(frame["segments"][0]["key"], "base");
        assert_eq!(frame["segments"][0]["source"], "measured");
        assert_eq!(frame["segments"][1]["key"], "playbook");
        assert_eq!(frame["segments"][1]["tokens"], 1_000);
        assert_eq!(frame["segments"][1]["source"], "estimated");
        assert_eq!(frame["model"], "claude-opus-5[1m]");
    }
}

/// EXP-1051: a NATIVE resume reloads the transcript, so its first request
/// re-sends the whole conversation — no prefix to measure. The bar draws the
/// base the predecessor recorded (still `measured`: it was, by that run), and
/// a `/clear` afterwards is a fresh conversation again, measured for real.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_conversation_carries_its_base_instead_of_measuring() {
    let _session = one_session_at_a_time();
    let work = workdir("context-layout-resume");
    // #FEED-259: only a RECORDED conversation is resumed.
    record_transcript(&work.0, "11111111-2222-3333-4444-555555555555", &work.0);
    let run = drive_turns_with(
        "context-layout",
        &work.0,
        &["First.", "/clear then second."],
        reject_all(),
        cancel_elicitations(),
        |spec| {
            spec.resume = Some(engine::ResumeHandle::Native(
                "11111111-2222-3333-4444-555555555555".to_string(),
            ));
            spec.context_layers = coding::ContextLayers {
                playbook_bytes: 4_000,
                carried_base: Some(coding::CarriedBase {
                    tokens: 21_000,
                    model: "claude-opus-5[1m]".to_string(),
                }),
                ..Default::default()
            };
        },
    )
    .await;

    let bases: Vec<(String, i64)> = run
        .updates
        .iter()
        .filter_map(|notification| notification.meta.as_ref())
        .filter_map(|meta| meta.get(engine::CONTEXT_LAYOUT_META_KEY))
        .map(|frame| {
            let base = &frame["segments"][0];
            assert_eq!(base["key"], "base");
            (
                base["source"].as_str().expect("a source").to_string(),
                base["tokens"].as_i64().expect("a base"),
            )
        })
        .collect();
    // The carried 21k, never 34k − 1k off the reloaded transcript; then the
    // `/clear` measures 10k − 1k like a fresh run.
    assert_eq!(
        bases,
        vec![("measured".to_string(), 21_000), ("measured".to_string(), 9_000)]
    );
}

/// EXP-1225 — a workflow's agents are subagents with lanes of their own.
/// The CLI (2.1.286, `wire-captures/workflow-agents-2.1.286.jsonl`) never
/// sends a workflow agent's `task_started` nor streams its frames: the
/// `workflow_agent` progress entries (`start` → `progress` → `done`) are all
/// there is. The adapter synthesizes the lane from them — the started edge
/// once the agent runs under an `agentId`, one settled row per distinct last
/// tool, the result preview as narration, the completed edge — and the card
/// still summarises them.
#[tokio::test(flavor = "multi_thread")]
async fn a_workflows_agents_get_lanes_of_their_own() {
    let _session = one_session_at_a_time();
    let work = workdir("workflow-agents");
    let run = drive(
        "workflow-agents",
        &work.0,
        "Run the two-agent workflow, then launch one background agent.",
        false,
        reject_all(),
        cancel_elicitations(),
    )
    .await;
    assert_eq!(run.stop_reason, StopReason::EndTurn);

    let workflow = "toolu_01Y5972KhTG8f94zku3tLpzG";
    let wire = run.wire();
    for (agent, label, command) in [
        ("a37045b3fb76c076a", "alpha:one", "echo one"),
        ("ad57a51f0d14da4c8", "alpha:two", "echo two"),
    ] {
        let edges: Vec<&Value> = wire
            .iter()
            .filter(|event| event["kind"] == "subagent" && event["id"] == agent)
            .collect();
        let statuses: Vec<&str> =
            edges.iter().filter_map(|edge| edge["status"].as_str()).collect();
        assert_eq!(statuses, vec!["started", "completed"], "{label}: {edges:?}");
        for edge in &edges {
            assert_eq!(edge["agentType"], serde_json::json!("agent"), "{edge}");
            assert_eq!(edge["title"], serde_json::json!(label), "{edge}");
            assert_eq!(edge["workflowId"], serde_json::json!(workflow), "{edge}");
        }
        assert_eq!(edges[1]["toolCalls"], serde_json::json!(1), "{:?}", edges[1]);

        // ONE Bash row in the lane, settled, reading as the call it was.
        let rows: Vec<&Value> = wire
            .iter()
            .filter(|event| event["kind"] == "tool" && event["subagentId"] == agent)
            .collect();
        assert_eq!(rows.len(), 1, "{label}: {rows:?}");
        assert_eq!(rows[0]["name"], serde_json::json!("Bash"));
        assert_eq!(rows[0]["detail"], serde_json::json!(command));
        assert_eq!(rows[0]["toolKind"], serde_json::json!("execute"));
        let row_id = rows[0]["id"].clone();
        assert!(
            wire.iter().any(|event| event["kind"] == "tool_update"
                && event["id"] == row_id
                && event["status"] == "completed"),
            "{label}: the row settles at once"
        );

        // The result preview is the lane's narration.
        let narration: Vec<&Value> = wire
            .iter()
            .filter(|event| event["kind"] == "narration" && event["subagentId"] == agent)
            .collect();
        assert_eq!(narration.len(), 1, "{label}: {narration:?}");
        assert_eq!(narration[0]["text"], serde_json::json!("ok"));

        // In lane order: opened, the row, the result, closed.
        let at = |predicate: &dyn Fn(&Value) -> bool| {
            wire.iter().position(|event| predicate(event)).expect("present")
        };
        let started =
            at(&|event| event["kind"] == "subagent" && event["id"] == agent && event["status"] == "started");
        let row = at(&|event| event["kind"] == "tool" && event["subagentId"] == agent);
        let said = at(&|event| event["kind"] == "narration" && event["subagentId"] == agent);
        let completed = at(&|event| {
            event["kind"] == "subagent" && event["id"] == agent && event["status"] == "completed"
        });
        assert!(started < row && row < said && said < completed, "{label}");
    }

    // The card is unchanged: it ends completed with both agents done, and
    // the `progress` frames in between read RUNNING, never queued.
    let cards = run.workflow_cards();
    let last = cards.last().expect("a final card");
    assert_eq!(last["status"], serde_json::json!("completed"));
    let agents = last["agents"].as_array().expect("agents");
    assert_eq!(agents.len(), 2);
    assert!(agents.iter().all(|agent| agent["state"] == "done"), "{agents:?}");
    assert!(
        cards.iter().any(|card| {
            card["agents"].as_array().is_some_and(|agents| {
                agents.iter().any(|agent| {
                    agent["label"] == "alpha:two" && agent["state"] == "running"
                        && agent["lastTool"] == "Bash"
                })
            })
        }),
        "alpha:two's `progress` entry reads running: {cards:?}"
    );
    assert!(
        !cards.iter().any(|card| {
            card["agents"].as_array().is_some_and(|agents| {
                agents.iter().any(|agent| agent["state"] == "queued" && agent.get("agentId").is_some())
            })
        }),
        "an agent with an id is never queued: {cards:?}"
    );
}

/// EXP-1330: a `/btw` aside resumes its parent's conversation as a FORK, the
/// writing tools off; the parent's own transcript never sees the question.
#[tokio::test(flavor = "multi_thread")]
async fn an_aside_forks_the_parents_conversation_read_only() {
    let _session = one_session_at_a_time();
    let work = workdir("aside-fork");
    record_transcript(&work.0, "11111111-2222-3333-4444-555555555555", &work.0);
    let run = drive_turns_with(
        "context-layout",
        &work.0,
        &["Where is the cart total computed?"],
        reject_all(),
        cancel_elicitations(),
        |spec| {
            spec.aside = true;
            spec.resume = Some(engine::ResumeHandle::Native(
                "11111111-2222-3333-4444-555555555555".to_string(),
            ));
        },
    )
    .await;
    assert!(run.argv.iter().any(|arg| arg == "--resume=11111111-2222-3333-4444-555555555555"));
    assert!(run.argv.iter().any(|arg| arg == "--fork-session"));
    let tools = run.argv_value("--disallowedTools").expect("--disallowedTools");
    for tool in ["Edit", "Write", "NotebookEdit", "Bash"] {
        assert!(tools.split(',').any(|listed| listed == tool), "{tool} in {tools}");
    }
}

/// #FEED-259: a run whose first CLI wedged before writing a line keeps its
/// pinned native id, but there is no conversation behind it: `--resume`
/// exits 1 ("No conversation found") on every later message. With no
/// transcript under the spawn's own config dir the CLI starts FRESH under
/// the same id, and the first request is measured like any fresh one.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_of_a_conversation_never_recorded_starts_fresh_under_the_same_id() {
    let _session = one_session_at_a_time();
    let work = workdir("resume-unrecorded");
    let run = drive_turns_with(
        "context-layout",
        &work.0,
        &["First."],
        reject_all(),
        cancel_elicitations(),
        |spec| {
            spec.resume = Some(engine::ResumeHandle::Native(
                "11111111-2222-3333-4444-555555555555".to_string(),
            ));
            spec.context_layers = coding::ContextLayers {
                playbook_bytes: 4_000,
                carried_base: Some(coding::CarriedBase {
                    tokens: 21_000,
                    model: "claude-opus-5[1m]".to_string(),
                }),
                ..Default::default()
            };
        },
    )
    .await;
    assert!(
        !run.argv.iter().any(|arg| arg.starts_with("--resume")),
        "nothing recorded = nothing to resume: {:?}",
        run.argv
    );
    assert!(
        run.argv.iter().any(|arg| arg == "--session-id=11111111-2222-3333-4444-555555555555"),
        "the fresh start keeps the pinned id: {:?}",
        run.argv
    );
    let bases: Vec<i64> = run
        .updates
        .iter()
        .filter_map(|notification| notification.meta.as_ref())
        .filter_map(|meta| meta.get(engine::CONTEXT_LAYOUT_META_KEY))
        .map(|frame| frame["segments"][0]["tokens"].as_i64().expect("a base"))
        .collect();
    assert!(
        !bases.is_empty() && !bases.contains(&21_000),
        "a fresh start measures its own base, never the carried one: {bases:?}"
    );
}

/// #FEED-337: a server the `init` lists as `failed` (a startup
/// `CONNECT_TIMEOUT`: 78e49265 lost `exponential` for its whole run) is
/// reconnected with `mcp_reconnect`; a connected one never is.
#[tokio::test]
async fn a_failed_mcp_server_is_reconnected() {
    let _session = one_session_at_a_time();
    let work = workdir("mcp-reconnect");
    let scenario = synthetic(
        &work.0,
        &[
            r#"{"type":"system","subtype":"init","cwd":"/work/tree","session_id":"11111111-2222-3333-4444-555555555555","tools":["Bash"],"model":"claude-opus-5[1m]","permissionMode":"bypassPermissions","slash_commands":[],"agents":[],"mcp_servers":[{"name":"exponential","status":"failed"},{"name":"codemode","status":"connected"}],"uuid":"00000000-0000-4000-8000-000000000001"}"#,
            // The reconnect is written on its own task. The fake reads stdin
            // in order, so the result waits behind a permission answer that
            // is sent after it.
            "@@SLEEP 1",
            r#"{"type":"control_request","request_id":"0f1c2d3e-4a5b-6c7d-8e9f-000000000337","request":{"subtype":"can_use_tool","tool_name":"Bash","display_name":"Bash","input":{"command":"rg todo","description":"Search for todos"},"description":"Search for todos","tool_use_id":"toolu_mcpreconnect"}}"#,
        ],
        &[
            r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Done.","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000002","queued_turn_count":0}"#,
        ],
    );
    // A second turn: the fake reads (and records) stdin only between turns,
    // so the reconnect written during turn 1 is on record before turn 2's
    // prompt, whatever the teardown's timing.
    std::fs::write(
        scenario.join("turn2.jsonl"),
        concat!(
            r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"Again.","session_id":"11111111-2222-3333-4444-555555555555","uuid":"00000000-0000-4000-8000-000000000003","queued_turn_count":0}"#,
            "\n"
        ),
    )
    .expect("turn 2");
    let run = drive_turns_with(
        scenario.to_str().expect("a utf-8 path"),
        &work.0,
        &["Go.", "Again."],
        reject_all(),
        cancel_elicitations(),
        |_| {},
    )
    .await;
    let reconnects: Vec<Value> = run
        .stdin
        .iter()
        .filter(|line| line["request"]["subtype"] == "mcp_reconnect")
        .map(|line| line["request"].clone())
        .collect();
    assert_eq!(reconnects, vec![serde_json::json!({ "subtype": "mcp_reconnect", "serverName": "exponential" })]);
}
