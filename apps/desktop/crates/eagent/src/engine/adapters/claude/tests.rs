use super::*;

/// #FEED-253 / #EXP-2053: unset, every startup waits the control
/// timeout; one value is every attempt's window, a list one per
/// attempt with the last for any later one.
#[test]
fn the_startup_window_is_per_attempt_when_the_env_lists_several() {
    let env = |value: &str| vec![(START_TIMEOUT_ENV.to_string(), value.to_string())];
    for attempt in 1..=START_ATTEMPTS {
        assert_eq!(start_timeout(&[], attempt), CONTROL_TIMEOUT);
        assert_eq!(start_timeout(&env("1000"), attempt), Duration::from_secs(1));
        assert_eq!(start_timeout(&env("soon"), attempt), CONTROL_TIMEOUT);
    }
    let listed = env("1500, 20000");
    assert_eq!(start_timeout(&listed, 1), Duration::from_millis(1500));
    assert_eq!(start_timeout(&listed, 2), Duration::from_secs(20));
    assert_eq!(start_timeout(&listed, 3), Duration::from_secs(20));
    assert_eq!(start_timeout(&env("1500,0"), 2), CONTROL_TIMEOUT);
}

/// #FEED-296: restarts wait 10 s, then 30 s (the env overrides them,
/// a test's `0` none), and the whole start's longest wait counts every
/// attempt at its memory-starved cap plus those waits.
#[test]
fn restarts_back_off_and_the_start_budget_counts_every_attempt() {
    assert_eq!(start_backoff(&[], 1), Duration::from_secs(10));
    assert_eq!(start_backoff(&[], 2), Duration::from_secs(30));
    assert_eq!(start_backoff(&[], 3), Duration::from_secs(30));
    let env = vec![(START_BACKOFF_ENV.to_string(), "0".to_string())];
    assert_eq!(start_backoff(&env, 1), Duration::ZERO);
    assert_eq!(START_ATTEMPTS, 3);
    // 3 × (90 s + 150 s) + 10 s + 30 s.
    assert_eq!(start_budget_max(&[]), Duration::from_secs(760));
}

/// #FEED-296: the reason says what a person can act on.
#[test]
fn a_starved_start_says_the_machine_is_short_of_memory() {
    assert_eq!(
        silent_start_reason(Duration::from_secs(90), 3, None, None),
        "claude did not start: it answered nothing for 90s at startup, 3 times in a row"
    );
    let starved = silent_start_reason(Duration::from_secs(90), 3, Some("expbg.slice"), None);
    assert!(starved.contains("this machine is short of memory (expbg.slice is over its memory limit"), "{starved}");
    // #FEED-306: the device's pressure, with numbers and the biggest scope.
    let pressure = starved::DevicePressure {
        cgroup: "expbg.slice".into(),
        current: 17_609_365_913,
        limit: Some(17_179_869_184),
        top: Some(("run-exp-52fdfc7f.scope".into(), 13_529_146_982)),
    };
    assert_eq!(
        silent_start_reason(Duration::from_secs(90), 2, Some("expbg.slice"), Some(&pressure)),
        "Device is under memory pressure (expbg.slice 16.4 GB of 16.0 GB; run-exp-52fdfc7f.scope holds 12.6 GB): claude did not start, it answered nothing at startup, 2 times in a row"
    );
}

/// EXP-1330: an aside adds the read-only set to the form gate.
#[test]
fn an_aside_disallows_the_writing_tools() {
    assert!(disallowed_tools(false, false).is_empty());
    assert_eq!(disallowed_tools(true, false), vec!["AskUserQuestion"]);
    let aside = disallowed_tools(true, true);
    assert_eq!(aside[0], "AskUserQuestion");
    for tool in ["Edit", "Write", "NotebookEdit", "Bash"] {
        assert!(aside.contains(&tool), "{tool}");
    }
}

fn launch_spec(dir: &Path, system_append: String, servers: Vec<crate::mcp::McpServerWire>) -> LaunchSpec {
    LaunchSpec {
        kind: super::super::AdapterKind::Claude,
        agent: crate::agent::CodingAgent::Claude,
        spawn: crate::spawn::SpawnSpec::new("claude"),
        options: Default::default(),
        mcp: crate::mcp::AgentMcp::ClaudeInline {
            url: "https://app.example/api/mcp".to_string(),
            session_id: Some("11111111-2222-3333-4444-555555555555".to_string()),
        },
        servers,
        cwd: cwd(),
        session_id: "11111111-2222-3333-4444-555555555555".to_string(),
        prompt: Some("s".repeat(200_000)),
        resume: None,
        replay: false,
        personal_key: None,
        reaper_settings_path: Some(dir.join("11111111-2222-3333-4444-555555555555.settings.json")),
        system_append,
        context_layers: Default::default(),
        name_conversation: false,
        aside: false,
        skills_dir: None,
        exit: crate::engine::ChildExitLink::new(),
    }
}

/// #FEED-308 / #FEED-309: a huge system prompt append, a huge MCP
/// document and a huge start text leave the command line small. The
/// texts ride files beside the settings file (the start text goes over
/// stdin as `session/prompt`), so no start meets Windows' 32,767
/// characters ("os error 206").
#[test]
fn a_huge_prompt_and_mcp_config_stay_off_the_command_line() {
    let dir = std::env::temp_dir().join(format!("exp-claude-launch-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
    let system_append = format!("# Playbook\n\n{}\n", "Regel \"eins\" \\ zwei. ".repeat(4_000));
    let servers: Vec<crate::mcp::McpServerWire> = (0..200)
        .map(|at| crate::mcp::McpServerWire {
            id: format!("row-{at}"),
            name: format!("server_{at}"),
            transport: crate::mcp::McpWireTransport::Http { url: format!("https://mcp-{at}.example/{}", "p".repeat(200)) },
            headers: vec![("Authorization".to_string(), format!("Bearer ${{EXP_MCP_TOKEN_{at}}}"))],
            token_env: Some(format!("EXP_MCP_TOKEN_{at}")),
            env: Vec::new(),
            actor: None,
        })
        .collect();
    assert!(system_append.len() > 80_000);
    let spec = launch_spec(&dir, system_append.clone(), servers);
    let picks = LaunchPicks {
        model: "opus",
        effort: Some("high"),
        disallow_ask: true,
        pin: "99999999-2222-3333-4444-555555555555",
        resume: None,
    };
    let argv = launch_argv(&spec, &picks).expect("the launch files are written");

    let value_of = |flag: &str| {
        let at = argv.iter().position(|arg| arg == flag).unwrap_or_else(|| panic!("{flag} in {argv:?}"));
        PathBuf::from(&argv[at + 1])
    };
    let prompt = value_of("--append-system-prompt-file");
    assert_eq!(std::fs::read_to_string(&prompt).unwrap(), system_append);
    let mcp = value_of("--mcp-config");
    let document: Value = serde_json::from_str(&std::fs::read_to_string(&mcp).unwrap()).unwrap();
    assert_eq!(document["mcpServers"].as_object().unwrap().len(), 201, "exponential and the team's 200");
    assert_eq!(document["mcpServers"]["exponential"]["headers"]["Authorization"], "Bearer ${EXP_MCP_TOKEN}");
    assert!(argv.contains(&"--strict-mcp-config".to_string()));
    assert!(!argv.iter().any(|arg| arg == "--append-system-prompt"), "never the text on argv");

    // Both beside the settings file, under short names (MAX_PATH).
    for file in [&prompt, &mcp] {
        assert_eq!(file.parent(), Some(dir.as_path()));
        assert!(file.file_name().unwrap().len() <= 32, "{file:?}");
    }
    // The whole line is a few hundred characters, far under both of
    // Windows' limits (`claude.exe`, and `claude.cmd` through cmd.exe).
    let mut line = vec!["claude.cmd".to_string()];
    line.extend(argv.iter().cloned());
    assert!(argv.iter().all(|arg| arg.len() < 512), "{argv:?}");
    for program in ["claude.exe", "claude.cmd"] {
        crate::command_line::check(&line, 0, &crate::command_line::Limits::windows(program)).expect(program);
    }
    // What the old argv was, measured the same way: refused by name.
    line.extend(["--append-system-prompt".to_string(), system_append]);
    let refused = crate::command_line::check(&line, 0, &crate::command_line::Limits::windows("claude.exe")).unwrap_err();
    assert!(refused.contains("the value of --append-system-prompt"), "{refused}");

    // A resume names the same files: the same text, one file.
    let resumed = launch_argv(&spec, &LaunchPicks { resume: Some("99999999-2222-3333-4444-555555555555"), ..picks }).unwrap();
    assert!(resumed.contains(&prompt.display().to_string()));
    assert!(resumed.contains(&mcp.display().to_string()));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server-free run has no settings file: its files go under the temp
/// dir, and an aside's constant document stays inline.
#[test]
fn launch_files_without_a_settings_file_go_under_the_temp_dir() {
    let mut spec = launch_spec(Path::new("/unused"), "playbook".to_string(), Vec::new());
    spec.reaper_settings_path = None;
    spec.aside = true;
    assert!(launch_dir(&spec).starts_with(std::env::temp_dir()));
    let picks = LaunchPicks { model: "", effort: None, disallow_ask: false, pin: "pin", resume: Some("parent") };
    let argv = launch_argv(&spec, &picks).unwrap();
    let at = argv.iter().position(|arg| arg == "--mcp-config").unwrap();
    assert_eq!(argv[at + 1], crate::engine::launch::ASIDE_MCP_CONFIG);
    let at = argv.iter().position(|arg| arg == "--append-system-prompt-file").unwrap();
    assert_eq!(std::fs::read_to_string(&argv[at + 1]).unwrap(), "playbook");
    let _ = std::fs::remove_file(&argv[at + 1]);
}

fn cwd() -> PathBuf {
    PathBuf::from("/work/tree")
}

fn task(turn_seq: u64, live: bool, age: Duration) -> TaskEntry {
    TaskEntry {
        tool_use_id: Some("toolu_1".to_string()),
        subagent_type: Some("explore".to_string()),
        title: Some("Audit the shape proxies".to_string()),
        live,
        backgrounded: true,
        turn_seq,
        started_at: Instant::now() - age,
        last_status: None,
        workflow_id: None,
        silent: false,
    }
}

/// EXP-847: the subagent chip's title is the spawning call's own
/// `description`, its `name` second, nothing when it named neither.
fn title_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "exp905-title-{name}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn append(path: &Path, text: &str) {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// EXP-905: the LATEST `ai-title` names the conversation (claude
/// re-appends it as the conversation evolves), a `custom-title` outranks
/// it, and an unchanged name reports nothing.
#[test]
fn the_latest_ai_title_wins_and_a_custom_title_outranks_it() {
    let dir = title_dir("latest");
    let path = dir.join("s1.jsonl");
    let body = [
        json!({ "type": "user", "message": { "role": "user", "content": "the \"ai-title\" word in a prompt" } }),
        json!({ "type": "ai-title", "aiTitle": "First  guess", "sessionId": "s1" }),
        json!({ "type": "assistant", "message": { "id": "m1", "content": [] } }),
        json!({ "type": "ai-title", "aiTitle": "Better\nguess", "sessionId": "s1" }),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect::<String>();
    append(&path, &body);
    let mut tail = TitleTail::default();
    assert_eq!(tail.poll("s1", || Some(path.clone())).as_deref(), Some("Better guess"));
    assert_eq!(tail.poll("s1", || Some(path.clone())), None, "unchanged");

    append(&path, &format!("{}\n", json!({ "type": "custom-title", "customTitle": "Mine", "sessionId": "s1" })));
    assert_eq!(tail.poll("s1", || Some(path.clone())).as_deref(), Some("Mine"));
    // A later model guess never overrides the user's own name.
    append(&path, &format!("{}\n", json!({ "type": "ai-title", "aiTitle": "Third guess", "sessionId": "s1" })));
    assert_eq!(tail.poll("s1", || Some(path.clone())), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// EXP-1134: an asked-for name publishes at once, the transcript's own
/// line for it then reads as no change, and a `/rename` still outranks it.
#[test]
fn an_adopted_title_publishes_once_and_yields_to_a_rename() {
    let dir = title_dir("adopt");
    let path = dir.join("s1.jsonl");
    append(&path, &format!("{}\n", json!({ "type": "user", "message": { "content": "hi" } })));
    let mut tail = TitleTail::default();
    assert_eq!(tail.poll("s1", || Some(path.clone())), None);
    assert_eq!(tail.adopt("Fix login".into()).as_deref(), Some("Fix login"));
    append(&path, &format!("{}\n", json!({ "type": "ai-title", "aiTitle": "Fix login", "sessionId": "s1" })));
    assert_eq!(tail.poll("s1", || unreachable!()), None);
    append(&path, &format!("{}\n", json!({ "type": "custom-title", "customTitle": "Mine", "sessionId": "s1" })));
    assert_eq!(tail.poll("s1", || unreachable!()).as_deref(), Some("Mine"));
    assert_eq!(tail.adopt("Later guess".into()), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// EXP-905: each poll reads only what was appended, never consumes a
/// half-written line, and starts over on a `/clear`'s new transcript.
#[test]
fn the_title_tail_reads_incrementally_from_its_offset() {
    let dir = title_dir("offset");
    let path = dir.join("s1.jsonl");
    let mut tail = TitleTail::default();
    // No transcript yet: nothing, and the locator is retried next poll.
    assert_eq!(tail.poll("s1", || None), None);

    let first = format!("{}\n", json!({ "type": "user", "message": { "content": "hi" } }));
    append(&path, &first);
    assert_eq!(tail.poll("s1", || Some(path.clone())), None);
    assert_eq!(tail.offset, first.len() as u64);

    // A title line claude is still writing: not consumed yet.
    let line = json!({ "type": "ai-title", "aiTitle": "Split write", "sessionId": "s1" }).to_string();
    let (head, rest) = line.split_at(20);
    append(&path, head);
    assert_eq!(tail.poll("s1", || unreachable!("the path is cached")), None);
    assert_eq!(tail.offset, first.len() as u64);
    append(&path, &format!("{rest}\n"));
    assert_eq!(tail.poll("s1", || unreachable!()).as_deref(), Some("Split write"));
    assert_eq!(tail.offset, std::fs::metadata(&path).unwrap().len());

    // Bytes before the offset are never re-read: a title planted there
    // (by rewriting the prefix in place, same length) is not seen.
    let mut bytes = std::fs::read(&path).unwrap();
    let planted = format!("{}\n", json!({ "type": "ai-title", "aiTitle": "Zz" }));
    assert!(planted.len() <= first.len());
    let padded = format!("{}{}\n", &planted[..planted.len() - 1], " ".repeat(first.len() - planted.len()));
    bytes.splice(0..first.len(), padded.bytes());
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(tail.poll("s1", || unreachable!()), None);

    // `/clear`: a new native id follows its own transcript from zero.
    let other = dir.join("s2.jsonl");
    append(&other, &format!("{}\n", json!({ "type": "ai-title", "aiTitle": "Fresh start" })));
    assert_eq!(tail.poll("s2", || Some(other.clone())).as_deref(), Some("Fresh start"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_task_title_prefers_the_description() {
    assert_eq!(
        task_title(&json!({ "description": "  Audit the shape proxies  ", "name": "explore" })),
        Some("Audit the shape proxies".to_string())
    );
    assert_eq!(
        task_title(&json!({ "description": "   ", "name": "explore" })),
        Some("explore".to_string())
    );
    assert_eq!(task_title(&json!({ "prompt": "do it" })), None);
    assert_eq!(task_title(&Value::Null), None);
}

/// EXP-847: `agentType: "agent"` (what the CLI reports for a teammate
/// spawn) says nothing — the spawning call's own `subagent_type`/`name`
/// takes over, and only a call that named nothing either keeps the
/// generic word.
#[test]
fn a_generic_agent_type_defers_to_the_spawning_call() {
    let input = json!({ "subagent_type": "explore", "name": "scout" });
    assert_eq!(
        task_agent_type(Some("agent"), Some(&input)),
        Some("explore".to_string())
    );
    assert_eq!(
        task_agent_type(Some("  "), Some(&json!({ "name": "scout" }))),
        Some("scout".to_string())
    );
    // A SPECIFIC report always wins — the CLI knows the type best.
    assert_eq!(
        task_agent_type(Some("general-purpose"), Some(&input)),
        Some("general-purpose".to_string())
    );
    // Nothing named anywhere: the generic word is all there is.
    assert_eq!(
        task_agent_type(Some("agent"), Some(&json!({ "prompt": "do it" }))),
        Some("agent".to_string())
    );
    assert_eq!(task_agent_type(None, None), None);
}

/// EXP-850 §3 review — a card called `""` is dropped by web, iOS and
/// Android, so a `task_started` without a `workflow_name` used to show no
/// card at all. The description is the fallback, the word `workflow` the
/// floor.
#[test]
fn a_workflow_card_is_never_nameless() {
    assert_eq!(
        workflow_card_name(Some("Nightly sweep"), Some("Probe the wire")),
        "Nightly sweep"
    );
    assert_eq!(workflow_card_name(Some("  "), Some("Probe the wire")), "Probe the wire");
    assert_eq!(workflow_card_name(None, Some("Probe the wire")), "Probe the wire");
    assert_eq!(workflow_card_name(Some(""), Some("   ")), "workflow");
    assert_eq!(workflow_card_name(None, None), "workflow");
}

/// EXP-850 §3 review — the adapter's card map is capped like the journal
/// and the relay room, and an evicted card takes its `task_id` mappings
/// with it. Without this a run that starts workflows all day grows three
/// maps for the life of the process.
#[test]
fn the_workflow_map_is_capped_and_evicts_its_id_maps() {
    let mut state = State::default();
    let total = crate::wire::frames::JOURNAL_WORKFLOW_CAP + 4;
    for index in 0..total {
        let id = format!("toolu_{index}");
        let task_id = format!("task-{index}");
        state.workflows.push(WorkflowRun {
            id: id.clone(),
            name: "wire-probe".to_string(),
            description: None,
            status: crate::wire::WorkflowStatus::Running,
            phases: BTreeMap::new(),
            agents: BTreeMap::new(),
            summary: None,
            published_at: None,
            lanes: BTreeMap::new(),
        });
        state.workflow_of_task.insert(task_id.clone(), id.clone());
        state.task_tool_ids.insert(task_id, id);
        evict_workflows(&mut state);
    }

    assert_eq!(state.workflows.len(), crate::wire::frames::JOURNAL_WORKFLOW_CAP);
    // The NEWEST cards survive, in first-appearance order.
    assert_eq!(state.workflows.first().map(|run| run.id.as_str()), Some("toolu_4"));
    assert_eq!(
        state.workflows.last().map(|run| run.id.as_str()),
        Some(format!("toolu_{}", total - 1).as_str())
    );
    // …and the dropped cards left no id mappings behind.
    assert_eq!(state.workflow_of_task.len(), crate::wire::frames::JOURNAL_WORKFLOW_CAP);
    assert_eq!(state.task_tool_ids.len(), crate::wire::frames::JOURNAL_WORKFLOW_CAP);
    assert!(!state.workflow_of_task.contains_key("task-0"));
    assert!(!state.task_tool_ids.contains_key("task-0"));
    assert_eq!(state.workflow_of_task.get("task-4").map(String::as_str), Some("toolu_4"));
}

fn lane_agent(state: crate::wire::WorkflowAgentState) -> crate::wire::WorkflowAgent {
    crate::wire::WorkflowAgent {
        index: 1,
        label: "alpha:one".to_string(),
        agent_id: Some("a37045b3fb76c076a".to_string()),
        state,
        ..crate::wire::WorkflowAgent::default()
    }
}

fn step_names(steps: &[LaneStep]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            LaneStep::Started { .. } => "started".to_string(),
            LaneStep::Tool { name, summary, .. } => format!("tool:{name}:{summary}"),
            LaneStep::Narration { text, .. } => format!("say:{text}"),
            LaneStep::Finished { status, .. } => format!("end:{status}"),
        })
        .collect()
}

/// EXP-1225: a workflow agent's lane, step by step off its progress
/// entries — nothing while queued, the edge once it runs, ONE row per
/// distinct last tool, the preview and the end once done, and nothing
/// after that.
#[test]
fn a_workflow_agents_lane_follows_its_progress_entries() {
    let mut lane = AgentLane::default();
    let mut queued = lane_agent(crate::wire::WorkflowAgentState::Queued);
    queued.agent_id = None;
    assert!(lane_steps("wf", &queued, &mut lane).is_empty());

    let running = lane_agent(crate::wire::WorkflowAgentState::Running);
    assert_eq!(step_names(&lane_steps("wf", &running, &mut lane)), vec!["started"]);
    // The same entry again says nothing.
    assert!(lane_steps("wf", &running, &mut lane).is_empty());

    let mut on_bash = running.clone();
    on_bash.last_tool = Some("Bash".to_string());
    on_bash.last_tool_summary = Some("echo one".to_string());
    assert_eq!(
        step_names(&lane_steps("wf", &on_bash, &mut lane)),
        vec!["tool:Bash:echo one"]
    );
    assert!(lane_steps("wf", &on_bash, &mut lane).is_empty(), "one row per distinct call");

    let mut done = on_bash.clone();
    done.state = crate::wire::WorkflowAgentState::Done;
    done.result_preview = Some("ok".to_string());
    done.tool_calls = Some(1);
    let steps = lane_steps("wf", &done, &mut lane);
    assert_eq!(step_names(&steps), vec!["say:ok", "end:completed"]);
    assert!(matches!(
        steps.last(),
        Some(LaneStep::Finished { tool_calls: Some(1), title, workflow_id, .. })
            if title == "alpha:one" && workflow_id == "wf"
    ));
    assert!(lane_steps("wf", &done, &mut lane).is_empty(), "a finished lane is closed");

    // Straight from queued to error, in one frame: the whole life.
    let mut lane = AgentLane::default();
    let mut failed = lane_agent(crate::wire::WorkflowAgentState::Error);
    failed.error = Some("panicked".to_string());
    assert_eq!(
        step_names(&lane_steps("wf", &failed, &mut lane)),
        vec!["started", "say:panicked", "end:failed"]
    );
}

/// EXP-1225: the synthesized row reads as the call it stands for.
#[test]
fn a_lane_row_is_titled_like_the_tool_it_names() {
    let cwd = PathBuf::from("/work/tree");
    let bash = tool_info("Bash", &lane_tool_input("Bash", "echo one"), &cwd);
    assert_eq!(bash.kind, ToolKind::Execute);
    assert_eq!(bash.title, "echo one");
    let read = tool_info("Read", &lane_tool_input("Read", "/work/tree/src/lib.rs"), &cwd);
    assert_eq!(read.kind, ToolKind::Read);
    assert_eq!(read.locations.len(), 1);
    let other = tool_info("Frobnicate", &lane_tool_input("Frobnicate", "it"), &cwd);
    assert_eq!(other.kind, ToolKind::Other);
    assert_eq!(other.title, "Frobnicate");
}

/// EXP-1225: a workflow that ends with lanes still open (stopped, killed)
/// closes them, so no agent tab spins for the rest of the run.
#[test]
fn a_stopped_workflow_closes_its_open_lanes() {
    let mut run = WorkflowRun {
        id: "wf".to_string(),
        name: "wire-probe".to_string(),
        description: None,
        status: crate::wire::WorkflowStatus::Stopped,
        phases: BTreeMap::new(),
        agents: BTreeMap::new(),
        summary: None,
        published_at: None,
        lanes: BTreeMap::new(),
    };
    let running = lane_agent(crate::wire::WorkflowAgentState::Running);
    let mut lane = AgentLane::default();
    lane_steps("wf", &running, &mut lane);
    run.agents.insert(1, running);
    run.lanes.insert("a37045b3fb76c076a".to_string(), lane);
    let steps = close_lanes(&mut run);
    assert_eq!(step_names(&steps), vec!["end:failed"]);
    assert!(close_lanes(&mut run).is_empty(), "closed once");
}

fn empty_run(id: &str) -> WorkflowRun {
    WorkflowRun {
        id: id.to_string(),
        name: "wire-probe".to_string(),
        description: None,
        status: crate::wire::WorkflowStatus::Running,
        phases: BTreeMap::new(),
        agents: BTreeMap::new(),
        summary: None,
        published_at: None,
        lanes: BTreeMap::new(),
    }
}

/// EXP-1225 review: lanes are keyed by `agentId`, never the progress
/// index. A workflow that reuses an index for a different agent (a
/// retried phase, a re-queued slot) gives the newcomer its own started
/// edge and rows instead of the old lane's finished flags.
#[test]
fn a_reused_index_opens_a_lane_for_the_new_agent() {
    let mut run = empty_run("wf");
    let mut steps = Vec::new();
    let mut first = lane_agent(crate::wire::WorkflowAgentState::Error);
    first.error = Some("panicked".to_string());
    run.fold_agent(first, &mut steps);
    assert_eq!(step_names(&steps), vec!["started", "say:panicked", "end:failed"]);

    // The retry, same index, another agent.
    let mut steps = Vec::new();
    let mut retry = lane_agent(crate::wire::WorkflowAgentState::Running);
    retry.agent_id = Some("b11111111111111111".to_string());
    retry.last_tool = Some("Bash".to_string());
    retry.last_tool_summary = Some("echo again".to_string());
    run.fold_agent(retry, &mut steps);
    assert_eq!(step_names(&steps), vec!["started", "tool:Bash:echo again"]);
    assert!(matches!(
        steps.first(),
        Some(LaneStep::Started { id, .. }) if id == "b11111111111111111"
    ));
    assert_eq!(run.agents.len(), 1, "the card keeps one agent per index");

    // The workflow ending closes the retry's lane, not the finished one.
    run.status = crate::wire::WorkflowStatus::Completed;
    let closed = close_lanes(&mut run);
    assert_eq!(step_names(&closed), vec!["end:completed"]);
    assert!(matches!(
        closed.first(),
        Some(LaneStep::Finished { id, title, .. })
            if id == "b11111111111111111" && title == "alpha:one"
    ));
}

/// EXP-1225 review: a lane whose index was taken over while it still ran
/// is closed by the workflow's end all the same.
#[test]
fn a_replaced_running_lane_still_closes_with_its_workflow() {
    let mut run = empty_run("wf");
    run.fold_agent(lane_agent(crate::wire::WorkflowAgentState::Running), &mut Vec::new());
    let mut other = lane_agent(crate::wire::WorkflowAgentState::Running);
    other.agent_id = Some("b11111111111111111".to_string());
    run.fold_agent(other, &mut Vec::new());
    run.status = crate::wire::WorkflowStatus::Stopped;
    let mut closed: Vec<String> = close_lanes(&mut run)
        .into_iter()
        .filter_map(|step| match step {
            LaneStep::Finished { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    closed.sort();
    assert_eq!(closed, vec!["a37045b3fb76c076a", "b11111111111111111"]);
}

/// EXP-780 — the "Working…" wedge. A task the CLI never reported back on
/// used to defer EVERY later turn forever, because the deferral gate
/// asked "is ANY task live" over a map nothing ever pruned.
#[test]
fn a_stale_task_blocks_only_its_own_turn_and_only_for_a_while() {
    let mut state = State { turn_seq: 4, ..State::default() };

    // Live, this turn, fresh: the deliberate #864/#866 deferral.
    state.tasks.insert("t-now".to_string(), task(4, true, Duration::ZERO));
    assert_eq!(blocking_tasks(&state).count(), 1);

    // An EARLIER turn's live task is not this turn's problem.
    state.tasks.clear();
    state.tasks.insert("t-old".to_string(), task(3, true, Duration::ZERO));
    assert_eq!(blocking_tasks(&state).count(), 0);

    // Neither is one this turn started and then went silent about.
    state.tasks.clear();
    state.tasks.insert(
        "t-lost".to_string(),
        task(4, true, TASK_MAX_LIFETIME + Duration::from_secs(1)),
    );
    assert_eq!(blocking_tasks(&state).count(), 0);

    // A task that reported terminal never blocks at all.
    state.tasks.clear();
    state.tasks.insert("t-done".to_string(), task(4, false, Duration::ZERO));
    assert_eq!(blocking_tasks(&state).count(), 0);
}

/// EXP-927: a lane that outlives the lifetime keeps its tab for as long as
/// the CLI's own list names it — it stops DEFERRING the settle, nothing
/// more — and is retired the moment the list drops it.
#[test]
fn an_overdue_task_the_cli_still_lists_is_not_retired() {
    let mut state = State { turn_seq: 4, ..State::default() };
    let overdue = TASK_MAX_LIFETIME + Duration::from_secs(1);
    state.tasks.insert("lane".to_string(), task(4, true, overdue));
    state.tasks.insert("lost".to_string(), task(4, true, overdue));
    state.tasks.insert("young".to_string(), task(4, true, Duration::ZERO));
    state.background_tasks = vec![crate::wire::BackgroundTask {
        id: "lane".to_string(),
        kind: crate::wire::BackgroundTaskKind::Agent,
        description: "web lane".to_string(),
        tool_id: None,
        started_at: None,
    }];
    assert_eq!(expired_tasks(&state), vec!["lost".to_string()]);
    // Neither overdue task defers the settle any more.
    assert_eq!(blocking_tasks(&state).count(), 1);

    state.background_tasks.clear();
    let mut expired = expired_tasks(&state);
    expired.sort();
    assert_eq!(expired, vec!["lane".to_string(), "lost".to_string()]);
}

/// The defer timer is sized for the LAST blocking task to expire: an
/// older task's remaining lifetime is shorter, and a timer sized for it
/// would wake to find the younger one still blocking and go back to
/// sleep — which is why the wakeup re-arms when a deferral survives it.
#[test]
fn the_defer_timer_waits_for_the_youngest_blocking_task() {
    let mut state = State { turn_seq: 2, ..State::default() };
    state.tasks.insert("old".to_string(), task(2, true, Duration::from_secs(500)));
    state.tasks.insert("young".to_string(), task(2, true, Duration::from_secs(20)));
    // An earlier turn's task and a dead one never count.
    state.tasks.insert("other-turn".to_string(), task(1, true, Duration::ZERO));
    state.tasks.insert("done".to_string(), task(2, false, Duration::ZERO));

    let wait = defer_timer_wait(&state);
    // 600 - 20 (+1 s), give or take the test's own elapsed time.
    assert!(wait >= Duration::from_secs(579) && wait <= Duration::from_secs(582), "{wait:?}");

    // Nothing blocking: a full lifetime, not a zero-length spin.
    state.tasks.clear();
    assert_eq!(defer_timer_wait(&state), TASK_MAX_LIFETIME + Duration::from_secs(1));
}

/// A settled turn drops the dead tasks of every EARLIER turn, so `tasks`
/// cannot grow for the life of the process.
#[test]
fn settling_a_turn_prunes_the_tasks_of_the_ones_before_it() {
    let mut state = State { turn_seq: 7, ..State::default() };
    state.tasks.insert("old-done".to_string(), task(2, false, Duration::ZERO));
    state.tasks.insert("old-live".to_string(), task(2, true, Duration::ZERO));
    state.tasks.insert("now-done".to_string(), task(7, false, Duration::ZERO));
    let (tx, _rx) = flume::bounded(1);
    state.turns.push_back(tx.into());

    settle_turns(
        &mut state,
        DeferredSettle {
            outcome: TurnOutcome::EndTurn,
            queued: None,
        },
    );

    // The finished task of an old turn goes; a still-live one and this
    // turn's own bookkeeping (the duplicate-edge memo) stay.
    assert!(!state.tasks.contains_key("old-done"));
    assert!(state.tasks.contains_key("old-live"));
    assert!(state.tasks.contains_key("now-done"));
}

/// EXP-1224 review: a continuation's end prunes like a settled prompt and
/// closes the task generation (no prompt is in flight to own it), so a
/// run that lives on continuations drops each one's dead tasks at the
/// next turn end instead of keeping every task since its last prompt.
#[test]
fn a_continuations_end_prunes_dead_tasks() {
    let mut state = State { turn_seq: 4, ..State::default() };
    state.tasks.insert("old-done".to_string(), task(3, false, Duration::ZERO));
    state.tasks.insert("now-done".to_string(), task(4, false, Duration::ZERO));
    state.tasks.insert("now-live".to_string(), task(4, true, Duration::ZERO));

    retire_continuation_tasks(&mut state);
    assert!(!state.tasks.contains_key("old-done"));
    // This turn's memo stays for the terminal frame pair's second half.
    assert!(state.tasks.contains_key("now-done"));
    assert_eq!(state.turn_seq, 5, "the next continuation is a new generation");

    // The next continuation's end takes the previous one's dead tasks.
    retire_continuation_tasks(&mut state);
    assert!(!state.tasks.contains_key("now-done"));
    assert!(state.tasks.contains_key("now-live"), "a live task is never pruned");
    assert_eq!(state.tasks.len(), 1);

    // A prompt in flight owns the generation: pruned, but never bumped.
    let (tx, _rx) = flume::bounded(1);
    state.turns.push_back(tx.into());
    retire_continuation_tasks(&mut state);
    assert_eq!(state.turn_seq, 6);
}

/// Two in-flight prompts, one `result`: `queued_turn_count` is the only
/// thing that says whether the second was FOLDED INTO this turn (settle it
/// too) or QUEUED behind it (leave it waiting for its own `result`).
#[test]
fn a_result_settles_the_steers_the_cli_folded_into_it() {
    fn two_turns() -> (State, flume::Receiver<TurnOutcome>, flume::Receiver<TurnOutcome>) {
        let mut state = State::default();
        let (first_tx, first) = flume::bounded(1);
        let (second_tx, second) = flume::bounded(1);
        state.turns.push_back(first_tx.into());
        state.turns.push_back(second_tx.into());
        (state, first, second)
    }

    // Folded in: one `result`, nothing left queued behind it.
    let (mut folded, first, second) = two_turns();
    settle_turns(
        &mut folded,
        DeferredSettle {
            outcome: TurnOutcome::EndTurn,
            queued: Some(0),
        },
    );
    assert_eq!(first.try_recv(), Ok(TurnOutcome::EndTurn));
    assert_eq!(second.try_recv(), Ok(TurnOutcome::EndTurn));
    assert!(folded.turns.is_empty());

    // Queued: the CLI still holds one turn, which owns the NEXT `result`.
    let (mut queued, first, second) = two_turns();
    settle_turns(
        &mut queued,
        DeferredSettle {
            outcome: TurnOutcome::EndTurn,
            queued: Some(1),
        },
    );
    assert_eq!(first.try_recv(), Ok(TurnOutcome::EndTurn));
    assert!(second.try_recv().is_err(), "the queued turn keeps waiting");
    assert_eq!(queued.turns.len(), 1);

    // No count at all: nothing is assumed folded.
    let (mut silent, first, second) = two_turns();
    settle_turns(
        &mut silent,
        DeferredSettle {
            outcome: TurnOutcome::EndTurn,
            queued: None,
        },
    );
    assert_eq!(first.try_recv(), Ok(TurnOutcome::EndTurn));
    assert!(second.try_recv().is_err());
    assert_eq!(silent.turns.len(), 1);
}

/// #FEED-229: a stranded `idle` settles what the CLI read, resends what
/// it dropped (once), and settles a resent one that is still stranded;
/// a cancelled run resends nothing.
#[test]
fn a_stranded_idle_settles_the_read_and_resends_the_dropped_once() {
    let line = |text: &str| json!({ "type": "user", "text": text });
    let mut state = State::default();
    let (read_tx, read) = flume::bounded(1);
    let (dropped_tx, dropped) = flume::bounded(1);
    state.turns.push_back(OpenTurn::new(read_tx, "Make it two words.", Some(line("a"))));
    state.turns.push_back(OpenTurn::new(dropped_tx, "And a third.", Some(line("b"))));
    mark_echoed(&mut state, "  Make it two words.\n");
    assert!(stranded(&state));

    assert_eq!(rescue_stranded(&mut state), vec![line("b")]);
    assert_eq!(read.try_recv(), Ok(TurnOutcome::EndTurn));
    assert!(dropped.try_recv().is_err(), "the resent prompt waits for its own result");
    assert_eq!(state.turns.len(), 1);

    // Dropped again: settled, never a second resend.
    assert!(rescue_stranded(&mut state).is_empty());
    assert_eq!(dropped.try_recv(), Ok(TurnOutcome::EndTurn));
    assert!(!stranded(&state));

    // A cancelled run settles as cancelled and resends nothing.
    let (tx, rx) = flume::bounded(1);
    state.turns.push_back(OpenTurn::new(tx, "x", Some(line("x"))));
    state.cancelled = true;
    assert!(rescue_stranded(&mut state).is_empty());
    assert_eq!(rx.try_recv(), Ok(TurnOutcome::Cancelled));
}

/// #FEED-229: anything that will still settle the prompt (a deferred
/// settle, a continuation running or ending) is no strand.
#[test]
fn a_prompt_something_will_still_settle_is_not_stranded() {
    let mut state = State::default();
    assert!(!stranded(&state));
    let (tx, _rx) = flume::bounded(1);
    state.turns.push_back(tx.into());
    assert!(stranded(&state));
    state.continuation_running = true;
    assert!(!stranded(&state));
    state.continuation_running = false;
    state.continuation_end_pending = true;
    assert!(!stranded(&state));
    state.continuation_end_pending = false;
    state.deferred = Some(DeferredSettle { outcome: TurnOutcome::EndTurn, queued: None });
    assert!(!stranded(&state));
}

#[test]
fn the_tool_table_matches_the_upstream_case_for_case() {
    let read = tool_info(
        "Read",
        &json!({ "file_path": "/work/tree/src/main.rs", "offset": 10, "limit": 5 }),
        &cwd(),
    );
    assert_eq!(read.title, "Read src/main.rs (10 - 14)");
    assert_eq!(read.kind, ToolKind::Read);
    assert_eq!(read.locations.len(), 1);

    let bash = tool_info(
        "Bash",
        &json!({ "command": "ls -la", "description": "List files" }),
        &cwd(),
    );
    assert_eq!(bash.title, "ls -la");
    assert_eq!(bash.kind, ToolKind::Execute);
    // Never a terminal: the client advertises `terminal: false`.
    assert!(matches!(bash.content.first(), Some(ToolCallContent::Content(_))));

    let edit = tool_info(
        "Edit",
        &json!({ "file_path": "/work/tree/a.rs", "old_string": "a", "new_string": "b" }),
        &cwd(),
    );
    assert_eq!(edit.title, "Edit a.rs");
    assert_eq!(edit.kind, ToolKind::Edit);
    match edit.content.first() {
        Some(ToolCallContent::Diff(diff)) => {
            assert_eq!(diff.old_text.as_deref(), Some("a"));
            assert_eq!(diff.new_text, "b");
        }
        other => panic!("expected a diff, got {other:?}"),
    }

    let plan = tool_info("ExitPlanMode", &json!({ "plan": "# Plan" }), &cwd());
    assert_eq!(plan.title, "Approve Plan");
    // The plan card hangs off this kind on all four clients.
    assert_eq!(plan.kind, ToolKind::SwitchMode);

    let grep = tool_info(
        "Grep",
        &json!({ "-i": true, "pattern": "fn main", "path": "src", "glob": "*.rs" }),
        &cwd(),
    );
    assert_eq!(grep.title, "grep -i --include=\"*.rs\" \"fn main\" src");

    // Everything the upstream never special-cased falls through, MultiEdit
    // and every mcp__ tool included.
    let unknown = tool_info("mcp__exponential__issues_get", &json!({}), &cwd());
    assert_eq!(unknown.title, "mcp__exponential__issues_get");
    assert_eq!(unknown.kind, ToolKind::Other);
}

#[test]
fn a_read_result_is_rebuilt_from_its_structured_output() {
    let block = json!({
        "tool_use_id": "t1",
        "content": "     1\tline\n<system-reminder>never show this</system-reminder>",
    });
    let structured = json!({
        "type": "text",
        "file": { "content": "line one\nline two\n", "startLine": 4 },
    });
    let fields = tool_result_fields(
        "Read",
        &json!({ "file_path": "/work/tree/a.rs" }),
        &block,
        Some(&structured),
        false,
    );
    let content = fields.content.expect("a rebuilt view");
    match content.first() {
        Some(ToolCallContent::Content(content)) => match &content.content {
            ContentBlock::Text(text) => {
                assert!(text.text.contains("4\tline one"));
                assert!(text.text.contains("5\tline two"));
                assert!(!text.text.contains("system-reminder"));
            }
            other => panic!("expected text, got {other:?}"),
        },
        other => panic!("expected content, got {other:?}"),
    }
}

#[test]
fn an_edit_result_renders_nothing_because_the_hook_owns_the_diff() {
    let block = json!({ "tool_use_id": "t1", "content": "The file has been updated." });
    let fields = tool_result_fields("Edit", &Value::Null, &block, None, false);
    assert!(fields.content.is_none());
    assert_eq!(fields.status, Some(ToolCallStatus::Completed));
    // …and the hook's structuredPatch is what actually renders.
    let (content, locations) = diff_from_hook(&json!({
        "filePath": "/work/tree/a.rs",
        "structuredPatch": [{ "newStart": 3, "lines": [" keep", "-old", "+new"] }],
    }));
    assert_eq!(locations.len(), 1);
    match content.first() {
        Some(ToolCallContent::Diff(diff)) => {
            assert_eq!(diff.old_text.as_deref(), Some("keep\nold"));
            assert_eq!(diff.new_text, "keep\nnew");
        }
        other => panic!("expected a diff, got {other:?}"),
    }
}

#[test]
fn an_agent_result_loses_its_model_directed_trailer() {
    let block = json!({
        "tool_use_id": "t1",
        "content": [{ "type": "text", "text": "The report\nagentId: abc (use SendMessage)" }],
    });
    let fields = tool_result_fields("Task", &Value::Null, &block, None, false);
    match fields.content.as_ref().and_then(|content| content.first()) {
        Some(ToolCallContent::Content(content)) => match &content.content {
            ContentBlock::Text(text) => assert_eq!(text.text, "The report"),
            other => panic!("expected text, got {other:?}"),
        },
        other => panic!("expected content, got {other:?}"),
    }
}

fn first_text(fields: &ToolCallUpdateFields) -> String {
    match fields.content.as_ref().and_then(|content| content.first()) {
        Some(ToolCallContent::Content(content)) => match &content.content {
            ContentBlock::Text(text) => text.text.clone(),
            other => panic!("expected text, got {other:?}"),
        },
        other => panic!("expected content, got {other:?}"),
    }
}

/// EXP-1202: an MCP answer settles with its JSON as `raw_output` (the
/// server's `{content:[…]}` envelope, what the mapper reads a preview
/// off) AND its text as content, which the transcript shows.
#[test]
fn an_mcp_result_carries_its_answer_as_raw_output() {
    let answer = r#"{"id":"7c0b9f3e-2d4a-4e8b-9a61-3f5d2c1b0a99","topic":"Progress","label":"web"}"#;
    let block = json!({
        "tool_use_id": "t1",
        "content": [{ "type": "text", "text": answer }],
    });
    let fields = tool_result_fields(
        "mcp__exponential__exponential_attachments_upload",
        &json!({ "file": "/work/tree/shot.png" }),
        &block,
        None,
        false,
    );
    assert_eq!(
        fields.raw_output,
        Some(json!({ "content": [{ "type": "text", "text": answer }] }))
    );
    assert_eq!(first_text(&fields), answer);
    let payload = crate::engine::exp_tool_refs::tool_result_payload(
        fields.raw_output.as_ref().expect("an answer"),
    );
    assert_eq!(
        payload.and_then(|payload| payload.get("id").cloned()),
        Some(json!("7c0b9f3e-2d4a-4e8b-9a61-3f5d2c1b0a99"))
    );

    // The message-level structured result wins when it is one, and a
    // bare string answer stays a string.
    let structured = json!({ "id": "i-1", "identifier": "EXP-1" });
    let fields = tool_result_fields(
        "mcp__exponential__exponential_issues_get",
        &Value::Null,
        &block,
        Some(&structured),
        false,
    );
    assert_eq!(fields.raw_output, Some(structured));
    let string = json!({ "tool_use_id": "t1", "content": answer });
    let fields = tool_result_fields(
        "mcp__exponential__exponential_attachments_upload",
        &Value::Null,
        &string,
        None,
        false,
    );
    assert_eq!(fields.raw_output, Some(json!(answer)));

    // Only MCP calls: a built-in tool's answer is no preview source.
    let fields = tool_result_fields("Grep", &Value::Null, &block, None, false);
    assert!(fields.raw_output.is_none());
}

/// EXP-1202: a failed MCP call has no answer, so no `raw_output` and no
/// preview — even when its text parses as a row.
#[test]
fn a_failed_mcp_result_has_no_raw_output() {
    let block = json!({
        "tool_use_id": "t1",
        "is_error": true,
        "content": [{ "type": "text", "text": r#"{"id":"i-1","identifier":"EXP-404"}"# }],
    });
    let fields = tool_result_fields(
        "mcp__exponential__exponential_issues_get",
        &Value::Null,
        &block,
        Some(&json!({ "id": "i-1" })),
        true,
    );
    assert_eq!(fields.status, Some(ToolCallStatus::Failed));
    assert!(fields.raw_output.is_none());
    assert!(first_text(&fields).contains("EXP-404"), "the error still renders");
}

/// EXP-1202: a `Bash` settle is the bare output — no markdown fence, which
/// would otherwise open and close the published command output.
#[test]
fn a_bash_result_is_the_bare_output() {
    let block = json!({ "tool_use_id": "t1", "content": "fg-done" });
    let structured = json!({ "stdout": "fg-done\n", "stderr": "", "interrupted": false });
    let fields = tool_result_fields(
        "Bash",
        &json!({ "command": "echo fg-done", "description": "Print the marker" }),
        &block,
        Some(&structured),
        false,
    );
    assert_eq!(first_text(&fields), "fg-done");
}

/// EXP-761: one context window per session. The id heuristic bridges
/// until the first report; a report for the session's own model is
/// final, so a later helper-only turn (haiku, 200000) cannot flip the
/// published size back and forth.
#[test]
fn the_context_window_is_taken_once_per_session() {
    use wire::ContextWindowReport;
    let mut window = ContextWindow::default();
    assert_eq!(window.size(), 0, "nothing published before a model is known");
    window.infer("claude-opus-4-6");
    assert_eq!(window.size(), 200_000);
    // A second inference (message_start) never re-guesses.
    window.infer("claude-opus-4-6[1m]");
    assert_eq!(window.size(), 200_000);
    // The turn's result: exact for the session model — final.
    window.report(ContextWindowReport { window: 1_000_000, exact: true });
    assert_eq!(window.size(), 1_000_000);
    window.report(ContextWindowReport { window: 200_000, exact: false });
    window.report(ContextWindowReport { window: 200_000, exact: true });
    assert_eq!(window.size(), 1_000_000, "locked for the session");

    // A fallback read (the id spelled differently) holds until an exact
    // one arrives, and is never re-derived by another fallback.
    let mut window = ContextWindow::Inferred(200_000);
    window.report(ContextWindowReport { window: 1_000_000, exact: false });
    assert_eq!(window.size(), 1_000_000);
    window.report(ContextWindowReport { window: 200_000, exact: false });
    assert_eq!(window.size(), 1_000_000);
    window.report(ContextWindowReport { window: 500_000, exact: true });
    assert_eq!(window.size(), 500_000);

    // ...but a LIVE model switch is a new model: the locked window goes
    // and the new id is re-derived, so 1M ↔ 200k publishes the size of
    // the model actually running.
    let mut window = ContextWindow::Reported { window: 1_000_000, exact: true };
    window.switch_model("claude-opus-4-6");
    assert_eq!(window.size(), 200_000, "kept the old model's window");
    window.report(ContextWindowReport { window: 200_000, exact: true });
    window.switch_model("claude-opus-4-6[1m]");
    assert_eq!(window.size(), 1_000_000);
}

/// #EXP-1791: a guess the run outgrows before the first `result` (a
/// long first turn) moves to the 1M window instead of publishing
/// `320k / 200k`; a REPORTED window is a fact and is never moved.
#[test]
fn an_outgrown_guess_becomes_the_million_token_window() {
    use wire::ContextWindowReport;
    let mut window = ContextWindow::default();
    window.infer("claude-opus-5-5");
    assert_eq!(window.size(), 1_000_000, "Claude 5 guesses 1M up front");

    let mut window = ContextWindow::Inferred(200_000);
    window.outgrown(150_000);
    assert_eq!(window.size(), 200_000, "inside the guess: kept");
    window.outgrown(320_000);
    assert_eq!(window.size(), 1_000_000);

    let mut window = ContextWindow::Unknown;
    window.outgrown(320_000);
    assert_eq!(window.size(), 0, "nothing guessed, nothing published");

    let mut window = ContextWindow::Inferred(200_000);
    window.report(ContextWindowReport { window: 200_000, exact: true });
    window.outgrown(210_000);
    assert_eq!(window.size(), 200_000, "a reported window is a fact");
}

#[test]
fn ask_user_question_answers_are_keyed_by_the_question_text() {
    let input = json!({
        "questions": [{
            "question": "Tabs or spaces?",
            "header": "Indentation",
            "options": [
                { "label": "Spaces", "description": "The common one" },
                { "label": "Tabs" },
            ],
        }],
    });
    let questions = ask_questions(&input);
    assert_eq!(questions.len(), 1);
    let request = ask_elicitation(&SessionId::new("s1"), "toolu_1", &questions);
    assert_eq!(request.message, "Tabs or spaces?");
    let schema = match &request.mode {
        agent_client_protocol::v1::schema::ElicitationMode::Form(form) => {
            &form.requested_schema
        }
        other => panic!("expected a form, got {other:?}"),
    };
    assert!(schema.properties.contains_key("question_0"));
    assert!(schema.properties.contains_key("question_0_custom"));
    assert_eq!(
        questions[0].options,
        [("Spaces".to_string(), Some("The common one".to_string())), ("Tabs".to_string(), None)]
    );
    // Nothing is required — the built-in tool has its own Skip.
    assert!(schema.required.as_ref().map(Vec::is_empty).unwrap_or(true));

    let mut content = BTreeMap::new();
    content.insert(
        "question_0".to_string(),
        ElicitationContentValue::String("Tabs".to_string()),
    );
    let answers = ask_answers(&questions, &content);
    assert_eq!(answers.get("Tabs or spaces?"), Some(&json!("Tabs")));

    // A typed answer beats the selection.
    content.insert(
        "question_0_custom".to_string(),
        ElicitationContentValue::String("  two spaces  ".to_string()),
    );
    let answers = ask_answers(&questions, &content);
    assert_eq!(answers.get("Tabs or spaces?"), Some(&json!("two spaces")));
}

/// Whatever an option carries beside its label is said with it.
#[test]
fn an_options_preview_is_not_dropped() {
    let said = |extra: Value| {
        let mut option = json!({ "label": "Grid" });
        option.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ask_questions(&json!({ "questions": [{ "question": "Layout?", "options": [option] }] }))[0].options[0].1.clone()
    };
    assert_eq!(said(json!({ "description": "Two columns", "preview": "[ ][ ]" })).as_deref(), Some("Two columns\n[ ][ ]"));
    assert_eq!(said(json!({ "preview": "[ ][ ]" })).as_deref(), Some("[ ][ ]"));
    assert_eq!(said(json!({ "description": "", "preview": null })), None);
}

#[test]
fn todo_write_becomes_the_plan() {
    let entries = todo_entries(&json!({
        "todos": [
            { "content": "Write it", "activeForm": "Writing it", "status": "in_progress" },
            { "content": "Ship it", "status": "pending" },
        ],
    }));
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].content, "Writing it");
    assert_eq!(entries[0].status, PlanEntryStatus::InProgress);
    assert_eq!(entries[1].content, "Ship it");
    assert_eq!(entries[1].status, PlanEntryStatus::Pending);
}

#[test]
fn the_user_message_carries_images_beside_its_text() {
    let blocks = vec![
        ContentBlock::Text(TextContent::new("look at this")),
        ContentBlock::Image(agent_client_protocol::v1::schema::ImageContent::new(
            "AAAA", "image/png",
        )),
    ];
    let text = prompt_text(&blocks);
    assert_eq!(text, "look at this");
    let message = claude_user_message(&blocks, &text);
    assert_eq!(message["message"]["content"][0]["text"], json!("look at this"));
    assert_eq!(message["message"]["content"][1]["source"]["data"], json!("AAAA"));
    assert_eq!(message["origin"]["kind"], json!("human"));
}

/// EXP-772: plan on, plan off. Nothing else is steerable — every other
/// permission mode differs in nothing a user can see.
#[test]
fn the_mode_picker_offers_plan_and_build_only() {
    let ids: Vec<String> =
        available_modes().iter().map(|mode| mode.id.0.to_string()).collect();
    assert_eq!(ids, vec!["plan".to_string(), "bypassPermissions".to_string()]);
    let labels: Vec<String> =
        available_modes().iter().map(|mode| mode.name.clone()).collect();
    assert_eq!(labels, vec!["Plan".to_string(), "Build".to_string()]);
}

/// EXP-1051: the base is measured off what a request SENT — the output
/// it is about to produce is not part of the prefix, which is the whole
/// difference between this and `TokenSnapshot::used()`.
#[test]
fn the_prefix_is_the_input_halves_and_never_the_output() {
    let usage = json!({
        "input_tokens": 2,
        "cache_creation_input_tokens": 6_721,
        "cache_read_input_tokens": 11_474,
        "output_tokens": 4_000,
    });
    assert_eq!(prefix_tokens(&usage), 2 + 6_721 + 11_474);
    assert_eq!(
        wire::TokenSnapshot {
            input: 2,
            cache_creation: 6_721,
            cache_read: 11_474,
            output: 4_000,
        }
        .used(),
        prefix_tokens(&usage) + 4_000,
        "the occupancy adds the answer; the prefix does not"
    );
}

/// A frame with no usage object at all is not a measurement of zero — the
/// caller's `prefix > 0` guard is what keeps it off the slot.
#[test]
fn a_missing_usage_measures_nothing() {
    assert_eq!(prefix_tokens(&Value::Null), 0);
    assert_eq!(prefix_tokens(&json!({})), 0);
    assert_eq!(prefix_tokens(&json!({ "output_tokens": 900 })), 0);
}

/// #EXP-2806: the home folder's `.claude` is the CLI's own login's settings,
/// never the project's of a run on a picked login.
#[test]
fn a_picked_login_in_the_home_folder_reads_only_its_own_settings() {
    let home = Path::new("/home/someone");
    assert_eq!(setting_sources("0000000a", home, Some(home)), Some("user"));
    assert_eq!(setting_sources("0000000a", &home.join("repo"), Some(home)), None);
    assert_eq!(setting_sources("", home, Some(home)), None, "the CLI's own login");
    assert_eq!(setting_sources("0000000a", home, None), None);
    let argv = wire::claude_argv(&ClaudeArgs { setting_sources: Some("user"), ..ClaudeArgs::default() });
    assert!(argv.windows(2).any(|pair| pair == ["--setting-sources", "user"]));
}

/// Windows sets no `HOME`: the login's folder is still found, or every resume
/// starts "fresh" under an id the CLI refuses as taken. In a process of its
/// own, for the environment.
#[test]
fn the_default_login_is_found_without_home() {
    const INSIDE: &str = "EXP_TEST_WITHOUT_HOME";
    if std::env::var_os(INSIDE).is_some() {
        let dir = claude_config_dir(&[]).expect("a config dir without HOME");
        assert!(dir.is_absolute() && dir.ends_with(".claude"), "{}", dir.display());
        let own = [("CLAUDE_CONFIG_DIR".to_string(), "/logins/a".to_string())];
        assert_eq!(claude_config_dir(&own), Some(PathBuf::from("/logins/a")));
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "engine::adapters::claude::tests::the_default_login_is_found_without_home"])
        .env(INSIDE, "1")
        .env_remove("HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}
