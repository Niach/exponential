//! The REAL claude adapter (against `fake-claude.sh`) driven through the REAL
//! engine host (`engine::start_with`): what `claude_adapter.rs` cannot see,
//! because it stops at the ACP notifications — the host's own state (the
//! `agent_busy` mirror, FEED-44) and the rows the ONE mapper publishes for a
//! host-sent prompt (EXP-1098).
//!
//! No network: `publish: false` with a recording sink, and an unroutable
//! tRPC base, so every server call (an attachment download included) fails at
//! once.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine::adapters::claude::ClaudeAgent;
use engine::adapters::{AdapterKind, AdapterSpec};
use engine::{
    ChildExitLink, EngineExit, EngineHost, EngineParts, EngineSession, EngineStart, EventSink,
    KillFeed, LocalFeedEvent, RecordingSink,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");
const BUDGET: Duration = Duration::from_secs(15);

/// Every claude session attaches to the process-global live usage registry;
/// one at a time, as in `claude_adapter.rs`.
static SESSION_LOCK: Mutex<()> = Mutex::new(());

fn one_session_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    match SESSION_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[derive(Default)]
struct TestHost;

impl EngineHost for TestHost {
    fn on_exit(&self, _exit: EngineExit) {}
}

/// The Conversation as the outbox writes it: every reply body, in order.
#[derive(Default)]
struct RecordingConversation {
    replies: Mutex<Vec<String>>,
}

impl engine::outbox::ConversationApi for RecordingConversation {
    fn reply(
        &self,
        _session_id: &str,
        body: &str,
        _card: Option<&serde_json::Value>,
        _extras: &api::session_device::ReplyExtras,
    ) -> Result<api::session_device::ReplyResult, runner_core::WorkError> {
        let mut replies = self.replies.lock().expect("the reply log is not poisoned");
        replies.push(body.to_string());
        Ok(api::session_device::ReplyResult { message_id: format!("msg-{}", replies.len()), listeners: Vec::new() })
    }

    fn consume(&self, _session_id: &str, _message_ids: &[String]) -> Result<(), runner_core::WorkError> {
        Ok(())
    }
}

impl RecordingConversation {
    fn replies(&self) -> Vec<String> {
        self.replies.lock().expect("the reply log is not poisoned").clone()
    }
}

struct Harness {
    session: EngineSession,
    sink: Arc<RecordingSink>,
    feed: flume::Receiver<LocalFeedEvent>,
    work: PathBuf,
    _hold: coding::LaunchHold,
    _runtime: Arc<steer::SteerRuntime>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.session.kill("killed");
        let _ = self.session.wait_timeout(Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&self.work);
    }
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

fn options() -> coding::LaunchOptions {
    coding::LaunchOptions {
        agent: coding::CodingAgent::Claude,
        model: "opus".to_string(),
        effort: String::new(),
        plan_mode: false,
        subagent_model: String::new(),
        mcp_server_ids: Vec::new(),
        account: None,
        computer_use: None,
        computer_place: Default::default(),
    }
}

fn adapter_spec(scenario: &str, work: &Path, session_id: &str, exit: ChildExitLink) -> AdapterSpec {
    let spawn = terminal::pty::SpawnSpec::new(fake_claude().display().to_string())
        .cwd(work)
        .env("CLAUDE_CONFIG_DIR", work.join("claude-config").display().to_string())
        .env(
            "EXP_FAKE_CLAUDE_DIR",
            Path::new(FIXTURES).join(scenario).display().to_string(),
        )
        .env("EXP_FAKE_CLAUDE_STDIN", work.join("stdin.jsonl").display().to_string())
        .env(coding::MCP_TOKEN_ENV, "expu_test-key");
    AdapterSpec {
        kind: AdapterKind::Claude,
        agent: coding::CodingAgent::Claude,
        spawn,
        options: options(),
        mcp: coding::AgentMcp::ClaudeInline {
            url: "https://app.example/api/mcp".to_string(),
            session_id: Some(session_id.to_string()),
        },
        servers: Vec::new(),
        cwd: work.to_path_buf(),
        session_id: session_id.to_string(),
        // The ENGINE sends the seed (`PreparedLaunch::acp.prompt`), exactly
        // as a real launch does.
        prompt: None,
        resume: None,
        replay: false,
        personal_key: Some("expu_test-key".to_string()),
        reaper_settings_path: Some(work.join("claude-hooks/1/row.settings.json")),
        system_append: coding::skill::system_append(None),
        context_layers: coding::ContextLayers::default(),
        name_conversation: false,
        skills_dir: None,
        aside: false,
        exit,
    }
}

fn prepared(session_id: &str, worktree: &Path, seed: Option<String>) -> coding::PreparedLaunch {
    coding::PreparedLaunch {
        session_id: session_id.to_string(),
        issue_identifier: "EXP-12".to_string(),
        worktree: worktree.to_path_buf(),
        clone: worktree.to_path_buf(),
        repository_id: None,
        account_pick: None,
        branch: "exp/EXP-12".to_string(),
        base_branch: None,
        base_ref: None,
        run_cleanup: None,
        mcp_warnings: Vec::new(),
        spawn: terminal::pty::SpawnSpec::new("claude"),
        acp: coding::AcpLaunch {
            prompt: seed,
            options: options(),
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
        tab_title: "claude · EXP-12".to_string(),
        tab_title_prefix: "EXP-12".to_string(),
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

fn start(scenario: &str, seed: Option<String>) -> Harness {
    start_noted(scenario, seed, None)
}

/// [`start`] for a run the pickup relaunched with a note (#EXP-2085).
fn start_noted(scenario: &str, seed: Option<String>, start_note: Option<String>) -> Harness {
    start_parts(scenario, seed, start_note, None, None, None)
}

/// [`start_noted`], optionally as the RELAUNCH of a recorded conversation
/// (`transcript`: what the previous run's CLI left on disk, reopened through
/// `session/load`) and with a recording Conversation (#EXP-2100).
fn start_parts(
    scenario: &str,
    seed: Option<String>,
    start_note: Option<String>,
    transcript: Option<&str>,
    conversation: Option<Arc<RecordingConversation>>,
    // EXP-2099: the wall reset an earlier process of this session waited for.
    wall: Option<i64>,
) -> Harness {
    let work = std::env::temp_dir().join(format!(
        "exp-claude-engine-{scenario}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&work).expect("a scratch worktree");
    let hold = coding::launch_gate::hold(&work);
    let session_id = format!("sess-{scenario}");
    coding::wall_resume::set(&work, &session_id, wall);
    let runtime = steer::SteerRuntime::new().expect("a steer runtime");
    let sink = RecordingSink::new();
    let child_exit = ChildExitLink::new();
    let mut spec = adapter_spec(scenario, &work, &session_id, child_exit.clone());
    let mut launch = coding::PreparedLaunch { start_note, ..prepared(&session_id, &work, seed) };
    if let Some(transcript) = transcript {
        let project = work.join("claude-config/projects/-work-tree");
        std::fs::create_dir_all(&project).expect("a projects dir");
        std::fs::write(project.join(format!("{session_id}.jsonl")), transcript).expect("a transcript");
        spec.resume = Some(engine::ResumeHandle::Acp(session_id.clone()));
        launch.acp.resume = Some(coding::ResumeSeed::Acp(session_id.clone()));
    }
    if conversation.is_some() {
        coding::sealing::note_clear_tree(&session_id);
    }
    let adapter = ClaudeAgent::new(spec).expect("the adapter builds");
    let session = engine::start_with(
        EngineStart {
            prepared: launch,
            trpc: Arc::new(api::TrpcClient::new("http://127.0.0.1:1", Arc::new(|| None))),
            work: Arc::new(api::TrpcClient::new("http://127.0.0.1:1", Arc::new(|| None))),
            runtime: Arc::clone(&runtime),
            data_dir: work.clone(),
            account_id: "acct-1".to_string(),
            own_user_id: Some("user-1".to_string()),
            personal_key: Some("expu_test-key".to_string()),
            persistent: false,
            foreign_host: false,
            rotation_host: false,
            publish: false,
            kill: KillFeed::inert(),
            local_sink: None,
        },
        Arc::new(TestHost),
        EngineParts {
            adapter,
            child_exit,
            sink: Some(sink.clone() as Arc<dyn EventSink>),
            conversation: conversation.map(|conversation| conversation as Arc<dyn engine::outbox::ConversationApi>),
            computer: None,
            thread: None,
        },
    )
    .expect("the engine starts");
    // Subscribed before the handshake finishes, so the seed's rows are seen.
    let feed = session.subscribe();
    Harness {
        session,
        sink,
        feed,
        work,
        _hold: hold,
        _runtime: runtime,
    }
}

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

fn events_of(sink: &RecordingSink, kind: &str) -> Vec<serde_json::Value> {
    sink.snapshot()
        .iter()
        .filter_map(|event| serde_json::to_value(event).ok())
        .filter(|event| event.get("kind").and_then(|kind| kind.as_str()) == Some(kind))
        .collect()
}

/// How many turns have ENDED after starting (the seeded `ended` does not
/// count).
fn ended_turns(sink: &RecordingSink) -> usize {
    let states: Vec<String> = events_of(sink, "turn")
        .iter()
        .map(|event| event["state"].as_str().unwrap_or_default().to_string())
        .collect();
    let mut open = false;
    let mut ended = 0;
    for state in states {
        match state.as_str() {
            "started" => open = true,
            "ended" if open => {
                open = false;
                ended += 1;
            }
            _ => {}
        }
    }
    ended
}

fn has_agent_task(list: &serde_json::Value) -> bool {
    list["tasks"]
        .as_array()
        .is_some_and(|tasks| tasks.iter().any(|task| task["kind"] == "agent"))
}

/// FEED-44: the agent launched a subagent with `run_in_background` and ENDED
/// its own turn to wait for the completion notification. The turn is over
/// (the queue may drain, an account switch may run) but the run is still
/// working: `agent_busy` — the synced column every list spins on — holds
/// until the CLI's background-task list stops naming an agent.
///
/// The fixture is synthesized from the `basic` capture plus the
/// `background_tasks_changed` frame recorded in `duplicate-agent`
/// (`task_type: local_agent`). The `task_started` frame is left out on
/// purpose: a LIVE task of the current turn defers the turn's settle for up
/// to `TASK_MAX_LIFETIME` (10 min), and the state this test pins — turn
/// settled, agent still listed — is exactly where that deferral ends.
#[test]
fn background_subagents_keep_the_run_busy_past_the_turn_end() {
    let _session = one_session_at_a_time();
    let harness = start("background-agent", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());
    assert!(!harness.session.agent_busy(), "a fresh session is idle");

    harness
        .session
        .send_prompt("Launch the slowpoke agent in the background and wait for it.".to_string());
    until("the first turn to end", || ended_turns(&harness.sink) >= 1);
    until("the agent-kind background list", || {
        events_of(&harness.sink, "background_tasks").iter().any(has_agent_task)
    });
    // The adapter publishes a turn's events before it flips the turn
    // signal: wait for the edge, never race it.
    until("the turn itself to end", || harness.session.turn_signal().is_idle());
    // Held, not a race with the edge: still busy a few ticker periods on.
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        harness.session.agent_busy(),
        "a live background subagent keeps the run busy after its turn ended"
    );

    // The next list no longer names the agent: the run goes idle with it.
    harness.session.send_prompt("Is the slowpoke agent done?".to_string());
    until("the second turn to end", || ended_turns(&harness.sink) >= 2);
    let lists = events_of(&harness.sink, "background_tasks");
    assert!(
        lists.last().is_some_and(|list| !has_agent_task(list)),
        "the strip closed: {lists:?}"
    );
    until("the run to read idle", || !harness.session.agent_busy());
}

/// FEED-44 (the stuck half): the agent's completion arrives as a
/// `task_notification` and the CLI never re-lists (a Stop killing
/// background agents, a `/clear`, a lost frame). The strip has to drop the
/// finished agent off that notification alone, or `agent_busy` holds the
/// working dot on an idle session until Stop.
///
/// Same first turn as `background-agent`; the second turn carries the
/// notification and NO `background_tasks_changed`.
#[test]
fn a_completion_notification_alone_lets_the_run_go_idle() {
    let _session = one_session_at_a_time();
    let harness = start("background-agent-notification", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());

    harness
        .session
        .send_prompt("Launch the slowpoke agent in the background and wait for it.".to_string());
    until("the first turn to end", || ended_turns(&harness.sink) >= 1);
    until("the agent-kind background list", || {
        events_of(&harness.sink, "background_tasks").iter().any(has_agent_task)
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(harness.session.agent_busy(), "the listed agent keeps the run busy");
    let lists_before = events_of(&harness.sink, "background_tasks").len();

    harness.session.send_prompt("Is the slowpoke agent done?".to_string());
    until("the second turn to end", || ended_turns(&harness.sink) >= 2);
    until("the run to read idle", || !harness.session.agent_busy());
    // The strip closed off the notification: one more list, empty of agents,
    // that the CLI never sent.
    let lists = events_of(&harness.sink, "background_tasks");
    assert!(lists.len() > lists_before, "the adapter republished the strip: {lists:?}");
    assert!(
        lists.last().is_some_and(|list| !has_agent_task(list)),
        "the finished agent left the strip: {lists:?}"
    );
}

fn has_any_task(list: &serde_json::Value) -> bool {
    list["tasks"].as_array().is_some_and(|tasks| !tasks.is_empty())
}

/// EXP-1374 (FEED-139): a `run_in_background` SHELL keeps the run busy past
/// its turn end exactly like a subagent does, and the run reads
/// `background` (busy only because of it) until the list empties. Same
/// shape as `background-agent`, the list entry a `local_bash` task.
#[test]
fn a_background_shell_keeps_the_run_busy_and_reads_background() {
    let _session = one_session_at_a_time();
    let harness = start("background-shell", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());
    assert!(!harness.session.agent_busy(), "a fresh session is idle");
    assert!(!harness.session.background(), "a fresh session runs nothing in the background");

    harness
        .session
        .send_prompt("Launch the dev server shell in the background and wait for it.".to_string());
    until("the first turn to end", || ended_turns(&harness.sink) >= 1);
    until("the shell background list", || {
        events_of(&harness.sink, "background_tasks").iter().any(has_any_task)
    });
    // The adapter publishes a turn's events before it flips the turn
    // signal: wait for the edge, never race it.
    until("the turn itself to end", || harness.session.turn_signal().is_idle());
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        harness.session.agent_busy(),
        "a live background shell keeps the run busy after its turn ended"
    );
    assert!(harness.session.background(), "busy only because of the shell");

    harness.session.send_prompt("Is the dev server shell done?".to_string());
    until("the second turn to end", || ended_turns(&harness.sink) >= 2);
    until("the run to read idle", || !harness.session.agent_busy());
    assert!(!harness.session.background(), "the empty list clears background");
}

/// EXP-1374: a shell's terminal `task_notification` alone retires it from
/// the strip (no re-list), so it cannot hold the run busy forever.
#[test]
fn a_shell_completion_notification_alone_lets_the_run_go_idle() {
    let _session = one_session_at_a_time();
    let harness = start("background-shell-notification", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());

    harness
        .session
        .send_prompt("Launch the dev server shell in the background and wait for it.".to_string());
    until("the first turn to end", || ended_turns(&harness.sink) >= 1);
    until("the shell background list", || {
        events_of(&harness.sink, "background_tasks").iter().any(has_any_task)
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(harness.session.background(), "the listed shell holds the run in background");

    harness.session.send_prompt("Is the dev server shell done?".to_string());
    until("the second turn to end", || ended_turns(&harness.sink) >= 2);
    until("the run to read idle", || !harness.session.agent_busy());
    assert!(!harness.session.background());
    let lists = events_of(&harness.sink, "background_tasks");
    assert!(
        lists.last().is_some_and(|list| !has_any_task(list)),
        "the finished shell left the strip: {lists:?}"
    );
}

/// EXP-1098: a seed prompt with an image — the host announces the person's
/// text (`![image](/api/attachments/…)`, the issue ref, the mention) and the
/// agent receives the LOCALIZED text (`Image #1: …` manifest). Claude's
/// `--replay-user-messages` echo carries the localized spelling, and it must
/// retire the announced row's echo instead of landing as a SECOND row —
/// on the wire AND in the local feed.
#[test]
fn an_image_seed_publishes_exactly_one_user_row() {
    let _session = one_session_at_a_time();
    let attachment = "0f1e2d3c-4b5a-4968-8776-655443322110";
    let seed = format!(
        "Fix the header like #EXP-12 says, @dennis@example.com has the details:\n![image](/api/attachments/{attachment})"
    );
    let harness = start("image-seed", Some(seed.clone()));
    until("the seed turn to end", || ended_turns(&harness.sink) >= 1);
    // The fake received the localized text (the download failed, so the
    // manifest line carries the URL — deterministic, and still a spelling
    // that differs from the announce).
    let stdin = std::fs::read_to_string(harness.work.join("stdin.jsonl")).unwrap_or_default();
    // The recorded replay is that text byte for byte (#EXP-1682's id tail too).
    let manifest = format!("Image #1: ![image](/api/attachments/{attachment}) (attachment {attachment})");
    assert!(stdin.contains(&manifest), "the agent got the manifest: {stdin}");
    // Let the flush tick publish anything the replay coalesced.
    std::thread::sleep(Duration::from_millis(600));

    let rows = events_of(&harness.sink, "user_message");
    assert_eq!(rows.len(), 1, "exactly ONE initial message on the wire: {rows:?}");
    assert_eq!(rows[0]["text"], serde_json::json!(seed));

    let mut local = Vec::new();
    while let Ok(event) = harness.feed.try_recv() {
        if let LocalFeedEvent::Activity { event, .. } = event {
            let value = serde_json::to_value(&event).expect("an activity event serializes");
            if value["kind"] == "user_message" {
                local.push(value);
            }
        }
    }
    assert_eq!(local.len(), 1, "exactly ONE initial message in the local feed: {local:?}");
    assert_eq!(local[0]["text"], serde_json::json!(seed));
}

/// The settled `tool_update` the ONE mapper published for `id`.
fn settle_of(sink: &RecordingSink, id: &str) -> Option<serde_json::Value> {
    events_of(sink, "tool_update")
        .into_iter()
        .find(|event| event["id"] == serde_json::json!(id) && event.get("status").is_some())
}

/// EXP-1202 / EXP-1220: a CLAUDE run publishes an Exponential tool's preview
/// like a codex one does. The CLI hands an MCP answer over as a `tool_result`
/// whose content is the server's `[{type:"text",text:"<json>"}]` envelope; the
/// adapter forwards it as the settle's `raw_output`, so `attachments_upload`
/// settles with `preview.id` = the uploaded attachment.
/// A FAILED call settles with no preview, even when its text parses as a row.
///
/// The side finding: a `Bash` settle's wire `output` is what the command
/// printed, never the call's description or the transcript's console fence.
#[test]
fn a_claude_exponential_call_publishes_its_preview() {
    let _session = one_session_at_a_time();
    let harness = start("exp-tool-preview", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());
    harness
        .session
        .send_prompt("Show the screenshot, look up EXP-404, then print the marker.".to_string());
    until("the turn to end", || ended_turns(&harness.sink) >= 1);
    until("the bash settle", || settle_of(&harness.sink, "toolu_thebashcall").is_some());

    let shown = settle_of(&harness.sink, "toolu_theshowcall").expect("the show call settled");
    assert_eq!(shown["status"], serde_json::json!("completed"), "{shown}");
    assert_eq!(
        shown["preview"]["id"],
        serde_json::json!("7c0b9f3e-2d4a-4e8b-9a61-3f5d2c1b0a99"),
        "the settle carries the uploaded attachment: {shown}"
    );

    let failed = settle_of(&harness.sink, "toolu_thefailedcall").expect("the failed call settled");
    assert_eq!(failed["status"], serde_json::json!("failed"), "{failed}");
    assert!(failed.get("preview").is_none(), "a failed call has no preview: {failed}");

    let bash = settle_of(&harness.sink, "toolu_thebashcall").expect("the bash call settled");
    assert_eq!(bash["output"], serde_json::json!("fg-done"), "{bash}");
}

/// EXP-1224: claude CONTINUES ON ITS OWN after a `result` when a background
/// task's notification is pending — it re-announces `system/init` and runs a
/// turn no prompt opened. Cut from `wire-captures/workflow-agents-2.1.286.jsonl`
/// in the shape the reporting run's journal measured: the background agent
/// outlives the turn's `result` (the settle defers), its completion releases
/// the settle, and the CLI's continuation (`init` → thinking → "done" →
/// `result`) follows.
///
/// The slot reads `started` from the prompt to the END of the continuation:
/// never `ended` between the agent's notification and the continuation's
/// text (every client read that gap as "Done" while the agent worked on),
/// and the run reads busy throughout — `agent_busy` follows the same edges.
#[test]
fn a_continuation_the_cli_starts_on_its_own_keeps_the_turn_open() {
    let _session = one_session_at_a_time();
    let harness = start("continuation", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());

    harness.session.send_prompt(
        "Launch one background Explore agent, wait for its notification, then say done."
            .to_string(),
    );
    let said_done = |sink: &RecordingSink| {
        events_of(sink, "narration").iter().any(|event| event["text"] == "done")
    };
    until("the continuation's text", || said_done(&harness.sink));
    until("the turn to end", || ended_turns(&harness.sink) >= 1);
    // Anything trailing (the CLI's final `idle`) lands first.
    std::thread::sleep(Duration::from_millis(300));

    let wire: Vec<serde_json::Value> = harness
        .sink
        .snapshot()
        .iter()
        .filter_map(|event| serde_json::to_value(event).ok())
        .collect();
    // The slot's edges in order, a token tick (a `started` repeat) folded
    // into the edge it ticks.
    let mut edges: Vec<(usize, String)> = Vec::new();
    for (at, event) in wire.iter().enumerate() {
        if event["kind"] != "turn" {
            continue;
        }
        let state = event["state"].as_str().unwrap_or_default().to_string();
        if edges.last().map(|(_, last)| last) != Some(&state) {
            edges.push((at, state));
        }
    }
    let states: Vec<&str> = edges.iter().map(|(_, state)| state.as_str()).collect();
    assert_eq!(states, vec!["ended", "started", "ended"], "{edges:?}");
    let done_at = wire
        .iter()
        .position(|event| event["kind"] == "narration" && event["text"] == "done")
        .expect("the continuation's narration");
    let (ended_at, _) = edges.last().expect("the closing edge");
    assert!(
        *ended_at > done_at,
        "the turn ends after the continuation's text, not at the agent's notification \
         (ended at {ended_at}, \"done\" at {done_at})"
    );
    until("the run to read idle", || !harness.session.agent_busy());
}

/// EXP-1224 review: the background task's notification lands MID-turn —
/// `wire-captures/workflow-agents-2.1.286.jsonl` verbatim (a `@@SLEEP 0.5`,
/// the CLI's latency, before each continuation's `init`): the workflow's
/// terminal frames arrive while the prompt's turn still streams, its
/// `result` follows, and the CLI re-announces `init` and continues. Nothing
/// was between turns when the notification came, so nothing anticipated the
/// continuation there; the prompt's `result` must, or the prompt settles,
/// the slot reads ended, and the continuation's `init` re-opens it — every
/// client flipped busy false→true. The capture's first continuation repeats
/// the shape (its background agent completes before ITS `result`), so the
/// slot is held across both continuations and ends only at the last
/// `result`.
#[test]
fn a_notification_that_lands_mid_turn_keeps_the_turn_open_into_the_continuation() {
    let _session = one_session_at_a_time();
    let harness = start("workflow-continuation", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());

    harness.session.send_prompt(
        "Run the two-agent workflow, then launch one background agent and wait for it."
            .to_string(),
    );
    let said_done = |sink: &RecordingSink| {
        events_of(sink, "narration").iter().any(|event| event["text"] == "done")
    };
    until("the last continuation's text", || said_done(&harness.sink));
    until("the turn to end", || ended_turns(&harness.sink) >= 1);
    std::thread::sleep(Duration::from_millis(300));

    let wire: Vec<serde_json::Value> = harness
        .sink
        .snapshot()
        .iter()
        .filter_map(|event| serde_json::to_value(event).ok())
        .collect();
    let mut edges: Vec<(usize, String)> = Vec::new();
    for (at, event) in wire.iter().enumerate() {
        if event["kind"] != "turn" {
            continue;
        }
        let state = event["state"].as_str().unwrap_or_default().to_string();
        if edges.last().map(|(_, last)| last) != Some(&state) {
            edges.push((at, state));
        }
    }
    let states: Vec<&str> = edges.iter().map(|(_, state)| state.as_str()).collect();
    assert_eq!(states, vec!["ended", "started", "ended"], "{edges:?}");

    let narration_at = |prefix: &str| {
        wire.iter()
            .position(|event| {
                event["kind"] == "narration"
                    && event["text"].as_str().is_some_and(|text| text.starts_with(prefix))
            })
            .unwrap_or_else(|| panic!("narration {prefix:?}"))
    };
    let first_continuation = narration_at("Workflow completed.");
    let done_at = narration_at("done");
    let (ended_at, _) = edges.last().expect("the closing edge");
    assert!(
        first_continuation < done_at && *ended_at > done_at,
        "the turn ends at the last continuation's `result`, never at the prompt's \
         (ended at {ended_at}, first continuation at {first_continuation}, \"done\" at {done_at})"
    );
    until("the run to read idle", || !harness.session.agent_busy());
}

/// `/new` mid-turn (contract `steerCommands`): the host HOLDS it — a held
/// queue line, never written into the running turn — and applies it when
/// the turn ends: claude's own `/clear` goes in (never the `/new` line), its
/// local result settles the `/new` turn, and the run returns to idle with
/// the bar empty and `/new` announced once as the person's row.
#[test]
fn a_new_command_mid_turn_waits_for_the_turn_end() {
    let _session = one_session_at_a_time();
    let harness = start("new-conversation-mid-turn", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());

    harness.session.send_prompt("Long work".to_string());
    until("the first turn to start", || {
        events_of(&harness.sink, "turn").iter().any(|event| event["state"] == "started")
    });
    harness.session.send_prompt("/new".to_string());
    until("the held /new line", || {
        events_of(&harness.sink, "queue").iter().any(|queue| {
            queue["messages"].as_array().is_some_and(|lines| {
                lines.iter().any(|line| line["text"] == "/new" && line.get("sent").is_none())
            })
        })
    });
    assert_eq!(ended_turns(&harness.sink), 0, "held while the turn still runs");

    until("the /new turn to end", || ended_turns(&harness.sink) >= 2);
    until("the run to read idle", || harness.session.turn_signal().is_idle());
    let queues = events_of(&harness.sink, "queue");
    assert!(
        queues.last().is_some_and(|queue| queue["messages"].as_array().is_none_or(Vec::is_empty)),
        "the bar closed: {queues:?}"
    );
    let stdin = std::fs::read_to_string(harness.work.join("stdin.jsonl")).unwrap_or_default();
    let users: Vec<String> = stdin
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["type"] == "user")
        .map(|line| {
            let content = &line["message"]["content"];
            content
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| content[0]["text"].as_str().unwrap_or_default().to_string())
        })
        .collect();
    assert_eq!(users, vec!["Long work".to_string(), "/clear".to_string()]);
    std::thread::sleep(Duration::from_millis(600));
    let rows: Vec<String> = events_of(&harness.sink, "user_message")
        .iter()
        .map(|row| row["text"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(rows.iter().filter(|text| text.as_str() == "/new").count(), 1, "{rows:?}");
    assert!(!rows.iter().any(|text| text == "/clear"), "{rows:?}");
}

/// What the fake CLI was sent as user messages, in order.
fn user_lines(work: &Path) -> Vec<String> {
    std::fs::read_to_string(work.join("stdin.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["type"] == "user")
        .map(|line| {
            let content = &line["message"]["content"];
            content
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| content[0]["text"].as_str().unwrap_or_default().to_string())
        })
        .collect()
}

/// #EXP-2085 regression: the host stops the agent (a between-turn relaunch
/// for a changed pick, effort or computer use) while a `run_in_background`
/// shell of the run is still listed. The shell dies with the CLI, but the
/// `background_tasks` slot kept naming it: the relay's latest-wins slot and
/// every client showed the dead run's "1 to do" card for hours. The run's
/// end now closes the slot (an EMPTY list) and keeps what it took down for
/// the relaunch note.
#[test]
fn a_run_that_ends_closes_its_background_task_slot_and_names_what_it_ended() {
    let _session = one_session_at_a_time();
    let harness = start("background-shell", None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());
    harness
        .session
        .send_prompt("Launch the dev server shell in the background and wait for it.".to_string());
    until("the first turn to end", || ended_turns(&harness.sink) >= 1);
    until("the shell background list", || {
        events_of(&harness.sink, "background_tasks").iter().any(has_any_task)
    });
    assert!(harness.session.ended_background_tasks().is_empty(), "a live run ended nothing");
    assert_eq!(harness.session.background_tasks().len(), 1);

    harness.session.kill("suspended");
    harness.session.wait_timeout(Duration::from_secs(5)).expect("the run ends");

    let lists = events_of(&harness.sink, "background_tasks");
    assert!(
        lists.last().is_some_and(|list| !has_any_task(list)),
        "the slot closes with the run: {lists:?}"
    );
    let ended: Vec<String> =
        harness.session.ended_background_tasks().into_iter().map(|task| task.description).collect();
    assert_eq!(ended, vec!["bun dev".to_string()]);
    assert!(!harness.session.agent_busy());
}

/// #EXP-2085: the relaunch note reaches both readers once: the person as a
/// notice in the feed, the agent as the lead of its first input (never as
/// part of the announced message row).
#[test]
fn a_relaunch_note_is_a_feed_notice_and_leads_the_agents_first_input() {
    let _session = one_session_at_a_time();
    let note = "Note from Exponential: this device restarted the agent between turns.";
    let harness = start_noted("basic", Some("Carry on with the build.".to_string()), Some(note.to_string()));
    until("the seed turn to end", || ended_turns(&harness.sink) >= 1);
    let notices: Vec<String> = events_of(&harness.sink, "narration")
        .iter()
        .map(|row| row["text"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(notices.iter().any(|text| text == note), "the person reads it in the feed: {notices:?}");
    assert_eq!(user_lines(&harness.work), vec![format!("{note}\n\nCarry on with the build.")]);
    let rows: Vec<String> = events_of(&harness.sink, "user_message")
        .iter()
        .map(|row| row["text"].as_str().unwrap_or_default().to_string())
        .collect();
    // (The fixture also replays its own recorded user line.)
    assert_eq!(rows.first().map(String::as_str), Some("Carry on with the build."), "{rows:?}");
    assert!(!rows.iter().any(|text| text.contains("Note from Exponential")), "never in a message row: {rows:?}");
}

/// Danny, 2026-11-28 ("the harness wakes you up until you talk"): a team
/// agent's tick answered with `quiet` is ONE clean quiet turn, end to end
/// through the host: the hook stops the CLI after the first `quiet` (the
/// fixture's model would keep calling it), so the device never interrupts,
/// never hands the agent a note (#FEED-274's line, which every client drew
/// as the member's own message), no nudge filler is said and no reply is
/// posted to the chat.
#[test]
fn a_quiet_tick_is_one_clean_turn_with_no_bubble_no_nudge_and_no_note() {
    let _session = one_session_at_a_time();
    let conversation = Arc::new(RecordingConversation::default());
    let harness = start_parts("quiet-loop", None, None, None, Some(conversation.clone()), None);
    until("the seeded turn slot", || !events_of(&harness.sink, "turn").is_empty());
    harness.session.deliver("m-1".to_string(), "Schedule `*/30 * * * *` fired.".to_string());
    until("the quiet turn to end", || ended_turns(&harness.sink) >= 1);
    // Past the coalescers' flush and the settle edge the note used to ride.
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(user_lines(&harness.work), vec!["Schedule `*/30 * * * *` fired.".to_string()], "no device note");
    let rows: Vec<String> = events_of(&harness.sink, "user_message")
        .iter()
        .map(|row| row["text"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(!rows.iter().any(|text| text.contains("Note from Exponential")), "no member bubble: {rows:?}");
    let said: Vec<String> = events_of(&harness.sink, "narration")
        .iter()
        .map(|row| row["text"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(said.is_empty(), "nothing said, no nudge filler: {said:?}");
    assert!(conversation.replies().is_empty(), "no chat message: {:?}", conversation.replies());
    assert_eq!(ended_turns(&harness.sink), 1, "one turn");
}

/// #FEED-289: a start on a login past its weekly limit, replayed from the
/// real CLI (2.1.327, captured 2026-11-24 on an exhausted login: `rejected`
/// `seven_day` event, the synthetic notice, an `is_error` result with
/// `api_error_status` 429). The seed turn runs and ends, and the run reads
/// walled: `rate_limit`, the weekly window and its reset, which the
/// lifecycle forwards to the row. Never an idle run with nothing said.
#[test]
fn a_start_on_an_exhausted_login_walls_the_run() {
    let _session = one_session_at_a_time();
    let harness = start("usage-wall-start", Some("Fix the failing test.".to_string()));
    until("the seed turn to end", || ended_turns(&harness.sink) >= 1);
    until("the wall", || harness.session.blocked_wall().is_some());
    let wall = harness.session.blocked_wall().expect("the run reads walled");
    assert_eq!((wall.kind.as_str(), wall.agent.as_str(), wall.window.as_str()), ("rate_limit", "claude", "weekly"));
    assert_eq!(wall.resets_at.as_deref(), Some("2100-01-01T00:00:00.000Z"));
    let limits = events_of(&harness.sink, "rate_limit");
    assert!(
        limits.iter().any(|slot| slot["message"] == "You've hit your weekly limit · resets 8pm (Europe/Berlin)"),
        "{limits:?}"
    );
    let prose = events_of(&harness.sink, "narration");
    assert!(prose.is_empty(), "the notice is state, never prose: {prose:?} / {:?}", harness.sink.snapshot().iter().filter_map(|e| serde_json::to_value(e).ok()).map(|e| e.to_string()).collect::<Vec<_>>());
}

/// The reset in the `usage-wall-start` scenario (2100-01-01, unix ms).
const WALL_RESET_MS: i64 = 4_102_444_800_000;

/// What a run that met the wall leaves the next process: the CLI wrote the
/// input, then its notice.
const WALLED_TRANSCRIPT: &str = concat!(
    r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Fix the failing test."}]},"uuid":"u-1","sessionId":"s"}"#,
    "\n",
);

/// EXP-2099: the input that hit the wall was lost behind it. A turn the wall
/// ended keeps its reset on disk until a newer turn or a Stop takes it.
#[test]
fn a_walled_turn_keeps_the_reset_its_continuation_waits_for_until_a_stop() {
    let _session = one_session_at_a_time();
    let harness = start("usage-wall-start", Some("Fix the failing test.".to_string()));
    let kept = || coding::wall_resume::get(&harness.work, "sess-usage-wall-start");
    until("the reset to be kept", || kept() == Some(WALL_RESET_MS));
    // A newer input that meets the same wall waits for it again.
    harness.session.send_prompt("And the other one.".to_string());
    until("the second turn to end", || ended_turns(&harness.sink) >= 2);
    until("the reset to be kept again", || kept() == Some(WALL_RESET_MS));
    harness.session.cancel_turn();
    until("the Stop to drop it", || kept().is_none());
    assert_eq!(user_lines(&harness.work).len(), 2, "nothing is sent before the reset");
}

/// EXP-2099: the daemon restarted during the wall. The next process of the
/// session sends the continuation once the reset has passed, exactly once.
#[test]
fn a_passed_wall_reset_continues_a_relaunched_run_exactly_once() {
    let _session = one_session_at_a_time();
    let passed = steer::now_unix_millis() - 120_000;
    let harness = start_parts("basic", None, None, Some(WALLED_TRANSCRIPT), None, Some(passed));
    until("the continuation", || !user_lines(&harness.work).is_empty());
    until("its turn to end", || ended_turns(&harness.sink) >= 1);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(user_lines(&harness.work), vec![engine::wall_resume::WALL_RESUME_PROMPT.to_string()]);
    assert_eq!(coding::wall_resume::get(&harness.work, "sess-basic"), None);
}

/// EXP-2099: a rotation's switch prompt (any seed) IS the continuation.
#[test]
fn a_seeded_relaunch_takes_the_wall_continuation() {
    let _session = one_session_at_a_time();
    let passed = steer::now_unix_millis() - 120_000;
    let seed = Some("Exponential moved this session.".to_string());
    let harness = start_parts("basic", seed, None, Some(WALLED_TRANSCRIPT), None, Some(passed));
    until("the seed turn to end", || ended_turns(&harness.sink) >= 1);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(user_lines(&harness.work), vec!["Exponential moved this session.".to_string()]);
    assert_eq!(coding::wall_resume::get(&harness.work, "sess-basic"), None);
}

/// #EXP-2100: a relaunch (a daemon restart, an app quit) reopens the recorded
/// conversation through `session/load`, which streams the transcript back
/// through the mapper. On this device the publisher drops that replay up to
/// the host's `turn` seed, because the journal file it inherits already holds
/// it (`steer::publisher`, `skip_history`). Nothing follows a conversation's
/// LAST message, so it sat in the mapper's coalescer past the seed and went
/// out 250 ms later as a live row: recorded a second time under its own
/// message id, which every client merges onto the row the previous run
/// recorded ("alpha beta gammaalpha beta gamma"). The whole replay, its last
/// message included, lands before the seed; what follows it is only what the
/// agent says now.
#[test]
fn a_relaunch_replays_its_last_reply_before_the_seed_never_as_a_live_row() {
    let _serial = one_session_at_a_time();
    let transcript = concat!(
        r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"reply with three lines"}]},"uuid":"u-1","sessionId":"s"}"#,
        "\n",
        r#"{"type":"assistant","message":{"model":"claude-opus-5","id":"msg_previous","type":"message","role":"assistant","content":[{"type":"text","text":"alpha\nbeta\ngamma"}],"stop_reason":"end_turn"},"uuid":"a-1","sessionId":"s"}"#,
        "\n",
    );
    let conversation = Arc::new(RecordingConversation::default());
    let harness = start_parts("basic", None, None, Some(transcript), Some(conversation.clone()), None);
    until("the host seeds the turn slot", || !events_of(&harness.sink, "turn").is_empty());
    // Past the coalescers' idle flush (250 ms, on a 250 ms tick).
    std::thread::sleep(Duration::from_millis(1200));
    // The first message after the restart: the agent answers `ok`.
    harness.session.deliver("m-1".to_string(), "Reply with the single word ok.".to_string());
    until("the turn ends", || ended_turns(&harness.sink) >= 1);
    until("the reply is posted", || !conversation.replies().is_empty());

    // (kind, text) of every row and turn edge, in wire order.
    let wire: Vec<(String, String)> = harness
        .sink
        .snapshot()
        .iter()
        .filter_map(|event| serde_json::to_value(event).ok())
        .filter_map(|event| {
            let kind = event["kind"].as_str()?.to_string();
            matches!(kind.as_str(), "narration" | "turn")
                .then(|| (kind, event["text"].as_str().unwrap_or_default().to_string()))
        })
        .collect();
    let seed = wire.iter().position(|(kind, _)| kind == "turn").expect("a seed");
    let history: Vec<&str> =
        wire[..seed].iter().filter(|(kind, _)| kind == "narration").map(|(_, text)| text.as_str()).collect();
    let live: Vec<&str> =
        wire[seed..].iter().filter(|(kind, _)| kind == "narration").map(|(_, text)| text.as_str()).collect();
    assert_eq!(history, vec!["alpha\nbeta\ngamma"], "the replay, its last message included, precedes the seed: {wire:?}");
    assert_eq!(live, vec!["ok"], "after the seed only what the agent says now: {wire:?}");
    assert_eq!(conversation.replies(), vec!["ok".to_string()]);
}
