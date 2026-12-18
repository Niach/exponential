//! `coding` — the Start-coding launcher (masterplan-v3 §3.1 / §07, DC-1).
//!
//! Phase 5 lands: git worktree creation via argv `git` (never `gh`, never a
//! git library), the `exp/<IDENTIFIER>` branch, ambient git auth via the
//! repo-local credential helper ([`git_credentials`] — EXP-73: `origin` stays
//! bare; the token is never logged — [`git_worktree::TokenUrl`] redacts, git
//! output is scrubbed), `.exp-mcp.json`, the seed prompt, the tooling doctor, the
//! coding settings (repos root / branch prefix / per-agent paths — never
//! a manual API-key field), and the agent spawn into the embedded
//! terminal. EXP-201/EXP-849: two agents — `claude` and `codex`
//! ([`agent::CodingAgent`]).
//!
//! ## The one entry point (§7.1)
//!
//! EXP-1292: every session is a `sessions` row; a `queued` one
//! naming this device is picked up off the shape ([`pickup`]), claimed, and
//! run through the SAME sequence:
//!
//! ```text
//! // background executor (blocking network + git I/O, gpui-free):
//! let prepared = coding::prepare(&PrepareRequest::Session(req), &deps)?;
//! // foreground:
//! match prepared {
//!     Prepared::Ready(p) => engine::start(p, ..)?,
//!     Prepared::Disabled(reason) => LaunchOutcome::Disabled { reason },
//! }
//! ```
//!
//! EXP-773: the in-process ACP engine (`crates/engine`) is the ONE host —
//! it owns the publisher, the activity vocabulary and the session's end.
//! `coding` deliberately depends on neither `engine` nor `steer` (§3.1
//! dependency direction).
//!
//! The eight steps, their failure surfaces (`DisabledReason` — never
//! falsely block, always explain), and the worktree layout are specified in
//! [`launcher`] / [`git_worktree`].

pub mod account_option;
// EXP-1082: the account-rotation seams EXP-1005 fills.
pub mod account_rotation;
pub mod agent;
pub mod agent_accounts;
pub mod agent_login;
pub mod agent_profiles;
pub mod agent_update;
pub mod agent_usage;
pub use eagent::atomic_config;
pub mod argv;
// #EXP-1618: the device pushes a session's branch and uncommitted work on its own.
pub mod auto_push;
pub mod cargo_target_gc;
pub mod disk_alert;
// #EXP-2518: keeps the floor free (unused triples, DerivedData, ended sessions' temp dirs).
pub mod disk_keeper;
pub mod claude_oauth;
// EXP-1533: a profile's long-lived `claude setup-token` login.
pub mod claude_token;
pub use eagent::claude_trust;
pub mod clone_manager;
/// #EXP-2285: the built-ins (`tools.local.*`) of a run's code-mode scripts.
pub mod codemode_local;
pub use eagent::codex_app_server;
pub use eagent::codex_sessions;
pub use eagent::codex_trust;
pub mod computer_place;
/// #EXP-2805 (c): the Computer use switch, effectively (held on macOS).
pub mod computer_switch;
/// #EXP-2827: the permission epoch and its canary (macOS).
pub mod tcc_epoch;
pub mod context_layout;
pub mod continue_attempts;
pub mod memory_wait;
// #EXP-2354: no new engine while the machine is short of memory.
pub mod memory_guard;
// #EXP-2351: the systemd-run shim on every run's PATH, and the units that escaped a run.
pub mod run_shim;
pub mod scope_escapes;
pub mod wall_resume;
pub mod device_doctor;
pub mod direct_inbox;
pub mod doctor;
pub mod express_blocks;
pub mod genui_tool;
pub mod git_credentials;
pub mod git_worktree;
pub mod history_peers;
pub mod inventory;
pub mod launch_defaults_sync;
pub mod launch_gate;
pub mod launcher;
/// #EXP-2582: the device job queue on this machine (lanes.json).
pub mod lane_queue;
pub mod leftover;
pub use eagent::lockfile;
pub mod managed_codex;
// EXP-1099: the rotating log file + the heartbeat failure policy.
pub mod logging;
// #EDE-293: offline = reconnect, wedged or broken = restart.
pub mod offline_watchdog;
pub mod old_screen_memory;
pub mod history_stats;
pub mod mcp_gateway;
pub mod mcp_json;
pub mod mcp_servers;
pub mod memory_index;
pub mod memory_sync;
pub mod memory_pressure;
pub mod process;
pub mod prompt;
/// #FEED-311: the person's own MCP clients on this device, sealed here.
pub mod client_mcp;
pub mod pickup;
/// #EXP-2791: the one path from an agent to a provider package's ops.
pub mod provider_mount;
pub mod prune;
pub mod remote_admin;
pub mod reaper;
pub mod ecode_helper;
pub mod run_cleanup;
pub mod run_registry;
pub mod scratch;
// #NEW-136: the issue search's one-shot translate call on the user's own claude login.
pub mod search_translate;
pub mod sealing;
pub mod scm;
pub mod stale_worktree;
pub mod upstream_revert_guard;
pub mod wip_save;
pub mod session_retention;
pub mod session_env;
/// #EXP-2231: teammates' sessions in a shared device's sandbox.
pub mod session_sandbox;
/// #EXP-2231: the git of a device sandbox's paths, in a git-only space.
pub mod git_space;
pub mod session_manifest;
pub mod session_teardown;
pub mod settings;
pub mod skill;
pub mod space_logins;
pub mod team_hub;
pub mod team_skills;
#[cfg(test)]
pub(crate) mod test_support;
pub mod token_cache;
pub mod token_refresh;
pub mod token_refresh_host;
pub mod trunk_state;
pub mod usage_cache;
pub mod usage_worker;
pub mod worktree_agents;
// EXP-1375: build-output prune, worktree prune + stale locks, the kept list, free disk.
pub mod worktree_guard;
pub mod worktree_lifecycle;

/// EXP-1196: the device's computer-use server, re-exported so the hosts
/// (engine, ui, cli) reach it through the launcher crate they already link.
pub use epilot as computer;
/// EXP-1236: the device's code-mode server, re-exported for the same reason.
/// #EXP-2805: the attacks on the local screen servers, as tests.
#[cfg(all(test, target_os = "linux"))]
mod local_endpoint_tests;
/// #EXP-2804: the eDE VM check of `use_screen` over the local endpoint.
#[cfg(all(test, target_os = "linux"))]
mod vm_local_endpoint;
pub use codemode;
/// #EXP-2805: the hosts' `main`s dispatch the local servers' relay
/// (`mcp_bridge::requested`) before anything else starts.
pub use emcp::local::bridge as mcp_bridge;
/// NEW-58: the voice device's screen memory, re-exported for the same reason.
pub use epilot_screen as screen;

pub use agent::{claude_model_alias, CodingAgent, CodingAgentExt};
pub use argv::{
    permission_args, shell_args, AgentMcp, LaunchOptions, McpServerWire, McpWireTransport,
    MCP_SESSION_ID_ENV, MCP_TOKEN_ENV,
};
pub use clone_manager::{AutoSyncOutcome, CloneEvent};
pub use context_layout::{CarriedBase, ContextLayers, ProjectMemoryFile};
pub use codex_sessions::default_codex_sessions_root;
pub use doctor::{
    device_caps, parse_claude_version, parse_codex_version, run_doctor,
    AgentAdvertisement, AgentLaunchDefaults, ClaudeAuthStatus, DoctorReport, Tool,
    ToolCheck, DEVICE_CAPS, MIN_CLAUDE_ACP_VERSION, RUN_CAPS, ClaudeAuthStatusExt, ToolMessages,
    MIN_CLAUDE_VERSION, MIN_CODEX_ACP_VERSION,
};
pub use agent_update::{update_agent, AgentUpdateOutcome, AGENT_UPDATE_COMMAND};
pub use account_option::{
    carried_account_option, flatten_accounts, last_used_account_option, parse_account_option_key, AccountLimits,
    AccountModelLimit, AccountOption,
};
pub use agent_accounts::{now_iso, AgentAccount, AgentAccounts, AgentProfileEntry, Health};
pub use agent_profiles::{profile_id, AgentProfile};
pub use agent_login::{login_plan, LoginPhase, LoginPlan, LoginProgress};
pub use agent_usage::{
    collect_if_due, force_collect, refresh_on_demand, AgentStatusPayload,
    AgentUsage, AgentUsageMap, UsageWindow,
};
pub use mcp_servers::ResolvedMcp;
pub use scm::{
    diff_status, CommitInfo, ConflictKind, ConflictState, DiffFile, DiffHunk, DiffLine,
    DiffLineKind, DiffStatus, FileChange, FileStatus, StatusSummary,
};
pub use git_credentials::{ensure_repo_auth, ensure_repo_auth_with_margin};
pub use token_cache::{token_cache, MintedToken, TokenCache};
pub use token_refresh_host::{clone_refreshers, CloneRefreshers, RefresherHold};
pub use trunk_state::TrunkState;
pub use git_worktree::{
    branch_name, clone_path, shell_cwd, worktree_path, GitError, TokenUrl,
};
pub use launch_gate::LaunchHold;
pub use launcher::{apply_account_env, set_session_end_observer};
pub use launcher::{
    claude_projects_root, claude_transcript_exists, context_layers_for, default_device_label,
    end_session, end_session_because, end_session_best_effort, end_session_lost, idle_session, idle_session_on, locate_claude_transcript, prepare,
    prepare_agent_shell, record_last_used, clone_repository, RepoCloneRequest, session_branch, session_label, session_launch_options, SteerAudience,
    AcpLaunch, ACP_TRANSPORT, AgentShellLaunch, AgentShellRequest, CodingDeps, CodingError,
    DisabledReason, GitWorktrees, LaunchOutcome, Prepared, PreparedAgentShell, PrepareRequest,
    PreparedLaunch, ResumeReconfigure, ResumeRun, ResumeSeed, SessionEndObserver, SessionLaunchRequest,
    WorktreeProvider, SESSION_BRANCH_PREFIX,
};
pub use run_cleanup::{
    finish_session_worktree, finish_session_worktree_retrying, finish_worktree, leftover_note, post_leftover_note, remove_if_clean,
    session_id8,
    CleanupOutcome, FinishOutcome, LiveHolders, RunCleanup, SkipReason as CleanupSkipReason,
    LEFTOVER_BRANCH_PREFIX,
};
pub use wip_save::{save_tracked_wip_commit, save_wip_commit, WipSave};
pub use mcp_json::{render_mcp_json, write_mcp_json, MCP_JSON_FILE};
pub use prune::{
    open_branches, prune_landed, OpenBranches, settle_sweep_report, sweep_stale_worktrees, sweep_stale_worktrees_if_due,
    PrunePolicy, PruneReport, SkipReason, SweepPolicy, SweepReport, SweptWorktree, SWEEP_INTERVAL,
    SWEEP_MAX_AGE,
};
pub use inventory::{
    inventory_fingerprint, scan_clones, scan_inventory, CloneRef, WorktreeInventoryEntry,
    MAX_REPORTED_WORKTREES,
};
pub use launch_defaults_sync::{
    defaults_fingerprint, read_marker, reconcile, write_marker, ReconcileAction, SyncMarker,
};
pub use remote_admin::{
    apply_defaults_patch, defaults_wire, local_defaults_wire, seed_defaults_wire, ComputerSwitchMove, ComputerSwitchWatch, display_push_pending, mark_display_pushed,
    overlay_launch_defaults, upgrade_display_pick, AgentDefaultsPatch, DefaultsPatch, DisplayPick,
};
pub use prompt::{reclaimed_workspace_note, ACCOUNT_SWITCH_CONTINUE_PROMPT};
pub use settings::Settings;
pub use token_refresh::{
    next_refresh_delay, refresh_clone_token, REFRESH_LEAD, TOKEN_REFRESH_RETRY,
};
pub use worktree_agents::{
    record_worktree_agent, record_worktree_agent_id, worktree_agents, AGENTS_FILE,
};

/// #EXP-2820: a host's `main`, FIRST (before any thread):
/// - started as the PTY trampoline ([`eagent::disclaim::TRAMPOLINE_ARG`]):
///   become the program disclaimed and never return;
/// - started in a hidden mode by anything but this same binary
///   ([`eagent::disclaim::SELF_ONLY_MODES`]: `open -a … --args __ecode-job`):
///   exit before reading anything;
/// - otherwise install the disclaiming hooks on every process emcp (stdio
///   MCP servers, code mode's `local.sh`) and eCode (git, CI steps, repo
///   commands) start.
///
/// On macOS these then answer for their own privacy requests, never with
/// this app's Screen Recording or Accessibility grant; without the hooks
/// emcp and eCode refuse to spawn there.
pub fn disclaim_agent_spawns() {
    eagent::disclaim::run_trampoline_if_asked();
    eagent::disclaim::refuse_stranger_modes();
    emcp::spawn_policy::install(eagent::disclaim::prepare_inherited);
    ecode::spawn_policy::install(ecode_spawn);
    genui_local::spawn_policy::install(eagent::disclaim::prepare_inherited);
    // #EXP-2791: the provider runtime's worker.
    eengine_provider::spawn_policy::install(|command, cleared| eagent::disclaim::prepare(command, base_env(cleared)));
}

fn base_env(cleared: bool) -> eagent::disclaim::BaseEnv {
    if cleared { eagent::disclaim::BaseEnv::Cleared } else { eagent::disclaim::BaseEnv::Inherited }
}

/// eCode's hook: disclaimed, and a git without its own `PATH` gets the one
/// with the `git-remote-exp` link (never on the app's own PATH on macOS).
fn ecode_spawn(command: &mut std::process::Command, cleared: bool) -> std::io::Result<()> {
    let has_path = command.get_envs().any(|(key, value)| key == "PATH" && value.is_some());
    if !cleared && !has_path {
        if let Some(path) = eagent::git_command::helper_path() {
            command.env("PATH", path);
        }
    }
    eagent::disclaim::prepare(command, base_env(cleared))
}
