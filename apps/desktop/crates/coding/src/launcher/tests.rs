use super::*;
use crate::test_support::{
    canned_server, canned_server_recording, make_deps, temp_dir, FakeWorktrees, MINT_OK,
    REPORT_OK, RESOLVE_NONE, SKILLS_NONE, TOKEN_OK,
};
use api::token_store::SecretKind;
use std::fs;
use std::rc::Rc;

const SESSION_ID: &str = "5ECB3C42-1f2e-4c7a-9d1b-0a7b6c5d4e3f";

/// A claimed CHAT row (EXP-1292) — the runner pickers the dialog
/// defaults used to carry: claude, fable, plan mode ON.
fn row(id: &str, repository_id: Option<&str>) -> runner_core::WorkItem {
    serde_json::from_value::<domain::rows::SessionRow>(serde_json::json!({
        "id": id,
        "team_id": "ws-1",
        "kind": "thread",
        "device_id": "dev-1",
        "user_id": "user-1",
        "cli": "claude",
        "model": "fable",
        "plan_mode": true,
        "repository_id": repository_id,
        "status": "running",
        "title": "Code review",
    }))
    .unwrap()
    .into()
}

/// The host defaults the row's pickers layer over.
fn base_options() -> LaunchOptions {
    LaunchOptions {
        agent: CodingAgent::Claude,
        model: "fable".to_string(),
        effort: String::new(),
        plan_mode: false,
        subagent_model: String::new(),
        mcp_server_ids: Vec::new(),
        account: None,
        computer_use: None,
        computer_place: Default::default(),
    }
}

/// EXP-1542 (#FEED-169, review): a continuation waits only when it
/// MOVED here from another device, until that device reports its
/// hand-off (re-read off `sessions.moveState`), bounded: an offline
/// source leaves it un-handed after the wait. A moved session tries the
/// reported leftover, then its old row's `exp/leftover-<id8>`.
#[test]
fn a_moved_continuation_waits_for_its_source_hand_off_bounded() {
    use runner_core::work::{HandedOff, SessionMove};
    let moved = SessionMove {
        move_id: "mv-1".to_string(),
        session_id: "1a2b3c4d-0000".to_string(),
        from_device_id: "dev-a".to_string(),
        ..SessionMove::default()
    };
    let brief = SessionBrief { moved: Some(moved.clone()), ..SessionBrief::default() };
    assert!(moved_here(&brief, Some("dev-b")).is_some());
    assert!(moved_here(&brief, Some("dev-a")).is_none(), "moved FROM here: no wait");
    assert!(moved_here(&SessionBrief::default(), Some("dev-b")).is_none());

    let ms = std::time::Duration::from_millis;
    let pending = r#"{"result":{"data":{"moveId":"mv-1","sessionId":"1a2b3c4d-0000","fromDeviceId":"dev-a","handedOff":null}}}"#;
    let handed = r#"{"result":{"data":{"moveId":"mv-1","sessionId":"1a2b3c4d-0000","fromDeviceId":"dev-a","handedOff":{"outcome":"parked","leftover":"exp/leftover-1a2b3c4d-2"}}}}"#;
    let (base, requests) = crate::test_support::canned_server_recording(vec![
        (200, pending.to_string()),
        (200, handed.to_string()),
    ]);
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    let state = await_hand_off(&trpc, "s-new", &moved, ms(5_000), ms(10));
    assert_eq!(
        state.handed_off,
        Some(HandedOff { outcome: "parked".to_string(), leftover: Some("exp/leftover-1a2b3c4d-2".to_string()) })
    );
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert_eq!(
        moved_base_candidates(&state),
        vec!["exp/leftover-1a2b3c4d-2".to_string(), "exp/leftover-1a2b3c4d".to_string()]
    );
    // An offline source: the wait ends, still not handed off.
    let (base, _requests) = crate::test_support::canned_server_recording(
        (0..20).map(|_| (200, pending.to_string())).collect(),
    );
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    let started = std::time::Instant::now();
    let state = await_hand_off(&trpc, "s-new", &moved, ms(60), ms(20));
    assert_eq!(state.handed_off, None);
    assert!(started.elapsed() < ms(2_000));
    assert!(crate::prompt::hand_off_missing_note("exp/session-1a2b3c4d").contains("may be missing its latest commits"));
    // A move long past is never waited for again (a source gone for good).
    let old = SessionMove { moved_at: Some("2020-01-01T00:00:00Z".to_string()), ..moved.clone() };
    let at = domain::instant::parse_instant("2020-01-01T00:00:00Z").unwrap();
    assert!(hand_off_fresh(&old, at + 60_000));
    assert!(!hand_off_fresh(&old, at + 16 * 60_000));
    let started = std::time::Instant::now();
    let (base, requests) = crate::test_support::canned_server_recording(vec![]);
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    assert_eq!(await_hand_off(&trpc, "s-new", &old, ms(5_000), ms(10)).handed_off, None);
    assert!(started.elapsed() < ms(1_000));
    assert!(requests.lock().unwrap().is_empty());
}

/// #FEED-253: a run this device ended itself (the stall watchdog) says
/// WHY in its end report, so the parent never reads a bare "Ended
/// without a summary."; a plain end sends no reason.
#[test]
fn a_stalled_end_reports_its_reason() {
    let (base, requests) = canned_server_recording(vec![(200, REPORT_OK.to_string()), (200, REPORT_OK.to_string())]);
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    end_session_because(&trpc, "s-stalled", Some(runner_core::work::EndReason::Stalled)).unwrap();
    end_session(&trpc, "s-plain").unwrap();
    let requests = requests.lock().unwrap().clone();
    assert!(requests[0].contains("sessions.report"), "{}", requests[0]);
    assert!(requests[0].contains(r#""status":"ended""#) && requests[0].contains(r#""endReason":"stalled""#), "{}", requests[0]);
    assert!(requests[1].contains(r#""status":"ended""#) && !requests[1].contains("endReason"), "{}", requests[1]);
}

/// #EXP-2058: an end report answers whether the row reads ended: the
/// server's `status` (a child ended; a kept root reads idle), and
/// nothing from a server that does not say.
#[test]
fn an_end_report_reads_the_rows_status_from_the_reply() {
    let reply = |status: &str| (200, format!(r#"{{"result":{{"data":{{"txid":1{status}}}}}}}"#));
    let (base, _requests) = canned_server_recording(vec![
        reply(r#","status":"ended""#),
        reply(r#","status":"idle""#),
        reply(""),
        reply(r#","status":"idle""#),
    ]);
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    assert!(end_session_because(&trpc, "s-child", None).unwrap().ended);
    assert!(!end_session_because(&trpc, "s-root", None).unwrap().ended, "the server kept it");
    assert!(!end_session_because(&trpc, "s-old-server", None).unwrap().ended, "the sweep's");
    let lost = end_session_lost(&trpc, "s-lost", runner_core::work::LostReason::ProcessLost, true).unwrap();
    assert!(!lost.ended, "a lost run never ends");
}

const BRIEF: &str = "Work on EXP-42: Fix login flicker.\n\n## Request\n\nThe login page flickers.";

fn session_request(row: runner_core::WorkItem, identifiers: &[&str]) -> SessionLaunchRequest {
    SessionLaunchRequest {
        session: row,
        brief: SessionBrief {
            brief: BRIEF.to_string(),
            ..SessionBrief::default()
        },
        issue_identifiers: identifiers.iter().map(|id| id.to_string()).collect(),
        resume: None,
        device_label: "testbox".to_string(),
        options: base_options(),
    }
}

fn ready(prepared: Result<Prepared, CodingError>) -> PreparedLaunch {
    match prepared.unwrap() {
        Prepared::Ready(prepared) => prepared,
        Prepared::Disabled(reason) => panic!("unexpectedly disabled: {reason:?}"),
    }
}

fn launch(req: SessionLaunchRequest, deps: &CodingDeps) -> Result<Prepared, CodingError> {
    prepare(&PrepareRequest::Session(req), deps)
}

/// The seed prompt the ACP engine sends as the run's first message.
fn seed_prompt(prepared: &PreparedLaunch) -> &str {
    prepared.acp.prompt.as_deref().expect("a seed prompt")
}

/// A repo-backed fresh launch's canned calls: the token mint, the branch
/// report, the team-server resolve.
fn repo_calls() -> Vec<(u16, String)> {
    vec![
        (200, TOKEN_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]
}

fn fake_worktrees(worktree: &Path) -> Arc<FakeWorktrees> {
    Arc::new(FakeWorktrees {
        worktree: worktree.to_path_buf(),
        seen: Default::default(),
    })
}


/// EXP-752: nothing about plan mode gates a launch — a plan-mode run is
/// as ACP-ready as any other.
#[test]
fn plan_mode_is_acp_ready_like_any_other_launch() {
    let dir = temp_dir("plan-acp");
    let base = canned_server(Vec::new());
    let worktrees = Arc::new(FakeWorktrees {
        worktree: dir.0.join("unused"),
        seen: Default::default(),
    });
    let deps = make_deps(&base, &dir.0, worktrees);
    let ready = |tool| ToolCheck {
        tool,
        ok: true,
        version: Some("1.0.0".to_string()),
        error: None,
        authed: None,
        account: None,
        usage_eligible: false,
        signed_in_profile: None,
        profiles: Vec::new(),
        acp: Some(true),
        acp_note: None,
    };
    let report = crate::doctor::DoctorReport {
        claude: ready(crate::doctor::Tool::Claude),
        codex: ready(crate::doctor::Tool::Codex),
        git: ready(crate::doctor::Tool::Git),
    };
    let codex = CodingAgent::Codex;
    let claude = CodingAgent::Claude;
    assert!(acp_ready(&report, codex, &deps));
    assert!(acp_ready(&report, claude, &deps));
    // A host with no engine is never ready, whatever the agent says.
    let mut hostless = make_deps(&base, &dir.0, Arc::new(FakeWorktrees {
        worktree: dir.0.join("unused"),
        seen: Default::default(),
    }));
    hostless.acp_available = false;
    assert!(!acp_ready(&report, codex, &hostless));
    assert!(!acp_ready(&report, claude, &hostless));
    assert!(acp_gate(&report, claude, &deps).is_none());
    assert!(matches!(
        acp_gate(&report, claude, &hostless),
        Some(DisabledReason::AcpUnavailable { .. })
    ));
    // The mode is no part of the gate (S-3: no plan default, so a
    // launch never enters plan mode from a UI default).
    assert!(!LaunchOptions::defaults_for(&deps.settings, CodingAgent::Claude).plan_mode);
}

/// A stub `claude` that answers `--version` with an ACP-ready version and
/// nothing else — the doctor then reports `acp: Some(true)` without any
/// real CLI on the machine.
#[cfg(unix)]
fn acp_ready_claude_stub(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let stub = dir.join("bin").join("claude-acp-stub");
    fs::create_dir_all(stub.parent().unwrap()).unwrap();
    fs::write(
        &stub,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '9.9.9 (Claude Code stub)'; exit 0; fi\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    // EXP-781: same ETXTBSY fork race as `test_support::acp_ready_stub` —
    // see the note there.
    crate::test_support::wait_until_executable(&stub);
    stub
}

/// EXP-1124: the anchor is also the flag-settings layer that keeps a
/// user `defaultMode: auto` out of plan runs — auto disabled, and plan
/// never taking auto-mode semantics.
#[test]
fn claude_flag_settings_disable_auto_mode() {
    let settings: serde_json::Value =
        serde_json::from_str(CLAUDE_FLAG_SETTINGS).expect("valid json");
    assert_eq!(settings["permissions"]["disableAutoMode"], "disable");
    assert!(settings.get("useAutoModeDuringPlan").is_none(), "EXP-1280: no CLI plan mode");
}

/// EXP-761: claude caps a long cwd's project dir name (~200 chars) and
/// appends a hash; the transcript is found by session id under ANY
/// project dir, and the recomputed full-length name is never consulted.
#[test]
fn locate_claude_transcript_finds_a_hash_suffixed_project_dir() {
    let dir = temp_dir("locate-transcript");
    let projects = dir.0.join("projects");
    let cwd = format!(
        "/private/tmp/{}/daemon-data/actions/5ecb3c42-1f2e-4c7a-9d1b-0a7b6c5d4e3f/wt",
        "x".repeat(160)
    );
    assert!(cwd.len() > 200, "{}", cwd.len());
    let munged: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // What claude actually creates: the first ~200 chars plus `-<hash>`.
    let capped = format!("{}--71h4ur", &munged[..200]);
    let project_dir = projects.join(&capped);
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(project_dir.join("sess-1.jsonl"), "{}\n").unwrap();
    // Noise: a stray file at the root, an empty sibling dir, and a
    // sibling holding a DIFFERENT session.
    fs::write(projects.join("notes.txt"), "").unwrap();
    fs::create_dir_all(projects.join("-other")).unwrap();
    fs::write(projects.join("-other").join("sess-2.jsonl"), "{}\n").unwrap();

    assert_eq!(
        locate_claude_transcript(&projects, "sess-1"),
        Some(project_dir.join("sess-1.jsonl"))
    );
    assert!(!projects.join(&munged).exists(), "the full name is never created");
    assert_eq!(locate_claude_transcript(&projects, "sess-3"), None);
    assert_eq!(locate_claude_transcript(&dir.0.join("missing"), "sess-1"), None);
    let mut deps = make_deps(
        &canned_server(vec![]),
        &dir.0,
        Arc::new(FakeWorktrees {
            worktree: dir.0.join("unused"),
            seen: Default::default(),
        }),
    );
    deps.claude_projects_root = Some(projects);
    assert!(claude_transcript_exists(&deps, Path::new(&cwd), "sess-1"));
    assert!(!claude_transcript_exists(&deps, Path::new(&cwd), "sess-2-missing"));
}

/// EXP-773: the EXP-474 ignore guard belongs to the FILE-writing arm — the
/// agent SHELL. A repo whose committed `.gitignore` re-includes
/// `.exp-mcp.json` still refuses a shell there, but a coding run writes no
/// file at all (the key rides the child env), so it must launch.
#[cfg(unix)]

/// EXP-474: the write-site guard — a repo whose committed `.gitignore`
/// re-includes `.exp-mcp.json` (a `!` pattern outranks
/// `.git/info/exclude`) must refuse the Claude wiring BEFORE the key
/// ever lands on disk.
#[test]
fn wire_agent_mcp_refuses_claude_when_the_repo_reincludes_the_key_file() {
    let dir = temp_dir("mcp-reinclude");
    let repo = dir.0.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    };
    git(&["init", "--quiet", "-b", "main"]);
    fs::write(repo.join(".gitignore"), "!.exp-mcp.json\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "reinclude"]);

    let err = wire_agent_mcp(CodingAgent::Claude, &repo, "http://localhost:1", "expu_x", None, true)
        .unwrap_err();
    assert!(matches!(err, CodingError::Git(_)), "wrong error: {err:?}");
    assert!(!repo.join(crate::mcp_json::MCP_JSON_FILE).exists(), "key landed on disk");
}

/// EXP-746: the ACP arm never writes the key file — the engine passes the
/// MCP server inline and the key rides the child env.
#[test]
fn wire_agent_mcp_on_the_acp_arm_keeps_the_claude_key_off_disk() {
    let dir = temp_dir("mcp-acp-inline");
    let cwd = dir.0.join("wt");
    fs::create_dir_all(&cwd).unwrap();
    let mcp = wire_agent_mcp(
        CodingAgent::Claude,
        &cwd,
        "http://localhost:1/",
        "expu_x",
        Some("sid-1"),
        false,
    )
    .unwrap();
    assert!(
        matches!(&mcp, AgentMcp::ClaudeInline { url, session_id }
            if url == "http://localhost:1/api/mcp" && session_id.as_deref() == Some("sid-1")),
        "wrong wiring: {mcp:?}"
    );
    assert!(!cwd.join(crate::mcp_json::MCP_JSON_FILE).exists(), "key landed on disk");
}

#[test]
fn apply_mcp_env_gives_claude_the_token_only_on_the_acp_arm() {
    let base = SpawnSpec::new("claude");
    let shell = apply_mcp_env(base.clone(), CodingAgent::Claude, "expu_k", Some("s"), true);
    assert!(!shell.env.iter().any(|(k, _)| k == MCP_TOKEN_ENV), "the agent shell keeps the key in the file");
    let acp = apply_mcp_env(base, CodingAgent::Claude, "expu_k", Some("s"), false);
    assert!(acp.env.iter().any(|(k, v)| k == MCP_TOKEN_ENV && v == "expu_k"));
    assert!(acp.env.iter().any(|(k, v)| k == MCP_SESSION_ID_ENV && v == "s"));
}

/// EXP-981: a claude subagent pick exports `CLAUDE_CODE_SUBAGENT_MODEL`
/// with the SAME value `--model` would take; a blank pick (the CLI's own
/// default) and every non-claude agent export nothing at all.
#[test]
fn apply_subagent_model_env_sets_the_claude_var_only_when_picked() {
    let base = SpawnSpec::new("agent").env("KEEP", "1");
    let picked = apply_subagent_model_env(base.clone(), CodingAgent::Claude, "haiku");
    assert_eq!(picked.env.len(), 2, "{:?}", picked.env);
    assert_eq!(
        picked.env[1],
        ("CLAUDE_CODE_SUBAGENT_MODEL".to_string(), "haiku".to_string())
    );
    // The value is the `--model` flag's, so the two can never drift.
    let flag = crate::argv::shell_args(
        &LaunchOptions {
            model: "haiku".to_string(),
            ..LaunchOptions::defaults_for(&Settings::default(), CodingAgent::Claude)
        },
        &crate::argv::AgentMcp::ClaudeFile,
        crate::skill::RUN_SKILL,
        Path::new("/data/shell-prompts/prompt.md"),
    );
    let model_at = flag.iter().position(|arg| arg == "--model").expect("--model");
    assert_eq!(flag[model_at + 1], picked.env[1].1);

    // Blank = the CLI's own default: nothing exported.
    for blank in ["", "   "] {
        let spawn = apply_subagent_model_env(base.clone(), CodingAgent::Claude, blank);
        assert_eq!(spawn.env, base.env, "{blank:?}");
    }
    // Codex has no subagent model to pin.
    let codex = apply_subagent_model_env(base.clone(), CodingAgent::Codex, "haiku");
    assert_eq!(codex.env, base.env);
}

/// Fable is always 5.2 and Opus 5.6: a claude spawn pins the CLI's `fable`
/// and `opus` aliases (so a typed `/model opus` lands on 5.6), a Fable pick
/// reaches `--model` and the subagent env as the 5.2 id, an Opus (or retired
/// Sonnet) pick as the 5.6 id, and the default stays Opus.
#[test]
fn fable_is_always_5_2_and_the_default_stays_opus() {
    let base = SpawnSpec::new("agent");
    assert_eq!(
        apply_fable_model_env(base.clone(), CodingAgent::Claude).env,
        vec![
            ("ANTHROPIC_DEFAULT_FABLE_MODEL".to_string(), "claude-fable-5-2".to_string()),
            ("ANTHROPIC_DEFAULT_OPUS_MODEL".to_string(), "claude-opus-5-6".to_string()),
        ]
    );
    assert!(apply_fable_model_env(base.clone(), CodingAgent::Codex).env.is_empty());

    let defaults = LaunchOptions::defaults_for(&Settings::default(), CodingAgent::Claude);
    assert_eq!(defaults.model, "opus");
    let model_flag = |model: &str| {
        let args = crate::argv::shell_args(
            &LaunchOptions { model: model.to_string(), ..defaults.clone() },
            &crate::argv::AgentMcp::ClaudeFile,
            crate::skill::RUN_SKILL,
            Path::new("/data/shell-prompts/prompt.md"),
        );
        let at = args.iter().position(|arg| arg == "--model").expect("--model");
        args[at + 1].clone()
    };
    assert_eq!(model_flag("fable"), "claude-fable-5-2");
    assert_eq!(model_flag("claude-fable-5-1"), "claude-fable-5-2");
    assert_eq!(model_flag("opus"), "claude-opus-5-6");
    assert_eq!(model_flag("claude-opus-5-5"), "claude-opus-5-6");
    assert_eq!(model_flag("sonnet"), "claude-opus-5-6");
    assert_eq!(model_flag("haiku"), "haiku");
    let fable_subagents = apply_subagent_model_env(base, CodingAgent::Claude, "fable");
    assert_eq!(fable_subagents.env[0].1, "claude-fable-5-2");
}

/// EXP-792 (EXP-747 B2): a profile pick sets the agent's config-dir
/// variable and NOTHING else; `None`/`system` and an unknown id set
/// nothing.
#[test]
fn apply_account_env_sets_only_the_config_dir_var() {
    let data_dir = std::env::temp_dir().join(format!(
        "exp-account-env-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&data_dir).unwrap();
    let work = crate::agent_profiles::create(&data_dir, CodingAgent::Claude).unwrap();
    let codex_work = crate::agent_profiles::create(&data_dir, CodingAgent::Codex).unwrap();
    let base = SpawnSpec::new("agent").env("KEEP", "1");
    let claude = CodingAgent::Claude;

    let picked = apply_account_env(base.clone(), claude, &data_dir, Some(&work.id));
    assert_eq!(picked.env.len(), 2, "{:?}", picked.env);
    assert_eq!(
        picked.env[1],
        (
            "CLAUDE_CONFIG_DIR".to_string(),
            data_dir.join("agents").join("claude").join(&work.id).to_string_lossy().into_owned()
        )
    );
    let codex = apply_account_env(base.clone(), CodingAgent::Codex, &data_dir, Some(&codex_work.id));
    assert_eq!(codex.env[1].0, "CODEX_HOME");

    for none in [None, Some("system"), Some(""), Some("deadbeef")] {
        let spawn = apply_account_env(base.clone(), claude, &data_dir, none);
        assert_eq!(spawn.env, base.env, "{none:?}");
    }
    let _ = std::fs::remove_dir_all(&data_dir);
}

/// FEED-25: a claude child carries a finite per-call MCP timeout on BOTH
/// arms — the agent shell and the ACP session (the CLI's own default is
/// 27 hours); codex has its own bounds and never sees the
/// variable.
#[test]
fn apply_mcp_env_bounds_claude_mcp_calls_on_both_arms() {
    let timeout = |spawn: &SpawnSpec| {
        spawn
            .env
            .iter()
            .find(|(k, _)| k == CLAUDE_MCP_TOOL_TIMEOUT_ENV)
            .map(|(_, v)| v.clone())
    };
    let base = SpawnSpec::new("agent");
    for shell in [true, false] {
        let claude = apply_mcp_env(base.clone(), CodingAgent::Claude, "expu_k", Some("s"), shell);
        // The host's own value wins when set; the test process may carry
        // one, so only the shape is pinned here — the pure helper below
        // pins the fill-the-gap rule.
        if std::env::var_os(CLAUDE_MCP_TOOL_TIMEOUT_ENV).is_none_or(|v| v.is_empty()) {
            assert_eq!(timeout(&claude), Some(CLAUDE_MCP_TOOL_TIMEOUT_MS.to_string()), "shell={shell}");
        }
        let codex = apply_mcp_env(base.clone(), CodingAgent::Codex, "expu_k", Some("s"), shell);
        assert_eq!(timeout(&codex), None, "shell={shell}");
    }
}

#[test]
fn the_claude_mcp_timeout_only_fills_the_gap() {
    let base = SpawnSpec::new("claude");
    let filled = with_claude_mcp_timeout(base.clone(), None);
    assert_eq!(
        filled.env,
        vec![(CLAUDE_MCP_TOOL_TIMEOUT_ENV.to_string(), "120000".to_string())]
    );
    // An empty inherited value is no value.
    let empty = with_claude_mcp_timeout(base.clone(), Some(std::ffi::OsString::new()));
    assert_eq!(empty.env, filled.env);
    // A tuned host keeps its own number: nothing is pushed, so the child
    // inherits the parent's variable untouched.
    let tuned = with_claude_mcp_timeout(base, Some(std::ffi::OsString::from("30000")));
    assert!(tuned.env.is_empty(), "{:?}", tuned.env);
}

/// #EXP-2596: the FEED-25 bound cut every code-mode exec at ~120 s although
/// its timeout_ms reaches 30 min. With code mode wired, the filled bound
/// covers the longest exec; without it, it stays FEED-25's; a host's own
/// value is never touched (the server caps execs under it instead).
#[test]
fn code_mode_lifts_the_claude_tool_timeout_past_the_longest_exec() {
    assert!(
        std::time::Duration::from_millis(CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS) >= codemode::EXEC_MAX_TIMEOUT + std::time::Duration::from_secs(30),
        "the client must outlive the longest exec"
    );
    let timeout = |spawn: &SpawnSpec| {
        spawn.env.iter().find(|(k, _)| k == CLAUDE_MCP_TOOL_TIMEOUT_ENV).map(|(_, v)| v.clone())
    };
    let mut wired = ResolvedMcp::default();
    let grant = codemode::Grant { url: "http://127.0.0.1:1/mcp".into(), token: "t".into() };
    crate::mcp_servers::attach_codemode(&mut wired, &grant);
    let filled = with_claude_mcp_timeout(SpawnSpec::new("claude"), None);
    let lifted = with_codemode_tool_timeout(filled.clone(), CodingAgent::Claude, &wired);
    assert_eq!(timeout(&lifted), Some(CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS.to_string()));
    assert_eq!(lifted.env.len(), 1, "replaced, not doubled: {:?}", lifted.env);
    let plain = with_codemode_tool_timeout(filled.clone(), CodingAgent::Claude, &ResolvedMcp::default());
    assert_eq!(timeout(&plain), Some(CLAUDE_MCP_TOOL_TIMEOUT_MS.to_string()));
    let tuned = SpawnSpec::new("claude").env(CLAUDE_MCP_TOOL_TIMEOUT_ENV, "30000");
    assert_eq!(timeout(&with_codemode_tool_timeout(tuned, CodingAgent::Claude, &wired)), Some("30000".to_string()));
    let codex = with_codemode_tool_timeout(SpawnSpec::new("codex"), CodingAgent::Codex, &wired);
    assert_eq!(timeout(&codex), None);

    // What the code-mode server is told to cap execs under.
    let ms = |ms: u64| Some(std::time::Duration::from_millis(ms));
    assert_eq!(codemode_client_timeout(CodingAgent::Claude, None), ms(CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS));
    assert_eq!(codemode_client_timeout(CodingAgent::Claude, Some("".into())), ms(CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS));
    assert_eq!(codemode_client_timeout(CodingAgent::Claude, Some("30000".into())), ms(30_000));
    assert_eq!(codemode_client_timeout(CodingAgent::Claude, Some("soon".into())), None);
    assert_eq!(codemode_client_timeout(CodingAgent::Codex, None), ms(eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS * 1000));
}

/// The repo-less action-scratch flow keeps working: no governing work
/// tree means nothing can stage the file, so the guard passes and the
/// config is written.
#[test]
fn wire_agent_mcp_writes_the_key_file_in_a_repo_less_scratch_dir() {
    let dir = temp_dir("mcp-scratch");
    let wired = wire_agent_mcp(CodingAgent::Claude, &dir.0, "http://localhost:1", "expu_x", None, true)
        .unwrap();
    assert_eq!(wired, AgentMcp::ClaudeFile);
    assert!(dir.0.join(crate::mcp_json::MCP_JSON_FILE).exists());
}

// ---- EXP-1292: the branch, the label, the layered options ----

#[test]
fn the_branch_rule_is_the_rows_then_one_issue_then_the_session_id() {
    let mut fresh = row(SESSION_ID, Some("repo-1"));
    let one = ["EXP-42".to_string()];
    assert_eq!(session_branch(&fresh, &one, "exp/", None), "exp/EXP-42");
    // Several issues (or none): the session's own, lowercased so the
    // server's identifier parse can never link it.
    let two = ["EXP-42".to_string(), "EXP-43".to_string()];
    assert_eq!(session_branch(&fresh, &two, "exp/", None), "exp/session-5ecb3c42");
    assert_eq!(session_branch(&fresh, &[], "exp/", None), "exp/session-5ecb3c42");
    assert!(SESSION_BRANCH_PREFIX.starts_with("exp/"));
    // A row that already runs on a branch keeps it (a reclaimed row).
    fresh.branch = Some("exp/EXP-7".to_string());
    assert_eq!(session_branch(&fresh, &two, "exp/", None), "exp/EXP-7");
    fresh.branch = Some("  ".to_string());
    assert_eq!(session_branch(&fresh, &[], "exp/", None), "exp/session-5ecb3c42");
    // EXP-1292: a child of a CODING parent is handed its ROOT's issue,
    // whose branch the parent runs on: the child takes its own.
    let mut child = row(SESSION_ID, Some("repo-1"));
    child.parent_id = Some("parent-1".to_string());
    assert_eq!(
        session_branch(&child, &one, "exp/", Some("exp/EXP-42")),
        "exp/session-5ecb3c42"
    );
    // A child whose brief names no parent branch takes the issue branch.
    assert_eq!(session_branch(&child, &one, "exp/", None), "exp/EXP-42");
    assert_eq!(session_branch(&child, &one, "exp/", Some("  ")), "exp/EXP-42");
    assert_eq!(session_branch(&child, &two, "exp/", None), "exp/session-5ecb3c42");
    // NEW-1: every root owns its issue work.
    assert!(owns_issue_work(&row(SESSION_ID, Some("repo-1")), None));
    assert!(owns_issue_work(&row(SESSION_ID, None), None));
    assert!(owns_issue_work(&child, None) && !owns_issue_work(&child, Some("exp/x")));
}

/// Who reads the agents part of the playbook: exactly an agent's
/// conversation session (the persistent kind).
#[test]
fn only_agent_conversations_read_the_agents_playbook() {
    let chat = row("t-1", None);
    assert!(!dispatches(&chat));
    let mut agent = row("a-1", None);
    agent.agent_id = Some("ag-1".to_string());
    assert!(dispatches(&agent));
    let mut child = row("c-1", None);
    child.parent_id = Some("t-1".to_string());
    assert!(!dispatches(&child));
}

/// NEW-1: a root's own pickers decide its options; every launch carries
/// an explicit model.
#[test]
fn a_roots_pickers_decide_the_options() {
    let dir = temp_dir("dispatch-options");
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    let mut root = row("d-1", None);
    root.model = Some("opus".to_string());
    root.effort = Some("max".to_string());
    let host = base_options();
    let plain = session_launch_options(&root, &host, &deps.settings);
    assert_eq!(plain.model, "opus");
    assert_eq!(plain.effort, "max");
    // #EXP-1734: subagents run on the session's model unless the row
    // names its own subagent model.
    assert_eq!(plain.subagent_model, "opus");
    assert_eq!(plain.subagent_model_or_model(), "opus");
    let mut pinned = root.clone();
    pinned.subagent_model = Some("haiku".to_string());
    assert_eq!(session_launch_options(&pinned, &host, &deps.settings).subagent_model, "haiku");
    // A blank model anywhere still launches explicit.
    let mut blank_host = base_options();
    blank_host.model = String::new();
    let mut plain = row("p-1", None);
    plain.model = None;
    assert_eq!(session_launch_options(&plain, &blank_host, &deps.settings).model, "opus");
    plain.cli = Some("codex".to_string());
    deps.settings.codex_model = String::new();
    assert_eq!(session_launch_options(&plain, &blank_host, &deps.settings).model, "gpt-6.3-astra");
}

/// EXP-1341: the label = THE session title over what the launch knows
/// (title, the brief-titled issues, the request's first line), never a generic `Session`.
#[test]
fn the_label_is_the_session_title() {
    let brief = "## Request\n\n![shot](/api/attachments/x)\nSpeed it up\n\n## Issues\n\n- EXP-42 Cold start is slow\n- EXP-43 Lag";
    let mut chat = row("s-1", None);
    assert_eq!(session_label(&chat, &["EXP-42".to_string()], brief), "Code review");
    chat.title = None;
    assert_eq!(
        session_label(&chat, &["EXP-42".to_string()], brief),
        "#EXP-42 Cold start is slow"
    );
    assert_eq!(
        session_label(
            &chat,
            &["EXP-42".to_string(), "EXP-43".to_string(), "EXP-44".to_string()],
            brief
        ),
        "#EXP-42 Cold start is slow + 2"
    );
    // An issue the brief does not title reads by its identifier alone.
    assert_eq!(session_label(&chat, &["EXP-9".to_string(), "EXP-42".to_string()], ""), "#EXP-9 + 1");
    assert_eq!(session_label(&chat, &[], brief), "Speed it up");
    assert_eq!(session_label(&chat, &[], "## Issues\n\n- not-an-id"), "Untitled");
    let mut agent = row("a-1", None);
    agent.agent_id = Some("ag-1".to_string());
    agent.title = Some("Inbox watcher".to_string());
    assert_eq!(session_label(&agent, &[], ""), "Inbox watcher");
}

/// #EXP-1899: the device's switch is the gate. Switch off + a session
/// whose row says on = no grant and no computer entry; an opted-out
/// session gets none with the switch on either. (Neither reaches the
/// screen: the gate answers before a grant is asked.)
#[test]
fn a_switch_that_is_off_gives_no_grant_whatever_the_session_says() {
    let dir = temp_dir("computer-use-gate");
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    let mut on = row("s-1", None);
    on.computer_use = true;
    deps.settings.computer_use = false;
    let options = session_launch_options(&on, &base_options(), &deps.settings);
    assert_eq!(options.computer_use, Some(true));
    let mut mcp = ResolvedMcp::default();
    use crate::computer_place::Placed;
    assert_eq!(attach_computer_use(&deps, &options, &mut mcp, "s-1", "EXP-1", false), Placed::None(None));
    assert_eq!(mcp, ResolvedMcp::default());

    deps.settings.computer_use = true;
    let opted_out = session_launch_options(&row("s-2", None), &base_options(), &deps.settings);
    assert_eq!(opted_out.computer_use, Some(false));
    assert_eq!(attach_computer_use(&deps, &opted_out, &mut mcp, "s-2", "EXP-2", false), Placed::None(None));
    assert_eq!(mcp, ResolvedMcp::default());
}

/// #EXP-1514: the machine a launch asks about computer use, as a test
/// sets it: the desktop's offer, whether the person's screen can be
/// driven, the spaces this host keeps; what the launch did, in order.
struct FakeMachine {
    offer: crate::computer_place::Offer,
    screen: Result<(), String>,
    kept: std::cell::RefCell<Vec<String>>,
    did: std::cell::RefCell<Vec<String>>,
    /// Each space grant's `had_space`.
    had: std::cell::RefCell<Vec<bool>>,
}

impl FakeMachine {
    fn new(offer: crate::computer_place::Offer, screen: Result<(), &str>, kept: &[&str]) -> Rc<FakeMachine> {
        Rc::new(FakeMachine {
            offer,
            screen: screen.map_err(str::to_string),
            kept: std::cell::RefCell::new(kept.iter().map(|s| s.to_string()).collect()),
            did: Default::default(),
            had: Default::default(),
        })
    }

    fn did(&self) -> Vec<String> {
        self.did.borrow().clone()
    }

    fn grant_for(&self, what: &str, session_id: &str) -> Result<epilot::Grant, String> {
        self.did.borrow_mut().push(format!("{what} {session_id}"));
        Ok(epilot::Grant { url: "http://127.0.0.1:9/mcp".to_string(), token: format!("{what}-token") })
    }
}

impl crate::computer_place::Machine for FakeMachine {
    fn space_offer(&self) -> crate::computer_place::Offer {
        self.did.borrow_mut().push("offer".to_string());
        self.offer
    }

    fn screen(&self) -> Result<(), String> {
        self.screen.clone()
    }

    fn kept(&self, session_id: &str) -> bool {
        self.kept.borrow().iter().any(|kept| kept == session_id)
    }

    fn close_space(&self, session_id: &str) {
        self.kept.borrow_mut().retain(|kept| kept != session_id);
        self.did.borrow_mut().push(format!("close {session_id}"));
    }

    fn grant(&self, session_id: &str, _label: &str) -> Result<epilot::Grant, String> {
        self.grant_for("grant", session_id)
    }

    fn grant_space(&self, session_id: &str, _label: &str, had_space: bool) -> Result<epilot::Grant, String> {
        self.had.borrow_mut().push(had_space);
        self.grant_for("grant_space", session_id)
    }
}

/// #EXP-1514: the run record names the host keeping the session's space
/// (this one after a space run's launch, nobody after any other launch)
/// and says whether the session had one, which its next space grant
/// hears (a first call that then finds none says new and empty).
#[test]
fn the_run_record_names_the_space_host_and_keeps_had_space() {
    use crate::computer_place::Offer;
    let dir = temp_dir("computer-record");
    let session = "cu-record";
    let deps_for = |pick: Option<&str>| {
        let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
        let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
        deps.settings.computer_use = true;
        deps.settings.computer_use_display_id = pick.map(str::to_string);
        deps.device_id = Some("dev-here".to_string());
        deps
    };
    let mut req = session_request(row(session, None), &[]);
    req.session.computer_use = true;
    let machine = FakeMachine::new(Offer::Offered, Ok(()), &[]);
    crate::computer_place::with_machine(machine.clone(), || ready(launch(req, &deps_for(None))));
    let record = crate::run_registry::get(&dir.0, session).expect("record");
    assert_eq!((record.space_host(), record.had_space()), (Some("dev-here"), false));
    assert_eq!(*machine.had.borrow(), [false]);
    assert_eq!(crate::run_registry::space_sessions(&dir.0, "dev-here"), [session]);

    // Its first space was made (ePilot's observer); the next launch says so.
    crate::run_registry::note_space_made(&dir.0, session);
    let resume = |pick: Option<&str>, machine: Rc<FakeMachine>| {
        let mut req = resume_request(crate::run_registry::get(&dir.0, session).unwrap());
        req.session.computer_use = true;
        crate::computer_place::with_machine(machine, || ready(launch(req, &deps_for(pick))));
        crate::run_registry::get(&dir.0, session).unwrap()
    };
    let machine = FakeMachine::new(Offer::Offered, Ok(()), &[session]);
    let record = resume(None, machine.clone());
    assert_eq!(*machine.had.borrow(), [true]);
    assert_eq!((record.space_host(), record.had_space()), (Some("dev-here"), true));

    // A display is picked: a person run; no host keeps a space for it.
    let machine = FakeMachine::new(Offer::Offered, Ok(()), &[session]);
    let record = resume(Some("output:DP-1"), machine.clone());
    assert_eq!(machine.did(), [format!("close {session}"), format!("grant {session}")]);
    assert_eq!((record.space_host(), record.had_space()), (None, true));
    assert!(crate::run_registry::space_sessions(&dir.0, "dev-here").is_empty());
}

/// #EXP-1514 (the state table's rows 2 to 5): where a launch's computer
/// use happens is asked at the first start AND at every resume: a space
/// (the space section; a desktop that did not answer too), the person's
/// screen (today's section; a session that had a space has it closed
/// FIRST), nothing for `Agent space only` without a space (no tools, no
/// words), nothing with ONE line saying why when nothing can be driven.
#[test]
fn the_place_is_asked_at_the_first_start_and_at_every_resume() {
    use crate::computer_place::Offer;
    let space_words = "You have an agent space on this device";
    let person_words = "own screen, pointer and keyboard, in the foreground";
    struct Row {
        name: &'static str,
        pick: Option<&'static str>,
        offer: Offer,
        screen: Result<(), &'static str>,
        kept: bool,
        did: &'static [&'static str],
        section: Option<&'static str>,
        line: Option<&'static str>,
    }
    let rows = [
        Row { name: "2: Auto, a space offered", pick: None, offer: Offer::Offered, screen: Ok(()), kept: false, did: &["offer", "grant_space"], section: Some(space_words), line: None },
        Row { name: "2: Auto, the desktop did not answer", pick: None, offer: Offer::Unknown, screen: Ok(()), kept: true, did: &["offer", "grant_space"], section: Some(space_words), line: None },
        Row { name: "2: Agent space only, offered", pick: Some("space"), offer: Offer::Offered, screen: Err("unasked"), kept: false, did: &["offer", "grant_space"], section: Some(space_words), line: None },
        Row { name: "3: a display is picked, the session had a space", pick: Some("output:DP-1"), offer: Offer::Offered, screen: Ok(()), kept: true, did: &["close", "grant"], section: Some(person_words), line: None },
        Row { name: "3: Auto, no space offered", pick: None, offer: Offer::No, screen: Ok(()), kept: true, did: &["offer", "close", "grant"], section: Some(person_words), line: None },
        Row { name: "4: Agent space only, none offered", pick: Some("space"), offer: Offer::No, screen: Ok(()), kept: true, did: &["offer", "close"], section: None, line: None },
        Row { name: "5: Auto, no space and no screen", pick: None, offer: Offer::No, screen: Err("No display session (DISPLAY is not set)."), kept: false, did: &["offer"], section: None, line: Some("no computer tools: No display session (DISPLAY is not set).") },
        Row { name: "5: a display is picked, no screen", pick: Some("output:DP-1"), offer: Offer::Offered, screen: Err("No display session (DISPLAY is not set)."), kept: false, did: &[], section: None, line: Some("No display session (DISPLAY is not set). If the task needs the screen, say so.") },
    ];
    let dir = temp_dir("computer-place");
    for (n, case) in rows.iter().enumerate() {
        for resume in [false, true] {
            let name = format!("{} ({})", case.name, if resume { "resume" } else { "first start" });
            let session = format!("cu-{n}-{resume}");
            let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
            let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
            deps.settings.computer_use = true;
            deps.settings.computer_use_display_id = case.pick.map(str::to_string);
            let mut req = if resume {
                resume_request(resume_record(&dir.0, &session))
            } else {
                session_request(row(&session, None), &[])
            };
            req.session.computer_use = true;
            let kept: &[&str] = if case.kept { &[session.as_str()] } else { &[] };
            let machine = FakeMachine::new(case.offer, case.screen, kept);
            let prepared = crate::computer_place::with_machine(machine.clone(), || ready(launch(req, &deps)));
            let expected: Vec<String> = case
                .did
                .iter()
                .map(|what| if *what == "offer" { what.to_string() } else { format!("{what} {session}") })
                .collect();
            assert_eq!(machine.did(), expected, "{name}");
            let computer = prepared.acp.servers.iter().any(|server| server.name == epilot::SERVER_NAME);
            assert_eq!(computer, case.section.is_some(), "{name}: the computer server");
            let append = &prepared.acp.system_append;
            assert_eq!(append.contains(space_words), case.section == Some(space_words), "{name}: {append}");
            assert_eq!(append.contains(person_words), case.section == Some(person_words), "{name}");
            assert_eq!(append.contains(crate::skill::COMPUTER_USE_UNAVAILABLE_LEAD), case.line.is_some(), "{name}");
            if let Some(line) = case.line {
                assert!(append.contains(line), "{name}: {append}");
                assert_eq!(append.matches(crate::skill::COMPUTER_USE_UNAVAILABLE_LEAD).count(), 1);
            }
            // The launch's context layout counts all of it as the launcher's.
            assert_eq!(prepared.acp.context_layers.team_bytes, None, "{name}");
        }
    }
}

/// #EXP-1514 (L1): a space grant that fails launches without computer
/// use: never the person's screen instead.
#[test]
fn a_failed_space_grant_is_never_the_screen() {
    struct Refusing;
    impl crate::computer_place::Machine for Refusing {
        fn space_offer(&self) -> crate::computer_place::Offer {
            crate::computer_place::Offer::Unknown
        }
        fn screen(&self) -> Result<(), String> {
            Ok(())
        }
        fn kept(&self, _: &str) -> bool {
            false
        }
        fn close_space(&self, _: &str) {}
        fn grant(&self, _: &str, _: &str) -> Result<epilot::Grant, String> {
            panic!("never the person's seat")
        }
        fn grant_space(&self, _: &str, _: &str, _: bool) -> Result<epilot::Grant, String> {
            Err("no free port".to_string())
        }
    }
    let dir = temp_dir("computer-space-refused");
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    deps.settings.computer_use = true;
    let mut on = row("s-refused", None);
    on.computer_use = true;
    let options = session_launch_options(&on, &base_options(), &deps.settings);
    let mut mcp = ResolvedMcp::default();
    let placed = crate::computer_place::with_machine(Rc::new(Refusing), || attach_computer_use(&deps, &options, &mut mcp, "s-refused", "EXP-1", false));
    // #FEED-313: the run is told why, and its end says it when it says nothing.
    assert_eq!(placed, crate::computer_place::Placed::None(Some("no free port".to_string())));
    assert_eq!(epilot::cannot_run("s-refused").as_deref(), Some("no free port"));
    assert_eq!(mcp, ResolvedMcp::default());
}

/// #EXP-1919: a launch never puts its settings snapshot's Work screen
/// back over the pick the hosts keep current: the person may have
/// changed it while the launch prepared.
#[test]
fn a_launch_leaves_the_work_screen_pick_alone() {
    let dir = temp_dir("computer-use-pick");
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    deps.settings.computer_use = true;
    deps.settings.computer_use_display_id = Some("display-1".to_string());
    let mut on = row("s-pick", None);
    on.computer_use = true;
    let options = session_launch_options(&on, &base_options(), &deps.settings);
    // Saved while the launch prepared (the hosts' `set_work_display`).
    epilot::set_work_display(Some("display-2".to_string()));
    let mut mcp = ResolvedMcp::default();
    attach_computer_use(&deps, &options, &mut mcp, "s-pick", "EXP-1", false);
    epilot::revoke("s-pick");
    assert_eq!(epilot::work_display().as_deref(), Some("display-2"));
}

/// The row's pickers win over the host's defaults, normalized against the
/// agent's closed sets and masked by its capabilities.
#[test]
fn the_rows_pickers_layer_over_the_host_defaults() {
    let dir = temp_dir("options-layering");
    let deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    let mut picked = row("s-1", None);
    picked.effort = Some("HIGH".to_string());
    picked.computer_use = true;
    picked.account = Some(" 0a1b2c3d ".to_string());
    let options = session_launch_options(&picked, &base_options(), &deps.settings);
    assert_eq!(options.agent, CodingAgent::Claude);
    assert_eq!(options.model, "fable");
    assert_eq!(options.effort, "high");
    assert!(options.plan_mode);
    assert_eq!(options.computer_use, Some(true));
    assert_eq!(options.account.as_deref(), Some("0a1b2c3d"));

    // A model outside the set keeps the default; blank pickers keep the
    // host's; no account on the row keeps the host's.
    let mut sparse = row("s-2", None);
    sparse.model = Some("not-a-model".to_string());
    sparse.plan_mode = false;
    let mut host = base_options();
    host.effort = "low".to_string();
    host.account = Some("host-profile".to_string());
    let options = session_launch_options(&sparse, &host, &deps.settings);
    assert_eq!(options.model, "fable");
    assert_eq!(options.effort, "low");
    assert!(!options.plan_mode);
    assert_eq!(options.computer_use, Some(false));
    assert_eq!(options.account.as_deref(), Some("host-profile"));

    // Another agent starts from ITS defaults (EXP-1280: plan mode is
    // every agent's, the row's pick).
    let mut codex = row("s-3", None);
    codex.cli = Some("codex".to_string());
    codex.model = Some("gpt-6-luna".to_string());
    let options = session_launch_options(&codex, &base_options(), &deps.settings);
    assert_eq!(options.agent, CodingAgent::Codex);
    assert_eq!(options.model, "gpt-6-luna");
    assert_eq!(options.plan_mode, codex.plan_mode);
}

/// #FEED-342: a row naming no agent runs claude, its claude login and
/// model kept, also on a machine whose default (last used) agent is
/// codex: never the machine's default agent.
#[test]
fn a_row_without_an_agent_runs_claude_on_a_codex_default_machine() {
    let dir = temp_dir("null-cli-claude");
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    deps.settings.default_agent = CodingAgent::Codex;
    let host = LaunchOptions::defaults_for(&deps.settings, CodingAgent::Codex);
    let mut root = row("n-1", None);
    root.cli = None;
    root.model = Some("opus".to_string());
    root.account = Some("4aa18f80".to_string());
    let options = session_launch_options(&root, &host, &deps.settings);
    assert_eq!(options.agent, CodingAgent::Claude);
    assert_eq!(options.model, "opus");
    assert_eq!(options.account.as_deref(), Some("4aa18f80"));
}

// ---- the fresh session happy path ----

/// An ordinary session opens the files of another chat it may read, a
/// sandboxed one those of its own alone.
#[test]
fn a_sandboxed_session_opens_its_own_chats_files_alone() {
    let _serial = crate::sealing::test_support::serial();
    let dir = temp_dir("session-files");
    let deps = make_deps("http://127.0.0.1:9", &dir.0, fake_worktrees(&dir.0));
    let row = row("sess-files", None);
    for (sandboxed, elsewhere) in [(false, true), (true, false)] {
        let transform = session_transform(&deps, &row, sandboxed);
        assert!(transform.opens_files(row.root_id_or_self()));
        assert_eq!(transform.opens_files("another-root"), elsewhere);
    }
}

/// What the agent of a session, started or resumed, reads of a message with a
/// file in ANOTHER chat: asked through the gateway its launch wired.
#[cfg(unix)]
fn reads_another_chat(name: &str, resumed: bool) -> String {
    const OTHER: &str = "11111111-1111-4111-8111-111111111111";
    let fake = crate::sealing::test_support::install_fake();
    let key = crate::sealing::generate_tree_key();
    fake.keyring.insert_secret(OTHER, 1, key.secret);
    let dir = temp_dir(name);
    let (plain, sealed) = (dir.0.join("plain"), dir.0.join("sealed"));
    fs::write(&plain, b"text").unwrap();
    let file = enet_core::sealed_message::SealedFile {
        object: enet_core::sealed_message::SealedObject {
            attachment_id: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            entry: enet_core::sealed_file::seal_file(&plain, &sealed).unwrap(),
        },
        name: "a.txt".into(),
        content_type: "text/plain".into(),
        width: None,
        height: None,
        duration_ms: None,
        poster: None,
    };
    let body = enet_core::sealed_message::seal_message(&key.public, 1, OTHER, "user_1", "Look", &[file]).unwrap();
    let tree = serde_json::json!({ "root": { "id": OTHER }, "children": [], "messages": [{
        "id": "m", "sessionId": OTHER, "rootId": OTHER, "authorKind": "user", "authorId": "user_1", "authorSessionId": null,
        "attachmentIds": ["aaaaaaaa-0000-4000-8000-000000000001"], "body": body,
    }] });
    let answer = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": tree.to_string() }] } });
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()), (200, answer.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let req = if resumed { resume_request(resume_record(&dir.0, name)) } else { session_request(row(name, None), &[]) };
    GATEWAY_IN_TEST.with(|on| on.set(true));
    let prepared = ready(launch(req, &deps));
    GATEWAY_IN_TEST.with(|on| on.set(false));
    let AgentMcp::ClaudeInline { url, .. } = &prepared.acp.mcp else { panic!("{:?}", prepared.acp.mcp) };
    let token = prepared.spawn.env.iter().find(|(k, _)| k == MCP_TOKEN_ENV).map(|(_, v)| v.clone()).unwrap();
    let call = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": crate::mcp_gateway::SESSIONS_TOOL, "arguments": { "op": "get", "id": OTHER } } });
    let got = reqwest::blocking::Client::builder().no_proxy().build().unwrap().post(url).bearer_auth(token)
        .header("Content-Type", "application/json").header("Accept", "application/json, text/event-stream")
        .body(call.to_string()).send().unwrap().text().unwrap();
    codemode::revoke(name);
    crate::sealing::uninstall();
    got
}

/// A process that is a member space's daemon stays one: the test below runs
/// this in a process of its own.
#[cfg(unix)]
#[test]
#[ignore = "a helper process of the member space's test"]
fn member_space_process() {
    if std::env::var_os("EXP_TEST_MEMBER_SPACE").is_none() {
        return;
    }
    let _serial = crate::sealing::test_support::serial();
    let (file, refused) = ("/api/attachments/aaaaaaaa", enet_core::sealed_message::FILES_REFUSED_TEXT);
    for resumed in [false, true] {
        let got = reads_another_chat(&format!("own-{resumed}"), resumed);
        assert!(got.contains(file) && !got.contains(refused), "on the person's own computer, resumed {resumed}: {got}");
    }
    api::member_spaces::enter();
    for resumed in [false, true] {
        let got = reads_another_chat(&format!("space-{resumed}"), resumed);
        assert!(got.contains("Look") && got.contains(refused) && !got.contains(file), "in a member space, resumed {resumed}: {got}");
    }
}

/// A session started or resumed for a member on a shared computer opens the
/// files of its own chat alone; the same person's on their own computer also
/// those of the other chats it reads.
#[cfg(unix)]
#[test]
fn a_member_spaces_sessions_open_their_own_chats_files_alone() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "launcher::tests::member_space_process", "--ignored", "--nocapture"])
        .env("EXP_TEST_MEMBER_SPACE", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

/// EXP-1292: one claimed row with one issue — the brief is the seed
/// prompt verbatim, the worktree sits on `exp/<IDENTIFIER>`, the branch
/// is reported once the worktree exists, and no row is created.
#[cfg(unix)]
#[test]
fn a_sealing_process_routes_the_sessions_mcp_through_the_gateway() {
    let _serial = crate::sealing::test_support::serial();
    let dir = temp_dir("session-gateway");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let (base, _captured) = canned_server_recording(repo_calls());
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    crate::sealing::test_support::install_fake();
    GATEWAY_IN_TEST.with(|on| on.set(true));
    let prepared = ready(launch(session_request(row("sess-gw", Some("repo-happy")), &["EXP-42"]), &deps));
    GATEWAY_IN_TEST.with(|on| on.set(false));
    crate::sealing::uninstall();
    let AgentMcp::ClaudeInline { url, session_id } = &prepared.acp.mcp else {
        panic!("expected the inline MCP posture, got {:?}", prepared.acp.mcp);
    };
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/gateway/api/mcp"), "{url}");
    assert_eq!(session_id.as_deref(), Some("sess-gw"));
    let token = prepared.spawn.env.iter().find(|(k, _)| k == MCP_TOKEN_ENV).map(|(_, v)| v.clone()).unwrap();
    assert!(token.starts_with("gw"), "the agent holds the gateway token, never the expu_ key");
    assert!(!prepared.spawn.env.iter().any(|(_, v)| v == "expu_seeded"), "{:?}", prepared.spawn.env);
    codemode::revoke("sess-gw");

    // #EXP-2118: no holder, none expected yet (a pickup in the daemon's
    // first seconds): the gateway all the same, never the direct wiring
    // that would send in clear for the agent's whole life.
    let (base, _captured) = canned_server_recording(repo_calls());
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    crate::sealing::expect_service(false);
    GATEWAY_IN_TEST.with(|on| on.set(true));
    let prepared = ready(launch(session_request(row("sess-gw2", Some("repo-happy")), &["EXP-42"]), &deps));
    GATEWAY_IN_TEST.with(|on| on.set(false));
    match &prepared.acp.mcp {
        AgentMcp::ClaudeInline { url, .. } => assert!(url.ends_with("/gateway/api/mcp"), "{url}"),
        other => panic!("{other:?}"),
    }
    assert!(!prepared.spawn.env.iter().any(|(_, v)| v == "expu_seeded"), "{:?}", prepared.spawn.env);
    codemode::revoke("sess-gw2");

    // No gateway at all: a sealed tree's session does not run, a clear
    // tree's is wired directly.
    let direct = || ("https://x".to_string(), "expu_k".to_string());
    let refused = gateway_or_direct(&row("sess-gw4", None), Err("no port".into()), direct).unwrap_err();
    assert!(matches!(&refused, DisabledReason::GatewayUnavailable { message } if message.contains("no port")));
    assert!(refused.passes_by_itself(), "its messages stay pending");
    let mut clear = row("sess-gw5", None);
    clear.clear_tree = true;
    assert_eq!(gateway_or_direct(&clear, Err("no port".into()), direct).unwrap(), direct());

    // #FEED-184: a key holder still COMING (a boot while offline: the
    // agent launches before the install registers) is the gateway too,
    // never the direct wiring that would send in clear for good.
    let (base, _captured) = canned_server_recording(repo_calls());
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    crate::sealing::expect_service(true);
    GATEWAY_IN_TEST.with(|on| on.set(true));
    let prepared = ready(launch(session_request(row("sess-gw3", Some("repo-happy")), &["EXP-42"]), &deps));
    GATEWAY_IN_TEST.with(|on| on.set(false));
    crate::sealing::expect_service(false);
    match &prepared.acp.mcp {
        AgentMcp::ClaudeInline { url, .. } => assert!(url.ends_with("/gateway/api/mcp"), "{url}"),
        other => panic!("{other:?}"),
    }
    assert!(!prepared.spawn.env.iter().any(|(_, v)| v == "expu_seeded"), "{:?}", prepared.spawn.env);
    codemode::revoke("sess-gw3");
}

#[cfg(unix)]
#[test]
fn prepare_session_full_sequence() {
    let dir = temp_dir("session-happy");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let (base, captured) = canned_server_recording(repo_calls());
    let worktrees = fake_worktrees(&worktree);
    let mut deps = make_deps(&base, &dir.0, worktrees.clone());
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();

    let prepared = ready(launch(session_request(row("sess-1", Some("repo-happy")), &["EXP-42"]), &deps));

    assert_eq!(prepared.session_id, "sess-1");
    assert_eq!(prepared.acp.session_id, "sess-1");
    assert_eq!(prepared.branch, "exp/EXP-42");
    assert_eq!(prepared.worktree, worktree);
    assert_eq!(prepared.tab_title, "claude · Code review");
    assert_eq!(prepared.tab_title_prefix, "Code review");
    assert_eq!(prepared.issue_identifier, "Code review");
    assert_eq!(prepared.repository_id.as_deref(), Some("repo-happy"));
    assert_eq!(prepared.clone, dir.0.join("repos").join("acme").join("web"));
    assert_eq!(prepared.base_ref.as_deref(), Some("origin/main"));
    // An issue's worktree is the prune's, never the run cleanup's.
    assert!(prepared.run_cleanup.is_none());
    assert_eq!(prepared.base_branch, None);
    assert_eq!(prepared.seed_message_id, None);

    // The spawn: configured program, worktree cwd, NO argv (the ACP
    // adapter composes it); the brief is the first message, verbatim.
    assert_eq!(prepared.spawn.program, deps.settings.claude_path);
    assert!(prepared.spawn.args.is_empty(), "{:?}", prepared.spawn.args);
    assert_eq!(prepared.spawn.cwd.as_deref(), Some(worktree.as_path()));
    assert_eq!(seed_prompt(&prepared), BRIEF);
    assert_eq!(prepared.acp.options.model, "fable");
    assert!(prepared.acp.options.plan_mode, "the row's pick");
    // EXP-1280: plan mode is Exponential's flag; the CLI always bypasses.
    assert!(prepared.bypass_permissions && prepared.plan_mode);
    assert!(prepared.acp.resume.is_none());

    let seen = worktrees.seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![(
            "acme/web".to_string(),
            "main".to_string(),
            "exp/EXP-42".to_string(),
            Some("2026-07-03T12:55:00.000Z".to_string())
        )]
    );

    // Claude's MCP server rides INLINE, keyed to the row; the key never
    // lands on disk.
    assert!(!worktree.join(crate::mcp_json::MCP_JSON_FILE).exists());
    match &prepared.acp.mcp {
        AgentMcp::ClaudeInline { url, session_id } => {
            assert_eq!(url, &mcp_url(&base));
            assert_eq!(session_id.as_deref(), Some("sess-1"));
        }
        other => panic!("expected the inline MCP posture, got {other:?}"),
    }
    assert!(prepared
        .spawn
        .env
        .contains(&(MCP_TOKEN_ENV.to_string(), "expu_seeded".to_string())));
    // The reaper's anchor carries the flag settings.
    let anchor = prepared.acp.reaper_settings_path.as_ref().expect("reaper anchor");
    assert_eq!(fs::read_to_string(anchor).unwrap(), CLAUDE_FLAG_SETTINGS);
    assert!(anchor.starts_with(dir.0.join("claude-hooks")), "{anchor:?}");

    // The wire: mint, branch report, resolve — and never a row creation.
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 4, "{requests:?}");
    assert!(requests[0].contains("repositories.credentials"), "{}", requests[0]);
    assert!(requests[1].starts_with("POST /api/trpc/sessions.report"), "{}", requests[1]);
    assert!(
        requests[1].ends_with(r#"{"sessionId":"sess-1","branch":"exp/EXP-42","baseBranch":"main"}"#),
        "{}",
        requests[1]
    );
    assert!(requests[2].contains("mcpServers.resolveForLaunch"), "{}", requests[2]);
    assert!(!requests[2].contains("serverIds"), "{}", requests[2]);
    assert!(requests[2].to_ascii_lowercase().contains("x-exp-session-id: sess-1"));
    // #EXP-1658: the skills resolve, for the same row.
    assert!(requests[3].contains("skills.resolveForLaunch"), "{}", requests[3]);
    assert!(requests[3].to_ascii_lowercase().contains("x-exp-session-id: sess-1"));
    assert!(!requests.iter().any(|r| r.contains("codingSessions")));
    drop(requests);

    // The record a later message's resume re-enters.
    let record = crate::run_registry::get(&dir.0, "sess-1").expect("run record");
    assert_eq!(record.kind, RunKind::Thread);
    assert_eq!(record.issues, vec!["EXP-42".to_string()]);
    assert_eq!(record.display_name(), "EXP-42");
    assert_eq!(record.team_id, "ws-1");
    assert_eq!(record.cwd, worktree);
    assert_eq!(record.repo.as_deref(), Some("acme/web"));
    assert_eq!(record.repository_id.as_deref(), Some("repo-happy"));
    assert_eq!(record.branch.as_deref(), Some("exp/EXP-42"));
    assert_eq!(record.base_branch.as_deref(), Some("main"));
    assert_eq!(record.account().as_deref(), Some(crate::test_support::TEST_PROFILE));
    assert!(record.is_acp());
    assert_eq!(record.acp_session_id, None, "the engine upserts it");
    assert!(!record.owns_run_worktree());
}

/// EXP-1292: a CHILD's worktree is cut from its parent's branch (the
/// brief names it), and a session with no single issue runs on — and
/// owns — `exp/session-<id8>`.
#[test]
fn a_child_session_cuts_its_worktree_from_the_parent_branch() {
    let dir = temp_dir("session-child");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let (base, captured) = canned_server_recording(repo_calls());
    let worktrees = fake_worktrees(&worktree);
    let deps = make_deps(&base, &dir.0, worktrees.clone());
    let mut child = row(SESSION_ID, Some("repo-child"));
    child.parent_id = Some("parent-1".to_string());
    child.root_id = Some("root-1".to_string());
    // Handed its ROOT's one issue: still its own branch and worktree.
    let mut req = session_request(child, &["EXP-41"]);
    req.brief.parent_branch = Some("exp/EXP-41".to_string());

    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.branch, "exp/session-5ecb3c42");
    let seen = worktrees.seen.lock().unwrap().clone();
    assert_eq!(seen[0].1, "exp/EXP-41", "based on the parent's branch");
    assert_eq!(seen[0].2, "exp/session-5ecb3c42");
    assert_eq!(prepared.base_ref.as_deref(), Some("origin/exp/EXP-41"));
    let cleanup = prepared.run_cleanup.as_ref().expect("its own worktree");
    assert_eq!(cleanup.branch, "exp/session-5ecb3c42");
    assert_eq!(cleanup.base_branch, "exp/EXP-41");
    assert_eq!(prepared.base_branch.as_deref(), Some("exp/EXP-41"));
    assert_eq!(prepared.tab_title, "claude · Code review");
    let requests = captured.lock().unwrap();
    assert!(
        requests[1].ends_with(&format!(
            r#"{{"sessionId":"{SESSION_ID}","branch":"exp/session-5ecb3c42","baseBranch":"exp/EXP-41"}}"#
        )),
        "{}",
        requests[1]
    );
    drop(requests);
    let record = crate::run_registry::get(&dir.0, SESSION_ID).expect("record");
    assert!(record.owns_run_worktree());
    assert_eq!(record.base_branch.as_deref(), Some("exp/EXP-41"));
}

/// EXP-1536 A: the workspace notes (a leftover question, a base
/// fallback) lead the first turn, in order, before the brief.
#[test]
fn workspace_notes_lead_the_first_turn() {
    let notes = vec!["ask first".to_string(), "base fell back".to_string()];
    assert_eq!(with_workspace_notes("brief".to_string(), &notes), "ask first\n\nbase fell back\n\nbrief");
    assert_eq!(with_workspace_notes("brief".to_string(), &[]), "brief");
}

/// FEED-170: a child's bases, most wanted first — the parent's reported
/// branch, the parent's own session branch, the repo default — deduped.
#[test]
fn a_child_falls_back_to_the_parents_own_branch_then_the_default() {
    let mut child = row(SESSION_ID, Some("repo-child"));
    child.parent_id = Some("2fb083bf-0000-4000-8000-000000000000".to_string());
    assert_eq!(
        child_base_candidates(&child, "verify", "master", true),
        ["verify", "exp/session-2fb083bf", "exp/leftover-2fb083bf", "master"]
    );
    // #FEED-169: a moved root's continuation (a child of the ended root,
    // on its branch) tries the work its old device parked first.
    assert_eq!(
        child_base_candidates(&child, "exp/session-2fb083bf", "master", true),
        ["exp/session-2fb083bf", "exp/leftover-2fb083bf", "master"]
    );
}

/// #EXP-2037 (Release shepherd #10's 57 children): a LIVE parent whose
/// branch never reached origin has an 18-day-old `exp/leftover-<id8>`
/// from an old stop: its children cut from the default, never from it.
#[test]
fn a_live_parents_stale_leftover_is_never_a_childs_base() {
    let mut child = row(SESSION_ID, Some("repo-child"));
    child.parent_id = Some("3500e6a3-0000-4000-8000-000000000000".to_string());
    assert_eq!(
        child_base_candidates(&child, "exp/ede-smoke-arch", "master", false),
        ["exp/ede-smoke-arch", "exp/session-3500e6a3", "master"]
    );
}

/// NEW-1: a ROOT with a repository works itself — a worktree on its
/// `exp/<IDENT>` branch cut from the default, exactly like a child, with
/// the coding playbook;
/// #EXP-1890: a repo-less run carries the same flag layer as a worktree
/// run (no scratch confinement).
#[test]
fn a_root_works_in_its_own_worktree_and_a_repo_less_run_is_not_confined() {
    let dir = temp_dir("root-worktree");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let (base, captured) = canned_server_recording(repo_calls());
    let worktrees = fake_worktrees(&worktree);
    let deps = make_deps(&base, &dir.0, worktrees.clone());
    let root = row("root-1", Some("repo-r"));

    let prepared = ready(launch(session_request(root, &["EXP-42"]), &deps));
    assert_eq!(prepared.branch, "exp/EXP-42");
    assert_eq!(prepared.worktree, worktree);
    let seen = worktrees.seen.lock().unwrap().clone();
    assert_eq!((seen[0].1.as_str(), seen[0].2.as_str()), ("main", "exp/EXP-42"));
    let append = &prepared.acp.system_append;
    assert!(!append.contains(crate::skill::DISPATCH_HEADING));
    let requests = captured.lock().unwrap();
    assert!(requests.iter().any(|r| r.contains("sessions.report")), "{requests:?}");
    drop(requests);
    let record = crate::run_registry::get(&dir.0, "root-1").expect("record");
    assert_eq!(record.branch.as_deref(), Some("exp/EXP-42"));
    assert_eq!(record.issues, vec!["EXP-42".to_string()]);
    assert!(!record.extra.contains_key("dispatch"), "nothing writes the legacy flag");

    // Repo-less: the scratch dir, with the plain flag layer.
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let prepared = ready(launch(session_request(row("scratch-1", None), &[]), &deps));
    assert!(crate::scratch::is_scratch_dir(&dir.0, &prepared.worktree));
    let anchor = prepared.acp.reaper_settings_path.as_ref().expect("reaper anchor");
    assert_eq!(fs::read_to_string(anchor).unwrap(), CLAUDE_FLAG_SETTINGS, "no sandbox, no deny rules");
}

/// NEW-58 (screen-memory.json TOOL): screen memory only for a voice
/// conversation the server calls private, never on a `shared` row.
#[test]
fn screen_memory_needs_a_private_voice_conversation() {
    let mut req = session_request(row("sess-s", None), &[]);
    assert!(!screen_memory_allowed(&req), "not a voice conversation");
    req.brief.voice_policy = true;
    assert!(!screen_memory_allowed(&req), "the server did not grant it (a shared machine, an old server)");
    req.brief.screen_memory = true;
    assert!(screen_memory_allowed(&req));
    req.session.shared = true;
    assert!(!screen_memory_allowed(&req), "a team-visible conversation never gets it");
    let mut mcp = ResolvedMcp::default();
    // #EXP-2818: a call's own session, only when the server says so.
    let mut call = session_request(row("sess-call", None), &[]);
    call.brief.call = true;
    assert!(!screen_memory_allowed(&call), "an older server: a call never reads");
    call.brief.screen_memory = true;
    assert!(screen_memory_allowed(&call));
    call.session.shared = true;
    assert!(!screen_memory_allowed(&call));
    assert!(!attach_screen_memory(false, &mut mcp, "sess-s"));
    assert!(mcp.servers.is_empty());
}

/// A child whose brief names no parent branch cuts from the repo default
/// and takes the root's one issue branch, owning the issue work.
#[test]
fn a_child_without_a_parent_branch_takes_the_issue_branch_off_the_default() {
    let dir = temp_dir("dispatch-child");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let (base, captured) = canned_server_recording(repo_calls());
    let worktrees = fake_worktrees(&worktree);
    let deps = make_deps(&base, &dir.0, worktrees.clone());
    let mut child = row(SESSION_ID, Some("repo-dc"));
    child.parent_id = Some("disp-1".to_string());
    child.root_id = Some("disp-1".to_string());
    let prepared = ready(launch(session_request(child, &["EXP-42"]), &deps));
    assert_eq!(prepared.branch, "exp/EXP-42");
    let seen = worktrees.seen.lock().unwrap().clone();
    assert_eq!((seen[0].1.as_str(), seen[0].2.as_str()), ("main", "exp/EXP-42"));
    assert!(prepared.run_cleanup.is_none(), "an issue's worktree is the prune's");
    assert!(!prepared.acp.system_append.contains(crate::skill::DISPATCH_HEADING));
    // #EXP-2631: a child's text only reaches its parent: no express layer,
    // even from a server that sends no `unattended`.
    assert_eq!(context_layout::express_bytes(&prepared.acp.system_append), None);
    assert_eq!(prepared.acp.context_layers.express_bytes, None);
    let requests = captured.lock().unwrap();
    assert!(requests[1].ends_with(&format!(
        r#"{{"sessionId":"{SESSION_ID}","branch":"exp/EXP-42","baseBranch":"main"}}"#
    )));
    drop(requests);
    let record = crate::run_registry::get(&dir.0, SESSION_ID).expect("record");
    assert_eq!(record.issues, vec!["EXP-42".to_string()]);
}

/// EXP-1292: an issue sits in many chats — a second one starting while
/// a LIVE session here holds the issue's branch takes its own branch
/// instead of sharing the checkout.
#[test]
fn a_second_chat_on_a_held_issue_branch_takes_its_own() {
    let dir = temp_dir("session-held-branch");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let mut holder: RunRecord = serde_json::from_value(serde_json::json!({
        "sessionId": "holder-1",
        "accountId": "acct",
        "agent": "claude",
        "kind": "thread",
        "teamId": "ws-1",
        "cwd": worktree.to_string_lossy(),
        "recordedAt": 1,
    }))
    .unwrap();
    holder.repository_id = Some("repo-held".to_string());
    holder.branch = Some("exp/EXP-41".to_string());
    holder.host_pid = Some(std::process::id());
    crate::run_registry::record(&dir.0, holder);
    let (base, _captured) = canned_server_recording(repo_calls());
    let deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    let req = session_request(row(SESSION_ID, Some("repo-held")), &["EXP-41"]);

    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.branch, "exp/session-5ecb3c42");
}

/// Server data is untrusted: a parent branch that could smuggle a git
/// option refuses the launch before any git work.
#[test]
fn a_hostile_parent_branch_is_refused() {
    let dir = temp_dir("session-hostile-parent");
    let (base, _captured) = canned_server_recording(repo_calls());
    let worktrees = fake_worktrees(&dir.0.join("wt"));
    let deps = make_deps(&base, &dir.0, worktrees.clone());
    let mut req = session_request(row("s-hostile", Some("repo-hostile")), &[]);
    req.brief.parent_branch = Some("--upload-pack=evil".to_string());
    assert!(launch(req, &deps).is_err());
    assert!(worktrees.seen.lock().unwrap().is_empty());
}

/// EXP-1292: a row with no repository runs in its scratch dir — no
/// token, no git, no branch report; ONE call (the resolve).
#[test]
fn a_repo_less_session_runs_in_its_scratch_dir() {
    let dir = temp_dir("session-scratch");
    let (base, captured) = canned_server_recording(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let mut child = row("child-1", None);
    child.root_id = Some("root-1".to_string());
    child.parent_id = Some("root-1".to_string());

    let prepared = ready(launch(session_request(child, &[]), &deps));
    let scratch = dir.0.join("scratch").join("root-1").join("child-1");
    assert_eq!(prepared.worktree, scratch);
    assert!(scratch.is_dir());
    assert!(crate::scratch::is_scratch_dir(&dir.0, &scratch));
    assert!(!scratch.join(crate::mcp_json::MCP_JSON_FILE).exists());
    assert_eq!(prepared.repository_id, None);
    assert_eq!(prepared.branch, "");
    assert_eq!(prepared.base_ref, None);
    assert!(prepared.run_cleanup.is_none());
    assert!(prepared.launch_hold.is_none());
    assert_eq!(prepared.tab_title, "claude · Code review");
    assert_eq!(seed_prompt(&prepared), BRIEF);
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[0].contains("mcpServers.resolveForLaunch"));
    assert!(requests[1].contains("skills.resolveForLaunch"));
    drop(requests);
    let record = crate::run_registry::get(&dir.0, "child-1").expect("record");
    assert_eq!(record.clone, None);
    assert_eq!(record.cwd, scratch);
}

/// A crafted id must stay under `<data_dir>/scratch/` (defense in
/// depth — real ids are UUIDs).
#[test]
fn a_hostile_session_id_stays_under_the_scratch_root() {
    let dir = temp_dir("session-traversal");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let prepared = ready(launch(session_request(row("../../escape", None), &[]), &deps));
    assert!(prepared.worktree.starts_with(dir.0.join("scratch")));
    assert!(!prepared.worktree.to_string_lossy().contains(".."));
}

/// EXP-1292: a team AGENT's channel records as `agent` (it never ends),
/// and its instructions ride the system append after the team prompt.
#[test]
fn an_agent_root_carries_its_instructions_and_records_as_an_agent() {
    let dir = temp_dir("session-agent");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    // #EXP-1383: an agent's tree runs on its team's key (already minted).
    deps.token_store
        .set("acct", SecretKind::AgentTeamKey("ws-1".to_string()), "expu_team_stored")
        .unwrap();
    let mut agent = row("agent-1", None);
    agent.agent_id = Some("ag-1".to_string());
    agent.title = Some("Inbox watcher".to_string());
    agent.plan_mode = false;
    let mut req = session_request(agent, &[]);
    req.brief.team_prompt = Some("Always write tests.".to_string());
    req.brief.agent_instructions = Some("Triage new issues.".to_string());

    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.tab_title, "claude · Inbox watcher");
    let append = &prepared.acp.system_append;
    let team = append.find(crate::skill::TEAM_PROMPT_HEADING).expect("team block");
    let agent = append.find(crate::skill::AGENT_INSTRUCTIONS_HEADING).expect("agent block");
    // An agent's conversation reads the agents playbook.
    assert!(append.starts_with(crate::skill::playbook(true).trim_end()));
    assert!(team < agent, "{append}");
    // #EXP-2069: the express layer rides last, measured on its own.
    assert!(crate::skill::split_express_layer(append).0.ends_with("Triage new issues.\n"), "{append}");
    assert!(append.ends_with(&format!("{}\n", crate::skill::express_layer().trim_end())));
    assert_eq!(prepared.acp.context_layers.express_bytes, context_layout::express_bytes(append));
    assert!(prepared.acp.context_layers.express_bytes.is_some());
    // Both server layers count as the team segment.
    assert_eq!(
        prepared.acp.context_layers.team_bytes,
        context_layout::team_bytes(append)
    );
    assert_eq!(prepared.acp.context_layers.task_bytes, Some(BRIEF.len()));
    assert_eq!(prepared.acp.context_layers.tools_bytes, None);
    let record = crate::run_registry::get(&dir.0, "agent-1").expect("record");
    assert_eq!(record.kind, RunKind::Agent);
    assert_eq!(record.display_name(), "Inbox watcher");
}

/// #EXP-1383: `users.mintPersonalApiKey` answering a key scoped to the
/// test row's team (`ws-1`).
const TEAM_MINT_OK: &str = r#"{"result":{"data":{"key":"expu_team_ws1","id":"key-t","name":"Device: box (agent)","start":"expu_te","prefix":"expu_","createdAt":"2026-10-24T10:00:00.000Z","scope":{"teams":[{"id":"ws-1","name":"Acme"}],"boards":[]}}}}"#;

fn agent_row(id: &str) -> runner_core::WorkItem {
    let mut agent = row(id, None);
    agent.agent_id = Some("ag-1".to_string());
    agent.plan_mode = false;
    agent
}

/// #EXP-1383: who gets which key — an agent's root, a session the brief
/// places in an agent's tree, a recorded agent run: the team's; a chat
/// (root or child): #EXP-2028 its own session's; an agent tree with no
/// team: refused.
#[test]
fn the_key_scope_follows_the_agent_tree() {
    SESSION_KEYS_IN_TEST.with(|on| on.set(true));
    let brief = SessionBrief::default();
    let team = || SessionKeyScope::AgentTeam("ws-1".to_string());
    let session = |id: &str| SessionKeyScope::Session(id.to_string());
    assert_eq!(session_key_scope(&row("t-1", None), &brief, None).ok(), Some(session("t-1")));
    assert_eq!(session_key_scope(&agent_row("a-1"), &brief, None).ok(), Some(team()));
    let mut child = row("c-1", None);
    child.parent_id = Some("a-1".to_string());
    assert_eq!(session_key_scope(&child, &brief, None).ok(), Some(session("c-1")));
    let in_tree = SessionBrief { root_agent_id: Some("ag-1".to_string()), ..SessionBrief::default() };
    assert_eq!(session_key_scope(&child, &in_tree, None).ok(), Some(team()));
    let instructed = SessionBrief { agent_instructions: Some("Triage.".to_string()), ..SessionBrief::default() };
    assert_eq!(session_key_scope(&child, &instructed, None).ok(), Some(team()));
    let dir = temp_dir("scope-record");
    let mut record = resume_record(&dir.0, "a-2");
    assert_eq!(session_key_scope(&row("a-2", None), &brief, Some(&record)).ok(), Some(session("a-2")));
    record.kind = RunKind::Agent;
    record.team_id = "ws-9".to_string();
    let mut teamless = row("a-2", None);
    teamless.team_id = None;
    assert_eq!(
        session_key_scope(&teamless, &brief, Some(&record)).ok(),
        Some(SessionKeyScope::AgentTeam("ws-9".to_string()))
    );
    record.team_id = String::new();
    assert!(matches!(
        session_key_scope(&teamless, &brief, Some(&record)),
        Err(DisabledReason::AgentKeyUnavailable { .. })
    ));
}

/// #EXP-1383: an agent's root mints its TEAM key once (`purpose: agent`,
/// `teamId`), stores it per (account, team), and hands it — never the
/// device key — to the agent's MCP wiring and the redactor.
#[test]
fn an_agent_root_launches_on_its_team_key() {
    let dir = temp_dir("agent-team-key");
    let (base, captured) = canned_server_recording(vec![
        (200, TEAM_MINT_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let prepared = ready(launch(session_request(agent_row("agent-1"), &[]), &deps));
    let env = &prepared.spawn.env;
    assert!(env.contains(&(MCP_TOKEN_ENV.to_string(), "expu_team_ws1".to_string())), "{env:?}");
    assert!(!env.iter().any(|(_, value)| value == "expu_seeded"), "never the device key");
    assert!(prepared.acp.mcp_secrets.clone().into_vec().contains(&"expu_team_ws1".to_string()));
    assert_eq!(
        deps.token_store.get("acct", SecretKind::AgentTeamKey("ws-1".to_string())).as_deref(),
        Some("expu_team_ws1")
    );
    let requests = captured.lock().unwrap().clone();
    assert!(requests[0].starts_with("POST /api/trpc/users.mintPersonalApiKey"), "{}", requests[0]);
    assert!(
        requests[0].contains(r#""purpose":"agent""#) && requests[0].contains(r#""teamId":"ws-1""#),
        "{}",
        requests[0]
    );
    // The second launch of the team's tree reads the stored key.
    let again = ready(launch(session_request(agent_row("agent-2"), &[]), &make_deps(
        &canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]),
        &dir.0,
        fake_worktrees(&dir.0.join("unused")),
    )));
    assert!(again.spawn.env.contains(&(MCP_TOKEN_ENV.to_string(), "expu_team_ws1".to_string())));
}

/// #EXP-2028: `users.mintPersonalApiKey` answering a key bound to the
/// session `t-1`.
const SESSION_MINT_OK: &str = r#"{"result":{"data":{"key":"expu_session_t1","id":"key-s","name":"Device: box (session)","start":"expu_se","prefix":"expu_","createdAt":"2026-11-22T10:00:00.000Z","scope":null,"sessionId":"t-1"}}}"#;

/// #EXP-2028: a plain chat's launch mints a key bound to its session
/// (`purpose: agent`, `sessionId`), hands it, never the device key, to
/// the agent's MCP wiring (the direct one here: no seal service) and
/// the redactor, and stores nothing.
#[test]
fn a_chat_launches_on_a_key_bound_to_its_session() {
    SESSION_KEYS_IN_TEST.with(|on| on.set(true));
    let dir = temp_dir("chat-session-key");
    let (base, captured) = canned_server_recording(vec![
        (200, SESSION_MINT_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let prepared = ready(launch(session_request(row("t-1", None), &[]), &deps));
    let env = &prepared.spawn.env;
    assert!(env.contains(&(MCP_TOKEN_ENV.to_string(), "expu_session_t1".to_string())), "{env:?}");
    assert!(!env.iter().any(|(_, value)| value == "expu_seeded"), "never the device key");
    assert!(prepared.acp.mcp_secrets.clone().into_vec().contains(&"expu_session_t1".to_string()));
    let requests = captured.lock().unwrap().clone();
    assert!(requests[0].starts_with("POST /api/trpc/users.mintPersonalApiKey"), "{}", requests[0]);
    assert!(
        requests[0].contains(r#""purpose":"agent""#) && requests[0].contains(r#""sessionId":"t-1""#),
        "{}",
        requests[0]
    );
    assert_eq!(deps.token_store.get("acct", SecretKind::PersonalApiKey).as_deref(), Some("expu_seeded"));
}

/// #EXP-1383: the device key (a chat's on a server older than
/// #EXP-2028) adds no extra key to the redactor list.
#[test]
fn a_chat_keeps_the_device_key() {
    let dir = temp_dir("chat-device-key");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let prepared = ready(launch(session_request(row("t-1", None), &[]), &deps));
    assert!(prepared.spawn.env.contains(&(MCP_TOKEN_ENV.to_string(), "expu_seeded".to_string())));
    assert!(!prepared.acp.mcp_secrets.clone().into_vec().contains(&"expu_seeded".to_string()));
    assert_eq!(deps.token_store.get("acct", SecretKind::AgentTeamKey("ws-1".to_string())), None);
}

/// #EXP-1383: a refused team-key mint (or an answer not scoped to the
/// team) disables the launch with the agent-key message — never a
/// fall back to the device key; a transient failure is the pickup's to
/// retry.
#[test]
fn an_agent_tree_never_falls_back_to_the_device_key() {
    let dir = temp_dir("agent-key-refused");
    let refused = r#"{"error":{"message":"Not a member of this team","code":-32603,"data":{"code":"FORBIDDEN","httpStatus":403}}}"#;
    let deps = make_deps(&canned_server(vec![(403, refused.to_string())]), &dir.0, fake_worktrees(&dir.0.join("unused")));
    match launch(session_request(agent_row("agent-1"), &[]), &deps).unwrap() {
        Prepared::Disabled(DisabledReason::AgentKeyUnavailable { message, retry }) => {
            assert!(!retry, "a mint the server refused is final");
            assert!(message.contains("Not a member of this team"), "{message}");
            assert!(message.contains("team key"), "{message}");
        }
        other => panic!("expected the agent-key refusal, got {other:?}"),
    }
    // A server that ignored `teamId` (an unscoped answer): refused too.
    let unscoped = make_deps(
        &canned_server(vec![(200, MINT_OK.to_string()), (200, r#"{"result":{"data":{"ok":true}}}"#.to_string())]),
        &dir.0,
        fake_worktrees(&dir.0.join("unused")),
    );
    assert!(matches!(
        launch(session_request(agent_row("agent-1"), &[]), &unscoped).unwrap(),
        Prepared::Disabled(DisabledReason::AgentKeyUnavailable { .. })
    ));
    assert_eq!(unscoped.token_store.get("acct", SecretKind::AgentTeamKey("ws-1".to_string())), None);
    // A server error is transient: the launch fails for a retry.
    let flaky = make_deps(
        &canned_server(vec![(500, r#"{"error":{"message":"boom"}}"#.to_string())]),
        &dir.0,
        fake_worktrees(&dir.0.join("unused")),
    );
    assert!(matches!(
        launch(session_request(agent_row("agent-1"), &[]), &flaky),
        Err(CodingError::Api(ApiError::Http { status: 500, .. }))
    ));
}

/// #EXP-1383: a child of an agent's tree (the brief names the root's
/// agent) and a resumed agent run both run on the team key.
#[test]
fn an_agent_trees_child_and_resume_use_the_team_key() {
    let dir = temp_dir("agent-tree-key");
    let deps = make_deps(&canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]), &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.token_store
        .set("acct", SecretKind::AgentTeamKey("ws-1".to_string()), "expu_team_stored")
        .unwrap();
    let mut child = row("c-1", None);
    child.parent_id = Some("agent-1".to_string());
    let mut req = session_request(child, &[]);
    req.brief.root_agent_id = Some("ag-1".to_string());
    let prepared = ready(launch(req, &deps));
    assert!(prepared.spawn.env.contains(&(MCP_TOKEN_ENV.to_string(), "expu_team_stored".to_string())));

    let deps = make_deps(&canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]), &dir.0, fake_worktrees(&dir.0.join("unused")));
    let mut record = resume_record(&dir.0, "agent-1");
    record.kind = RunKind::Agent;
    let prepared = ready(launch(resume_request(record), &deps));
    assert!(prepared.spawn.env.contains(&(MCP_TOKEN_ENV.to_string(), "expu_team_stored".to_string())));
}

/// FEED-73: a session whose resolve carries a member roster gets the
/// delegation note at the END of its `system_append`, after the layers
/// were measured — `context_layers.team` stays the brief layers' bytes.
#[test]
fn a_session_with_a_roster_appends_the_delegation_note() {
    let dir = temp_dir("session-mcp-note");
    let resolve = serde_json::json!({"result":{"data":{
        "servers":[
            {"id":"s-lin","name":"linear","transport":"http","url":"https://l/mcp",
             "headers":[{"name":"Authorization","value":"Bearer at-danny"}],
             "actor":{"userId":"u1","name":"Danny","shared":false}},
            {"id":"s-lin","name":"linear-as-chris","transport":"http","url":"https://l/mcp",
             "headers":[{"name":"Authorization","value":"Bearer at-chris"}],
             "actor":{"userId":"u2","name":"Chris","shared":true}}
        ],
        "skipped":[],"warnings":[],
        "members":[
            {"serverId":"s-lin","serverName":"linear","userId":"u1","name":"Danny","state":"self"},
            {"serverId":"s-lin","serverName":"linear","userId":"u2","name":"Chris","state":"shared"},
            {"serverId":"s-lin","serverName":"linear","userId":"u3","name":"Max","state":"not_connected"}
        ]
    }}})
    .to_string();
    let (base, _captured) = canned_server_recording(vec![(200, resolve)]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let mut req = session_request(row("s-roster", None), &[]);
    req.brief.team_prompt = Some("Always write tests.".to_string());
    let prepared = ready(launch(req, &deps));
    let append = &prepared.acp.system_append;
    let note = "## Team MCP connections\n\
linear = your connection (Danny). linear-as-chris = acts as Chris (shared).\n\
Not shared: Max (not connected). Until a member shares their connection (Settings → MCP servers → Share with team), act through your own and say on whose behalf you write; you may ask them by @email in your reply.";
    assert!(append.ends_with(&format!("\n\n{note}")), "{append}");
    let before = append.strip_suffix(&format!("\n\n{note}")).unwrap();
    // EXP-1236: every launch carries the code-mode server, so its
    // section rides between the playbook and the team prompt.
    let extras = crate::skill::Extras { code_mode: true, ..crate::skill::Extras::NONE };
    let unnoted = crate::skill::system_append_layers(Some("Always write tests."), None, &extras);
    assert_eq!(before, unnoted.trim_end());
    assert_eq!(
        prepared.acp.context_layers.team_bytes,
        context_layout::team_bytes(&unnoted)
    );
    let names: Vec<&str> = prepared.acp.servers.iter().map(|s| s.name.as_str()).collect();
    // #NEW-148: the team servers ride ONE hub entry.
    assert_eq!(names, vec!["team", "codemode"]);
}

// ---- the disabled surfaces (explain, never crash) ----

#[test]
fn doctor_failure_disables_without_any_network_call() {
    let dir = temp_dir("doctor");
    // Unroutable base: any network call would error the launch — proving
    // the doctor gate fires first.
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    deps.settings.claude_path = "definitely-not-a-real-binary-exp".to_string();
    match launch(session_request(row("s-doc", Some("repo-doc")), &["EXP-42"]), &deps).unwrap() {
        Prepared::Disabled(DisabledReason::DoctorFailed(check)) => {
            assert_eq!(check.tool, crate::doctor::Tool::Claude);
            assert_eq!(
                check.error.as_deref(),
                Some("claude not found on PATH. Set an absolute path.")
            );
        }
        other => panic!("expected DoctorFailed, got {other:?}"),
    }
}

/// EXP-201 per-agent doctor gate: a missing codex blocks a CODEX session
/// with the codex copy — while claude (the settings stub) stays fine.
#[test]
fn missing_selected_agent_blocks_with_its_own_copy() {
    let dir = temp_dir("codex-missing");
    let mut deps = make_deps("http://127.0.0.1:1", &dir.0, fake_worktrees(&dir.0.join("wt")));
    deps.settings.codex_path = "definitely-not-a-real-binary-exp".to_string();
    let mut codex = row("s-codex-missing", Some("repo-codex-missing"));
    codex.cli = Some("codex".to_string());
    match launch(session_request(codex, &["EXP-42"]), &deps).unwrap() {
        Prepared::Disabled(DisabledReason::DoctorFailed(check)) => {
            assert_eq!(check.tool, crate::doctor::Tool::Codex);
            assert_eq!(
                check.error.as_deref(),
                Some("codex did not start at the configured path. Remove codexPath from settings.json or set an absolute path.")
            );
        }
        other => panic!("expected DoctorFailed, got {other:?}"),
    }
}

#[test]
fn app_missing_412_maps_to_github_app_missing() {
    let dir = temp_dir("app-missing");
    let base = canned_server(vec![
        (412, r#"{"error":{"message":"The Exponential GitHub App is not installed on acme/web. Reconnect it in team settings.","code":-32012,"data":{"code":"PRECONDITION_FAILED","httpStatus":412}}}"#.to_string()),
    ]);
    let worktrees = fake_worktrees(&dir.0.join("wt"));
    let deps = make_deps(&base, &dir.0, worktrees.clone());
    match launch(session_request(row("s-412", Some("repo-412")), &["EXP-42"]), &deps).unwrap() {
        Prepared::Disabled(reason @ DisabledReason::GithubAppMissing { .. }) => {
            assert!(reason.message().contains("not installed"));
        }
        other => panic!("expected GithubAppMissing, got {other:?}"),
    }
    assert!(worktrees.seen.lock().unwrap().is_empty(), "no git without a token");
}

/// A 412 that is not about the GitHub App never says the App is missing.
#[test]
fn another_412_is_not_the_github_app() {
    let refused = |message: &str| {
        token_error_reason(ApiError::Http { status: 412, message: message.to_string() }, "acme/web").unwrap()
    };
    match refused("acme/web is archived for this team. Restore it in team settings.") {
        reason @ DisabledReason::TokenDenied { .. } => assert!(reason.message().starts_with("acme/web is archived")),
        other => panic!("expected TokenDenied, got {other:?}"),
    }
    assert!(matches!(
        refused("The GitHub App no longer has access to acme/web."),
        DisabledReason::GithubAppMissing { .. }
    ));
}

#[test]
fn token_403_maps_to_token_denied() {
    let dir = temp_dir("denied");
    let base = canned_server(vec![
        (403, r#"{"error":{"message":"You are not a member of this team","code":-32003,"data":{"code":"FORBIDDEN","httpStatus":403}}}"#.to_string()),
    ]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("wt")));
    match launch(session_request(row("s-403", Some("repo-403")), &["EXP-42"]), &deps).unwrap() {
        Prepared::Disabled(DisabledReason::TokenDenied { message }) => {
            assert!(message.contains("not a member"));
        }
        other => panic!("expected TokenDenied, got {other:?}"),
    }
}

/// EXP-690: plan mode OFF rides the classic bypass flag — every run
/// bypasses, there is nothing left to opt into.
#[test]
fn plan_mode_off_bypasses_permissions() {
    let dir = temp_dir("skip-flag");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let base = canned_server(repo_calls());
    let deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    let mut picked = row("s-bypass", Some("repo-bypass"));
    picked.plan_mode = false;
    picked.effort = Some("xhigh".to_string());
    let prepared = ready(launch(session_request(picked, &["EXP-42"]), &deps));
    assert_eq!(prepared.acp.options.model, "fable");
    assert_eq!(prepared.acp.options.effort, "xhigh");
    assert!(!prepared.acp.options.plan_mode);
    assert!(prepared.bypass_permissions);
    assert!(!prepared.plan_mode);
}

/// EXP-201: a CODEX session writes NO `.exp-mcp.json` (the raw key rides
/// only the spawn env as EXP_MCP_TOKEN), and titles the tab `codex · …`.
#[test]
fn prepare_codex_full_sequence() {
    let dir = temp_dir("codex-happy");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let base = canned_server(repo_calls());
    let deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    let mut codex = row("sess-1", Some("repo-codex"));
    codex.cli = Some("codex".to_string());
    codex.model = Some("gpt-6-luna".to_string());
    codex.effort = Some("high".to_string());

    let prepared = ready(launch(session_request(codex, &["EXP-42"]), &deps));
    assert_eq!(prepared.tab_title, "codex · Code review");
    assert_eq!(prepared.spawn.program, deps.settings.codex_path);
    assert!(!worktree.join(".exp-mcp.json").exists());
    assert!(prepared.spawn.args.is_empty(), "{:?}", prepared.spawn.args);
    match &prepared.acp.mcp {
        AgentMcp::CodexOverrides { url, session_id } => {
            assert_eq!(url, &mcp_url(&base));
            assert_eq!(session_id.as_deref(), Some("sess-1"));
        }
        other => panic!("expected the codex MCP posture, got {other:?}"),
    }
    assert!(prepared
        .spawn
        .env
        .contains(&("EXP_MCP_TOKEN".to_string(), "expu_seeded".to_string())));
    assert!(prepared.bypass_permissions, "codex never plans");
    assert_eq!(prepared.acp.options.model, "gpt-6-luna");
    assert_eq!(prepared.acp.options.effort, "high");
    // EXP-443: the per-session originator is minted and stamped into the
    // spawn env for rollout discovery.
    assert_eq!(prepared.claude_session_id, None);
    let originator = crate::argv::codex_session_originator("sess-1");
    assert_eq!(prepared.codex_originator.as_deref(), Some(originator.as_str()));
    assert_eq!(prepared.codex_resume_id, None);
    assert!(prepared
        .spawn
        .env
        .contains(&(crate::argv::CODEX_ORIGINATOR_ENV.to_string(), originator)));
}

/// EXP-478: `prepare` gates the clone from before the worktree exists,
/// and the hold rides the `PreparedLaunch` until the caller drops it.
#[test]
fn prepare_takes_the_launch_gate_hold_until_dropped() {
    let dir = temp_dir("launch-gate");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let base = canned_server(repo_calls());
    let deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    let prepared = ready(launch(session_request(row("s-gate", Some("repo-gate")), &["EXP-42"]), &deps));
    let clone = prepared.clone.clone();
    assert!(prepared.launch_hold.is_some());
    assert!(
        crate::launch_gate::try_exclusive(&clone, || ()).is_none(),
        "the prune must be refused while the launch is in flight"
    );
    drop(prepared);
    assert!(
        crate::launch_gate::try_exclusive(&clone, || ()).is_some(),
        "dropping the prepared launch releases the gate"
    );
}

/// §7.2: the first session ever on a machine mints the hidden personal
/// key (after the token mint, before the branch report), stores it, and
/// the spawn env carries the fresh key.
#[test]
fn first_session_auto_mints_the_hidden_personal_key() {
    let dir = temp_dir("auto-mint");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let base = canned_server(vec![
        (200, TOKEN_OK.to_string()),
        (200, MINT_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    deps.token_store.delete("acct", SecretKind::PersonalApiKey);
    assert_eq!(deps.token_store.get("acct", SecretKind::PersonalApiKey), None);

    let prepared = ready(launch(session_request(row("sess-1", Some("repo-mint")), &["EXP-42"]), &deps));
    assert_eq!(prepared.session_id, "sess-1");
    assert_eq!(
        deps.token_store.get("acct", SecretKind::PersonalApiKey).as_deref(),
        Some("expu_minted_runtime")
    );
    assert_eq!(
        deps.token_store.get("acct", SecretKind::PersonalApiKeyId).as_deref(),
        Some("key-9")
    );
    assert!(!worktree.join(".exp-mcp.json").exists());
    assert!(prepared
        .spawn
        .env
        .contains(&(MCP_TOKEN_ENV.to_string(), "expu_minted_runtime".to_string())));
}

/// §7.6: N sessions = N worktrees/branches (per-launch state never
/// bleeds across sessions).
#[test]
fn two_sessions_prepare_into_isolated_worktrees() {
    let dir = temp_dir("concurrent-prep");
    let wt_a = dir.0.join("wt-a");
    let wt_b = dir.0.join("wt-b");
    fs::create_dir_all(&wt_a).unwrap();
    fs::create_dir_all(&wt_b).unwrap();
    let launch_one = |identifier: &str, session: &str, worktree: &PathBuf| {
        let base = canned_server(repo_calls());
        let deps = make_deps(&base, &dir.0, fake_worktrees(worktree));
        ready(launch(session_request(row(session, Some("repo-pair")), &[identifier]), &deps))
    };
    let a = launch_one("EXP-1", "sess-a", &wt_a);
    let b = launch_one("EXP-2", "sess-b", &wt_b);
    assert_eq!(a.branch, "exp/EXP-1");
    assert_eq!(b.branch, "exp/EXP-2");
    assert_ne!(a.worktree, b.worktree);
    assert_ne!(a.session_id, b.session_id);
    assert_eq!(a.tab_title, "claude · Code review");
    assert_eq!(b.tab_title, "claude · Code review");
    assert_eq!(a.spawn.cwd.as_deref(), Some(wt_a.as_path()));
    assert_eq!(b.spawn.cwd.as_deref(), Some(wt_b.as_path()));
}

/// EXP-773: the EXP-474 ignore guard belongs to the FILE-writing arm — the
/// agent SHELL. A repo whose committed `.gitignore` re-includes
/// `.exp-mcp.json` still refuses a shell there, but a session writes no
/// file at all (the key rides the child env), so it must launch.
#[cfg(unix)]
#[test]
fn the_key_file_guard_gates_the_agent_shell_only() {
    let dir = temp_dir("guard-transport");
    let worktree = dir.0.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&worktree)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    };
    git(&["init", "--quiet", "-b", "main"]);
    fs::write(worktree.join(".gitignore"), "!.exp-mcp.json\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "reinclude"]);

    guard_agent_mcp(CodingAgent::Claude, &worktree, false)
        .expect("a session has no file to guard");
    let direct = guard_agent_mcp(CodingAgent::Claude, &worktree, true).unwrap_err();
    assert!(matches!(direct, CodingError::Git(_)), "wrong error: {direct:?}");

    let base = canned_server(repo_calls());
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&worktree));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    ready(launch(session_request(row("s-guard", Some("repo-guard")), &["EXP-42"]), &deps));
    assert!(!worktree.join(crate::mcp_json::MCP_JSON_FILE).exists());
}

// ---- EXP-792: the team servers ----

/// A pick the member cannot use (here: the resolve call fails outright)
/// never refuses a launch: the resolver warns and hands back no servers.
/// The call names the row and no ids — the pick lives on the row.
#[test]
fn an_unusable_mcp_pick_degrades_to_a_warning_never_a_blocker() {
    let dir = temp_dir("mcp-degraded");
    let (base, captured) =
        canned_server_recording(vec![(500, r#"{"error":{"message":"boom"}}"#.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let resolved = resolve_mcp_servers(&deps, "sess-1");
    assert!(resolved.servers.is_empty() && resolved.env.is_empty());
    assert_eq!(resolved.warnings.len(), 1, "{:?}", resolved.warnings);
    let requests = captured.lock().unwrap();
    assert!(requests[0].contains("mcpServers.resolveForLaunch"));
    assert!(!requests[0].contains("serverIds"), "{}", requests[0]);
    assert!(
        requests[0].to_ascii_lowercase().contains("x-exp-session-id: sess-1"),
        "{}",
        requests[0]
    );
}

/// The warning RIDES the prepared launch so the hosts can show it; the
/// run still prepares, with only the device's own code-mode server.
#[cfg(unix)]
#[test]
fn a_skipped_mcp_pick_rides_the_prepared_launch() {
    let dir = temp_dir("mcp-degraded-prepared");
    let base = canned_server(vec![(
        200,
        r#"{"result":{"data":{"servers":[],"skipped":[{"id":"srv-9","name":"Linear","reason":"not connected"}],"warnings":[]}}}"#.to_string(),
    )]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    let prepared = ready(launch(session_request(row("s-skip", None), &[]), &deps));
    assert_eq!(
        prepared.mcp_warnings,
        vec![
            "MCP server Linear: not connected; starting without it. Connect it in Settings → MCP servers."
                .to_string()
        ]
    );
    let names: Vec<&str> = prepared.acp.servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["codemode"]);
    assert_eq!(prepared.acp.servers[0].token_env.as_deref(), Some(codemode::TOKEN_ENV));
    assert!(!prepared.acp.mcp_secrets.is_empty());
    // S-3: the codemode server explains itself; no playbook section.
    assert!(!prepared.acp.system_append.contains("# Code mode"));
}

// ---- EXP-1158: the last used stamp ----

/// Only a chat ROOT a person sent stamps last used — with the account
/// they NAMED, or the agent alone. A child (an agent's), a team agent's
/// channel and every resume never do.
#[test]
fn a_person_started_root_stamps_last_used_and_nothing_else_does() {
    let options = |account: Option<&str>| LaunchOptions {
        agent: CodingAgent::Codex,
        account: account.map(str::to_string),
        ..base_options()
    };
    let root = PrepareRequest::Session(session_request(row("s-root", None), &[]));
    assert_eq!(
        last_used_stamp(&root, &options(Some(" 0a1b2c3d "))),
        Some(LastUsedStamp { agent: CodingAgent::Codex, account: Some("0a1b2c3d".to_string()) })
    );
    assert_eq!(
        last_used_stamp(&root, &options(None)),
        Some(LastUsedStamp { agent: CodingAgent::Codex, account: None })
    );
    let mut child_row = row("s-child", None);
    child_row.parent_id = Some("s-root".to_string());
    let child = PrepareRequest::Session(session_request(child_row, &[]));
    assert_eq!(last_used_stamp(&child, &options(Some("0a1b2c3d"))), None);
    let mut agent_row = row("s-agent", None);
    agent_row.agent_id = Some("ag-1".to_string());
    let agent = PrepareRequest::Session(session_request(agent_row, &[]));
    assert_eq!(last_used_stamp(&agent, &options(None)), None);
    let dir = temp_dir("stamp-resume");
    let mut resumed = session_request(row("sess-old", None), &[]);
    resumed.resume = Some(ResumeRun {
        record: resume_record(&dir.0, "sess-old"),
        prompt: "go on".to_string(),
        message_id: None,
        reconfigure: None,
        fresh: false,
    });
    assert_eq!(last_used_stamp(&PrepareRequest::Session(resumed), &options(None)), None);
}


/// The stamp writes the login pointer and `defaultAgent`; the retired
/// `system` clears the pointer (back to the first profile).
#[test]
fn the_stamp_records_the_login_and_the_agent() {
    let dir = temp_dir("stamp-apply");
    let first = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    let work = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    apply_last_used_stamp(
        &LastUsedStamp { agent: CodingAgent::Codex, account: Some(work.id.clone()) },
        &dir.0,
    );
    assert_eq!(crate::agent_profiles::active_profile(&dir.0, CodingAgent::Codex), Some(work.id.clone()));
    let path = Settings::default_path(&dir.0);
    assert_eq!(Settings::load(&path).default_agent, CodingAgent::Codex);
    // An agent-only stamp leaves the login alone.
    apply_last_used_stamp(&LastUsedStamp { agent: CodingAgent::Codex, account: None }, &dir.0);
    assert_eq!(crate::agent_profiles::active_profile(&dir.0, CodingAgent::Codex), Some(work.id.clone()));
    apply_last_used_stamp(
        &LastUsedStamp { agent: CodingAgent::Claude, account: Some("system".to_string()) },
        &dir.0,
    );
    assert_eq!(Settings::load(&path).default_agent, CodingAgent::Claude);
    apply_last_used_stamp(
        &LastUsedStamp { agent: CodingAgent::Codex, account: Some("system".to_string()) },
        &dir.0,
    );
    assert_eq!(crate::agent_profiles::active_profile(&dir.0, CodingAgent::Codex), Some(first.id));
}


#[test]
fn default_device_label_is_never_empty() {
    assert!(!default_device_label().trim().is_empty());
}

fn agent_shell_request(cwd_override: Option<PathBuf>) -> AgentShellRequest {
    AgentShellRequest {
        options: LaunchOptions {
            agent: CodingAgent::Claude,
            model: "fable".to_string(),
            effort: String::new(),
            plan_mode: false,
            subagent_model: String::new(),
            mcp_server_ids: Vec::new(),
            account: None,
            computer_use: None,
            computer_place: Default::default(),
        },
        repository_id: "repo-1".to_string(),
        full_name: "acme/web".to_string(),
        cwd_override,
        team_id: None,
    }
}

/// EXP-369: a pinned worktree becomes the agent's cwd (and with it the
/// `.exp-mcp.json` target); without one the trunk clone is.
#[test]
fn agent_shell_runs_in_the_pinned_worktree_when_given_one() {
    let clone = PathBuf::from("/repos/acme/web");
    let worktree = PathBuf::from("/repos/acme/web.worktrees/exp-EXP-42");

    assert_eq!(agent_shell_cwd(&agent_shell_request(None), &clone), clone);
    assert_eq!(
        agent_shell_cwd(&agent_shell_request(Some(worktree.clone())), &clone),
        worktree
    );
}

/// The tab title names the worktree for a pinned run (every worktree of a
/// repo would otherwise render the same chip) and the repo otherwise.
#[test]
fn agent_shell_tab_title_names_the_worktree_then_the_repo() {
    let clone = PathBuf::from("/repos/acme/web");
    let worktree = PathBuf::from("/repos/acme/web.worktrees/exp-EXP-42");
    assert_eq!(
        agent_shell_tab_title(CodingAgent::Claude, &agent_shell_request(None), &clone),
        "claude · web"
    );
    assert_eq!(
        agent_shell_tab_title(
            CodingAgent::Codex,
            &agent_shell_request(Some(worktree.clone())),
            &worktree
        ),
        "codex · exp-EXP-42"
    );
}

// ---- EXP-792: team MCP servers ----

/// The two-server pick: an OAuth http server whose bearer rides
/// `${EXP_MCP_TOKEN_1}` and a stdio server with a typed env value.
fn two_servers() -> Vec<McpServerWire> {
    use crate::argv::McpWireTransport;
    vec![
        McpServerWire {
            id: "srv-1".to_string(),
            name: "linear".to_string(),
            transport: McpWireTransport::Http {
                url: "https://mcp.linear.app/mcp".to_string(),
            },
            headers: vec![("Authorization".to_string(), "Bearer ${EXP_MCP_TOKEN_1}".to_string())],
            token_env: Some("EXP_MCP_TOKEN_1".to_string()),
            env: Vec::new(),
            actor: None,
        },
        McpServerWire {
            id: "srv-2".to_string(),
            name: "github".to_string(),
            transport: McpWireTransport::Stdio {
                command: "npx".to_string(),
                args: vec!["-y".to_string(), "@acme/github-mcp".to_string()],
            },
            headers: Vec::new(),
            token_env: None,
            env: vec![("GITHUB_TOKEN".to_string(), "${GITHUB_TOKEN}".to_string())],
            actor: None,
        },
    ]
}

fn resolved_two() -> ResolvedMcp {
    ResolvedMcp {
        servers: two_servers(),
        env: vec![
            ("EXP_MCP_TOKEN_1".to_string(), "oauth-access-token-value-1".to_string()),
            ("GITHUB_TOKEN".to_string(), "ghp_typed_value_2".to_string()),
        ],
        warnings: Vec::new(),
        members: Vec::new(),
        pick: None,
        ..ResolvedMcp::default()
    }
}

/// Every resolved pair lands in the spawn env; the server LIST never
/// does (claude and codex both carry it in their own config), and no
/// value ever reaches the env under a name the agent could print.
#[test]
fn apply_mcp_server_env_lands_every_resolved_pair() {
    let resolved = resolved_two();
    let spawn = apply_mcp_server_env(SpawnSpec::new("agent"), &resolved);
    let env = |name: &str| {
        spawn
            .env
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(env("EXP_MCP_TOKEN_1"), Some("oauth-access-token-value-1"));
    assert_eq!(env("GITHUB_TOKEN"), Some("ghp_typed_value_2"));
    // An empty pick adds nothing at all — the pre-792 env, byte for byte.
    let bare = apply_mcp_server_env(SpawnSpec::new("agent"), &ResolvedMcp::default());
    assert!(bare.env.is_empty());
}

/// The launch's secret set reaches the engine as a value that never
/// prints, and comes back out as the redactor's exact-match entries.
#[test]
fn mcp_secrets_never_print_but_round_trip() {
    let secrets = McpSecrets::new(resolved_two().secret_values());
    assert_eq!(format!("{secrets:?}"), "McpSecrets(<2 redacted>)");
    assert_eq!(secrets.len(), 2);
    assert!(!secrets.is_empty());
    assert_eq!(
        secrets.into_vec(),
        vec!["oauth-access-token-value-1".to_string(), "ghp_typed_value_2".to_string()]
    );
    assert!(McpSecrets::default().is_empty());
}


// ---- EXP-1292: the native resume of the SAME row ----

/// A repo-LESS recorded session — the shortest resume path (no token,
/// no git), so the tests below exercise identity + wire, not plumbing.
fn resume_record(dir: &Path, session_id: &str) -> RunRecord {
    let cwd = dir.join("scratch");
    fs::create_dir_all(&cwd).unwrap();
    RunRecord {
        session_id: session_id.to_string(),
        account_id: "acct".to_string(),
        agent: CodingAgent::Claude,
        kind: RunKind::Thread,
        team_id: "ws-1".to_string(),
        issues: Vec::new(),
        title: Some("Code review".to_string()),
        cwd,
        clone: None,
        repo: None,
        repository_id: None,
        branch: None,
        base_branch: None,
        claude_session_id: Some("claude-1".to_string()),
        codex_originator: None,
        model: "fable".to_string(),
        effort: String::new(),
        recorded_at: crate::run_registry::now_secs(),
        extra: std::collections::BTreeMap::new(),
        transport: None,
        acp_session_id: None,
        agent_native_session_id: None,
        acp_child_pid: None,
        host_pid: None,
    }
}

const MESSAGE: &str = "Please also fix the flaky test.";

/// The resume of `record`'s own row, woken by [`MESSAGE`].
fn resume_request(record: RunRecord) -> SessionLaunchRequest {
    let mut row = row(&record.session_id, record.repository_id.as_deref());
    row.plan_mode = false;
    let mut req = session_request(row, &[]);
    req.resume = Some(ResumeRun {
        record,
        prompt: MESSAGE.to_string(),
        message_id: Some("msg-1".to_string()),
        reconfigure: None,
        fresh: false,
    });
    req
}

fn seed_transcript(dir: &Path, deps: &mut CodingDeps, id: &str) {
    let projects = dir.join("claude-projects");
    // The dir name is claude's business (EXP-761: capped + hashed on a
    // long cwd); the launcher finds the file by session id alone.
    let project_dir = projects.join("-Users-u-some-long-worktree-path--71h4ur");
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(project_dir.join(format!("{id}.jsonl")), "{\"turn\":1}\n").unwrap();
    deps.claude_projects_root = Some(projects);
}

/// EXP-746 (D8): a session recorded on the ACP path resumes into the
/// engine seeded with the recorded `session/load` handle, and the waking
/// message is the first turn — consumed once sent (its id rides along).
/// Same row, same record key: nothing server-side is created.
#[cfg(unix)]
#[test]
fn an_acp_resume_reopens_the_recorded_session_with_the_message() {
    let dir = temp_dir("resume-acp");
    let (base, captured) = canned_server_recording(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    let mut record = resume_record(&dir.0, "sess-old");
    record.transport = Some("acp".to_string());
    record.acp_session_id = Some("acp-42".to_string());

    let prepared = ready(launch(resume_request(record), &deps));
    assert_eq!(prepared.session_id, "sess-old", "the SAME row");
    assert_eq!(prepared.acp.resume, Some(ResumeSeed::Acp("acp-42".to_string())));
    assert_eq!(prepared.acp.prompt.as_deref(), Some(MESSAGE));
    assert_eq!(prepared.seed_message_id.as_deref(), Some("msg-1"));
    assert!(!prepared.plan_mode, "a resume never re-enters plan mode");
    assert!(prepared.bypass_permissions);
    assert_eq!(prepared.claude_session_id, None);
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[0].to_ascii_lowercase().contains("x-exp-session-id: sess-old"));
    // #EXP-1658: every resume re-resolves the skills, for the same row.
    assert!(requests[1].contains("skills.resolveForLaunch"));
    assert!(requests[1].to_ascii_lowercase().contains("x-exp-session-id: sess-old"));
    drop(requests);
    let record = crate::run_registry::get(&dir.0, "sess-old").expect("record");
    assert_eq!(record.acp_session_id.as_deref(), Some("acp-42"), "kept until the engine upserts");
    assert_eq!(record.host_pid, None);
}

/// A session whose conversation did NOT survive starts over from its
/// brief, with the waking message after it.
#[cfg(unix)]
#[test]
fn a_resume_without_a_conversation_reseeds_the_brief_and_the_message() {
    let dir = temp_dir("resume-fresh");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    deps.claude_projects_root = Some(dir.0.join("empty-projects"));
    let mut record = resume_record(&dir.0, "sess-old");
    record.transport = Some("acp".to_string());

    let prepared = ready(launch(resume_request(record), &deps));
    assert_eq!(prepared.acp.resume, None);
    assert_eq!(seed_prompt(&prepared), format!("{BRIEF}\n\n{MESSAGE}"));
    assert_eq!(prepared.seed_message_id.as_deref(), Some("msg-1"));
}

/// EXP-773: a session whose agent lost its ACP readiness has no terminal
/// to fall back to — the resume is REFUSED with the doctor's reason.
#[test]
fn a_resume_whose_agent_lost_acp_readiness_is_refused() {
    let dir = temp_dir("resume-acp-not-ready");
    let base = canned_server(vec![]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    // `git --version` never parses as a claude version, so the doctor
    // leaves `acp` unknown and the ACP gate refuses.
    deps.settings.claude_path = "git".to_string();
    let mut record = resume_record(&dir.0, "sess-old");
    record.transport = Some("acp".to_string());
    record.acp_session_id = Some("acp-42".to_string());
    let before = record.clone();
    crate::run_registry::record(&dir.0, record.clone());

    match launch(resume_request(record), &deps).unwrap() {
        Prepared::Disabled(DisabledReason::AcpUnavailable { label, .. }) => {
            assert_eq!(label, "Claude Code");
        }
        other => panic!("expected AcpUnavailable, got {other:?}"),
    }
    assert_eq!(crate::run_registry::get(&dir.0, "sess-old"), Some(before), "untouched");
}

/// The claude native path: the recorded transcript still exists (under a
/// hash-suffixed project dir), so the resume reopens THAT conversation
/// through the agent's own handle.
#[cfg(unix)]
#[test]
fn a_resume_reuses_the_recorded_claude_transcript() {
    let dir = temp_dir("resume-claude");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    seed_transcript(&dir.0, &mut deps, "claude-1");
    let record = resume_record(&dir.0, "sess-old");
    assert!(!record.is_acp(), "no ACP id to load");

    let prepared = ready(launch(resume_request(record), &deps));
    assert_eq!(prepared.acp.resume, Some(ResumeSeed::Native("claude-1".to_string())));
    assert_eq!(prepared.acp.prompt.as_deref(), Some(MESSAGE));
    let record = crate::run_registry::get(&dir.0, "sess-old").expect("record");
    assert_eq!(record.claude_session_id.as_deref(), Some("claude-1"));
}

/// EXP-1280: a plan approved "in a fresh context" waking a session with
/// no engine (a daemon restart) starts a NEW conversation — the
/// recorded transcript is not reopened, the brief and the approval seed
/// it — instead of silently keeping the old context.
#[cfg(unix)]
#[test]
fn a_fresh_approval_resume_starts_a_new_conversation() {
    let dir = temp_dir("resume-fresh");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    seed_transcript(&dir.0, &mut deps, "claude-1");
    let mut req = resume_request(resume_record(&dir.0, "sess-old"));
    req.resume.as_mut().unwrap().fresh = true;

    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.acp.resume, None, "no reopen: a fresh conversation");
    let prompt = prepared.acp.prompt.as_deref().unwrap_or_default();
    assert!(prompt.ends_with(MESSAGE), "{prompt}");
    assert!(prompt.len() > MESSAGE.len(), "seeded from the brief too: {prompt}");
    assert_eq!(prepared.seed_message_id.as_deref(), Some("msg-1"));
    // #EXP-1383: the old conversation's handles left the record, so no
    // later resume can reopen it.
    let record = crate::run_registry::get(&dir.0, "sess-old").expect("record");
    assert_eq!(record.claude_session_id, None);
    assert_eq!(record.acp_session_id, None);
    assert_eq!(record.agent_native_session_id, None);
}

/// #EXP-1383: an agent's `/new` restart = a fresh resume with an empty
/// prompt and the brief cleared by the pickup: NO seed turn at all, no
/// reopen, the system append rebuilt from the brief just fetched (the
/// current instructions), the old conversation's ids gone.
#[cfg(unix)]
#[test]
fn an_agent_restart_resume_seeds_nothing_and_takes_the_new_instructions() {
    let dir = temp_dir("resume-restart");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    deps.token_store
        .set("acct", SecretKind::AgentTeamKey("ws-1".to_string()), "expu_team_stored")
        .unwrap();
    seed_transcript(&dir.0, &mut deps, "claude-1");
    let mut record = resume_record(&dir.0, "agent-1");
    record.kind = RunKind::Agent;
    record.transport = Some("acp".to_string());
    record.acp_session_id = Some("acp-old".to_string());
    record.agent_native_session_id = Some("claude-1".to_string());
    let mut req = resume_request(record);
    req.session.agent_id = Some("ag-1".to_string());
    req.brief.brief = String::new();
    req.brief.agent_instructions = Some("The NEW instructions.".to_string());
    let resume = req.resume.as_mut().unwrap();
    resume.fresh = true;
    resume.prompt = String::new();
    resume.message_id = None;

    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.acp.resume, None, "a new CLI conversation");
    assert_eq!(prepared.acp.prompt, None, "no seed turn");
    assert_eq!(prepared.seed_message_id, None);
    // #EXP-2069: a resume carries the express layer last too.
    let append = &prepared.acp.system_append;
    assert!(crate::skill::split_express_layer(append).0.ends_with("The NEW instructions.\n"), "{append}");
    assert!(append.ends_with(&format!("{}\n", crate::skill::express_layer().trim_end())));
    assert!(prepared.acp.context_layers.express_bytes.is_some());
    let record = crate::run_registry::get(&dir.0, "agent-1").expect("record");
    assert_eq!((record.claude_session_id, record.acp_session_id, record.agent_native_session_id), (None, None, None));
    assert_eq!(record.kind, RunKind::Agent);
}

/// #EXP-2631 (`chat-express.json`): a root another session watches
/// (`sessions.brief` `unattended`) resumes without the express layer.
#[cfg(unix)]
#[test]
fn an_unattended_resume_carries_no_express_layer() {
    let dir = temp_dir("resume-unattended");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    let mut record = resume_record(&dir.0, "watched-1");
    record.transport = Some("acp".to_string());
    record.acp_session_id = Some("acp-old".to_string());
    let mut req = resume_request(record);
    req.brief.team_prompt = Some("Rules.".to_string());
    req.brief.unattended = true;

    let prepared = ready(launch(req, &deps));
    let append = &prepared.acp.system_append;
    assert!(!append.contains(domain::chat_express::CHAT_EXPRESS.prompt.preamble.as_str()), "{append}");
    assert_eq!(prepared.acp.context_layers.express_bytes, None);
    assert!(append.trim_end().ends_with("Rules."), "{append}");
}

/// EXP-1330: a `/btw` aside resumes with NO MCP servers — the team pick
/// is never resolved (no call), code mode and computer use stay off, so
/// nothing of the person's key is reachable from a side question; the
/// engine renders the claude config empty on top (`engine::aside`).
#[cfg(unix)]
#[test]
fn an_aside_resume_carries_no_mcp_servers() {
    let dir = temp_dir("resume-aside");
    let (base, captured) = canned_server_recording(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.settings.claude_path = acp_ready_claude_stub(&dir.0).to_string_lossy().into_owned();
    seed_transcript(&dir.0, &mut deps, "claude-1");
    let mut record = resume_record(&dir.0, "aside-1");
    record.set_aside_of("sess-parent");

    let prepared = ready(launch(resume_request(record), &deps));
    assert!(prepared.acp.servers.is_empty(), "{:?}", prepared.acp.servers);
    assert!(prepared.acp.mcp_secrets.is_empty());
    assert!(prepared.mcp_warnings.is_empty());
    assert!(!prepared.acp.system_append.contains("# Code mode"));
    assert!(captured.lock().unwrap().is_empty(), "an aside never resolves the team pick");
}

/// A person may change the model on a live session; the resume runs on
/// the row's pick and re-records it.
#[test]
fn a_resume_takes_the_rows_model() {
    let dir = temp_dir("resume-model");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let mut req = resume_request(resume_record(&dir.0, "sess-old"));
    req.session.model = Some("opus".to_string());
    req.session.effort = Some("high".to_string());
    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.acp.options.model, "opus");
    assert_eq!(prepared.acp.options.effort, "high");
    let record = crate::run_registry::get(&dir.0, "sess-old").expect("record");
    assert_eq!(record.model, "opus");
}

/// EXP-1669 (2026-11-03, the macbook): a session sent to a device whose
/// ACTIVE claude login sits at 100 % weekly starts on the sibling with
/// the most headroom, on every fresh launch through `prepare`: the
/// composer's pick naming the walled login, the device default (an
/// unpinned row resolves to the last used login), rotation off — and
/// the run's first turn says why.
#[test]
fn a_launch_on_the_walled_active_login_starts_on_the_most_headroom() {
    let dir = temp_dir("walled-active");
    let calls: Vec<(u16, String)> = (0..3)
        .flat_map(|_| [(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())])
        .collect();
    let base = canned_server(calls);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let walled = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let more = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let most = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    crate::agent_profiles::note_last_used(&dir.0, CodingAgent::Claude, &walled.id).unwrap();
    let mut cache = crate::usage_cache::load(&dir.0);
    let reset = (chrono::Utc::now() + chrono::Duration::hours(14)).to_rfc3339();
    for (id, weekly) in [(&walled.id, 100u8), (&more.id, 40), (&most.id, 33), (&crate::test_support::TEST_PROFILE.to_string(), 100)] {
        cache.insert(
            crate::usage_cache::entry_key("claude", id),
            crate::usage_cache::AgentCacheEntry {
                account: Some(crate::agent_accounts::AgentAccount { signed_in: true, ..Default::default() }),
                health: Some("ok".to_string()),
                usage: Some(crate::agent_usage::AgentUsage {
                    fetched_at: "NOW".to_string(),
                    stale: false,
                    windows: vec![crate::agent_usage::UsageWindow {
                        key: "weekly".to_string(),
                        label: "Week".to_string(),
                        percent: weekly,
                        resets_at: Some(reset.clone()),
                    }],
                }),
                ..Default::default()
            },
        );
    }
    crate::usage_cache::save(&dir.0, &cache);

    let cases = [("composer-pick", Some(walled.id.clone()), true), ("device-default", None, true), ("rotation-off", Some(walled.id.clone()), false)];
    for (id, account, auto_rotate) in cases {
        deps.settings.auto_rotate_accounts = auto_rotate;
        let mut session = row(id, None);
        session.account = account;
        let prepared = ready(launch(session_request(session, &[]), &deps));
        let record = crate::run_registry::get(&dir.0, id).expect("record");
        assert_eq!(record.account().as_deref(), Some(most.id.as_str()), "{id}");
        let pick = prepared.account_pick.as_ref().unwrap_or_else(|| panic!("{id}: no pick"));
        assert_eq!(pick.from, walled.id, "{id}");
        assert!(pick.message.contains("hit its weekly limit"), "{id}: {}", pick.message);
        assert!(seed_prompt(&prepared).starts_with(&pick.run_note()), "{id}");
    }
}

/// EXP-849 — an account SWITCH (claude only, `options.account` on a
/// resume): the resume runs on the target profile, the transcript is
/// HANDED OVER into that profile's own `projects` tree, no credential
/// travels, and (EXP-935) the continue instruction closes the turn.
/// EXP-1532 (#FEED-181): the start pick moved a walled launch onto the
/// login with the most headroom, which the usage cache still called
/// healthy but `auth status` found signed out — and the start died. Now
/// that verdict is stamped into the cache and the pick runs again.
#[test]
fn a_start_pick_on_a_signed_out_login_moves_to_the_next_working_one() {
    let dir = temp_dir("verified-pick");
    let walled = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let stale = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let working = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut cache = crate::usage_cache::load(&dir.0);
    let reset = (chrono::Utc::now() + chrono::Duration::days(2)).to_rfc3339();
    for (id, weekly) in [(&walled.id, 100u8), (&stale.id, 0), (&working.id, 30)] {
        cache.insert(
            crate::usage_cache::entry_key("claude", id),
            crate::usage_cache::AgentCacheEntry {
                account: Some(crate::agent_accounts::AgentAccount {
                    signed_in: true,
                    ..Default::default()
                }),
                health: Some("ok".to_string()),
                usage: Some(crate::agent_usage::AgentUsage {
                    fetched_at: "NOW".to_string(),
                    stale: false,
                    windows: vec![crate::agent_usage::UsageWindow {
                        key: "weekly".to_string(),
                        label: "Week".to_string(),
                        percent: weekly,
                        resets_at: Some(reset.clone()),
                    }],
                }),
                ..Default::default()
            },
        );
    }
    crate::usage_cache::save(&dir.0, &cache);

    let probed = std::cell::RefCell::new(Vec::new());
    let mut account = Some(walled.id.clone());
    let pick = pick_verified_account(&mut account, &dir.0, true, CodingAgent::Claude, None, &Vec::new, |id| {
        probed.borrow_mut().push(id.to_string());
        id == stale.id
    })
    .expect("moved off the walled login");
    assert_eq!(account.as_deref(), Some(working.id.as_str()));
    assert_eq!(pick.to, working.id);
    assert_eq!(*probed.borrow(), vec![stale.id.clone(), working.id.clone()]);
    let snapshot = crate::agent_usage::profile_usage_snapshot(CodingAgent::Claude, &dir.0);
    let row = snapshot.iter().find(|row| row.profile_id == stale.id).unwrap();
    assert!(!row.signed_in);
    assert_eq!(row.health, crate::agent_accounts::Health::SignedOut);

    // A PINNED login that is signed out moves too, rotation off or on.
    let mut account = Some(stale.id.clone());
    let pick = pick_verified_account(&mut account, &dir.0, false, CodingAgent::Claude, None, &Vec::new, |_| false)
        .expect("moved off the signed-out pin");
    assert_eq!(account.as_deref(), Some(working.id.as_str()));
    assert!(pick.message.ends_with("is signed out"), "{}", pick.message);
}

#[test]
fn a_resume_hands_the_transcript_to_the_target_account() {
    let dir = temp_dir("resume-switch");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    // The run happened on the AMBIENT login, whose tree the fixture root
    // stands in for.
    seed_transcript(&dir.0, &mut deps, "claude-1");
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let credential = dir.0.join("creds.json");
    fs::write(&credential, "secret").unwrap();

    let mut req = resume_request(resume_record(&dir.0, "sess-old"));
    req.options.account = Some(target.id.clone());
    let prepared = ready(launch(req, &deps));
    assert_eq!(prepared.acp.resume, Some(ResumeSeed::Native("claude-1".to_string())));
    let target_dir =
        crate::agent_profiles::profile_dir(&dir.0, CodingAgent::Claude, &target.id).unwrap();
    let handed = target_dir
        .join("projects")
        .join("-Users-u-some-long-worktree-path--71h4ur")
        .join("claude-1.jsonl");
    assert_eq!(fs::read_to_string(&handed).unwrap(), "{\"turn\":1}\n");
    assert!(!target_dir.join("creds.json").exists());
    assert!(!target_dir.join(".credentials.json").exists());
    assert_eq!(fs::read_to_string(&credential).unwrap(), "secret");
    assert!(prepared
        .spawn
        .env
        .iter()
        .any(|(key, value)| key == "CLAUDE_CONFIG_DIR"
            && value == &target_dir.to_string_lossy().to_string()));
    let prompt = seed_prompt(&prepared);
    assert!(prompt.starts_with(MESSAGE), "{prompt}");
    assert!(prompt.ends_with(crate::prompt::ACCOUNT_SWITCH_CONTINUE_PROMPT), "{prompt}");
    // The next resume re-enters the login that now holds the transcript.
    let record = crate::run_registry::get(&dir.0, "sess-old").expect("record");
    assert_eq!(record.account().as_deref(), Some(target.id.as_str()));
}

/// EXP-1794 — two linked logins share one store: the hand-over finds the
/// transcript already in the target's tree and never copies a file onto
/// itself; the projects root of either login IS the store.
#[test]
fn linked_logins_hand_over_nothing() {
    let dir = temp_dir("store-switch");
    let base = canned_server(vec![]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let a = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let b = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let a_dir = crate::agent_profiles::profile_dir(&dir.0, CodingAgent::Claude, &a.id).unwrap();
    let b_dir = crate::agent_profiles::profile_dir(&dir.0, CodingAgent::Claude, &b.id).unwrap();
    let store = dir.0.join("agents").join("claude").join("store").join("projects");
    assert_eq!(claude_projects_root_in(&deps, Some(&a_dir)), Some(store.clone()));
    assert_eq!(claude_projects_root_in(&deps, Some(&b_dir)), Some(store.clone()));
    let transcript = a_dir.join("projects").join("-repo").join("claude-1.jsonl");
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(&transcript, "{\"turn\":1}\n").unwrap();
    assert!(copy_claude_transcript(&deps, Some(&a_dir), Some(&b_dir), "claude-1"));
    assert!(claude_transcript_exists_in(&deps, Some(&b_dir), "claude-1"));
    assert_eq!(fs::read_to_string(&transcript).unwrap(), "{\"turn\":1}\n");
    assert!(same_tree(&transcript, &b_dir.join("projects")));
}

/// EXP-1626 — PERSIST LOGIN: an account switch (a resume onto another
/// login, the rotation's path too) onto a PERSISTED profile runs on its
/// token (`CLAUDE_CODE_OAUTH_TOKEN`) beside the profile's config dir, and
/// the browser login the profile holds is left exactly as it was.
#[test]
fn an_account_switch_onto_a_persisted_login_runs_on_its_token() {
    let dir = temp_dir("resume-switch-persisted");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    seed_transcript(&dir.0, &mut deps, "claude-1");
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let target_dir =
        crate::agent_profiles::profile_dir(&dir.0, CodingAgent::Claude, &target.id).unwrap();
    let browser = r#"{"claudeAiOauth":{"accessToken":"at-browser","refreshToken":"rt-browser","expiresAt":1}}"#;
    fs::write(target_dir.join(".credentials.json"), browser).unwrap();
    crate::claude_token::write(
        &target_dir,
        &crate::claude_token::SetupToken::minted(
            "sk-ant-oat01-persisted".into(),
            chrono::Utc::now(),
            crate::claude_token::TOKEN_LIFETIME_SECS,
        ),
    )
    .unwrap();

    let mut req = resume_request(resume_record(&dir.0, "sess-old"));
    req.options.account = Some(target.id.clone());
    let prepared = ready(launch(req, &deps));
    assert!(prepared
        .spawn
        .env
        .contains(&(crate::claude_token::TOKEN_ENV.to_string(), "sk-ant-oat01-persisted".to_string())));
    assert!(prepared
        .spawn
        .env
        .contains(&("CLAUDE_CONFIG_DIR".to_string(), target_dir.to_string_lossy().into_owned())));
    assert_eq!(fs::read_to_string(target_dir.join(".credentials.json")).unwrap(), browser);
}

/// EXP-1626 — every spawn site goes through [`apply_account_env`] (a
/// fresh session, a resume, an account switch, an agent shell): a
/// PERSISTED profile (a browser login AND a valid token) always gets the
/// token env, a lapsed token none, codex never.
#[test]
fn a_persisted_profile_runs_on_its_token_whatever_its_browser_login_says() {
    let dir = temp_dir("persisted-env");
    let profile = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let home = crate::agent_profiles::profile_dir(&dir.0, CodingAgent::Claude, &profile.id).unwrap();
    // The browser login is long expired (its grant dead): irrelevant.
    fs::write(home.join(".credentials.json"), r#"{"claudeAiOauth":{"accessToken":"at","expiresAt":1}}"#).unwrap();
    let base = SpawnSpec::new("claude");
    let plain = apply_account_env(base.clone(), CodingAgent::Claude, &dir.0, Some(&profile.id));
    assert!(!plain.env.iter().any(|(key, _)| key == crate::claude_token::TOKEN_ENV));
    crate::claude_token::write(
        &home,
        &crate::claude_token::SetupToken::minted("sk-ant-oat01-p".into(), chrono::Utc::now(), 3_600),
    )
    .unwrap();
    let persisted = apply_account_env(base.clone(), CodingAgent::Claude, &dir.0, Some(&profile.id));
    assert!(persisted
        .env
        .contains(&(crate::claude_token::TOKEN_ENV.to_string(), "sk-ant-oat01-p".to_string())));
    assert_eq!(
        long_lived_env(&dir.0, CodingAgent::Claude, Some(&profile.id)),
        Some((crate::claude_token::TOKEN_ENV.to_string(), "sk-ant-oat01-p".to_string()))
    );
    assert_eq!(long_lived_env(&dir.0, CodingAgent::Codex, Some(&profile.id)), None);
    // A lapsed token is no token: the run falls back on the browser login.
    crate::claude_token::write(
        &home,
        &crate::claude_token::SetupToken::minted(
            "sk-ant-oat01-old".into(),
            chrono::Utc::now() - chrono::Duration::days(400),
            crate::claude_token::TOKEN_LIFETIME_SECS,
        ),
    )
    .unwrap();
    assert_eq!(long_lived_env(&dir.0, CodingAgent::Claude, Some(&profile.id)), None);
}

/// EXP-935: a switch with nothing to say, picked on the usage WALL,
/// still opens the turn itself (the walled work continues); the same
/// pick on an idle, unwalled session resumes idle — no turn of its own.
#[test]
fn an_account_switch_without_a_message_continues_only_a_walled_session() {
    for walled in [true, false] {
        let dir = temp_dir(if walled { "resume-switch-prompt" } else { "resume-switch-idle" });
        let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
        let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
        seed_transcript(&dir.0, &mut deps, "claude-1");
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut req = resume_request(resume_record(&dir.0, "sess-old"));
        req.options.account = Some(target.id.clone());
        if walled {
            req.session.blocked = Some(serde_json::json!({"kind": "rate_limit"}));
        }
        if let Some(resume) = req.resume.as_mut() {
            resume.prompt = String::new();
            resume.message_id = None;
        }
        let prepared = ready(launch(req, &deps));
        let expected = walled.then_some(crate::prompt::ACCOUNT_SWITCH_CONTINUE_PROMPT);
        assert_eq!(prepared.acp.prompt.as_deref(), expected, "walled = {walled}");
        assert_eq!(prepared.seed_message_id, None);
        // Either way the run now lives on the target login.
        let record = crate::run_registry::get(&dir.0, "sess-old").expect("record");
        assert_eq!(record.account().as_deref(), Some(target.id.as_str()));
    }
}

/// EXP-849 — the switches the launcher refuses outright, before it
/// touches anything: an account this machine does not have, and codex.
/// Naming the account the run already used is no switch at all.
#[test]
fn a_resume_refuses_a_switch_it_cannot_honor() {
    let dir = temp_dir("resume-switch-refused");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));

    let mut req = resume_request(resume_record(&dir.0, "sess-old"));
    req.options.account = Some("deadbeef".to_string());
    match launch(req, &deps).unwrap() {
        Prepared::Disabled(DisabledReason::AccountSwitchRefused { message }) => {
            assert!(message.contains("deadbeef"), "{message}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }

    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    let mut record = resume_record(&dir.0, "sess-old");
    record.agent = CodingAgent::Codex;
    let mut req = resume_request(record);
    req.options.account = Some(target.id);
    match launch(req, &deps).unwrap() {
        Prepared::Disabled(DisabledReason::AccountSwitchRefused { message }) => {
            assert!(message.to_lowercase().contains("codex"), "{message}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }

    let mut req = resume_request(resume_record(&dir.0, "sess-old"));
    req.options.account = Some("system".to_string());
    assert!(
        !matches!(
            launch(req, &deps),
            Ok(Prepared::Disabled(DisabledReason::AccountSwitchRefused { .. }))
        ),
        "same-account resume must not be refused"
    );
}

/// A REPO-BACKED workspace with no recorded branch has nothing to
/// re-create from — the resume refuses rather than spawn in a
/// fabricated directory.
#[test]
fn a_resume_refuses_a_missing_branchless_workspace() {
    let dir = temp_dir("resume-gone");
    let base = canned_server(vec![]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let mut record = resume_record(&dir.0, "sess-old3");
    record.clone = Some(dir.0.join("clone"));
    record.cwd = dir.0.join("vanished");
    match launch(resume_request(record), &deps) {
        Err(CodingError::Io(message)) => {
            assert!(message.contains("workspace is gone"), "{message}");
        }
        other => panic!("expected the missing-workspace error, got {other:?}"),
    }
}

/// A session's worktree the prune reclaimed once its PR merged: the
/// resume re-creates it through the provider on the recorded branch,
/// spawns INTO it, and opens with the reclaimed-workspace note before
/// the message.
#[test]
fn a_resume_recreates_a_reclaimed_worktree() {
    let dir = temp_dir("resume-reclaimed");
    let (base, captured) = canned_server_recording(vec![
        (200, TOKEN_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let layout = dir.0.join("repos").join("acme").join("web.worktrees").join("session-1a2b3c4d");
    let worktrees = fake_worktrees(&layout);
    let mut deps = make_deps(&base, &dir.0, worktrees.clone());
    let mut record = resume_record(&dir.0, "sess-old5");
    record.cwd = layout.clone();
    record.clone = Some(dir.0.join("repos").join("acme").join("web"));
    record.repo = Some("acme/web".to_string());
    record.repository_id = Some("repo-resume-reclaimed".to_string());
    record.branch = Some("exp/session-1a2b3c4d".to_string());
    record.base_branch = Some("main".to_string());
    assert!(!layout.exists(), "the worktree is gone");
    assert!(record.resumable() && record.workspace_reclaimed());
    seed_transcript(&dir.0, &mut deps, "claude-1");

    let prepared = ready(launch(resume_request(record), &deps));
    let seen = worktrees.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0].1, "main");
    assert_eq!(seen[0].2, "exp/session-1a2b3c4d");
    assert_eq!(prepared.spawn.cwd.as_deref(), Some(layout.as_path()));
    assert_eq!(prepared.worktree, layout);
    assert_eq!(prepared.acp.resume, Some(ResumeSeed::Native("claude-1".to_string())));
    let prompt = seed_prompt(&prepared);
    assert!(prompt.starts_with("Your worktree was reclaimed"), "{prompt}");
    assert!(prompt.contains("`exp/session-1a2b3c4d` now starts fresh from `origin/main`"), "{prompt}");
    assert!(prompt.ends_with(MESSAGE), "{prompt}");
    assert!(!prompt.contains("acknowledge this in one line"), "{prompt}");
    assert_eq!(
        prepared.run_cleanup.as_ref().map(|c| c.worktree.clone()),
        Some(layout.clone())
    );
    assert_eq!(prepared.repository_id.as_deref(), Some("repo-resume-reclaimed"));
    assert!(captured.lock().unwrap()[0].contains("repositories.credentials"));
}

const HOSTED_TOKEN: &str = r#"{"result":{"data":{"remoteUrl":"exp://team/web","username":"x-access-token","token":"exp_secret","fullName":"team/web","defaultBranch":"main","expiresAt":"2026-07-03T12:55:00.000Z"}}}"#;

/// [`FakeWorktrees`] that follows a board, or refuses to.
struct Following {
    inner: Arc<FakeWorktrees>,
    refuse: bool,
    asked: std::sync::Mutex<Vec<(String, bool)>>,
}

impl WorktreeProvider for Following {
    fn prepare(
        &self,
        repos_root: &Path,
        full_name: &str,
        default_branch: &str,
        branch: &str,
        url: &TokenUrl,
        expires_at: Option<&str>,
        parked: Parked,
    ) -> Result<PathBuf, GitError> {
        self.inner.prepare(repos_root, full_name, default_branch, branch, url, expires_at, parked)
    }

    fn follow(&self, req: &FollowRequest) -> Result<Followed, GitError> {
        self.asked.lock().unwrap().push((req.address.to_string(), req.previous.is_some()));
        if self.refuse {
            return Err(GitError { op: "follow".to_string(), detail: "in doubt".to_string() });
        }
        Ok(Followed { created: CreatedWorktree { path: req.worktree.to_path_buf(), note: None }, fetched: false })
    }
}

/// #EXP-2863: the row names the repository its board moved to: the resume
/// follows, the record keeps its own repository (the shared checkout's) and
/// no refresher gets either. In doubt it resumes exactly as recorded.
#[test]
fn a_resume_follows_its_board_or_stays_as_recorded() {
    const MOVED: &str = r#"{"error":{"message":"acme/web is archived for this team.","code":-32012,"data":{"code":"PRECONDITION_FAILED","httpStatus":412}}}"#;
    // (follow refused, old credentials to be had)
    for (n, (refuse, old)) in [(false, true), (false, false), (true, true), (true, false)].into_iter().enumerate() {
        let dir = temp_dir(&format!("resume-follow-{n}"));
        let (base, _captured) = canned_server_recording(vec![
            (200, HOSTED_TOKEN.to_string()),
            if old { (200, TOKEN_OK.to_string()) } else { (412, MOVED.to_string()) },
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let cwd = dir.0.join("repos").join("acme").join("web.worktrees").join("session-1a2b3c4d");
        fs::create_dir_all(&cwd).unwrap();
        let inner = fake_worktrees(&cwd);
        let provider = Arc::new(Following { inner: inner.clone(), refuse, asked: Default::default() });
        let mut deps = make_deps(&base, &dir.0, provider.clone());
        let mut record = resume_record(&dir.0, &format!("sess-follow-{n}"));
        record.cwd = cwd.clone();
        record.clone = Some(dir.0.join("repos").join("acme").join("web"));
        record.repo = Some("acme/web".to_string());
        record.repository_id = Some(format!("repo-follow-old-{n}"));
        record.branch = Some("exp/session-1a2b3c4d".to_string());
        record.base_branch = Some("main".to_string());
        seed_transcript(&dir.0, &mut deps, "claude-1");
        let session_id = record.session_id.clone();
        let mut req = resume_request(record);
        let hosted = format!("repo-follow-new-{n}");
        req.session.repository_id = Some(hosted.clone());

        let prepared = launch(req, &deps);
        assert_eq!(*provider.asked.lock().unwrap(), vec![("exp://team/web".to_string(), old)]);
        let as_recorded = inner.seen.lock().unwrap().clone();
        if refuse && !old {
            match prepared.unwrap() {
                Prepared::Disabled(DisabledReason::TokenDenied { message }) => assert!(message.contains("archived"), "{message}"),
                other => panic!("expected TokenDenied, got {other:?}"),
            }
            assert!(as_recorded.is_empty());
            continue;
        }
        let prepared = ready(prepared);
        assert_eq!(prepared.worktree, cwd);
        let stored = crate::run_registry::get(&deps.data_dir, &session_id).unwrap();
        assert_eq!(stored.repository_id, Some(format!("repo-follow-old-{n}")));
        if refuse {
            assert_eq!(as_recorded.len(), 1);
            assert_eq!(as_recorded[0].0, "acme/web");
            assert_eq!(prepared.repository_id, stored.repository_id);
            assert_eq!(stored.followed_repository(), None);
        } else {
            assert!(as_recorded.is_empty());
            assert_eq!(prepared.repository_id, None);
            assert_eq!(stored.followed_repository(), Some(hosted.as_str()));
        }
    }
}

/// A chat that follows its board already never goes back to the recorded
/// repository because the new one's credentials or address fail for a moment.
#[test]
fn a_following_resume_never_goes_back_by_an_error() {
    const DOWN: &str = r#"{"error":{"message":"down","code":-32603,"data":{"code":"INTERNAL_SERVER_ERROR","httpStatus":500}}}"#;
    for mint_fails in [true, false] {
        let dir = temp_dir(&format!("resume-following-{mint_fails}"));
        let base = canned_server(vec![
            if mint_fails { (500, DOWN.to_string()) } else { (200, HOSTED_TOKEN.to_string()) },
            (200, TOKEN_OK.to_string()),
        ]);
        let cwd = dir.0.join("repos").join("acme").join("web.worktrees").join("session-1a2b3c4d");
        fs::create_dir_all(&cwd).unwrap();
        let inner = fake_worktrees(&cwd);
        let provider = Arc::new(Following { inner: inner.clone(), refuse: true, asked: Default::default() });
        let deps = make_deps(&base, &dir.0, provider.clone());
        let mut record = resume_record(&dir.0, "sess-following");
        record.cwd = cwd.clone();
        record.clone = Some(dir.0.join("repos").join("acme").join("web"));
        record.repo = Some("acme/web".to_string());
        record.repository_id = Some(format!("repo-following-old-{mint_fails}"));
        record.branch = Some("exp/session-1a2b3c4d".to_string());
        let hosted = format!("repo-following-new-{mint_fails}");
        record.set_followed_repository(Some(&hosted));
        let mut req = resume_request(record);
        req.session.repository_id = Some(hosted);
        let failed = launch(req, &deps);
        assert!(failed.is_err(), "{failed:?}");
        assert!(inner.seen.lock().unwrap().is_empty(), "never prepared at the recorded repository");
    }
}

/// #EXP-1479: a reclaimed worktree resumed by a MESSAGE whose text reads
/// empty still carries the note, never "Nothing has been asked yet": a
/// person asked something. Only a resume no message woke waits unasked.
#[test]
fn a_reclaimed_resume_woken_by_a_message_never_says_nothing_was_asked() {
    for woken in [true, false] {
        let dir = temp_dir(if woken { "resume-reclaimed-woken" } else { "resume-reclaimed-alone" });
        let (base, _captured) = canned_server_recording(vec![
            (200, TOKEN_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let layout = dir.0.join("repos").join("acme").join("web.worktrees").join("session-9a8b7c6d");
        let mut deps = make_deps(&base, &dir.0, fake_worktrees(&layout));
        let mut record = resume_record(&dir.0, "sess-old6");
        record.cwd = layout.clone();
        record.clone = Some(dir.0.join("repos").join("acme").join("web"));
        record.repo = Some("acme/web".to_string());
        record.repository_id = Some("repo-resume-reclaimed".to_string());
        record.branch = Some("exp/session-9a8b7c6d".to_string());
        record.base_branch = Some("main".to_string());
        assert!(record.workspace_reclaimed());
        seed_transcript(&dir.0, &mut deps, "claude-1");
        let mut req = resume_request(record);
        let resume = req.resume.as_mut().unwrap();
        resume.prompt = String::new();
        if !woken {
            resume.message_id = None;
        }

        let prepared = ready(launch(req, &deps));
        let prompt = seed_prompt(&prepared);
        assert!(prompt.starts_with("Your worktree was reclaimed"), "{prompt}");
        assert_eq!(prompt.contains("Nothing has been asked yet"), !woken, "woken = {woken}: {prompt}");
    }
}

/// EXP-1536 A (#1560 review): a resume whose recorded folder the device
/// may not touch (here a broken gitlink, so the record still reads as
/// standing) runs in the sibling worktree the provider made, and the
/// provider's question opens its first turn.
#[test]
fn a_resume_beside_a_leftover_runs_there_and_asks_first() {
    struct Beside(PathBuf);
    impl WorktreeProvider for Beside {
        fn prepare(
            &self,
            _repos_root: &Path,
            _full_name: &str,
            _default_branch: &str,
            _branch: &str,
            _url: &TokenUrl,
            _expires_at: Option<&str>,
            _parked: Parked,
        ) -> Result<PathBuf, GitError> {
            panic!("the resume asks prepare_noted, so the note is never dropped");
        }
        fn prepare_noted(
            &self,
            _repos_root: &Path,
            _full_name: &str,
            _default_branch: &str,
            _branch: &str,
            _url: &TokenUrl,
            _expires_at: Option<&str>,
            parked: Parked,
        ) -> Result<CreatedWorktree, GitError> {
            assert_eq!(parked, Parked::Keep);
            fs::create_dir_all(&self.0).unwrap();
            Ok(CreatedWorktree { path: self.0.clone(), note: Some("ASK ABOUT THE LEFTOVER".to_string()) })
        }
    }
    let dir = temp_dir("resume-beside");
    let base = canned_server(vec![(200, TOKEN_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let layout = dir.0.join("repos").join("acme").join("web.worktrees").join("session-1a2b3c4d");
    fs::create_dir_all(&layout).unwrap();
    fs::write(layout.join(".git"), "gitdir: /nowhere/at/all\n").unwrap();
    let beside = layout.with_file_name("session-1a2b3c4d-2");
    let mut deps = make_deps(&base, &dir.0, Arc::new(Beside(beside.clone())));
    let mut record = resume_record(&dir.0, "sess-beside");
    record.cwd = layout.clone();
    record.clone = Some(dir.0.join("repos").join("acme").join("web"));
    record.repo = Some("acme/web".to_string());
    record.repository_id = Some("repo-resume-beside".to_string());
    record.branch = Some("exp/session-1a2b3c4d".to_string());
    record.base_branch = Some("main".to_string());
    assert!(!record.workspace_reclaimed(), "the broken gitlink reads as a standing worktree");
    seed_transcript(&dir.0, &mut deps, "claude-1");

    let prepared = ready(launch(resume_request(record), &deps));
    assert_eq!(prepared.spawn.cwd.as_deref(), Some(beside.as_path()));
    assert_eq!(prepared.worktree, beside);
    let prompt = seed_prompt(&prepared);
    assert!(prompt.starts_with("ASK ABOUT THE LEFTOVER"), "{prompt}");
    assert!(prompt.ends_with(MESSAGE), "{prompt}");
    assert!(layout.join(".git").exists(), "the leftover is untouched");
}

/// EXP-1292: a repo-less session's purged scratch dir is re-made where
/// it was (a team agent never ends, so its channel must survive one).
#[test]
fn a_resume_re_makes_a_purged_scratch_dir() {
    let dir = temp_dir("resume-scratch-purged");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    deps.claude_projects_root = Some(dir.0.join("empty-projects"));
    let record = resume_record(&dir.0, "sess-old4");
    let scratch = record.cwd.clone();
    fs::remove_dir_all(&scratch).unwrap();
    assert!(record.resumable());
    let prepared = ready(launch(resume_request(record), &deps));
    assert!(scratch.is_dir());
    assert_eq!(prepared.worktree, scratch);
}

// ---- EXP-1292: the end of a session's process ----

/// A chat's agent process is gone: `sessions.report{status: ended,
/// midTurn: false}` (FEED-160: a deliberate end, never guessed lost),
/// observed; an agent's: `{status: idle}`.
#[test]
fn end_and_idle_report_the_status() {
    let (base, captured) = canned_server_recording(vec![
        (200, REPORT_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("tok".into())));
    end_session(&trpc, "s-chat").expect("ended");
    idle_session(&trpc, "s-agent").expect("idled");
    let requests = captured.lock().unwrap();
    assert!(requests[0].starts_with("POST /api/trpc/sessions.report"));
    assert!(requests[0].ends_with(r#"{"sessionId":"s-chat","status":"ended","midTurn":false}"#), "{}", requests[0]);
    assert!(requests[1].ends_with(r#"{"sessionId":"s-agent","status":"idle","busy":false}"#), "{}", requests[1]);
}

/// Wave review of #1257: an idle written by a host that knows its device
/// names it (`deviceId`), so the server's stale-host guard (EXP-1252)
/// drops one from a device the row no longer names.
#[test]
fn an_idle_report_names_its_device() {
    let (base, captured) = canned_server_recording(vec![(200, REPORT_OK.to_string())]);
    let trpc = TrpcClient::new(&base, Arc::new(api::StaticToken("tok".into())));
    idle_session_on(&trpc, "s-agent", Some("dev-1")).expect("idled");
    let requests = captured.lock().unwrap();
    assert!(requests[0].starts_with("POST /api/trpc/sessions.report"));
    assert!(
        requests[0].ends_with(r#"{"sessionId":"s-agent","status":"idle","busy":false,"deviceId":"dev-1"}"#),
        "{}",
        requests[0]
    );
    assert_eq!(idle_report_on(None), idle_report());
}

// ---- EXP-1138: the gate judges the login the launch spends ----


// ---- EXP-1138: the gate judges the login the launch spends ----

/// Deps whose agent stubs answer sign-in per config dir
/// (`test_support::auth_stub`): the ambient login is always signed out,
/// a profile only with its marker.
#[cfg(unix)]
fn auth_deps(base: &str, dir: &Path) -> CodingDeps {
    let worktrees = Arc::new(FakeWorktrees {
        worktree: dir.join("unused"),
        seen: Default::default(),
    });
    let mut deps = make_deps(base, dir, worktrees);
    // Only the profiles each test creates.
    let _ = fs::remove_dir_all(dir.join("agents"));
    deps.settings.claude_path =
        crate::test_support::auth_stub(dir, "claude", "9.9.9 (Claude Code)");
    deps.settings.codex_path = crate::test_support::auth_stub(dir, "codex", "9.9.9");
    deps
}


fn codex_session(account: Option<&str>) -> SessionLaunchRequest {
    let mut codex = row("s-codex", None);
    codex.cli = Some("codex".to_string());
    codex.model = Some("gpt-6-luna".to_string());
    codex.effort = Some("high".to_string());
    codex.account = account.map(str::to_string);
    let mut req = session_request(codex, &[]);
    req.options = LaunchOptions {
        agent: CodingAgent::Codex,
        model: "gpt-6-luna".to_string(),
        ..base_options()
    };
    req
}

fn codex_home(dir: &Path, profile: &str) -> String {
    crate::agent_profiles::profile_dir(dir, CodingAgent::Codex, profile)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// A session naming no account lands on the signed-in profile — never
/// the ambient login. The retired `system` reads the same.
#[cfg(unix)]
#[test]
fn an_unnamed_launch_lands_on_the_signed_in_profile() {
    for account in [None, Some("system")] {
        let dir = temp_dir("gate-unnamed");
        let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
        let deps = auth_deps(&base, &dir.0);
        let work = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
        crate::test_support::sign_in_profile(&dir.0, CodingAgent::Codex, &work.id);

        let prepared = match launch(codex_session(account), &deps).unwrap() {
            Prepared::Ready(prepared) => prepared,
            other => panic!("{account:?}: expected Ready, got {other:?}"),
        };
        assert!(prepared
            .spawn
            .env
            .contains(&("CODEX_HOME".to_string(), codex_home(&dir.0, &work.id))));
        let record = crate::run_registry::get(&dir.0, "s-codex").expect("record");
        assert_eq!(record.account().as_deref(), Some(work.id.as_str()));
    }
}

/// EXP-1158: an UNNAMED launch whose LAST USED profile is signed out is
/// not refused on it — it lands on a login that is signed in. Naming that
/// profile is still refused by name.
#[cfg(unix)]
#[test]
fn an_unnamed_launch_skips_a_signed_out_last_used_profile() {
    let dir = temp_dir("gate-last-used-signed-out");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = auth_deps(&base, &dir.0);
    let work = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir.0, CodingAgent::Codex, &work.id).unwrap();
    crate::test_support::sign_in_profile(&dir.0, CodingAgent::Codex, &home.id);

    match launch(codex_session(Some(&work.id)), &deps).unwrap() {
        Prepared::Disabled(DisabledReason::DoctorFailed(_)) => {}
        other => panic!("expected DoctorFailed, got {other:?}"),
    }
    let prepared = match launch(codex_session(None), &deps).unwrap() {
        Prepared::Ready(prepared) => prepared,
        other => panic!("expected Ready, got {other:?}"),
    };
    assert!(prepared
        .spawn
        .env
        .contains(&("CODEX_HOME".to_string(), codex_home(&dir.0, &home.id))));
}

/// With NO signed-in profile there is nothing to run on: the agent's own
/// doctor check refuses before any network call.
#[cfg(unix)]
#[test]
fn no_signed_in_profile_refuses_the_launch() {
    let dir = temp_dir("gate-bare");
    let deps = auth_deps("http://127.0.0.1:1", &dir.0);
    match launch(session_request(row("s-bare", Some("repo-bare")), &["EXP-42"]), &deps).unwrap() {
        Prepared::Disabled(reason @ DisabledReason::DoctorFailed(_)) => {
            assert_eq!(
                reason.message(),
                "claude is installed but not signed in. Sign in from Settings → Agents, or from the Sign in button on the failed start."
            );
        }
        other => panic!("expected DoctorFailed, got {other:?}"),
    }
}

/// A session NAMING the signed-in profile starts inside that profile's dir.
#[cfg(unix)]
#[test]
fn a_named_signed_in_profile_launches_in_its_dir() {
    let dir = temp_dir("gate-profile");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = auth_deps(&base, &dir.0);
    let work = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    crate::test_support::sign_in_profile(&dir.0, CodingAgent::Codex, &work.id);
    let prepared = match launch(codex_session(Some(&work.id)), &deps).unwrap() {
        Prepared::Ready(prepared) => prepared,
        other => panic!("expected Ready, got {other:?}"),
    };
    assert!(prepared
        .spawn
        .env
        .contains(&("CODEX_HOME".to_string(), codex_home(&dir.0, &work.id))));
}

/// A named account that is signed out refuses by its email.
#[cfg(unix)]
#[test]
fn a_signed_out_named_account_refuses_the_launch() {
    let dir = temp_dir("gate-named-out");
    let deps = auth_deps("http://127.0.0.1:1", &dir.0);
    let work = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir.0, CodingAgent::Codex).unwrap();
    crate::agent_profiles::stamp_login(&dir.0, CodingAgent::Codex, &home.id, Some("h@acme.test"))
        .unwrap();
    crate::test_support::sign_in_profile(&dir.0, CodingAgent::Codex, &work.id);
    match launch(codex_session(Some(&home.id)), &deps).unwrap() {
        Prepared::Disabled(reason @ DisabledReason::DoctorFailed(_)) => {
            assert_eq!(
                reason.message(),
                "codex account h@acme.test is signed out on this machine. Sign in from Settings → Agents, or pick another account."
            );
        }
        other => panic!("expected DoctorFailed, got {other:?}"),
    }
}

/// A record that names no login (the retired ambient one) resumes on the
/// device's signed-in profile: it passes the gate rather than being
/// refused on a login no run may spend.
#[cfg(unix)]
#[test]
fn an_ambient_record_resumes_on_the_signed_in_profile() {
    let dir = temp_dir("gate-resume");
    let deps = auth_deps("http://127.0.0.1:1", &dir.0);
    let record = resume_record(&dir.0, "sess-old");
    assert_eq!(record.account(), None);
    let req = resume_request(record);
    if let Ok(Prepared::Disabled(reason)) = launch(req.clone(), &deps) {
        assert!(
            reason.message().starts_with("claude is installed but not signed in"),
            "no profile: refused for that, {}",
            reason.message()
        );
    }
    let work = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    crate::test_support::sign_in_profile(&dir.0, CodingAgent::Claude, &work.id);
    if let Ok(Prepared::Disabled(DisabledReason::DoctorFailed(failed))) = launch(req, &deps) {
        panic!("the resume must pass the gate: {:?}", failed.error);
    }
}

/// The agent shell takes the same rules as a session launch.
#[cfg(unix)]
#[test]
fn an_agent_shell_judges_its_login_like_a_session() {
    let dir = temp_dir("gate-shell");
    let deps = auth_deps("http://127.0.0.1:1", &dir.0);
    match prepare_agent_shell(&agent_shell_request(None), &deps).unwrap() {
        PreparedAgentShell::Disabled(reason @ DisabledReason::DoctorFailed(_)) => {
            assert!(
                reason.message().starts_with("claude is installed but not signed in"),
                "{}",
                reason.message()
            );
        }
        other => panic!("expected DoctorFailed, got {other:?}"),
    }
    let work = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    crate::test_support::sign_in_profile(&dir.0, CodingAgent::Claude, &work.id);
    match prepare_agent_shell(&agent_shell_request(None), &deps) {
        Err(CodingError::Api(ApiError::Transport { .. })) => {}
        other => {
            panic!("expected the launch to pass the gate and reach the network, got {other:?}")
        }
    }
}

/// #EXP-2372: the `repo_clone` payload; a repository is required.
#[test]
fn a_repo_clone_payload_names_its_repository() {
    let req = RepoCloneRequest::from_payload(&serde_json::json!({
        "repositoryId": "r-hello", "remote": "exp://acme/hello", "fullName": "acme/hello", "defaultBranch": "main",
    }))
    .unwrap();
    assert_eq!(
        req,
        RepoCloneRequest {
            repository_id: "r-hello".into(),
            remote: "exp://acme/hello".into(),
            full_name: "acme/hello".into(),
            default_branch: "main".into(),
        }
    );
    let bare = RepoCloneRequest::from_payload(&serde_json::json!({ "repositoryId": "r-1" })).unwrap();
    assert_eq!(bare.default_branch, "main");
    assert!(RepoCloneRequest::from_payload(&serde_json::json!({ "remote": "exp://acme/hello" })).is_none());
    assert!(RepoCloneRequest::from_payload(&serde_json::json!({ "repositoryId": " " })).is_none());
}

/// #EXP-2372: the clone mints its token first; an unreachable server fails
/// it before any git runs (nothing on disk).
#[cfg(unix)]
#[test]
fn a_repo_clone_without_a_token_fails_before_git() {
    let dir = temp_dir("repo-clone");
    let deps = auth_deps("http://127.0.0.1:1", &dir.0);
    let req = RepoCloneRequest::from_payload(&serde_json::json!({ "repositoryId": "r-clone-test-2372" })).unwrap();
    let root = dir.0.join("repos");
    match clone_repository(&deps.trpc, &root, &req) {
        Err(CodingError::Api(_)) => {}
        other => panic!("expected the token mint to fail, got {other:?}"),
    }
    assert!(!root.exists());
}

/// Part of #EXP-2584: a brief with team memories writes them into the
/// claude profile's memory dir for the run's repository (MEMORY.md rendered
/// from them) and the run syncs that dir; a brief without (an older
/// server) touches nothing.
#[test]
fn a_brief_with_memories_writes_the_profiles_memory_dir() {
    fn find(root: &Path, file: &str) -> Option<PathBuf> {
        for entry in fs::read_dir(root).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = find(&path, file) {
                    return Some(found);
                }
            } else if path.file_name().is_some_and(|n| n == file) {
                return Some(path);
            }
        }
        None
    }
    let dir = temp_dir("team-memory");
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let mut req = session_request(row("mem-0", None), &[]);
    ready(launch(req.clone(), &deps));
    assert!(find(&dir.0, "MEMORY.md").is_none(), "no memories, no dir");

    req.session = row("mem-1", None);
    req.brief.memories = Some(vec![runner_core::work::LaunchMemory {
        name: "ci".to_string(),
        description: "CI rules".to_string(),
        kind: "project".to_string(),
        body: "Run the gate.".to_string(),
        updated_at: "2026-12-08T10:00:00.000Z".to_string(),
    }]);
    let base = canned_server(vec![(200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let deps = make_deps(&base, &dir.0, fake_worktrees(&dir.0.join("unused")));
    let prepared = ready(launch(req, &deps));
    let file = find(&dir.0, "ci.md").expect("the memory file");
    assert!(file.starts_with(&dir.0), "inside the test's profile: {}", file.display());
    assert_eq!(file.parent().unwrap().file_name().unwrap(), "memory");
    assert_eq!(fs::read_to_string(file.with_file_name("MEMORY.md")).unwrap(), "- [ci](ci.md) — CI rules\n");
    assert!(!prepared.acp.system_append.contains("# Team memory"), "claude reads its own memory dir");
}
