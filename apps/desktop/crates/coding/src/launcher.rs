//! The Start-coding launcher (masterplan-v3 §7.1, DC-1) — ONE prepare
//! sequence for every session ([`PrepareRequest::Session`]): a chat
//! session, a team agent's channel, a child an agent started. A local start
//! and a remote one are the same thing now (EXP-1292): a
//! `queued` `sessions` row naming this device, picked up off the shape by
//! the host ([`crate::pickup`]), which CLAIMS it (`sessions.claim`) and
//! fetches its `sessions.brief` BEFORE calling [`prepare`]. The launcher
//! never creates a server row — the row exists before the device sees it.
//!
//! Split to match gpui's threading model while keeping one code path:
//!
//! 1. [`prepare`] — doctor → workspace (worktree on the session's branch, or
//!    a scratch dir for a repo-less session) → `sessions.report{branch}` →
//!    MCP wiring → the brief as the seed prompt. **Blocking network and git
//!    I/O, gpui-free** — run it on the background executor. Returns either a
//!    [`PreparedLaunch`] or a [`DisabledReason`] (never falsely block,
//!    always explain — none of these are errors/panics).
//! 2. The host hands the [`PreparedLaunch`] to the ACP engine
//!    (`engine::start`), which owns the session from there: its turns, its
//!    `sessions.report` state and its end.
//!
//! The launcher never touches PTYs and never talks to the steer relay (§3.1:
//! `coding` does not depend on `steer`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use api::error::ApiError;
use runner_core::run::RunSink;
use runner_core::work::{ReportReply, ReportStatus, SessionBrief, SessionReport, WorkError, WorkItem, WorkSink};
use api::token_store::TokenStore;
use api::trpc::TrpcClient;
use api::users;
use terminal::pty::SpawnSpec;
use terminal::tab::TabId;

use crate::agent::{CodingAgent, CodingAgentExt as _};
use crate::argv::{
    shell_args, AgentMcp, LaunchOptions, McpServerWire,
    CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS, CLAUDE_MCP_TOOL_TIMEOUT_ENV, CLAUDE_MCP_TOOL_TIMEOUT_MS,
    MCP_SESSION_ID_ENV, MCP_TOKEN_ENV,
};
use crate::context_layout::{self, CarriedBase, ContextLayers};
use crate::doctor::{run_doctor, ToolCheck};
use crate::follow_repository::{FollowRequest, Followed};
use crate::git_credentials;
use crate::git_worktree::{
    branch_name, carried_branch, clone_path, create_worktree_noted, ensure_clone, fetch_base, CreatedWorktree,
    seed_empty_remote, shared_cargo_target_dir, GitError, Parked, TokenUrl,
};
use crate::mcp_json::write_mcp_json;
use crate::mcp_servers::ResolvedMcp;
use crate::run_cleanup::RunCleanup;
use crate::run_registry::{launch_extra, RunKind, RunRecord};
use crate::settings::Settings;

/// EXP-511: the per-worktree scratch dir the steer publisher downloads a
/// steered message's image attachments into, so the agent reads a FILE instead
/// of an auth-gated URL. Wave D: a steered FILE (any type) lands here too, as
/// `<id>/<filename>`; the name stays because existing worktrees' git excludes
/// name it. `coding` never talks to the relay (§3.1) — it only
/// owns the name and the git exclusion; the hosts (`ui`/`cli`) hand the path to
/// the publisher.
pub const STEER_IMAGES_DIR: &str = ".exp-steer-images";

/// The launcher's never-committed seed files + scratch dirs, appended to the
/// clone's shared `.git/info/exclude`. Best-effort coverage only: the
/// secret-carrying `.exp-mcp.json` has its own HARD, verified guard at the
/// write site ([`wire_agent_mcp`] via [`crate::git_worktree::ensure_ignored`],
/// EXP-474).
pub(crate) const LOCAL_EXCLUDES: &[&str] = &[
    crate::mcp_json::MCP_JSON_FILE,
    crate::worktree_agents::AGENTS_FILE,
    STEER_IMAGES_DIR,
    // FEED-22: Claude Code's `isolation: "worktree"` nests agent worktrees
    // inside the checkout — hidden clone-wide so they never dirty the trunk.
    crate::git_worktree::CLAUDE_WORKTREES_DIR,
];

/// EXP-1005 — the start-time account pick for one launch: rewrite
/// `options.account` to the profile with the most headroom when the device
/// rotates accounts. Off the usage cache only (never a probe: a launch must
/// not wait on a fetch), so a machine that has never read its logins' usage
/// keeps the launch's own account.
fn apply_start_pick(
    options: &mut LaunchOptions,
    deps: &CodingDeps,
    check: &ToolCheck,
    team_id: Option<&str>,
) -> Option<crate::account_rotation::StartPick> {
    // Settle the profile first, so the rotation below judges a login that
    // exists (an unlisted launch account is never moved).
    resolve_launch_account(options, deps, check);
    let agent = options.agent;
    let model = Some(options.model.as_str()).filter(|model| !model.is_empty()).map(str::to_string);
    let allowed = || if crate::account_rotation::rotates(agent) { team_rotation_accounts(deps, team_id) } else { Vec::new() };
    pick_verified_account(
        &mut options.account,
        &deps.data_dir,
        deps.settings.auto_rotate_accounts,
        agent,
        model.as_deref(),
        &allowed,
        |profile| profile_signed_out(deps, agent, Some(check), profile),
    )
}

/// #EXP-2593: the team's rotation accounts (`teams.getRotationAccounts`).
/// BEST-EFFORT: no team or a failed fetch = no list (any login, as before),
/// logged, never a refused start.
pub(crate) fn team_rotation_accounts(deps: &CodingDeps, team_id: Option<&str>) -> Vec<String> {
    let Some(team_id) = team_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return Vec::new();
    };
    match api::teams::teams_get_rotation_accounts(&deps.trpc, team_id) {
        Ok(names) => names,
        Err(err) => {
            log::warn!("coding: rotation accounts for {team_id} unavailable, any login may be picked: {err}");
            Vec::new()
        }
    }
}

/// EXP-1532 (#FEED-181) — the start pick, VERIFIED. The pick judges logins
/// off the usage cache, which can still call a login healthy that the CLI
/// already signed out (a spent refresh grant); the launch gate's live `auth
/// status` then refused the start. Now the picked login is probed here: a
/// sign-out is stamped into the cache at once
/// ([`crate::usage_cache::note_signed_out`], so the heartbeat and every
/// later pick see it) and the pick runs again without it — until a login
/// answers signed in, or none is left and the gate says why.
pub(crate) fn pick_verified_account(
    account: &mut Option<String>,
    data_dir: &Path,
    auto_rotate: bool,
    agent: CodingAgent,
    model: Option<&str>,
    // #EXP-2593: the run's team's rotation accounts (empty = any), read
    // only when there is a choice (more than one login).
    allowed: &dyn Fn() -> Vec<String>,
    signed_out: impl Fn(&str) -> bool,
) -> Option<crate::account_rotation::StartPick> {
    let own = crate::agent_profiles::profile_id(account.as_deref());
    let mut team_allowed: Option<Vec<String>> = None;
    // #EXP-2806: the loop itself is every host's (eagent::accounts).
    eagent::accounts::pick_verified(
        account,
        auto_rotate,
        agent,
        model,
        |now_ms| {
            // FEED-61: the runs already live on each login count against it, so
            // concurrent starts spread instead of sharing one 5h window.
            let profiles = crate::account_rotation::weigh_live_runs(
                crate::agent_usage::profile_usage_snapshot(agent, data_dir),
                &crate::run_registry::live_runs_per_account(data_dir, agent),
                now_ms,
            );
            // #EXP-2751: only the logins this process's backend may use.
            let profiles = crate::account_rotation::backend_candidates(profiles, None);
            if profiles.len() > 1 {
                let allowed = team_allowed.get_or_insert_with(allowed);
                crate::account_rotation::rotation_candidates(profiles, allowed, Some(own.as_str()).filter(|own| !own.is_empty()))
            } else {
                profiles
            }
        },
        signed_out,
        |id| crate::usage_cache::note_signed_out(data_dir, agent.id(), id),
    )
}

/// EXP-1138 / EXP-1158 — settle `options.account` on the login the launch
/// runs on ([`crate::agent_profiles::resolve_launch_account`]) and say
/// whether the caller NAMED it. An unnamed launch's last used profile is
/// judged by the doctor's account gate here, so a signed-out one is skipped
/// rather than refused; `None` = no profile can take it (the gate refuses).
fn resolve_launch_account(options: &mut LaunchOptions, deps: &CodingDeps, check: &ToolCheck) -> bool {
    let agent = options.agent;
    let resolved = crate::agent_profiles::resolve_launch_account(
        &deps.data_dir,
        agent,
        options.account.take(),
        |profile| profile_signed_out(deps, agent, Some(check), profile),
    );
    options.account = resolved.account;
    resolved.named
}

/// Whether the named `profile` of `agent` is PROVABLY signed out — the
/// probe [`crate::doctor::DoctorReport::account_failure`] refuses on (an
/// unreadable answer fails open, like the gate). `check` = the doctor's,
/// when at hand: the profile it found signed in needs no second probe.
fn profile_signed_out(
    deps: &CodingDeps,
    agent: CodingAgent,
    check: Option<&ToolCheck>,
    profile: &str,
) -> bool {
    if check.and_then(|check| check.signed_in_profile.as_deref()) == Some(profile) {
        return false;
    }
    if crate::agent_profiles::profile_dir(&deps.data_dir, agent, profile).is_none() {
        return false;
    }
    let root = crate::agent_profiles::config_root(&deps.data_dir, agent, profile);
    crate::doctor::probe_profile_signed_in(
        agent,
        &deps.settings.resolved_path_for(agent),
        &terminal::pty::login_path(),
        root.as_deref(),
    ) == Some(false)
}

fn note_start_pick(pick: Option<&crate::account_rotation::StartPick>) {
    if let Some(pick) = pick {
        log::info!(
            "coding: account rotation at start — {} ({} → {})",
            pick.message,
            pick.from,
            pick.to
        );
    }
}

/// EXP-1005 — the pick's line, prefixed to the run's seed prompt: the hop
/// is visible in the transcript, and the agent reads that nothing about the
/// task changed.
fn with_start_note(prompt: String, pick: Option<&crate::account_rotation::StartPick>) -> String {
    match pick {
        Some(pick) => format!("{}\n\n{prompt}", pick.run_note()),
        None => prompt,
    }
}

/// `a` and `b` name the same directory (resolved when possible).
fn same_dir(a: &Path, b: &Path) -> bool {
    let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    a == b || canonical(a) == canonical(b)
}

/// EXP-1536 A — the workspace notes, said before the brief.
fn with_workspace_notes(prompt: String, notes: &[String]) -> String {
    notes.iter().rev().fold(prompt, |prompt, note| format!("{note}\n\n{prompt}"))
}

/// The machine's hostname — §7.1's `device_label` (also the server-side
/// device label). Env vars first (cheap), then the
/// ubiquitous `hostname` binary; never fails (falls back to a placeholder).
pub fn default_device_label() -> String {
    // #EXP-2653: one implementation, no `hostname` child on unix (it ran on
    // the main thread from the pickup).
    api::users::hostname()
}

/// EXP-1292 — the branch of a session with no single linked issue:
/// `exp/session-<first 8 of its id>`, lowercased so the server's
/// issue-identifier parse (an UPPERCASE `[A-Z0-9]+-\d+` tail) can never link
/// it to an issue.
pub const SESSION_BRANCH_PREFIX: &str = "exp/session-";

/// EXP-1292 — the branch rule: the row's own `branch` when it already has
/// one (a resume, a reclaimed row); else the session that OWNS the root's
/// issue work ([`owns_issue_work`]) with exactly one linked issue takes the
/// issue's (`<prefix><IDENTIFIER>`, the PR-linking convention); else
/// `exp/session-<id8>` ([`session_own_branch`]). `parent_branch` = the
/// brief's (a child of a coding parent works under that parent's branch, so
/// the issue branch is the parent's, never its own).
pub fn session_branch(
    row: &WorkItem,
    issue_identifiers: &[String],
    branch_prefix: &str,
    parent_branch: Option<&str>,
) -> String {
    if let Some(branch) = row.branch.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        return branch.to_string();
    }
    if let ([identifier], true) = (issue_identifiers, owns_issue_work(row, parent_branch)) {
        return branch_name(branch_prefix, identifier);
    }
    session_own_branch(row)
}

/// Whether this session carries its ROOT's issue work (its issue branch,
/// its run record's issues): every root (NEW-1: a root works itself), or a
/// child whose brief names no `parent_branch`. A child of a coding parent
/// never does (that parent holds the issue branch).
pub fn owns_issue_work(row: &WorkItem, parent_branch: Option<&str>) -> bool {
    !is_child_session(row) || parent_branch.map(str::trim).is_none_or(str::is_empty)
}

/// Whether the session runs the agents part of the playbook
/// ([`crate::skill::Extras::dispatch`]): exactly an agent's conversation
/// session (the persistent kind). NEW-1: the row's legacy `dispatch` stamp
/// is a read shim and never decides anything.
pub fn dispatches(row: &WorkItem) -> bool {
    row.is_persistent()
}

/// A trimmed, non-blank text field.
fn named_text(text: &Option<String>) -> Option<String> {
    text.as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// EXP-1292 — whether the row is a sub-session (it has a parent).
pub fn is_child_session(row: &WorkItem) -> bool {
    row.parent_id.as_deref().is_some_and(|parent| !parent.trim().is_empty())
}

/// #EXP-2631 (`chat-express.json`): nobody reads the session in person: the
/// server says so (`sessions.brief` `unattended`: a child, or a root another
/// live session watches), or the row is a child (an older server).
fn unattended(row: &WorkItem, brief: &SessionBrief) -> bool {
    brief.unattended || is_child_session(row)
}

/// EXP-1292 — the session's OWN branch, `exp/session-<id8>`
/// ([`SESSION_BRANCH_PREFIX`]): nobody else's, so the session owns (and may
/// reclaim) its worktree.
pub fn session_own_branch(row: &WorkItem) -> String {
    format!("{SESSION_BRANCH_PREFIX}{}", crate::run_cleanup::session_id8(&row.id))
}

/// EXP-1292/1341 — what a session is CALLED on this device (tab title, the
/// computer-use cursor badge, logs): THE session title
/// (`domain::session_title`) over what the launch knows — the row's stored
/// title, its issues (`issue_identifiers`, titled by the brief's
/// `## Issues` lines: a child's brief lists only its ASSIGNED issues), the
/// brief's `## Request` first line — else `Untitled`. Never a
/// generic `Session`.
pub fn session_label(row: &WorkItem, issue_identifiers: &[String], brief: &str) -> String {
    use domain::session_title::{title_from_parts, TitleIssue};
    let titled = crate::pickup::brief_issues(brief);
    let issues: Vec<TitleIssue<'_>> = issue_identifiers
        .iter()
        .map(|identifier| TitleIssue {
            identifier,
            title: titled
                .iter()
                .find(|(id, _)| id == identifier)
                .map_or("", |(_, title)| title.as_str()),
        })
        .collect();
    let label = title_from_parts(row.title.as_deref(), &issues, brief_request(brief));
    // An issue the brief did not title reads `#EXP-42` / `#EXP-42 + 2`.
    if issues.first().is_some_and(|issue| issue.title.trim().is_empty()) && label.starts_with('#') {
        return label.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    label
}

/// The brief's `## Request` body (always its FIRST section), `None` when the
/// brief opens with another one.
fn brief_request(brief: &str) -> Option<&str> {
    brief.strip_prefix("## Request\n\n")
}

/// EXP-1292 — the session's runner pickers layered OVER the host's launch
/// defaults (`base`): the row's `cli` picks the agent (a different agent than
/// the defaults' starts from that agent's own settings defaults), then its
/// model/effort (normalized against the agent's closed sets; blank keeps the
/// default), plan mode, computer use and account. Capabilities mask
/// everything.
///
/// Every launch leaves here with an explicit model.
pub fn session_launch_options(row: &WorkItem, base: &LaunchOptions, settings: &Settings) -> LaunchOptions {
    let mut options = runner_options(row, base, settings);
    let agent = options.agent;
    options.model = explicit_model(agent, &options.model, settings);
    // #EXP-1734: the row's explicit subagent model, else the session's own.
    options.subagent_model = if agent.supports_subagent_model() {
        crate::settings::normalize_choice(&options.subagent_model, agent.model_values(), &options.model)
    } else {
        String::new()
    };
    options
}

/// `model` inside `agent`'s closed set, else this machine's default model
/// for it: no launch omits the model flag.
fn explicit_model(agent: CodingAgent, model: &str, settings: &Settings) -> String {
    let fallback = Some(settings.model_for(agent))
        .filter(|model| agent.model_values().contains(model))
        .unwrap_or(agent.default_model());
    crate::settings::normalize_choice(model, agent.model_values(), fallback)
}

fn runner_options(row: &WorkItem, base: &LaunchOptions, settings: &Settings) -> LaunchOptions {
    use crate::settings::normalize_choice;
    // #FEED-342: the row's agent, a NULL (or unknown) one being claude's —
    // as every client reads it. Never the machine's default agent (the
    // last used one): a codex sign-in moved that, and an MCP start naming a
    // claude login and model launched as codex on a codex login.
    let agent = row
        .cli
        .as_deref()
        .and_then(CodingAgent::parse)
        .unwrap_or(CodingAgent::Claude);
    let mut options = if agent == base.agent {
        base.clone()
    } else {
        LaunchOptions::defaults_for(settings, agent)
    };
    let picked = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    if let Some(model) = picked(&row.model) {
        let normalized = normalize_choice(&model, agent.model_values(), "");
        if !normalized.is_empty() {
            options.model = normalized;
        }
    }
    if let Some(effort) = picked(&row.effort) {
        let normalized = normalize_choice(&effort, agent.effort_values(), "");
        if !normalized.is_empty() {
            options.effort = normalized;
        }
    }
    // EXP-1583: the launch's subagent model (claude only; blank = the
    // session's own model, applied by `session_launch_options`).
    if let Some(subagent) = picked(&row.subagent_model) {
        let normalized = normalize_choice(&subagent, agent.model_values(), "");
        if !normalized.is_empty() && agent.supports_subagent_model() {
            options.subagent_model = normalized;
        }
    }
    options.plan_mode = row.plan_mode;
    options.computer_use = Some(row.computer_use);
    if let Some(account) = picked(&row.account) {
        options.account = Some(account);
    }
    options
}

/// EXP-1292 — ONE launch input for every session: the claimed row, its
/// `sessions.brief`, the root's linked issues and, on a resume, the run
/// record that re-spawns its agent CLI natively.
#[derive(Clone, Debug)]
pub struct SessionLaunchRequest {
    /// The claimed row (runner pickers: cli, account, model, effort,
    /// plan_mode, computer_use, repository_id, branch, kind).
    pub session: WorkItem,
    /// Seed prompt = `brief.brief`; system append layers = runbook +
    /// `team_prompt` + `agent_instructions`; a child's worktree bases on
    /// `parent_branch`.
    pub brief: SessionBrief,
    /// The root's linked issues (session_issues ⋈ issues), link order; may
    /// be empty. One of them names the branch; they label the run.
    pub issue_identifiers: Vec<String>,
    /// `Some` = re-spawn THIS row's agent CLI natively from its run record
    /// (a message woke a session with no engine on this host).
    pub resume: Option<ResumeRun>,
    /// Hostname, for the log and the tab.
    pub device_label: String,
    /// The host's launch defaults, layered UNDER the row's pickers
    /// ([`session_launch_options`]).
    pub options: LaunchOptions,
}

/// EXP-1292 — a native resume of a session: the SAME row (no new row, no
/// `resumed_from_id`), its recorded run, and the first pending person
/// message as the turn that wakes it.
#[derive(Clone, Debug)]
pub struct ResumeRun {
    pub record: RunRecord,
    /// The first pending message's body.
    pub prompt: String,
    /// That message's `messages.id`, carried onto
    /// [`PreparedLaunch::seed_message_id`] so the engine consumes it once the
    /// seed turn is sent. `None` = nothing to consume (a resume the device
    /// started itself, e.g. an account hop).
    pub message_id: Option<String>,
    /// EXP-1334: `Some` = a RECONFIGURE (a person's `sessions.configure`
    /// moved the row's options past the run's): the row's pickers are
    /// authoritative — its effort (blank = this machine's default, never the
    /// record's) and computer use — and the run re-enters the plan
    /// mode it was in. `None` = an ordinary wake (never enters plan mode).
    pub reconfigure: Option<ResumeReconfigure>,
    /// EXP-1280: `true` = the waking message is a plan approved "in a fresh
    /// context" (`card.fresh`): the run starts a NEW conversation seeded
    /// with `prompt` instead of reopening the recorded one — what a live
    /// engine's `/clear` does, for a session whose engine is gone (a daemon
    /// restart while the card waited).
    pub fresh: bool,
}

/// EXP-1334: what a reconfigure resume carries beyond the row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResumeReconfigure {
    /// Re-enter plan mode (the live run's mode, else the row's pick).
    pub plan_mode: bool,
}

/// The launch shapes ONE [`prepare`] serves. EXP-1292: ONE — the issue,
/// batch, action and resume-row shapes all collapsed into a session.
#[derive(Clone, Debug)]
pub enum PrepareRequest {
    Session(SessionLaunchRequest),
}

/// §7.1 step 3, injectable for tests: turn (repos_root, repo, branch, token)
/// into a ready worktree. The real impl is [`GitWorktrees`] (argv git).
/// `expires_at` is the token's real ISO-8601 expiry from the mint — the
/// ambient-auth install's no-downgrade stamp (EXP-73).
/// `parked` = what to do with a layout dir that is not on `branch`: a launch
/// reclaims it, a resume keeps it where the agent left it (FEED-129).
pub trait WorktreeProvider: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &self,
        repos_root: &Path,
        full_name: &str,
        default_branch: &str,
        branch: &str,
        url: &TokenUrl,
        expires_at: Option<&str>,
        parked: Parked,
    ) -> Result<PathBuf, GitError>;

    /// [`Self::prepare`] plus the question the run's first turn opens with
    /// when an earlier run's folder was left untouched (EXP-1536 A,
    /// [`crate::git_worktree::create_worktree_noted`]). The default has none.
    #[allow(clippy::too_many_arguments)]
    fn prepare_noted(
        &self,
        repos_root: &Path,
        full_name: &str,
        default_branch: &str,
        branch: &str,
        url: &TokenUrl,
        expires_at: Option<&str>,
        parked: Parked,
    ) -> Result<CreatedWorktree, GitError> {
        self.prepare(repos_root, full_name, default_branch, branch, url, expires_at, parked)
            .map(|path| CreatedWorktree { path, note: None })
    }

    /// EXP-1542 (#FEED-169): a MOVED session's branch as `origin` has it
    /// once its old device handed it off ([`await_hand_off`]): a local
    /// branch of it, fast-forwarded when this device's copy is behind
    /// ([`crate::git_worktree::continue_branch`]), so the run carries the
    /// latest work on. `false` = origin has no such branch (the base
    /// fallback applies). The default trusts it is there.
    #[allow(clippy::too_many_arguments)]
    fn continue_branch(
        &self,
        _repos_root: &Path,
        _full_name: &str,
        _url: &TokenUrl,
        _expires_at: Option<&str>,
        _branch: &str,
        _wait: std::time::Duration,
    ) -> bool {
        true
    }

    /// #EXP-2863: the resumed chat's own worktree, working against the
    /// repository its row names now instead of the recorded one
    /// ([`crate::follow_repository`]). `Err` = nothing changed and the
    /// resume goes on as recorded. The default follows nothing.
    fn follow(&self, _req: &FollowRequest) -> Result<Followed, GitError> {
        Err(GitError { op: "follow the board's repository".to_string(), detail: "not supported here".to_string() })
    }

    /// FEED-170: the first of `candidates` (most wanted first, never empty)
    /// a child can cut from. The default trusts the first.
    fn pick_base(
        &self,
        _repos_root: &Path,
        _full_name: &str,
        _url: &TokenUrl,
        _expires_at: Option<&str>,
        candidates: &[String],
    ) -> String {
        candidates[0].clone()
    }
}

/// EXP-1542 (#FEED-169): how long a continuation waits for its branch to
/// reach origin from the device it moved from ([`WorktreeProvider::continue_branch`]),
/// and how often it looks.
pub const CONTINUE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
const CONTINUE_POLL: std::time::Duration = std::time::Duration::from_secs(3);

/// EXP-1542 (#FEED-169, review): the move a session continues when it came
/// from ANOTHER device (`brief.moved`); `None` = it never moved, or moved
/// from here.
pub fn moved_here<'a>(brief: &'a SessionBrief, device_id: Option<&str>) -> Option<&'a runner_core::work::SessionMove> {
    brief.moved.as_ref().filter(|moved| Some(moved.from_device_id.as_str()) != device_id)
}

/// EXP-1542: how long after a move its continuation still waits for (and
/// warns about) a missing hand-off; later launches and resumes of it go on
/// at once (a source gone for good never costs every resume a wait).
pub const HAND_OFF_FRESH: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// EXP-1542: whether `moved` is recent enough to wait for
/// ([`HAND_OFF_FRESH`]); an unreadable time counts as recent.
pub fn hand_off_fresh(moved: &runner_core::work::SessionMove, now_ms: i64) -> bool {
    moved
        .moved_at
        .as_deref()
        .and_then(domain::instant::parse_instant)
        .is_none_or(|at| now_ms - at <= HAND_OFF_FRESH.as_millis() as i64)
}

/// EXP-1542 (#FEED-169, review): wait (up to `wait`, re-reading
/// `sessions.moveState` every `poll`) until the move's SOURCE device
/// reports its hand-off, so the worktree starts from the tip it pushed,
/// never a stale one. Bounded: an offline source never hands off, and the
/// state comes back still without `handed_off` (the run's first turn says
/// so). Callers hold no launch gate while it waits.
pub fn await_hand_off(
    sink: &dyn WorkSink,
    session_id: &str,
    moved: &runner_core::work::SessionMove,
    wait: std::time::Duration,
    poll: std::time::Duration,
) -> runner_core::work::SessionMove {
    let deadline = std::time::Instant::now() + wait;
    let mut state = moved.clone();
    if !hand_off_fresh(moved, chrono::Utc::now().timestamp_millis()) {
        return state;
    }
    while state.handed_off.is_none() && std::time::Instant::now() + poll <= deadline {
        std::thread::sleep(poll);
        match sink.move_state(session_id) {
            Ok(Some(next)) => state = next,
            Ok(None) => break,
            Err(err) => log::info!("session {session_id}: move state not read: {err}"),
        }
    }
    state
}

/// EXP-1542 (#FEED-169): where a moved session's worktree may start when
/// origin has no `<branch>`: the branch its old device parked the work on
/// (the reported one, then the moved row's `exp/leftover-<id8>`), most
/// wanted first; the caller appends its usual bases.
pub fn moved_base_candidates(moved: &runner_core::work::SessionMove) -> Vec<String> {
    let reported = moved.handed_off.as_ref().and_then(|handed| handed.leftover.clone());
    let own = Some(format!(
        "{}{}",
        crate::run_cleanup::LEFTOVER_BRANCH_PREFIX,
        crate::run_cleanup::session_id8(&moved.session_id)
    ));
    let mut candidates: Vec<String> = Vec::new();
    for candidate in [reported, own].into_iter().flatten() {
        if !candidate.trim().is_empty() && !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }
    candidates
}

/// FEED-170 — where a child may cut its worktree from, most wanted first:
/// the parent's reported branch, the parent's own `exp/session-<id8>`,
/// (#FEED-169) the parent's parked `exp/leftover-<id8>` (a moved session's
/// device parks unpushed work there when it ends), the repo default.
/// Deduplicated; never empty.
///
/// #EXP-2037: the parent's leftover only when the child continues a MOVE
/// (`continues_move`, the brief's `moved`): a live parent's leftover is an
/// old stop's snapshot (a release shepherd's, 18 days behind), never its
/// current work; its children cut from the default instead.
pub fn child_base_candidates(
    row: &WorkItem,
    parent_branch: &str,
    default_branch: &str,
    continues_move: bool,
) -> Vec<String> {
    let parent_id8 = row
        .parent_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(crate::run_cleanup::session_id8);
    let parent_own = parent_id8.as_ref().map(|id8| format!("{SESSION_BRANCH_PREFIX}{id8}"));
    let parent_leftover = parent_id8
        .as_ref()
        .filter(|_| continues_move)
        .map(|id8| format!("{}{id8}", crate::run_cleanup::LEFTOVER_BRANCH_PREFIX));
    let mut candidates: Vec<String> = Vec::new();
    for candidate in [Some(parent_branch.to_string()), parent_own, parent_leftover, Some(default_branch.to_string())]
        .into_iter()
        .flatten()
    {
        if !candidate.trim().is_empty() && !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }
    if candidates.is_empty() {
        candidates.push(parent_branch.to_string());
    }
    candidates
}

/// FEED-170 — the branch the server row names for a resumed run (the
/// record's when the row has none).
fn reported_branch<'a>(row: &'a WorkItem, recorded: &'a str) -> &'a str {
    row.branch.as_deref().map(str::trim).filter(|branch| !branch.is_empty()).unwrap_or(recorded)
}

/// The real git path: `ensure_clone` → [`git_credentials::ensure`] (bare
/// origin + repo-local helper + downgrade-guarded token file, re-run EVERY
/// launch — EXP-73) → best-effort fetch of the base branch →
/// `create_worktree` (idempotent reuse) → repo-local excludes for the
/// credential-bearing seed file.
pub struct GitWorktrees;

impl WorktreeProvider for GitWorktrees {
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
        self.prepare_noted(repos_root, full_name, default_branch, branch, url, expires_at, parked)
            .map(|created| created.path)
    }

    fn prepare_noted(
        &self,
        repos_root: &Path,
        full_name: &str,
        default_branch: &str,
        branch: &str,
        url: &TokenUrl,
        expires_at: Option<&str>,
        parked: Parked,
    ) -> Result<CreatedWorktree, GitError> {
        let clone = ensure_clone(repos_root, full_name, url)?;
        git_credentials::ensure(&clone, url, expires_at)?;
        // An EMPTY repository gets its first commit here, so the run has a
        // base to cut from and its PR a base to target.
        let seeded = seed_empty_remote(&clone, default_branch, url)?;
        // Best-effort: a stale-but-present origin/<default> still yields a
        // valid worktree; only a truly missing base ref fails below.
        if !seeded {
            let _ = fetch_base(&clone, default_branch, url);
        }
        // No background save of the worktree until its saved work is back.
        let preparing = crate::auto_push::preparing(&clone, branch);
        let worktree =
            create_worktree_noted(&clone, branch, &format!("origin/{default_branch}"), url, parked)?;
        // Best-effort exclude coverage for the launcher's local-only files
        // ([`LOCAL_EXCLUDES`]), via the shared, never-committed
        // `.git/info/exclude`.
        let _ = crate::git_worktree::ensure_local_excludes(&clone, LOCAL_EXCLUDES);
        // #FEED-349: a commit putting back an earlier base's files over
        // upstream's newer ones (`git reset --soft` onto a newer base) is
        // refused by the clone's pre-commit hook.
        if let Err(err) = crate::upstream_revert_guard::ensure_installed(&clone, default_branch) {
            log::warn!("upstream revert guard not installed in {}: {err}", clone.display());
        }
        // #EXP-1618: a session continued here (a move, a resume on a
        // re-created worktree) gets back the uncommitted work its last
        // device snapshotted to `refs/exp-wip/<branch>`.
        match crate::auto_push::restore_wip(&clone, &worktree.path, branch, Some(url)) {
            crate::auto_push::WipRestore::None => {}
            restored => log::info!("auto-push: {branch} prepared in {}: {restored:?}", worktree.path.display()),
        }
        preparing.done();
        Ok(worktree)
    }

    fn continue_branch(
        &self,
        repos_root: &Path,
        full_name: &str,
        url: &TokenUrl,
        expires_at: Option<&str>,
        branch: &str,
        wait: std::time::Duration,
    ) -> bool {
        let ready = ensure_clone(repos_root, full_name, url)
            .and_then(|clone| git_credentials::ensure(&clone, url, expires_at).map(|_| clone));
        match ready {
            Ok(clone) => crate::git_worktree::continue_branch(&clone, branch, url, wait, CONTINUE_POLL),
            Err(_) => false,
        }
    }

    fn follow(&self, req: &FollowRequest) -> Result<Followed, GitError> {
        crate::follow_repository::follow(req)
    }

    fn pick_base(
        &self,
        repos_root: &Path,
        full_name: &str,
        url: &TokenUrl,
        expires_at: Option<&str>,
        candidates: &[String],
    ) -> String {
        let ready = ensure_clone(repos_root, full_name, url)
            .and_then(|clone| git_credentials::ensure(&clone, url, expires_at).map(|_| clone));
        match ready {
            Ok(clone) => crate::git_worktree::first_base_on_origin(&clone, candidates, url),
            // No clone to ask: the existing failure surfaces on prepare.
            Err(_) => candidates[0].clone(),
        }
    }
}

/// The injected collaborators (§7.1) — everything the sequence needs, so the
/// crate stays testable and both launch origins share one code path.
pub struct CodingDeps {
    /// Mutation client bound to the signed-in account (bearer at call time).
    pub trpc: Arc<TrpcClient>,
    /// #EXP-2750: where the pickup and the launch write about the sessions
    /// they run (the backend's [`WorkSink`]; the Exponential backend's is
    /// the same client).
    pub work: Arc<dyn WorkSink>,
    /// The file-based secret store holding the hidden `expu_` key (§7.2).
    pub token_store: Arc<TokenStore>,
    /// The account the key/session belong to ([`api::accounts`] id form).
    pub account_id: String,
    /// #EXP-2804: the signed-in member's user id (the account's): a
    /// message only this member wrote is the person's own.
    pub user_id: String,
    /// #EXP-2751: the backend's tools: its MCP endpoint and the run's key
    /// (the gateway's upstream), the team MCP servers (the hub's) and the
    /// team skills. The Exponential backend's are
    /// [`api::tools::TrpcTools`] over [`Self::trpc`].
    pub tools: Arc<dyn runner_core::backend::Tools>,
    /// Resolved coding settings (claude path, repos root, branch prefix).
    pub settings: Settings,
    /// Git ops ([`GitWorktrees`] in production).
    pub worktrees: Arc<dyn WorktreeProvider>,
    /// Where codex records its session rollouts, for the exact-session
    /// recovery a resume needs ([`prepare_resume`] — the only reader). `None` (production) = auto-detect
    /// [`crate::codex_sessions::default_codex_sessions_root`]; tests inject
    /// a fixture tree.
    pub codex_sessions_root: Option<PathBuf>,
    /// The app data dir — repo-less sessions run in
    /// `<data_dir>/scratch/<root id>/<session id>/` (EXP-1292).
    pub data_dir: PathBuf,
    /// EXP-637: where Claude Code writes per-cwd transcripts
    /// (`~/.claude/projects`). `None` (production) = auto-detect from `HOME`;
    /// tests inject a fixture tree. Read only by the resume probe — this
    /// crate cannot depend on `steer`, which owns the tailing side (§3.1).
    pub claude_projects_root: Option<PathBuf>,
    /// This machine's steer deviceId (desktop: [`api::device_identity`] via
    /// `steer::persistent_device_id`; CLI: `cli_device_id`) — the id a
    /// `queued` sessions row names to land here (EXP-1292). `None` only in
    /// tests.
    pub device_id: Option<String>,
    /// EXP-746: whether THIS host can run the ACP engine at all — a HOST
    /// fact, not a machine one: the engine drives its connection on the
    /// steer runtime, so a host that failed to start one (or has no engine
    /// linked in) has nowhere to run a session. EXP-773: the engine is the
    /// ONLY coding transport, so `false` disables coding on this host
    /// outright ([`DisabledReason::AcpUnavailable`]).
    pub acp_available: bool,
}

/// EXP-746: how an ACP run reopens the conversation it continues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResumeSeed {
    /// The recorded ACP `sessionId` — `session/load` takes it.
    Acp(String),
    /// The agent's OWN id (claude's session uuid, codex's rollout id) —
    /// EXP-758: the engine records it alongside the ACP one, so this is what
    /// reopens the conversation when no ACP session id survived.
    Native(String),
}

/// EXP-1426 part 4c: the agent runtime's resume handle is the engine's
/// (`engine::ResumeHandle` re-exports it); the seed converts one-to-one.
impl From<ResumeSeed> for eagent::engine::launch::ResumeHandle {
    fn from(seed: ResumeSeed) -> Self {
        match seed {
            ResumeSeed::Acp(id) => Self::Acp(id),
            ResumeSeed::Native(id) => Self::Native(id),
        }
    }
}

/// EXP-746: everything the ACP engine needs that the PTY path expresses as
/// argv — the prompt as TEXT (the engine sends it as a `session/prompt`
/// message; PROMPT.md delivery is a TUI affordance and never happens here),
/// the normalized options, the per-agent MCP posture already wired by
/// [`wire_agent_mcp`], the `sessions` row id and the resume seed.
#[derive(Clone, Debug)]
pub struct AcpLaunch {
    pub prompt: Option<String>,
    pub options: LaunchOptions,
    pub mcp: AgentMcp,
    pub session_id: String,
    pub resume: Option<ResumeSeed>,
    /// The claude `--settings <path>` file, carrying [`CLAUDE_FLAG_SETTINGS`]
    /// (EXP-1124): NOT a hooks sidecar (the ACP path has none) but the
    /// REAPER's only process selection anchor — `reaper::select` matches the
    /// `claude-hooks/<pid>/` segment in the process command line, so an ACP
    /// claude that dropped the flag would be invisible to the quit sweep
    /// (EXP-300 all over again).
    /// `None` for every other agent, which the reaper never anchored either.
    pub reaper_settings_path: Option<PathBuf>,
    /// EXP-1025: the text on the agent's additive system-prompt channel
    /// (claude `--append-system-prompt-file`, codex `developer_instructions`):
    /// the run playbook, the team prompt and (EXP-1292) a team agent's
    /// instructions, composed by [`crate::skill::system_append_layers`] off
    /// the session's `sessions.brief` at prepare time — start AND resume, so
    /// an edit reaches the next resume of every existing session.
    pub system_append: String,
    /// EXP-1051: the RAW BYTE COUNTS of everything this launch put into the
    /// agent's context before its first turn — playbook, team prompt, seed
    /// prompt, the project memory files the agent loads itself, and the
    /// Exponential MCP surface. The engine turns them into token estimates
    /// (`domain::contract::CONTEXT_LAYOUT_CHARS_PER_TOKEN`) and publishes the
    /// `context_layout` frame; nothing is estimated here. Built by
    /// [`context_layers_for`], best-effort throughout.
    pub context_layers: ContextLayers,
    /// EXP-792: the launch's team MCP servers, resolved (`exponential` is
    /// NOT among them — it stays [`Self::mcp`]). The adapters render them
    /// into their own config (claude inline, codex `thread/start`). Empty for
    /// an agent shell and for every pick-less run.
    pub servers: Vec<McpServerWire>,
    /// EXP-792: every credential value the launcher put in the spawn env
    /// for those servers — the engine's redactor masks them out of the
    /// activity channel like the `expu_` key. Never read for anything else.
    pub mcp_secrets: McpSecrets,
    /// #EXP-1658: the session's team skills folder
    /// ([`crate::team_skills`], `<data_dir>/skills/<session>`): claude
    /// `--add-dir`, codex `skills/extraRoots/set`. `None` = no skills.
    pub skills_dir: Option<PathBuf>,
    /// #EXP-1514: the run drives an agent space of its session's own
    /// ([`crate::computer_place::Placed::Space`]): every turn it runs keeps
    /// that space busy (the engine's turn signal, D 10).
    pub computer_space: bool,
}

/// EXP-792: the resolved servers' secret values, for the steer redactor.
/// A newtype so a `{:?}` of the launch never prints them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct McpSecrets(Vec<String>);

impl McpSecrets {
    pub fn new(values: Vec<String>) -> Self {
        Self(values)
    }

    pub fn into_vec(self) -> Vec<String> {
        self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl std::fmt::Debug for McpSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "McpSecrets(<{} redacted>)", self.0.len())
    }
}

/// §7.1's non-fatal "why this session can't run here" set — each renders as
/// a small inline error with a remediation link (never falsely block,
/// always explain). None of these panic and none are transport errors.
#[derive(Clone, Debug)]
pub enum DisabledReason {
    /// The GitHub App is not installed on the repo (a server 412 that says so) — install is
    /// web-only (§7.9); link out.
    GithubAppMissing { full_name: String, message: String },
    /// The agent CLI or `git` failed the doctor (§7.7) — names which tool.
    DoctorFailed(ToolCheck),
    /// The server refused to mint the repository's token (401/403, or a 412
    /// that is not about the GitHub App: an archived repository, …).
    TokenDenied { message: String },
    /// EXP-773: the picked agent cannot run on the ACP engine — the doctor's
    /// `acp` check said no (a too-old CLI) or this HOST
    /// has no engine at all. The engine is the ONLY coding transport, so
    /// there is nothing to fall back to; `note` carries the doctor's own
    /// explanation when it has one.
    AcpUnavailable { label: String, note: Option<String> },
    /// EXP-849: this resume asked to continue on a DIFFERENT account and the
    /// run cannot be handed over — codex (one login per session, its
    /// conversation lives in the login's own rollout store) or a missing
    /// target profile.
    AccountSwitchRefused { message: String },
    /// #EXP-1383: a session of an agent's conversation tree could not get
    /// its TEAM-scoped agent key (the server refused the mint, or answered
    /// with a key not confined to the team). It never falls back to the
    /// device's full key, so it does not run. #EXP-2081 `retry`: the mint
    /// failed in a way that can pass by itself (an answer this build could
    /// not read, the local key store), as opposed to the server refusing it
    /// (an HTTP 4xx) or a tree with no team.
    AgentKeyUnavailable { message: String, retry: bool },
    /// #EXP-2118: the device's loopback MCP gateway could not start, so the
    /// session's agent would reach the server unsealed. It does not run.
    GatewayUnavailable { message: String },
    /// #EXP-2231 (device-sandbox.json): a teammate's session this device
    /// must sandbox and cannot (`copy.unavailable`), or a login the sandbox
    /// cannot use (`copy.noToken`). It never runs unsandboxed.
    SandboxRefused { message: String },
}

impl DisabledReason {
    /// User-facing copy (§7.1: inline error / disabled-button helper text,
    /// and the agent message a refused pickup posts into the conversation).
    pub fn message(&self) -> String {
        match self {
            DisabledReason::GithubAppMissing { message, .. } => message.clone(),
            DisabledReason::DoctorFailed(check) => {
                check.error.clone().unwrap_or_else(|| format!("{} is not available", check.tool))
            }
            DisabledReason::TokenDenied { message } => message.clone(),
            DisabledReason::AccountSwitchRefused { message } => message.clone(),
            DisabledReason::AgentKeyUnavailable { message, .. }
            | DisabledReason::GatewayUnavailable { message }
            | DisabledReason::SandboxRefused { message } => message.clone(),
            DisabledReason::AcpUnavailable { label, note } => match note {
                Some(note) => format!("{label} cannot run a session here: {note}"),
                None => format!("{label} cannot run a session on this machine."),
            },
        }
    }

    /// #EXP-2081: whether the cause can pass WITHOUT the person writing
    /// again, so a refused wake keeps its messages pending and the pickup
    /// tries again on a backoff: the device is not ready (the agent CLI or
    /// git missing or mid-update, a CLI too old for the engine) or a key
    /// could not be minted yet. `false` = the refusal answers the messages
    /// for good (a policy the person has to act on: the GitHub App, a
    /// denied token, an account the run cannot move to, a mint the server
    /// refused), and they are consumed with it.
    pub fn passes_by_itself(&self) -> bool {
        match self {
            DisabledReason::DoctorFailed(_)
            | DisabledReason::AcpUnavailable { .. }
            | DisabledReason::GatewayUnavailable { .. } => true,
            DisabledReason::AgentKeyUnavailable { retry, .. } => *retry,
            DisabledReason::GithubAppMissing { .. }
            | DisabledReason::TokenDenied { .. }
            | DisabledReason::AccountSwitchRefused { .. }
            | DisabledReason::SandboxRefused { .. } => false,
        }
    }
}

/// A hard failure in the sequence (network/git/filesystem) — distinct from
/// [`DisabledReason`], which is the expected "can't run, here's why" surface.
#[derive(Debug)]
pub enum CodingError {
    Api(ApiError),
    Git(GitError),
    Io(String),
    Terminal(String),
}

impl std::fmt::Display for CodingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodingError::Api(err) => write!(f, "api: {err}"),
            CodingError::Git(err) => write!(f, "git: {err}"),
            CodingError::Io(msg) => write!(f, "io: {msg}"),
            CodingError::Terminal(msg) => write!(f, "terminal: {msg}"),
        }
    }
}

impl std::error::Error for CodingError {}

impl From<ApiError> for CodingError {
    fn from(err: ApiError) -> Self {
        CodingError::Api(err)
    }
}

impl From<GitError> for CodingError {
    fn from(err: GitError) -> Self {
        CodingError::Git(err)
    }
}

/// Steps 0–6 done: everything the foreground needs to open the Claude tab.
#[derive(Debug)]
pub struct PreparedLaunch {
    /// The `sessions` row id — keys the session tab (§06), the steer session
    /// room (§08) and the run record.
    pub session_id: String,
    /// What the session is called on this device ([`session_label`]):
    /// `EXP-42`, `EXP-42 +2`, its title, an agent's name. Feeds the
    /// log/registry surfaces.
    pub issue_identifier: String,
    pub worktree: PathBuf,
    /// The shared clone the worktree hangs off (`<repos_root>/<owner>/<name>`)
    /// — the token refresher's ambient-auth target (EXP-73: the credential
    /// file + helper config live in the clone's shared `.git`, so refreshing
    /// the clone covers every worktree).
    pub clone: PathBuf,
    /// The team `repositories` row id — re-mints the installation token
    /// mid-session (EXP-56 P9). `None` for a repo-less session (nothing to
    /// refresh: no clone, no token).
    pub repository_id: Option<String>,
    /// The real git branch (keeps its `/`), e.g. `exp/EXP-42` or
    /// `exp/session-<id8>` ([`session_branch`]), so
    /// `LocalSessions::holds_branch` protects the worktree and the
    /// inventory's `busy` follows. Empty for a repo-less session.
    pub branch: String,
    /// EXP-637: what [`branch`](Self::branch) was cut from — the run
    /// cleanup's "did anything land here" compare. `None` for an issue's
    /// session (the prune owns its worktree) and repo-less sessions.
    pub base_branch: Option<String>,
    /// EXP-688: the git ref "Latest changes" is measured from —
    /// `origin/<base>` for every session that has a repo (a child's base is
    /// its parent's branch). Unlike [`base_branch`](Self::base_branch) this
    /// is set for issue sessions too: it is the DIFF base, not the cleanup
    /// compare. `None` for a repo-less session — nothing to diff against.
    pub base_ref: Option<String>,
    /// EXP-637: the session worktree to auto-remove when the session ends,
    /// iff it is clean and carries no commits ([`crate::run_cleanup`]).
    /// `None` for an issue's session (its worktree survives by design) and
    /// for sessions with no worktree of their own.
    pub run_cleanup: Option<RunCleanup>,
    /// EXP-792: every picked team MCP server this run starts WITHOUT (not
    /// connected, refresh failed, removed, the resolve call failed) plus the
    /// server's own launch notes, as [`ResolvedMcp::warnings`] left them.
    /// Never a secret and never a blocker: the hosts show them (the desktop
    /// as one toast, the CLI as log lines) so a run missing its tools is not
    /// a silent one. Empty for every pick-less launch.
    pub mcp_warnings: Vec<String>,
    /// The agent invocation in the worktree (§7.1 step 7): program, cwd and
    /// env. `args` is always EMPTY — the ACP adapter composes the argv.
    pub spawn: SpawnSpec,
    /// EXP-746: the ACP engine's half of the spawn.
    pub acp: AcpLaunch,
    /// Tab strip default title (`claude · EXP-42` / `claude · EXP-42 +2`).
    pub tab_title: String,
    /// Issue identity re-attached to live OSC titles (EXP-145): `EXP-42` /
    /// `EXP-42 +2` — claude's OSC titles replace the whole tab title, so the
    /// strip shows `EXP-42 · <claude's title>`.
    pub tab_title_prefix: String,
    /// EXP-1292: the `messages.id` the seed turn delivers (a resume's waking
    /// message), consumed by the engine once that turn is sent. `None` for a
    /// fresh session (its brief is no message) and a device-started resume.
    pub seed_message_id: Option<String>,
    /// #EXP-2085: one line the host says as this run starts (the pickup's
    /// relaunch note: the background tasks the restart ended), a feed notice
    /// and the lead of the agent's first input. `None` from [`prepare`].
    pub start_note: Option<String>,
    /// EXP-275/EXP-690: the spawn runs with permissions bypassed
    /// (`--dangerously-skip-permissions` / codex bypass — mirrors
    /// `permission_args`: every claude/codex run bypasses, and plan mode
    /// wins the starting mode, so it clears this). The activity emitter uses
    /// it to keep permission-flavored
    /// notifications from becoming "blocked on approval" cards.
    pub bypass_permissions: bool,
    /// EXP-529: the spawn launched into plan mode. EXP-1280: Exponential's
    /// plan mode (the engine's flag), never a CLI permission mode, so it
    /// rides NEXT TO `bypass_permissions` (always on). The activity emitter
    /// stamps it into the launch narration.
    pub plan_mode: bool,
    /// EXP-383: which agent CLI the spawn runs. The steer wiring picks the
    /// matching activity emitter (claude transcript tail / codex rollout
    /// tail) — every steer-room launch path flows through
    /// here, so resume needs no separate plumbing.
    pub agent: CodingAgent,
    /// EXP-443: claude's own session id, minted here and passed via
    /// `--session-id` so the transcript pin (and the hook router's `bound`
    /// set) exist before the first hook fires. `None` on native resume (the
    /// conversation keeps its original id — the SessionStart hook seeds the
    /// pin instead) and on non-claude agents.
    pub claude_session_id: Option<String>,
    /// EXP-443: the originator stamped into codex's rollout metas via
    /// [`crate::argv::CODEX_ORIGINATOR_ENV`] — the codex emitter's discovery
    /// discriminator. `None` on non-codex agents.
    pub codex_originator: Option<String>,
    /// EXP-443: the exact rollout session id a codex NATIVE RESUME reopens —
    /// the strongest discovery pin (an id match beats any originator/mtime
    /// heuristic). `None` on fresh spawns and non-codex agents.
    pub codex_resume_id: Option<String>,
    /// EXP-478: the clone's launch gate, held since BEFORE the worktree was
    /// created — the auto-prune's policy is a pre-fetch snapshot that cannot
    /// protect a worktree born after it, so the gate parks the prune for the
    /// launch's whole flight. The host `.take()`s it out and drops it only
    /// after it registered the session; failure paths release via RAII.
    /// `None` for a repo-less session (no worktree to protect).
    pub launch_hold: Option<crate::launch_gate::LaunchHold>,
    /// EXP-1005: the start-time account pick that moved this launch off the
    /// account its options named (`None` = it runs on that account). The
    /// seed prompt carries the note; hosts log it.
    pub account_pick: Option<crate::account_rotation::StartPick>,
    /// EXP-1334: the team MCP pick this launch resolved
    /// ([`ResolvedMcp::pick`]): the baseline a live run's between-turn check
    /// compares `sessions.mcpPicks` against. `None` = unknown.
    pub mcp_pick: Option<Vec<String>>,
    /// #EXP-1658: the skill pick this launch resolved
    /// ([`crate::team_skills::ResolvedSkills::pick`]): the baseline the
    /// between-turn check compares `sessions.skillPicks` against. `None` =
    /// unknown.
    pub skill_pick: Option<Vec<String>>,
    /// VAPP-33: who may steer this run over eNet (`fixtures/steer-enet.json`
    /// ACCESS), off the synced row. `None` = unknown: nobody can.
    pub audience: Option<SteerAudience>,
}

/// VAPP-33: the session row's half of the eNet steer access rule: its team
/// (whose registry list names the viewer), its starter, and `shared`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteerAudience {
    pub team_id: String,
    pub starter_user_id: String,
    pub shared: bool,
}

impl SteerAudience {
    /// The audience of `row`, when the row names its team and starter.
    pub fn of(row: &WorkItem) -> Option<SteerAudience> {
        Self::named(row.team_id.as_deref(), row.user_id.as_deref(), row.shared)
    }

    /// The audience a session's team, starter and sharing name, when both
    /// are set (a synced row's columns as they are).
    pub fn named(team_id: Option<&str>, starter_user_id: Option<&str>, shared: bool) -> Option<SteerAudience> {
        Some(SteerAudience {
            team_id: team_id.filter(|id| !id.is_empty())?.to_string(),
            starter_user_id: starter_user_id.filter(|id| !id.is_empty())?.to_string(),
            shared,
        })
    }
}

/// [`prepare`]'s outcome: ready to spawn, or disabled-with-reason.
#[derive(Debug)]
pub enum Prepared {
    Ready(PreparedLaunch),
    Disabled(DisabledReason),
}

/// §7.1's `LaunchOutcome`, produced by the host's spawn (or directly by the
/// caller when [`prepare`] returned [`Prepared::Disabled`]).
#[derive(Debug)]
pub enum LaunchOutcome {
    Spawned {
        session_id: String,
        terminal_tab: TabId,
        worktree: PathBuf,
        branch: String,
    },
    Disabled {
        reason: DisabledReason,
    },
}

/// Where the per-session `--settings` files live: under the app data dir,
/// NEVER in the worktree. A `.claude/settings.json` inside the tree would be
/// committable by the agent AND would land in claude's project-approval scan
/// (the EXP-98 trap that made `.exp-mcp.json` non-discoverable). Files sit
/// one level down in a per-process dir (`claude-hooks/<pid>/`) so the path
/// in the agent's argv encodes WHICH exponential process (desktop or CLI
/// daemon — they share the data dir) spawned the session; the reaper's quit
/// sweep skips sessions a live sibling still owns (REV-20).
const HOOK_SETTINGS_DIR: &str = "claude-hooks";

/// EXP-773: the ONE `runs.json` `transport` value. The field survives the
/// PTY's deletion so an older reader still parses a record we write, and so
/// [`crate::run_registry::RunRecord::is_acp`] can refuse to resume a `"pty"`
/// record this build can no longer re-enter.
pub const ACP_TRANSPORT: &str = "acp";

/// One settings file per session accumulates; drop the ancient ones.
const HOOK_SETTINGS_TTL: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// The instance's `/api/mcp` endpoint from the tRPC base URL.
fn mcp_url(base_url: &str) -> String {
    format!("{}/api/mcp", base_url.trim_end_matches('/'))
}

/// EXP-1458: where a launched session's agent reaches Exponential's MCP —
/// `(base URL, bearer)` with `{base}/api/mcp` the endpoint: ALWAYS the
/// device's loopback MCP GATEWAY (`codemode::gateway_grant`). The agent
/// holds a per-run gateway token and the real `expu_` key stays in the
/// grant, which forwards every call upstream through
/// [`crate::mcp_gateway::SealingTransform`] (content sealed on the way up,
/// opened on the way back). #EXP-2118: the route never depends on whether
/// the key holder runs at the launch: an agent keeps its route for life,
/// while the gateway decides per CALL (a clear tree takes plaintext, any
/// other waits for the holder, then fails with the reason; nothing leaves
/// in clear). No loopback port = only a clear tree is wired directly, any
/// other session does not run ([`DisabledReason::GatewayUnavailable`]).
/// `codemode::revoke` (the engine's run end) drops the grant with the run's
/// code-mode token.
#[cfg(not(test))]
fn gateway_allowed_here() -> bool {
    true
}

// The seal service is process-global and other tests install one: a
// launcher test routes through the gateway only when it opts in on its own
// thread.
#[cfg(test)]
thread_local! {
    static GATEWAY_IN_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn gateway_allowed_here() -> bool {
    GATEWAY_IN_TEST.with(std::cell::Cell::get)
}

/// The gateway's transform of `row`'s session. A `sandboxed` one, and any in a
/// member space, opens the encrypted files of its own chat alone.
fn session_transform(deps: &CodingDeps, row: &WorkItem, sandboxed: bool) -> crate::mcp_gateway::SealingTransform {
    crate::mcp_gateway::SealingTransform::new(&row.id, row.root_id_or_self(), Some(Arc::clone(&deps.trpc)))
        .with_files(&deps.data_dir, &deps.account_id)
        .with_other_chats(!sandboxed && !api::member_spaces::active())
}

fn mcp_route(deps: &CodingDeps, row: &WorkItem, personal_key: &str, sandboxed: bool) -> Result<(String, String), DisabledReason> {
    let direct = || (deps.trpc.base_url().to_string(), personal_key.to_string());
    if !gateway_allowed_here() {
        return Ok(direct());
    }
    let upstream = codemode::Upstream {
        name: crate::mcp_servers::RESERVED_CONFIG_KEY.to_string(),
        url: mcp_url(deps.trpc.base_url()),
        headers: vec![
            ("Authorization".to_string(), format!("Bearer {personal_key}")),
            (api::trpc::SESSION_HEADER.to_string(), row.id.clone()),
        ],
    };
    let transform = Arc::new(session_transform(deps, row, sandboxed));
    gateway_or_direct(row, codemode::gateway_grant(&row.id, &row.id, upstream, transform), direct)
}

/// [`mcp_route`]'s answer for the gateway `grant`: without one only a clear
/// tree (plaintext is its legal wire) is wired directly.
fn gateway_or_direct(
    row: &WorkItem,
    grant: Result<codemode::Grant, String>,
    direct: impl FnOnce() -> (String, String),
) -> Result<(String, String), DisabledReason> {
    match grant {
        Ok(grant) => Ok((grant.url, grant.token)),
        Err(reason) if row.clear_tree || crate::sealing::tree_clear(row.root_id_or_self()) => {
            log::warn!("coding: the MCP gateway is unavailable, wiring {} (a clear tree) directly: {reason}", row.id);
            Ok(direct())
        }
        Err(reason) => {
            log::warn!("coding: the MCP gateway is unavailable, {} does not run: {reason}", row.id);
            Err(DisabledReason::GatewayUnavailable { message: format!("The session can't run on this device: its encryption gateway could not start ({reason}).") })
        }
    }
}

/// A single filesystem path segment from an untrusted server id — a crafted
/// id can never escape the directory it is joined onto.
fn path_segment(id: &str) -> Option<String> {
    let segment: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    (!segment.is_empty()).then_some(segment)
}

/// EXP-1124: the flag-settings layer every ACP claude spawn carries. Flag
/// settings outrank the user's, and a user `defaultMode: auto` otherwise
/// routes tool calls through the server-side classifier before
/// `can_use_tool` ever reaches the adapter, so auto is disabled outright.
/// EXP-1280: the CLI only ever runs `bypassPermissions` (plan mode is
/// Exponential's), so `useAutoModeDuringPlan` is gone.
pub const CLAUDE_FLAG_SETTINGS: &str = r#"{"permissions":{"disableAutoMode":"disable"}}"#;

/// EXP-746: the claude `--settings` file ([`CLAUDE_FLAG_SETTINGS`], EXP-1124;
/// #EXP-1890: the same bytes for a worktree and a repo-less run)
/// at a per-pid path. It wires no hooks (the engine reads `session/update`
/// notifications), and claude's `--settings <path>` argv is the REAPER's only process-selection
/// anchor (`reaper::select` matches the `claude-hooks/<pid>/` segment in the
/// process COMMAND LINE, reaper.rs:111), so an ACP claude that dropped the
/// flag would be invisible to the quit sweep and EXP-300's escaped processes
/// would return. `None` for every other agent — the reaper never anchored
/// those either (their children die with the engine's kill-on-drop guard).
fn write_acp_reaper_anchor(
    data_dir: &Path,
    session_id: &str,
    agent: CodingAgent,
) -> Option<PathBuf> {
    if agent != CodingAgent::Claude {
        return None;
    }
    let content = CLAUDE_FLAG_SETTINGS;
    let root = data_dir.join(HOOK_SETTINGS_DIR);
    prune_hook_settings(&root);
    let dir = root.join(std::process::id().to_string());
    let segment = path_segment(session_id)?;
    let settings = dir.join(format!("{segment}.settings.json"));
    // A lost anchor launches claude WITHOUT the flag layer (the EXP-1124
    // classifier wall), so retry once and say so rather than fail silently.
    let write = || {
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&settings, &content))
    };
    if let Err(err) = write().or_else(|_| write()) {
        log::warn!("coding: could not write the claude flag settings {}: {err}", settings.display());
        return None;
    }
    Some(settings)
}

/// EXP-746: can this launch actually run on the ACP engine? Both halves must
/// hold — the AGENT speaks the protocol ([`ToolCheck::acp`], non-fatal and
/// separate from the launch gate) and the HOST can drive one
/// ([`CodingDeps::acp_available`]).
///
/// EXP-752: plan mode is NOT an exception — a plan-mode launch resolves its
/// transport exactly like any other.
fn acp_ready(
    report: &crate::doctor::DoctorReport,
    agent: CodingAgent,
    deps: &CodingDeps,
) -> bool {
    deps.acp_available && report.check_for(agent).acp == Some(true)
}

/// EXP-758: the doctor's own explanation for [`acp_ready`] answering `false`,
/// when it has one — the claude version-floor copy, codex's version floor.
/// `None` for a host with no engine, where the reason is this BUILD rather
/// than anything the CLI could tell the user.
fn acp_note<'a>(report: &'a crate::doctor::DoctorReport, agent: CodingAgent) -> Option<&'a str> {
    report
        .check_for(agent)
        .acp_note
        .as_deref()
        .filter(|note| !note.trim().is_empty())
}

/// EXP-773: the ACP gate. The engine is the ONE coding transport, so an
/// agent that fails the doctor's `acp` check (or a host with no engine at
/// all) cannot start a run — it says WHY instead of silently opening a
/// terminal tab nobody asked for.
fn acp_gate(
    report: &crate::doctor::DoctorReport,
    agent: CodingAgent,
    deps: &CodingDeps,
) -> Option<DisabledReason> {
    if acp_ready(report, agent, deps) {
        return None;
    }
    Some(DisabledReason::AcpUnavailable {
        label: agent.label().to_string(),
        note: acp_note(report, agent).map(str::to_string),
    })
}

/// EXP-758: the step-0 doctor gate for the launch's agent — the agent's own
/// CLI check, plus git when the launch clones (`needs_git`). EXP-1138: then
/// the LOGIN the launch spends (`account`, [`DoctorReport::account_failure`])
/// — no profile, or a signed-out one, refuses.
fn doctor_gate(
    report: &crate::doctor::DoctorReport,
    deps: &CodingDeps,
    agent: CodingAgent,
    account: Option<&str>,
    needs_git: bool,
) -> Option<ToolCheck> {
    let failed = if needs_git {
        report.first_failure_for(agent)
    } else {
        let check = report.check_for(agent);
        (!check.ok).then_some(check)
    };
    if let Some(failed) = failed {
        return Some(failed.clone());
    }
    report.account_failure(&deps.settings, &deps.data_dir, agent, account)
}

/// Drop settings files past the TTL wherever they sit in the tree — per-pid
/// dirs and pre-REV-20 flat files alike — and clear pid dirs that end up
/// empty (`remove_dir` refuses non-empty ones, so a live dir is never lost).
/// THIS process's dir is skipped whole: its anchors belong to live runs, and
/// removing it could race a concurrent launch's `create_dir_all` + write.
fn prune_hook_settings(root: &Path) {
    let own = std::process::id().to_string();
    let stale = |entry: &std::fs::DirEntry| {
        entry
            .metadata()
            .and_then(|meta| meta.modified())
            .map(|modified| modified.elapsed().is_ok_and(|age| age > HOOK_SETTINGS_TTL))
            .unwrap_or(false)
    };
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() == own.as_str() {
                continue;
            }
            if let Ok(files) = std::fs::read_dir(&path) {
                for file in files.flatten() {
                    if stale(&file) {
                        let _ = std::fs::remove_file(file.path());
                    }
                }
            }
            let _ = std::fs::remove_dir(&path);
        } else if stale(&entry) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The per-agent MCP wiring, shared by every session launch, resume and the
/// agent shell. It
/// authenticates the spawned agent as the real user against `/api/mcp`:
///
/// - claude: the cwd `.exp-mcp.json` (any subagents it spawns inherit the
///   session's MCP servers; NOT named .mcp.json — EXP-98, see
///   [`crate::mcp_json`]) — the ONLY on-disk consumer of the raw key.
///   EXP-474 invariant: the launch HARD-FAILS unless that file is verifiably
///   git-ignored at the cwd ([`crate::git_worktree::ensure_ignored`], run
///   BEFORE the write so an unguardable repo never gets the key on disk).
/// - codex: `-c mcp_servers.*` argv overrides; the raw key rides ONLY the
///   spawn env (EXP_MCP_TOKEN) — never disk, never argv.
/// EXP-637: the GUARD half of [`wire_agent_mcp`], split out so a repo whose
/// ignore rules can't be verified fails the launch before any key is
/// written.
///
/// EXP-773: only the agent SHELL still writes a key file. A coding run is
/// ACP-only, where claude gets `AgentMcp::ClaudeInline` — nothing lands in
/// the cwd and the key rides the child env — so there is nothing to guard.
fn guard_agent_mcp(agent: CodingAgent, cwd: &Path, shell: bool) -> Result<(), CodingError> {
    if agent == CodingAgent::Claude && shell {
        // EXP-474: the key never lands in a repo we cannot prove ignores it.
        crate::git_worktree::ensure_ignored(cwd, &[crate::mcp_json::MCP_JSON_FILE])?;
    }
    Ok(())
}

/// EXP-637: `session_id` is the `sessions` row this launch runs — it rides
/// every MCP call as `X-Exp-Session-Id` so the server can resolve
/// `exponential_sessions_end` (and spare a self-merged session).
/// `None` = no session (agent shells), which keeps the pre-EXP-637 wiring
/// byte-identical.
///
/// EXP-773: `shell` marks the `+` menu's agent SHELL — an interactive TUI,
/// the only remaining consumer of claude's cwd `.exp-mcp.json`. Every coding
/// run is the ACP engine, where claude takes the inline config instead.
fn wire_agent_mcp(
    agent: CodingAgent,
    cwd: &Path,
    base_url: &str,
    personal_key: &str,
    session_id: Option<&str>,
    shell: bool,
) -> Result<AgentMcp, CodingError> {
    match agent {
        CodingAgent::Claude if !shell => {
            // EXP-746: no key file on the ACP arm — the engine passes inline
            // `--mcp-config` JSON with a `${EXP_MCP_TOKEN}` header and the key
            // rides the child env ([`apply_mcp_env`]).
            Ok(AgentMcp::ClaudeInline {
                url: mcp_url(base_url),
                session_id: session_id.map(str::to_string),
            })
        }
        CodingAgent::Claude => {
            // Re-run the guard: cheap, and it keeps this function safe to
            // call on its own.
            crate::git_worktree::ensure_ignored(cwd, &[crate::mcp_json::MCP_JSON_FILE])?;
            write_mcp_json(cwd, base_url, personal_key, session_id)
                .map_err(|e| CodingError::Io(format!("write .exp-mcp.json: {e}")))?;
            Ok(AgentMcp::ClaudeFile)
        }
        CodingAgent::Codex => Ok(AgentMcp::CodexOverrides {
            url: mcp_url(base_url),
            session_id: session_id.map(str::to_string),
        }),
    }
}

/// The spawn-env half of [`wire_agent_mcp`]: the MCP credential for codex
/// rides the ENV (claude's rides `.exp-mcp.json`) — codex reads it through
/// `bearer_token_env_var`.
fn apply_mcp_env(
    spawn: SpawnSpec,
    agent: CodingAgent,
    personal_key: &str,
    session_id: Option<&str>,
    shell: bool,
) -> SpawnSpec {
    let spawn = match agent {
        // EXP-746: the ACP arm's inline `--mcp-config` reads the key from the
        // env (`${EXP_MCP_TOKEN}`); the agent shell keeps it in `.exp-mcp.json`.
        CodingAgent::Claude if !shell => with_claude_mcp_timeout(
            spawn.env(MCP_TOKEN_ENV, personal_key),
            std::env::var_os(CLAUDE_MCP_TOOL_TIMEOUT_ENV),
        ),
        CodingAgent::Claude => {
            with_claude_mcp_timeout(spawn, std::env::var_os(CLAUDE_MCP_TOOL_TIMEOUT_ENV))
        }
        CodingAgent::Codex => spawn.env(MCP_TOKEN_ENV, personal_key),
    };
    // EXP-637: harmless (and unread) on claude/codex, which carry the session
    // header in their own config.
    match session_id {
        Some(id) => spawn.env(MCP_SESSION_ID_ENV, id),
        None => spawn,
    }
}

/// EXP-792 (EXP-747 B2): the account PROFILE half of the spawn env — ONLY
/// the agent's config-dir variable (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`)
/// pointed at the profile's dir under `{data_dir}/agents/<agent>/<id>/`.
/// Nothing at all for an unpinned slot and for an id no profile answers to —
/// never reached by a launch, which resolves a profile first and is refused
/// without one ([`DoctorReport::account_failure`]).
pub fn apply_account_env(
    spawn: SpawnSpec,
    agent: CodingAgent,
    data_dir: &Path,
    account: Option<&str>,
) -> SpawnSpec {
    // #EXP-2806: the config dir and (EXP-1533) a profile's long-lived token,
    // as every host's run gets them.
    crate::agent_profiles::launch_env(data_dir, agent, account)
        .into_iter()
        .fold(spawn, |spawn, (key, value)| spawn.env(key, value))
}

/// EXP-1533 — the `CLAUDE_CODE_OAUTH_TOKEN` pair of a claude profile that
/// holds a valid setup token ([`crate::claude_token`]).
pub fn long_lived_env(data_dir: &Path, agent: CodingAgent, account: Option<&str>) -> Option<(String, String)> {
    if agent != CodingAgent::Claude {
        return None;
    }
    let dir = crate::agent_profiles::config_root(data_dir, agent, account?)?;
    crate::claude_token::env(&dir)
}

/// EXP-981: the env var that pins the model claude's SUBAGENTS run on. Claude
/// reads it at spawn; there is no flag for it.
pub const CLAUDE_SUBAGENT_MODEL_ENV: &str = "CLAUDE_CODE_SUBAGENT_MODEL";

/// The subagent-model half of the spawn env, applied at every site
/// [`apply_account_env`] is (sessions, resumes and agent shells alike). Nothing at all for a blank pick (the CLI's own
/// default) or for any agent but claude.
///
/// The value is the same one the `--model` flag gets: claude takes its model
/// ALIASES verbatim, so [`crate::argv::claude_model_arg`] is the one
/// normalization both go through and the subagent can never end up on a
/// spelling the main agent would reject.
pub fn apply_subagent_model_env(
    spawn: SpawnSpec,
    agent: CodingAgent,
    subagent_model: &str,
) -> SpawnSpec {
    if !agent.supports_subagent_model() {
        return spawn;
    }
    match crate::argv::claude_model_arg(subagent_model) {
        Some(model) => spawn.env(CLAUDE_SUBAGENT_MODEL_ENV, model),
        None => spawn,
    }
}

/// Fable is always 5.2 and Opus always 5.6: every claude spawn pins the
/// CLI's own `fable` and `opus` aliases (a `/model opus` typed as a prompt,
/// the CLI's picker) to [`crate::agent::CLAUDE_FABLE_MODEL`] and
/// [`crate::agent::CLAUDE_OPUS_MODEL`]. Nothing for any other agent.
pub fn apply_fable_model_env(spawn: SpawnSpec, agent: CodingAgent) -> SpawnSpec {
    if agent != CodingAgent::Claude {
        return spawn;
    }
    spawn
        .env(crate::agent::CLAUDE_FABLE_MODEL_ENV, crate::agent::CLAUDE_FABLE_MODEL)
        .env(crate::agent::CLAUDE_OPUS_MODEL_ENV, crate::agent::CLAUDE_OPUS_MODEL)
}

/// FEED-25: bound every claude MCP call (both arms — the agent shell and the
/// ACP child run with the same [`SpawnSpec`] env). `inherited` is the
/// host's own `MCP_TOOL_TIMEOUT`: a user who tuned it keeps their value, the
/// launcher only fills the CLI's no-timeout default.
fn with_claude_mcp_timeout(spawn: SpawnSpec, inherited: Option<std::ffi::OsString>) -> SpawnSpec {
    if inherited.is_some_and(|value| !value.is_empty()) {
        return spawn;
    }
    spawn.env(CLAUDE_MCP_TOOL_TIMEOUT_ENV, CLAUDE_MCP_TOOL_TIMEOUT_MS.to_string())
}

/// #EXP-2596: a claude run with code mode wired: the FEED-25 bound the
/// launcher filled becomes [`CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS`], so an
/// exec runs to its own timeout_ms. A host's own value is left alone (the
/// code-mode server caps execs under it: [`codemode_client_timeout`]).
fn with_codemode_tool_timeout(mut spawn: SpawnSpec, agent: CodingAgent, team_mcp: &ResolvedMcp) -> SpawnSpec {
    if agent != CodingAgent::Claude || !team_mcp.servers.iter().any(|server| server.name == codemode::SERVER_NAME) {
        return spawn;
    }
    let filled = CLAUDE_MCP_TOOL_TIMEOUT_MS.to_string();
    for (key, value) in spawn.env.iter_mut() {
        if key == CLAUDE_MCP_TOOL_TIMEOUT_ENV && *value == filled {
            *value = CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS.to_string();
        }
    }
    spawn
}

/// #EXP-2596: how long the run's agent CLI waits for one code-mode call:
/// claude = the host's own `MCP_TOOL_TIMEOUT` when set (`inherited`; an
/// unreadable one = the CLI's no-timeout default), else what
/// [`with_codemode_tool_timeout`] filled; codex = its `tool_timeout_sec` on
/// the code-mode entry. `None` = no ceiling to cap under.
fn codemode_client_timeout(agent: CodingAgent, inherited: Option<std::ffi::OsString>) -> Option<std::time::Duration> {
    match agent {
        CodingAgent::Claude => match inherited.filter(|value| !value.is_empty()) {
            Some(value) => value.to_str().and_then(|text| text.trim().parse::<u64>().ok()).map(std::time::Duration::from_millis),
            None => Some(std::time::Duration::from_millis(CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS)),
        },
        CodingAgent::Codex => Some(std::time::Duration::from_secs(eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS)),
    }
}

/// #EXP-2596: tell the code-mode server the run's client ceiling.
fn set_codemode_client_timeout(session_id: &str, agent: CodingAgent) {
    if let Some(timeout) = codemode_client_timeout(agent, std::env::var_os(CLAUDE_MCP_TOOL_TIMEOUT_ENV)) {
        codemode::set_client_timeout(session_id, timeout);
    }
}

/// EXP-792: the launch's team MCP server pick, resolved server-side
/// (`mcpServers.resolveForLaunch`: the member's own credentials, refreshed
/// there). A pick NEVER blocks a launch: a server the member has not
/// connected, one whose refresh failed, one the team removed, or a failed
/// resolve call altogether is skipped with a logged warning and the run
/// starts without those tools. An empty pick resolves to nothing without
/// touching the network (every pick-less launch and every agent shell).
///
/// EXP-1140: resolved FOR `session_id` — the server hands out only that
/// row's persisted pick, to its owner or host, and never for the agent's own
/// key. EXP-1292: the pick lives on the `sessions` row (set by
/// `sessions.send`), so no ids are named here — the row's whole pick plus
/// the members' shared connections and the roster for the note (FEED-73).
/// #EXP-1658: the session's team skills, resolved server-side
/// (`skills.resolveForLaunch`) and written to its launcher-owned folder
/// ([`crate::team_skills`]). Like the MCP pick it NEVER blocks a launch: a
/// failed resolve is a logged warning and the run starts without skills.
fn resolve_team_skills(deps: &CodingDeps, session_id: &str) -> crate::team_skills::ResolvedSkills {
    let resolved = crate::team_skills::resolve(&*deps.tools, &deps.data_dir, session_id);
    for warning in &resolved.warnings {
        log::warn!("{warning}");
    }
    resolved
}

/// #NEW-148 (@exp/emcp hub-client.json): mount the run's team MCP servers
/// behind the device hub, leaving ONE `team` entry in `team_mcp`, and write
/// their verified skills into the session's skill dir. Called BEFORE
/// the device's own entries (computer use, code mode, screen memory) are
/// attached; never a blocker (every miss is a logged warning).
fn route_team_mcp(
    deps: &CodingDeps,
    team_mcp: &mut ResolvedMcp,
    team_skills: &mut crate::team_skills::ResolvedSkills,
    session_id: &str,
    label: &str,
) {
    let warned = team_mcp.warnings.len();
    let skills_warned = team_skills.warnings.len();
    let mounted = crate::team_hub::route(team_mcp, &deps.data_dir, Arc::clone(&deps.tools), session_id, label);
    crate::team_hub::write_mcp_skills(&deps.data_dir, session_id, &mounted, team_skills);
    for warning in team_mcp.warnings[warned..].iter().chain(&team_skills.warnings[skills_warned..]) {
        log::warn!("{warning}");
    }
}

fn resolve_mcp_servers(deps: &CodingDeps, session_id: &str) -> ResolvedMcp {
    let resolved = crate::mcp_servers::resolve(&*deps.tools, None, session_id);
    for warning in &resolved.warnings {
        log::warn!("{warning}");
    }
    resolved
}

/// EXP-1196: give the run this device's computer-use server while its
/// Computer use switch is on — #EXP-1899: and the RUN did not opt out
/// (`options`' per-run `computer_use`; a run's own `true` never wins over a
/// switch that is off, [`LaunchOptions::computer_use_on`]). The grant names the run by `session_id`, so it
/// is minted after the row exists like the team servers; the entry and its
/// token then ride [`ResolvedMcp`] through the same config and env path.
/// `label` = what the agent cursor's badge shows while this run drives
/// ([`session_label`]).
///
/// #EXP-1514: WHERE it happens is [`crate::computer_place::resolve`]'s
/// answer, asked at every launch (this is called at the first start and at
/// every resume, relaunch and reconfigure): an agent space of the session's
/// own (`epilot::grant_space`, no round trip: its first call asks the
/// desktop, and a desktop that did not answer is never the person's
/// screen), the person's screen (`epilot::grant`), or nothing. A launch
/// that is not a space run closes the session's kept space FIRST (the pick
/// or the offer changed since its last launch), so a person run never
/// drives beside it. A failed grant launches without, with a warning in the
/// log and no section in the prompt; a space grant that fails is never
/// turned into the person's screen. `had_space` = the session's run record
/// says it had a space ([`crate::run_registry::RunRecord::had_space`]): a
/// first call that finds none says it is new and empty.
fn attach_computer_use(
    deps: &CodingDeps,
    options: &LaunchOptions,
    team_mcp: &mut ResolvedMcp,
    session_id: &str,
    label: &str,
    had_space: bool,
) -> crate::computer_place::Placed {
    use crate::computer_place::{Inputs, Pick, Place, Placed};
    let inputs = Inputs {
        switch: deps.settings.computer_use,
        computer_use: options.computer_use_on(true),
        session: options.computer_place,
        pick: Pick::of(deps.settings.computer_use_display_id.as_deref()),
    };
    crate::computer_place::machine(|machine| {
        let mut undrivable = None;
        let place = crate::computer_place::resolve(&inputs, || machine.space_offer(), || match machine.screen() {
            Ok(()) => true,
            Err(reason) => {
                undrivable = Some(reason);
                false
            }
        });
        if place != Place::Space && machine.kept(session_id) {
            log::info!("coding: session {session_id}'s launch is not a space run: its agent space closes first");
            machine.close_space(session_id);
        }
        let granted = match place {
            // Row 5 when the screen was the place and cannot be driven
            // (asked only then); rows 1 and 4 say nothing.
            Place::None => {
                epilot::note_cannot_run(session_id, undrivable.as_deref());
                return Placed::None(undrivable);
            }
            Place::Person => machine.grant(session_id, label).map(|grant| (grant, Placed::Person)),
            Place::Space => machine.grant_space(session_id, label, had_space).map(|grant| (grant, Placed::Space)),
        };
        match granted {
            Ok((grant, placed)) => {
                epilot::note_cannot_run(session_id, None);
                crate::mcp_servers::attach_computer(team_mcp, &grant);
                if placed == Placed::Space {
                    crate::session_teardown::saw_space_row(session_id);
                }
                placed
            }
            Err(reason) => {
                log::warn!("coding: computer use is on but unavailable, launching without it: {reason}");
                // #FEED-313: the run is told why, never silently without.
                epilot::note_cannot_run(session_id, Some(&reason));
                Placed::None(Some(reason))
            }
        }
    })
}

/// NEW-58 (`fixtures/screen-memory.json` TOOL): only the member's PRIVATE
/// voice conversation may read this machine's screen: the server's brief
/// says `voice_policy` AND `screen_memory` (the agent on the member's own
/// machine shared with no team), and the row itself is not `shared`, so a
/// teammate's agent on a shared machine never reads its owner's screen and
/// no tool card lands in a team-visible conversation.
///
/// #EXP-2818: or a CALL's own session of that conversation (`call`; the
/// server says `screen_memory` for it only then, an older server never).
fn screen_memory_allowed(req: &SessionLaunchRequest) -> bool {
    (req.brief.voice_policy || req.brief.call) && req.brief.screen_memory && !req.session.shared
}

/// NEW-58: give the member's private voice conversation
/// ([`screen_memory_allowed`]) this device's screen memory while the IDE
/// captures here; [`epilot_screen::grant`] refuses while it is off (another device,
/// the CLI daemon), so such a run launches without. Wired AFTER code mode so
/// a script never reaches the screenshots. The engine revokes the grant when
/// the run ends.
fn attach_screen_memory(allowed: bool, team_mcp: &mut ResolvedMcp, session_id: &str) -> bool {
    if !allowed {
        return false;
    }
    match epilot_screen::grant(session_id) {
        Ok(grant) => {
            crate::mcp_servers::attach_screen(team_mcp, &grant);
            true
        }
        Err(reason) => {
            log::info!("coding: the voice conversation launches without screen memory: {reason}");
            false
        }
    }
}

/// #EXP-2791: the provider packages of the developer switch
/// ([`crate::provider_mount::config::SETTINGS_KEY`], off by default), for an
/// unsandboxed run only and AFTER code mode, whose scripts never reach
/// them. The engine's run end revokes it (`team_hub::run_ended`).
fn attach_providers(deps: &CodingDeps, row: &WorkItem, agent: CodingAgent, team_mcp: &mut ResolvedMcp, label: &str) -> bool {
    let id = crate::provider_mount::RunId { session_id: row.id.clone(), root_id: row.root_id_or_self().to_string(), label: label.to_string() };
    let client = codemode_client_timeout(agent, std::env::var_os(CLAUDE_MCP_TOOL_TIMEOUT_ENV));
    crate::provider_mount::attach(&deps.data_dir, team_mcp, id, client)
}

/// EXP-1236: wire the device's code-mode server for this run, AFTER
/// [`attach_computer_use`] so the computer entry is among the upstreams its
/// scripts may call. Returns whether the run got it. BEST-EFFORT like
/// computer use: a host that cannot bind a loopback port launches without,
/// with a warning in the log and no section in the prompt.
fn attach_code_mode(
    team_mcp: &mut ResolvedMcp,
    agent_mcp: &AgentMcp,
    personal_key: &str,
    session_id: &str,
    label: &str,
) -> bool {
    let Some((upstreams, direct_only)) =
        crate::mcp_servers::codemode_upstreams(agent_mcp, personal_key, session_id, team_mcp)
    else {
        return false;
    };
    match codemode::grant(session_id, label, upstreams, direct_only) {
        Ok(grant) => {
            crate::mcp_servers::attach_codemode(team_mcp, &grant);
            true
        }
        Err(reason) => {
            log::warn!("coding: code mode unavailable, launching without it: {reason}");
            false
        }
    }
}

/// #EXP-2524, #AOS-4: wire `generate_ui` while the Interface job is not Off
/// (Off = no server and no prompt line), its calls on the claude logins the
/// doctor found ([`crate::genui_tool::attach`]).
/// Wired AFTER computer use and BEFORE code mode, so code mode's scripts
/// reach it like the `computer` entry; it reads nothing of the person's, so
/// unlike screen memory it may. BEST-EFFORT: a failed bind launches
/// without, with a warning in the log. The engine's run end revokes it
/// (`team_hub::run_ended`).
fn attach_genui(
    deps: &CodingDeps,
    report: &crate::doctor::DoctorReport,
    team_mcp: &mut ResolvedMcp,
    session_id: &str,
    label: &str,
) -> bool {
    let logins = crate::genui_tool::logins(report, &deps.settings, &deps.data_dir);
    crate::genui_tool::attach(logins, &deps.data_dir, team_mcp, session_id, label)
}

/// EXP-1196/EXP-1236: what this launch carries beyond the playbook, for
/// [`crate::skill::system_append_layers`]: the computer-use section (#EXP-1514:
/// the person's or the space's, or row 5's one line) names the device's
/// subagent model.
fn run_extras(
    deps: &CodingDeps,
    computer_use: &crate::computer_place::Placed,
    code_mode: bool,
    dispatch: bool,
    voice_call: bool,
    genui: bool,
    unattended: bool,
) -> crate::skill::Extras {
    use crate::computer_place::Placed;
    use crate::skill::ComputerUse;
    let model = || crate::model_jobs::computer_use(&deps.data_dir);
    crate::skill::Extras {
        computer_use: match computer_use {
            Placed::Person => Some(ComputerUse::Screen(model())),
            Placed::Space => Some(ComputerUse::Space(model())),
            Placed::None(Some(reason)) => Some(ComputerUse::Unavailable(reason.clone())),
            Placed::None(None) => None,
        },
        code_mode,
        dispatch,
        voice_call,
        genui,
        unattended,
    }
}

/// EXP-792: the spawn-env half of the team servers, beside [`apply_mcp_env`]:
/// every resolved secret under the launcher-minted name (`EXP_MCP_TOKEN_<n>`,
/// `EXP_MCP_ENV_<n>_<NAME>`, a stdio server's own `<NAME>`) — the values the
/// agents' `${VAR}` references and codex's env-named fields resolve to. The
/// server LIST itself never rides the env: claude and codex both carry it in
/// their own config.
fn apply_mcp_server_env(spawn: SpawnSpec, resolved: &ResolvedMcp) -> SpawnSpec {
    let mut spawn = spawn;
    for (name, value) in &resolved.env {
        spawn = spawn.env(name, value);
    }
    spawn
}

/// The shared 412/401/403 mapping for `repositories.installationToken`.
fn token_error_reason(err: ApiError, full_name: &str) -> Result<DisabledReason, CodingError> {
    match err {
        // The server answers 412 for every repository it has no credentials
        // for right now; only its GitHub App answers are about the App.
        ApiError::Http { status: 412, message } if message.contains("GitHub App") => {
            Ok(DisabledReason::GithubAppMissing { full_name: full_name.to_string(), message })
        }
        ApiError::Http { status: 412, message } => Ok(DisabledReason::TokenDenied { message }),
        ApiError::Http { status: status @ (401 | 403), message } => {
            Ok(DisabledReason::TokenDenied {
                message: format!("{message} (HTTP {status})"),
            })
        }
        err => Err(err.into()),
    }
}

fn map_token_error(err: ApiError, full_name: &str) -> Result<Prepared, CodingError> {
    token_error_reason(err, full_name).map(Prepared::Disabled)
}

/// EXP-1158 — what a launch moves "last used" to, decided from the REQUEST
/// before `launch_account`/the start-time rotation rewrite its account.
/// Last used = per agent, the login a PERSON last started or switched a run
/// on, on that device (`agent_accounts[agent].profiles[].active`); the last
/// used agent = `launch_defaults.defaultAgent`. Agent-started sessions
/// (children, a team agent's channel), resumes and auto-rotation never move
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LastUsedStamp {
    agent: CodingAgent,
    /// The account the person NAMED; `None` = nothing named, so only the
    /// agent is stamped.
    account: Option<String>,
}

/// EXP-1292: a person starts a chat ROOT (`sessions.send` from a
/// composer); a child is an agent's doing and an agent root's channel wakes
/// on its triggers, so neither stamps. A resume keeps its recorded account.
fn last_used_stamp(req: &PrepareRequest, options: &LaunchOptions) -> Option<LastUsedStamp> {
    let PrepareRequest::Session(session_req) = req;
    let row = &session_req.session;
    let person = session_req.resume.is_none() && row.parent_id.is_none() && !row.is_persistent();
    person.then(|| LastUsedStamp {
        agent: options.agent,
        account: options
            .account
            .as_deref()
            .map(str::trim)
            .filter(|account| !account.is_empty())
            .map(str::to_string),
    })
}

fn apply_last_used_stamp(stamp: &LastUsedStamp, data_dir: &Path) {
    record_last_used(data_dir, stamp.agent, stamp.account.as_deref());
}

/// EXP-1158 — record that a PERSON started or switched a run on `agent` /
/// `account` (`None` = nothing named, the agent alone; the retired `system`
/// clears the login pointer): the login (`profiles.json`'s `active`) and `settings.json`'s
/// `defaultAgent`, each only on a change. [`prepare`] calls it for every
/// person-started launch; the desktop's LOCAL mid-run switch calls it itself
/// (a local resume is also what a rotation hop is, so `prepare` cannot tell
/// the two apart). Best effort — a failed write costs the memory, never the
/// launch.
pub fn record_last_used(data_dir: &Path, agent: CodingAgent, account: Option<&str>) {
    if let Some(account) = account.map(str::trim).filter(|account| !account.is_empty()) {
        if let Err(err) = crate::agent_profiles::note_last_used(data_dir, agent, account) {
            log::warn!("coding: last used login not recorded ({account}): {err}");
        }
    }
    let path = Settings::default_path(data_dir);
    let mut settings = Settings::load(&path);
    if settings.default_agent != agent {
        settings.default_agent = agent;
        if let Err(err) = settings.save(&path) {
            log::warn!("coding: last used agent not recorded: {err}");
        }
    }
}

/// [`prepare_session`], then (EXP-1158) the last used stamp of a launch a
/// PERSON started, once it is [`Prepared::Ready`]: a refused launch moves
/// nothing.
pub fn prepare(req: &PrepareRequest, deps: &CodingDeps) -> Result<Prepared, CodingError> {
    let PrepareRequest::Session(session_req) = req;
    let options = session_launch_options(&session_req.session, &session_req.options, &deps.settings);
    let stamp = last_used_stamp(req, &options);
    let prepared = match &session_req.resume {
        None => prepare_session(session_req, options, deps)?,
        Some(resume) => prepare_resume(session_req, resume, deps)?,
    };
    if let (Some(stamp), Prepared::Ready(_)) = (&stamp, &prepared) {
        apply_last_used_stamp(stamp, &deps.data_dir);
    }
    Ok(prepared)
}

/// #EXP-1383 — which MCP credential a session's agent is handed: the
/// device's key, a key bound to the ONE session (#EXP-2028: every session
/// of a plain chat's tree; the server treats each request on it as speaking
/// for the session, header or not, so the agent cannot leave its tree's
/// teams even on the direct wiring, [`mcp_route`]), or the agent key
/// confined to one team (every session of an agent's conversation tree).
/// #EXP-2751: the runner core's [`runner_core::backend::KeyScope`]; the
/// backend's tools mint it.
pub use runner_core::backend::KeyScope as SessionKeyScope;

// The launcher tests' canned servers answer the device key's store hit: a
// test mints session keys only when it opts in on its own thread.
#[cfg(not(test))]
fn session_keys_here() -> bool {
    true
}

#[cfg(test)]
thread_local! {
    static SESSION_KEYS_IN_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn session_keys_here() -> bool {
    SESSION_KEYS_IN_TEST.with(std::cell::Cell::get)
}

/// #EXP-1383 — the key scope of a session: an agent's conversation tree
/// (the row IS the agent's root, the brief says the tree's root is an
/// agent, or the run record was an agent's) gets its team's agent key;
/// everything else (#EXP-2028) a key bound to the session itself. `Err` =
/// an agent tree with no team to scope to (never the full key instead).
pub fn session_key_scope(
    row: &WorkItem,
    brief: &SessionBrief,
    record: Option<&RunRecord>,
) -> Result<SessionKeyScope, DisabledReason> {
    let agent_tree = row.is_agent()
        || brief.in_agent_tree()
        || record.is_some_and(|record| record.kind == RunKind::Agent);
    if !agent_tree {
        return Ok(if session_keys_here() {
            SessionKeyScope::Session(row.id.clone())
        } else {
            SessionKeyScope::Device
        });
    }
    let team = row
        .team_id
        .as_deref()
        .or(record.map(|record| record.team_id.as_str()))
        .map(str::trim)
        .filter(|team| !team.is_empty());
    match team {
        Some(team) => Ok(SessionKeyScope::AgentTeam(team.to_string())),
        None => Err(DisabledReason::AgentKeyUnavailable {
            message: AGENT_KEY_NO_TEAM.to_string(),
            retry: false,
        }),
    }
}

/// #EXP-1383: the refusal of an agent tree's session whose team is unknown.
pub const AGENT_KEY_NO_TEAM: &str =
    "This agent's conversation can't start: its team is unknown, and an agent only runs on a key scoped to its team.";

/// #EXP-1383: the refusal of an agent tree's session whose team key was
/// not minted (`reason` = the server's word).
pub fn agent_key_refusal(reason: &str) -> String {
    format!(
        "This agent's conversation can't start: its team key could not be minted ({reason}). An agent only runs on a key scoped to its team, never on your full key."
    )
}

/// §7.2 — the session's MCP credential ([`SessionKeyScope`]): read, or
/// minted on first use, on a side thread so it races the git prep.
///
/// #EXP-2751: minted by the backend's tools
/// ([`runner_core::backend::Tools::mcp_endpoint`]).
fn spawn_session_key(
    deps: &CodingDeps,
    row: &WorkItem,
    scope: &SessionKeyScope,
) -> std::thread::JoinHandle<Result<String, ApiError>> {
    let tools = Arc::clone(&deps.tools);
    let (row, scope) = (row.clone(), scope.clone());
    std::thread::spawn(move || match tools.mcp_endpoint(&row, &scope) {
        Ok(Some(endpoint)) => Ok(endpoint.bearer),
        Ok(None) => Err(ApiError::Decode("this backend has no MCP endpoint for the session".to_string())),
        Err(err) => Err(err.into()),
    })
}

/// Join [`spawn_session_key`]. The device key's failure is the launch's
/// (as ever); a team key's TRANSIENT failure too (the pickup retries it),
/// but a refused one disables the launch with [`agent_key_refusal`] — an
/// agent tree never falls back to the full key.
fn join_session_key(
    handle: std::thread::JoinHandle<Result<String, ApiError>>,
    scope: &SessionKeyScope,
) -> Result<Result<String, DisabledReason>, CodingError> {
    let result = handle
        .join()
        .map_err(|_| CodingError::Io("personal-key thread panicked".to_string()))?;
    match (result, scope) {
        (Ok(key), _) => Ok(Ok(key)),
        (Err(err), SessionKeyScope::Device | SessionKeyScope::Session(_)) => Err(err.into()),
        (Err(err), SessionKeyScope::AgentTeam(_)) if transient_api_error(&err) => Err(err.into()),
        (Err(err), SessionKeyScope::AgentTeam(_)) => Ok(Err(DisabledReason::AgentKeyUnavailable {
            message: agent_key_refusal(&err.user_message()),
            // The server REFUSING the mint is final; anything else (an
            // answer this build cannot read, the key store) may pass.
            retry: !matches!(err, ApiError::Http { .. } | ApiError::Unauthorized | ApiError::UpgradeRequired),
        })),
    }
}

/// The network, a server error, a timeout or a rate limit (the pickup's
/// retry rule).
fn transient_api_error(err: &ApiError) -> bool {
    match err {
        ApiError::Transport { .. } => true,
        ApiError::Http { status, .. } => *status >= 500 || *status == 408 || *status == 429,
        _ => false,
    }
}

/// The launch's redactor secrets: the team servers' values plus a team
/// agent key or (#EXP-2028) a session's key (the device key is the host's
/// own, masked already), plus
/// (EXP-1533) the profile's long-lived claude token the run is handed.
fn launch_secrets(
    team_mcp: &ResolvedMcp,
    scope: &SessionKeyScope,
    key: &str,
    long_lived: Option<(String, String)>,
) -> McpSecrets {
    let mut values = team_mcp.secret_values();
    if matches!(scope, SessionKeyScope::AgentTeam(_) | SessionKeyScope::Session(_)) {
        values.push(key.to_string());
    }
    values.extend(long_lived.map(|(_, token)| token));
    McpSecrets::new(values)
}

/// EXP-1292 — a repo-less session's scratch dir:
/// `<data_dir>/scratch/<root id>/<session id>/` ([`crate::scratch`]), path
/// segments sanitized (server ids are untrusted here by design, so a crafted
/// id can never escape the scratch root). Created on demand.
fn scratch_cwd(deps: &CodingDeps, row: &WorkItem) -> Result<PathBuf, CodingError> {
    let (Some(root), Some(session)) = (path_segment(row.root_id_or_self()), path_segment(&row.id)) else {
        return Err(CodingError::Io("empty session id".to_string()));
    };
    let dir = crate::scratch::scratch_root(&deps.data_dir).join(root).join(session);
    std::fs::create_dir_all(&dir)
        .map_err(|e| CodingError::Io(format!("create session scratch dir: {e}")))?;
    Ok(dir)
}

/// #EXP-2231: a sandboxed repo-less session's scratch dir
/// ([`crate::session_sandbox::TeamDirs::scratch`]), made 0700.
fn sandbox_scratch(sandbox: &crate::session_sandbox::Launch, row: &WorkItem) -> Result<PathBuf, CodingError> {
    let dir = sandbox
        .dirs
        .scratch(row.root_id_or_self(), &row.id)
        .ok_or_else(|| CodingError::Io("empty session id".to_string()))?;
    std::fs::create_dir_all(&dir).map_err(|e| CodingError::Io(format!("create session scratch dir: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// EXP-1292 — tell the server the branch the launcher put the session on,
/// once its worktree exists (the host claims with no branch). Best-effort:
/// a lost write costs the row its branch label until the agent's PR lands,
/// never the launch. #FEED-348: with the base it was cut from, when known.
fn report_branch(sink: &dyn WorkSink, session_id: &str, branch: &str, base_branch: Option<&str>) {
    let report = SessionReport {
        branch: Some(branch.to_string()),
        base_branch: base_branch.filter(|base| !base.is_empty()).map(str::to_string),
        ..SessionReport::default()
    };
    if let Err(err) = sink.report(session_id, &report) {
        log::warn!("coding: session {session_id}'s branch {branch} not reported: {err}");
    }
}

/// The steps of a FRESH session launch (blocking; run on the background
/// executor). The host already claimed the row and fetched its brief.
///
/// 0. doctor — the SELECTED agent (EXP-201: a missing codex never blocks a
///    claude launch), plus `git` when the session has a repository, then the
///    login it spends (EXP-1138) and the ACP gate (EXP-773);
/// 1. workspace — `repository_id` set: mint the JIT installation token
///    (session-gated, cache-seeded), then the worktree on the session's
///    branch ([`session_branch`]) cut from `origin/<brief.parent_branch>`
///    for a child, else the repo's resolved default; no repository: the
///    scratch dir ([`scratch_cwd`]);
/// 2. `sessions.report{branch}` once the worktree exists;
/// 3. the per-agent MCP wiring pinned to the row (`X-Exp-Session-Id`), the
///    team servers resolved FOR it, computer use and code mode;
/// 4. the run record (`runs.json`) a later resume re-enters;
/// 5. the seed prompt = the brief, verbatim; the system append = runbook +
///    team prompt + agent instructions ([`crate::skill::system_append_layers`]).
fn prepare_session(
    req: &SessionLaunchRequest,
    mut options: LaunchOptions,
    deps: &CodingDeps,
) -> Result<Prepared, CodingError> {
    let row = &req.session;
    let session_id = row.id.clone();
    // #EXP-1383: an agent's conversation tree runs on its team's key.
    let key_scope = match session_key_scope(row, &req.brief, None) {
        Ok(scope) => scope,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    // EXP-1005: every fresh launch on this device starts on the signed-in
    // profile of its agent with the MOST headroom, read off the usage cache
    // (`Settings.auto_rotate_accounts`, default on, turns it off; codex
    // never moves). The launch's own account stands on a tie.
    // The doctor runs FIRST (EXP-1138): the pick lands an unnamed launch on
    // a signed-in profile; the gate below judges the result.
    let report = run_doctor(&deps.settings, &deps.data_dir);
    let agent = options.agent;
    let account_pick = apply_start_pick(&mut options, deps, report.check_for(agent), row.team_id.as_deref());
    note_start_pick(account_pick.as_ref());
    let options = &options;
    let parent_branch = req
        .brief
        .parent_branch
        .as_deref()
        .map(str::trim)
        .filter(|parent| !parent.is_empty());
    // EXP-1292: a child is handed its ROOT's issues (its label); one under a
    // coding parent works on a branch of its own, so it owns its worktree
    // like an issue-less one ([`owns_issue_work`]).
    let own_issues: &[String] = if owns_issue_work(row, parent_branch) {
        &req.issue_identifiers
    } else {
        &[]
    };
    let repository_id = row
        .repository_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);

    // Step 0 — the doctor gate, PER-AGENT; git only when a clone is involved.
    if let Some(failed) =
        doctor_gate(&report, deps, agent, options.account.as_deref(), repository_id.is_some())
    {
        return Ok(Prepared::Disabled(DisabledReason::DoctorFailed(failed)));
    }
    // EXP-773: the ACP engine is the ONE coding transport — an agent that
    // cannot speak it says so here instead of falling back to a terminal tab.
    if let Some(reason) = acp_gate(&report, agent, deps) {
        return Ok(Prepared::Disabled(reason));
    }
    // #EXP-2231: a teammate's tree on this device's sandbox runs in it, or
    // not at all.
    let mut sandbox = match sandbox_launch(row, deps, agent, options.account.as_deref(), &req.device_label) {
        Ok(sandbox) => sandbox,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };

    // Step 1 — the workspace.
    let mut key_handle = None;
    let mut launch_hold: Option<crate::launch_gate::LaunchHold> = None;
    let mut workspace: Option<RepoWorkspace> = None;
    // EXP-1536 A: what the device alone knows about the workspace it made
    // (a leftover folder it left untouched, a base it fell back to), said
    // first in the run's first turn.
    let mut workspace_notes: Vec<String> = Vec::new();
    let cwd = match &repository_id {
        Some(repository_id) => {
            // Step 1a — the JIT installation token (≤1 h real TTL, never
            // persisted/logged server-side — TokenUrl + scrubbed git errors
            // enforce that). Through the process-wide cache, deliberately:
            // this seeds it, so the refresher's first pass and the git-bar's
            // next sync are cache hits (EXP-73). The margin is the
            // refresher's LEAD: the ambient token must be born with enough
            // life to reach the refresher's first scheduled pass.
            let minted = match crate::token_cache::token_cache().get_or_mint_with_margin(
                &deps.trpc,
                repository_id,
                // EXP-1292: sessions belong to a repository, not a board; the
                // mint resolves the repo's own branch (team pin → GitHub).
                None,
                crate::token_refresh::REFRESH_LEAD,
            ) {
                Ok(minted) => minted,
                Err(err) => return map_token_error(err, repository_id),
            };
            // §7.2 — the personal-key read/mint races the git prep on a side
            // thread; only the MCP wiring needs the result.
            key_handle = Some(spawn_session_key(deps, row, &key_scope));
            let url = minted.url.clone();
            // #EXP-2231: a sandboxed session's worktree hangs off its team's
            // own clone, never the owner's.
            let repos_root = match &sandbox {
                Some(sandbox) => sandbox.dirs.repos_root(),
                None => deps.settings.repos_root_path(),
            };
            let clone = clone_path(&repos_root, url.full_name());
            // EXP-1542 (#FEED-169, review): a session that MOVED here waits
            // for its old device's hand-off (bounded), BEFORE it takes the
            // clone's launch gate; a session that never moved never waits.
            let moved = moved_here(&req.brief, deps.device_id.as_deref())
                .map(|moved| await_hand_off(&*deps.work, &session_id, moved, CONTINUE_WAIT, CONTINUE_POLL));
            launch_hold = Some(crate::launch_gate::hold(&clone));
            {
                let mut branch = session_branch(row, own_issues, &deps.settings.branch_prefix, parent_branch);
                // EXP-1292: an issue sits in any number of chats; a second one
                // starting while another LIVE session on this machine holds the
                // issue's branch takes its own instead of sharing the checkout.
                if row.branch.as_deref().is_none_or(|own| own.trim().is_empty())
                    && branch != session_own_branch(row)
                    && crate::run_registry::live_branch_holder(
                        &deps.data_dir,
                        repository_id,
                        &branch,
                        &session_id,
                    )
                    .is_some()
                {
                    log::info!(
                        "session {session_id}: {branch} is held by a live session here — taking its own branch"
                    );
                    branch = session_own_branch(row);
                }
                crate::git_worktree::validate_branch_arg(&branch, "session")?;
                // EXP-1542 (#FEED-169): a moved session carries on from the
                // branch its old device handed off (origin's tip now); when
                // origin has none, from where that device parked the work.
                let mut moved_bases: Vec<String> = Vec::new();
                if let Some(moved) = &moved {
                    let continued = deps.worktrees.continue_branch(
                        &repos_root,
                        url.full_name(),
                        &url,
                        minted.expires_at.as_deref(),
                        &branch,
                        std::time::Duration::ZERO,
                    );
                    if !continued {
                        log::info!("session {session_id}: {branch} is not on origin, trying its parked work");
                        moved_bases = moved_base_candidates(moved);
                    }
                    match &moved.handed_off {
                        None if hand_off_fresh(moved, chrono::Utc::now().timestamp_millis()) => {
                            log::info!("session {session_id}: its old device did not hand {branch} off in time");
                            workspace_notes.push(crate::prompt::hand_off_missing_note(&branch));
                        }
                        Some(handed) if continued && handed.outcome == "parked" => {
                            if let Some(parked) = handed.leftover.as_deref() {
                                workspace_notes.push(crate::prompt::hand_off_parked_note(&branch, parked));
                            }
                        }
                        _ => {}
                    }
                }
                // EXP-1292: a child works ON its parent's branch line — its
                // worktree is cut from `origin/<parent branch>` (and its PR then
                // stacks on the parent's); a root (no parent branch) cuts
                // from the repo default. Server data is untrusted,
                // so the ref is validated before it can reach git argv.
                let base_branch = match parent_branch {
                    Some(parent) => {
                        crate::git_worktree::validate_branch_arg(parent, "parent branch")?;
                        // FEED-170: the parent's row may name a branch that
                        // never reached origin (a throwaway local checkout):
                        // the first base that exists on origin wins.
                        let candidates =
                            child_base_candidates(row, parent, &minted.default_branch, req.brief.moved.is_some());
                        let mut wanted = moved_bases.clone();
                        wanted.extend(candidates.iter().filter(|c| !moved_bases.contains(c)).cloned());
                        let picked = deps.worktrees.pick_base(
                            &repos_root,
                            url.full_name(),
                            &url,
                            minted.expires_at.as_deref(),
                            &wanted,
                        );
                        // #FEED-169: a moved session's branch never reached
                        // origin; the run says what it starts from.
                        if moved_bases.contains(&picked) {
                            workspace_notes.push(crate::prompt::base_fallback_note(&branch, &picked));
                        } else if picked != candidates[0] {
                            log::info!(
                                "session {session_id}: {} is not on origin, cutting from {picked}",
                                candidates[0]
                            );
                            workspace_notes.push(crate::prompt::base_fallback_note(&candidates[0], &picked));
                        }
                        picked
                    }
                    // EXP-1542 (review): a moved ROOT (an ended chat revived
                    // on this device) tries its parked work too.
                    None if !moved_bases.is_empty() => {
                        let mut wanted = moved_bases.clone();
                        wanted.push(minted.default_branch.clone());
                        let picked = deps.worktrees.pick_base(
                            &repos_root,
                            url.full_name(),
                            &url,
                            minted.expires_at.as_deref(),
                            &wanted,
                        );
                        if moved_bases.contains(&picked) {
                            workspace_notes.push(crate::prompt::base_fallback_note(&branch, &picked));
                        }
                        picked
                    }
                    None => minted.default_branch.clone(),
                };
                // EXP-478: the gate above is taken BEFORE the worktree exists:
                // from there until the host registers the session, the
                // auto-prune must not run on this clone (the clone path is the
                // P9 token refresher's target too).
                let created = deps.worktrees.prepare_noted(
                    &repos_root,
                    url.full_name(),
                    &base_branch,
                    &branch,
                    &url,
                    minted.expires_at.as_deref(),
                    Parked::Reclaim,
                )?;
                workspace_notes.extend(created.note);
                let worktree = created.path;
                workspace = Some(RepoWorkspace {
                    clone,
                    full_name: url.full_name().to_string(),
                    branch,
                    base_branch,
                });
                worktree
            }
        }
        // Repo-less: a scratch dir meant to hold only the launcher's
        // sidecars — it goes with the run (EXP-764). No git, no
        // token, no launch hold.
        // #EXP-2231: a sandboxed one's lives in its team's place, the only
        // working dir its sandbox shows.
        None => match sandbox.as_ref() {
            Some(sandbox) => sandbox_scratch(sandbox, row)?,
            None => scratch_cwd(deps, row)?,
        },
    };

    let personal_key = match join_session_key(
        key_handle.unwrap_or_else(|| spawn_session_key(deps, row, &key_scope)),
        &key_scope,
    )? {
        Ok(key) => key,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    // Step 2 — the branch the row runs on, now that its worktree exists.
    if let Some(workspace) = &workspace {
        report_branch(&*deps.work, &session_id, &workspace.branch, Some(&workspace.base_branch));
        // #EXP-2833: a session whose snapshots stay local is told so
        // (the app's and the daemon's launches alike).
        crate::auto_push::set_notice_sink(Arc::clone(&deps.work));
    }

    // Step 3 — the EXP-474 ignore guard, then the per-agent MCP wiring
    // pinned to the row (EXP-1458: through the device's MCP gateway).
    guard_agent_mcp(agent, &cwd, false)?;
    let (mcp_base, mcp_key) = match mcp_route(deps, row, &personal_key, sandbox.is_some()) {
        Ok(route) => route,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    let mcp_base = match &mut sandbox {
        Some(sandbox) => sandbox.reach.inside(&mcp_base),
        None => mcp_base,
    };
    let agent_mcp = wire_agent_mcp(
        agent,
        &cwd,
        &mcp_base,
        &mcp_key,
        Some(&session_id),
        false,
    )?;
    // EXP-792/1140: the row's team MCP server pick, resolved FOR it
    // server-side (unconnected or unpicked ones are skipped, never a
    // blocker). The pick lives on the row, so no ids are named here.
    let mut team_mcp = resolve_mcp_servers(deps, &session_id);
    // #EXP-1658: the row's skill pick, written outside the worktree.
    let mut team_skills = resolve_team_skills(deps, &session_id);
    let label = session_label(row, &req.issue_identifiers, &req.brief.brief);
    // #NEW-148: the team servers go behind the device hub (ONE `team`
    // entry), their verified skills into the session's skill dir.
    route_team_mcp(deps, &mut team_mcp, &mut team_skills, &session_id, &label);
    // #EXP-1514: a record of this row from before (a start that was retried)
    // keeps saying it had a space.
    let had_space = crate::run_registry::get(&deps.data_dir, &session_id).is_some_and(|record| record.had_space());
    // #EXP-2231 (computerUseCases): never computer use, screen memory or
    // the clipboard in the sandbox.
    let computer_use = match &sandbox {
        Some(_) => crate::computer_place::Placed::None(None),
        None => attach_computer_use(deps, options, &mut team_mcp, &session_id, &label, had_space),
    };
    // #EXP-2524: before code mode, so its scripts may call `generate_ui`.
    let genui = attach_genui(deps, &report, &mut team_mcp, &session_id, &label);
    let code_mode = attach_code_mode(&mut team_mcp, &agent_mcp, &mcp_key, &session_id, &label);
    if sandbox.is_none() {
        attach_screen_memory(screen_memory_allowed(req), &mut team_mcp, &session_id);
        attach_providers(deps, row, agent, &mut team_mcp, &label);
    }
    sandbox_servers(sandbox.as_mut(), &mut team_mcp);

    // EXP-210: stamp THIS agent into the workspace's recorded-agent marker
    // (after every can-still-fail step) — a later resume reads it to decide
    // whether the agent's native reopen can work here at all.
    let _ = crate::worktree_agents::record_worktree_agent_id(&cwd, agent.id());

    // EXP-389/EXP-414: pre-trust the workspace in the run's account PROFILE
    // config (EXP-792) — a remotely started session would otherwise park
    // forever on a directory-trust screen. codex resolves a linked
    // worktree's trust subject to the main clone (a scratch dir: its root's
    // dir, stable across the tree); claude keys trust by the spawn cwd.
    let profile_dir = match &sandbox {
        // #EXP-2231: the sandbox's HOME holds its login, trust and transcripts.
        Some(sandbox) => Some(crate::session_sandbox::config_dir(&sandbox.home, agent).0),
        None => crate::agent_profiles::run_config_dir(&deps.data_dir, Some(agent), options.account.as_deref()),
    };
    if agent == CodingAgent::Codex {
        let trust_root = workspace
            .as_ref()
            .map(|workspace| workspace.clone.as_path())
            .or_else(|| cwd.parent())
            .unwrap_or(&cwd);
        crate::codex_trust::ensure_trusted(trust_root, profile_dir.as_deref());
    }
    if agent == CodingAgent::Claude {
        // EXP-690: always seed `bypassPermissionsModeAccepted` — every run
        // bypasses, and even a plan-mode run is one Shift+Tab from it.
        crate::claude_trust::ensure_onboarded(&cwd, true, profile_dir.as_deref());
    }
    // EXP-746: the reaper's claude anchor (the EXP-1124 flag settings).
    let reaper_anchor = write_acp_reaper_anchor(&deps.data_dir, &session_id, agent);
    // EXP-443: the codex originator is stamped into its rollout metas before
    // the spawn. The claude session id is the ACP adapter's own to mint.
    let codex_originator =
        (agent == CodingAgent::Codex).then(|| crate::argv::codex_session_originator(&session_id));

    // Step 4 — the run record a later resume (a message waking this row on a
    // host with no engine) re-enters. Best-effort: a failed write only costs
    // that native resume.
    crate::run_registry::record(
        &deps.data_dir,
        RunRecord {
            session_id: session_id.clone(),
            account_id: deps.account_id.clone(),
            agent,
            kind: RunKind::of(row),
            team_id: row.team_id.clone().unwrap_or_default(),
            issues: own_issues.to_vec(),
            // EXP-1134/1292/1341: only a REAL name — the row's stored title
            // (`domain::session_title`'s first rung). Blank stays `None`,
            // which is what asks the agent CLI to name a chat
            // (`engine::session::record_wants_name`): children and issue
            // chats included; NEW-8: an agent's conversation never asks.
            title: named_text(&row.title),
            cwd: cwd.clone(),
            clone: workspace.as_ref().map(|workspace| workspace.clone.clone()),
            repo: workspace.as_ref().map(|workspace| workspace.full_name.clone()),
            repository_id: repository_id.clone(),
            branch: workspace.as_ref().map(|workspace| workspace.branch.clone()),
            base_branch: workspace.as_ref().map(|workspace| workspace.base_branch.clone()),
            claude_session_id: None,
            codex_originator: codex_originator.clone(),
            model: options.model.clone(),
            effort: options.effort.clone(),
            // EXP-773: the engine is the ONE transport; the string stays on
            // the record so an older reader still parses it. The ACP ids land
            // later: the engine upserts this record once `session/new` answers.
            transport: Some(ACP_TRANSPORT.to_string()),
            acp_session_id: None,
            agent_native_session_id: None,
            acp_child_pid: None,
            host_pid: None,
            recorded_at: crate::run_registry::now_secs(),
            // EXP-792: the account profile, for a resume to re-enter;
            // EXP-849: plus the row's account this launch honored.
            extra: {
                let mut extra = launch_extra(&[], options.account.as_deref());
                extra.insert(
                    crate::run_registry::ROW_ACCOUNT_KEY.to_string(),
                    serde_json::Value::String(crate::agent_profiles::profile_id(
                        row.account.as_deref(),
                    )),
                );
                // #EXP-1658: the skill pick this launch resolved.
                extra.extend(crate::run_registry::skill_ids_extra(
                    team_skills.pick.as_deref().unwrap_or_default(),
                ));
                // #EXP-1514: the space it had, and the host keeping its space.
                if had_space {
                    extra.insert(crate::run_registry::HAD_SPACE_KEY.to_string(), serde_json::Value::Bool(true));
                }
                if let (crate::computer_place::Placed::Space, Some(device)) = (&computer_use, &deps.device_id) {
                    extra.insert(crate::run_registry::SPACE_HOST_KEY.to_string(), serde_json::Value::String(device.clone()));
                }
                extra
            },
        },
    );

    let spawn = match session_spawn(
        deps,
        agent,
        &cwd,
        workspace.as_ref().map(|workspace| workspace.clone.as_path()),
        options,
        &mcp_key,
        &session_id,
        &team_mcp,
        codex_originator.as_deref(),
        sandbox.as_ref(),
    ) {
        Ok(spawn) => spawn,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    // #EXP-2285: the scripts' built-ins, shelling out like the agent itself.
    if code_mode {
        crate::codemode_local::attach(&session_id, &cwd, &spawn, &team_mcp.env);
        set_codemode_client_timeout(&session_id, agent);
    }

    // Step 5 — the seed prompt is the brief, verbatim (EXP-1005: the account
    // hop said first), and the layered system append.
    let seed = Some(req.brief.brief.trim_end())
        .filter(|brief| !brief.trim().is_empty())
        .map(|brief| with_start_note(brief.to_string(), account_pick.as_ref()))
        .map(|prompt| with_workspace_notes(prompt, &workspace_notes));
    let system_append = crate::skill::system_append_layers(
        req.brief.team_prompt.as_deref(),
        req.brief.agent_instructions.as_deref(),
        &run_extras(deps, &computer_use, code_mode, dispatches(row), req.brief.call, genui, unattended(row, &req.brief)),
    );
    // EXP-1051: a fresh session carries no base from anywhere — every layer
    // is one this launch just built.
    let context_layers = context_layers_for(
        agent,
        &cwd,
        profile_dir.as_deref(),
        &system_append,
        seed.as_deref(),
        None,
    );
    // FEED-73: the team-MCP delegation note rides AFTER the measured
    // layers (the team layer stays the server layers' bytes).
    let system_append = with_delegation_note(system_append, &team_mcp);
    // #EXP-2584: a claude run over its memory index's limit is told to compact it
    // (a synced dir's index is the launcher's own, never over it).
    let repo_root = workspace.as_ref().map(|workspace| workspace.clone.as_path()).unwrap_or(&cwd);
    let memory = launch_memories(deps, agent, profile_dir.as_deref(), repo_root, &session_id, req.brief.memories.as_deref());
    let system_append = crate::memory_index::with_memory_note(
        system_append,
        claude_memory_index(deps, agent, profile_dir.as_deref(), repo_root).filter(|_| !memory.synced).as_deref(),
    );
    let system_append = with_memory_layer(system_append, memory.layer);
    // EXP-637: a session with no issue of its own owns its worktree (its
    // `exp/session-<id8>` branch is nobody else's), so it also owns cleaning
    // it up when it ends clean and empty. An issue's worktree is the prune's
    // business and survives its session by design.
    let run_cleanup = workspace
        .as_ref()
        .filter(|_| own_issues.is_empty())
        .map(|workspace| RunCleanup {
            clone: workspace.clone.clone(),
            worktree: cwd.clone(),
            branch: workspace.branch.clone(),
            base_branch: workspace.base_branch.clone(),
        });
    Ok(Prepared::Ready(PreparedLaunch {
        session_id: session_id.clone(),
        account_pick: account_pick.clone(),
        issue_identifier: label.clone(),
        worktree: cwd.clone(),
        clone: workspace
            .as_ref()
            .map(|workspace| workspace.clone.clone())
            .unwrap_or_else(|| cwd.clone()),
        repository_id,
        branch: workspace
            .as_ref()
            .map(|workspace| workspace.branch.clone())
            .unwrap_or_default(),
        base_branch: run_cleanup.as_ref().map(|cleanup| cleanup.base_branch.clone()),
        base_ref: workspace
            .as_ref()
            .map(|workspace| format!("origin/{}", workspace.base_branch)),
        run_cleanup,
        mcp_warnings: team_mcp.warnings.clone(),
        spawn,
        tab_title: format!("{} · {label}", agent.id()),
        tab_title_prefix: label,
        acp: AcpLaunch {
            prompt: seed,
            options: options.clone(),
            mcp: agent_mcp,
            session_id,
            // A fresh session has nothing to reopen.
            resume: None,
            reaper_settings_path: reaper_anchor,
            system_append,
            context_layers,
            servers: team_mcp.servers.clone(),
            mcp_secrets: launch_secrets(
                &team_mcp,
                &key_scope,
                &personal_key,
                // #EXP-2231: never a long-lived token in the sandbox.
                long_lived_env(&deps.data_dir, options.agent, options.account.as_deref()).filter(|_| sandbox.is_none()),
            ),
            skills_dir: team_skills.dir.clone(),
            computer_space: computer_use == crate::computer_place::Placed::Space,
        },
        seed_message_id: None,
        start_note: None,
        bypass_permissions: true,
        plan_mode: options.plan_mode,
        agent,
        claude_session_id: None,
        codex_originator,
        codex_resume_id: None,
        launch_hold,
        mcp_pick: team_mcp.pick.clone(),
        skill_pick: team_skills.pick.clone(),
        audience: SteerAudience::of(row),
    }))
}

/// A repo-backed session's workspace, as step 1 left it.
struct RepoWorkspace {
    clone: PathBuf,
    full_name: String,
    branch: String,
    /// What the branch was cut from (the parent's branch for a child).
    base_branch: String,
}

/// #EXP-2231 (device-sandbox.json): the sandbox this start runs in, decided
/// on the device from the synced rows ([`crate::session_sandbox::decide`]);
/// `None` = not sandboxed. Err = it must be and cannot: refused with the
/// fixture's copy, never started without it.
fn sandbox_launch(
    row: &WorkItem,
    deps: &CodingDeps,
    agent: CodingAgent,
    account: Option<&str>,
    device_label: &str,
) -> Result<Option<crate::session_sandbox::Launch>, DisabledReason> {
    use crate::session_sandbox as sandbox;
    let (sandboxed, rows) = sandbox::sandboxed(row);
    if !sandboxed {
        return Ok(None);
    }
    let label = rows.device.as_ref().and_then(|device| device.label.clone()).filter(|label| !label.trim().is_empty());
    let refused = || sandbox::refusal(label.as_deref().unwrap_or(device_label));
    let exe = sandbox::launcher().map_err(|reason| {
        log::warn!("session {}: the sandbox is unavailable here: {reason}", row.id);
        refused()
    })?;
    let dirs = row.team_id.as_deref().and_then(|team| sandbox::TeamDirs::of(&deps.data_dir, team)).ok_or_else(refused)?;
    let (home, host) = dirs.ensure(&row.id).map_err(|reason| {
        log::warn!("session {}: the sandbox's dirs: {reason}", row.id);
        refused()
    })?;
    let login = sandbox::login(&deps.data_dir, &home, agent, account)?;
    let hosts = sandbox::resolve_hosts(rows.device.as_ref().map_or(&[][..], |device| device.sandbox_hosts.as_slice()));
    log::info!("session {}: runs in this device's sandbox ({} allowed hosts)", row.id, hosts.len());
    let label = label.unwrap_or_else(|| device_label.to_string());
    let files = crate::sealed_files::session_dir(&deps.data_dir, &deps.account_id, &row.id);
    Ok(Some(sandbox::Launch { exe, dirs, home, host, hosts, reach: sandbox::Reach::new(deps.trpc.base_url()), login, label, files }))
}

/// #EXP-2231: a sandboxed run's MCP servers as it reaches them (a loopback
/// URL at its stand-in, its port opened).
fn sandbox_servers(sandbox: Option<&mut crate::session_sandbox::Launch>, team_mcp: &mut ResolvedMcp) {
    let Some(sandbox) = sandbox else { return };
    for server in &mut team_mcp.servers {
        if let eagent::mcp::McpWireTransport::Http { url } = &mut server.transport {
            *url = sandbox.reach.inside(url);
        }
    }
}

/// The agent invocation in the workspace: program, cwd and env (the ACP
/// adapter composes its own argv from [`AcpLaunch`]). Shared by a fresh
/// launch and a resume so the two can never spawn differently.
#[allow(clippy::too_many_arguments)]
fn session_spawn(
    deps: &CodingDeps,
    agent: CodingAgent,
    cwd: &Path,
    clone: Option<&Path>,
    options: &LaunchOptions,
    personal_key: &str,
    session_id: &str,
    team_mcp: &ResolvedMcp,
    codex_originator: Option<&str>,
    sandbox: Option<&crate::session_sandbox::Launch>,
) -> Result<SpawnSpec, DisabledReason> {
    let mut spawn = SpawnSpec::new(&deps.settings.resolved_path_for(agent)).cwd(cwd);
    if let Some(sandbox) = sandbox {
        // #EXP-2231: the run's own pairs alone (never the owner's profile,
        // caches or XDG dirs: the sandbox's HOME and the team's caches).
        spawn = apply_mcp_env(spawn, agent, personal_key, Some(session_id), false);
        spawn = with_codemode_tool_timeout(spawn, agent, team_mcp);
        spawn = apply_mcp_server_env(spawn, team_mcp);
        spawn = apply_subagent_model_env(spawn, agent, options.subagent_model_or_model());
        spawn = apply_fable_model_env(spawn, agent);
        if let Some(originator) = codex_originator {
            spawn = spawn.env(crate::argv::CODEX_ORIGINATOR_ENV, originator);
        }
        let env = std::mem::take(&mut spawn.env);
        let roots = vec![deps.data_dir.join("claude-hooks"), crate::team_skills::skills_root(&deps.data_dir)];
        let program = PathBuf::from(&spawn.program);
        let wrap = crate::session_sandbox::wrap(sandbox, &program, cwd, clone, env, roots).map_err(|reason| {
            log::warn!("session {session_id}: the sandbox: {reason}");
            crate::session_sandbox::refusal(&sandbox.label)
        })?;
        spawn.space = Some(wrap);
        return Ok(spawn);
    }
    // The MCP credential env half of the wiring ([`apply_mcp_env`]).
    spawn = apply_mcp_env(spawn, agent, personal_key, Some(session_id), false);
    spawn = with_codemode_tool_timeout(spawn, agent, team_mcp);
    spawn = apply_mcp_server_env(spawn, team_mcp);
    spawn = apply_account_env(spawn, agent, &deps.data_dir, options.account.as_deref());
    spawn = apply_subagent_model_env(spawn, agent, options.subagent_model_or_model());
    spawn = apply_fable_model_env(spawn, agent);
    if let Some(originator) = codex_originator {
        spawn = spawn.env(crate::argv::CODEX_ORIGINATOR_ENV, originator);
    }
    if let Some(clone) = clone {
        // EXP-76 disk hygiene, both inherited by every cargo the session
        // runs: one shared build cache for ALL of this repo's session
        // worktrees, and no incremental caches (session builds are
        // few-shot). Inert for non-Rust repos and repo-less sessions.
        spawn = spawn
            .env(
                "CARGO_TARGET_DIR",
                shared_cargo_target_dir(clone).to_string_lossy().into_owned(),
            )
            .env("CARGO_INCREMENTAL", "0");
    }
    // #EXP-1875: no AppImage identity, and the session's own XDG dirs.
    let spawn = crate::session_env::apply(spawn, Some(session_id));
    // #EXP-2351: a `systemd-run --user` unit the run starts stays under its
    // slice's memory cap and names its session.
    Ok(crate::run_shim::apply(spawn, &deps.data_dir))
}

/// EXP-1292 — RESUME a session natively (blocking, background executor): a
/// person's message reached a `running`/`idle` row this host runs no engine
/// for (the host restarted, an agent's process exited idle), so the SAME
/// row's agent CLI is re-spawned from its run record and the message opens
/// its first turn. No new row, no `resumed_from_id`: the row id, the steer
/// room and the record key all stay.
///
/// The recorded [`RunRecord`] already answers every question the original
/// launch had to resolve (agent, cwd, branch, options), so this sequence is
/// the SHORT one: doctor → workspace still there (a reclaimed worktree is
/// re-created, a purged scratch dir re-made) → repo-backed re-auth and
/// idempotent worktree → native transcript probe → MCP wiring → re-record.
/// A resume never enters plan mode (whatever plan there was already ran) —
/// except a reconfigure ([`ResumeRun::reconfigure`], EXP-1334).
///
/// `req.options.account` names a SWITCH (EXP-849: the EXP-1005 rotation hop,
/// a person's account change); `None` keeps the recorded login.
fn prepare_resume(
    req: &SessionLaunchRequest,
    resume: &ResumeRun,
    deps: &CodingDeps,
) -> Result<Prepared, CodingError> {
    let row = &req.session;
    let record = &resume.record;
    let session_id = row.id.clone();
    let agent = record.agent;
    // #EXP-1383: an agent's conversation tree resumes on its team's key.
    let key_scope = match session_key_scope(row, &req.brief, Some(record)) {
        Ok(scope) => scope,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    // EXP-849: what account this resume runs on — the one asked for (a
    // switch), else the recorded one. A record that names none (written by
    // a build that ran the retired ambient login) resumes on the device's
    // resolved profile, its claude transcript handed over below.
    let requested_account = req
        .options
        .account
        .as_deref()
        .filter(|id| !crate::agent_profiles::is_unpinned(Some(id)))
        .map(|id| id.trim().to_string());
    let recorded_account = record.account();
    let legacy_ambient = requested_account.is_none() && recorded_account.is_none();
    let resume_account = requested_account.clone().or_else(|| recorded_account.clone()).or_else(|| {
        crate::agent_profiles::resolve_launch_account(&deps.data_dir, agent, None, |profile| {
            profile_signed_out(deps, agent, None, profile)
        })
        .account
    });
    // A switch is a request that names a DIFFERENT login than the run used;
    // "resume on the account it already ran on" is an ordinary resume,
    // however the caller spelled it.
    let switching = requested_account.is_some() && resume_account != recorded_account;
    let picked = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    // EXP-1334: a reconfigure takes the row's pickers as they are now — a
    // cleared effort is this machine's default for the agent, never the one
    // the record last ran on.
    let reconfigure = resume.reconfigure;
    let default_effort = || {
        if req.options.agent == agent {
            req.options.effort.clone()
        } else {
            LaunchOptions::defaults_for(&deps.settings, agent).effort
        }
    };
    let options = LaunchOptions {
        agent,
        // The row's pick wins (a person may change the model on a live
        // session); the record keeps what the run last ran on. Explicit
        // always: a blank falls to this machine's default.
        model: explicit_model(
            agent,
            &picked(&row.model).unwrap_or_else(|| record.model.clone()),
            &deps.settings,
        ),
        effort: match reconfigure {
            Some(_) => picked(&row.effort).unwrap_or_else(default_effort),
            None => picked(&row.effort).unwrap_or_else(|| record.effort.clone()),
        },
        // EXP-1280: plan mode is the engine's flag, so a resume re-enters it
        // as the row says (still planning = not approved yet) — a
        // reconfigure carries the mode the live run was in (EXP-1334).
        plan_mode: match reconfigure {
            Some(reconfigure) => reconfigure.plan_mode,
            None => row.plan_mode,
        },
        // #EXP-1734: the row's explicit subagent model (the registry keeps
        // no pin); blank = the session's own model.
        subagent_model: picked(&row.subagent_model)
            .map(|model| crate::settings::normalize_choice(&model, agent.model_values(), ""))
            .filter(|model| !model.is_empty() && agent.supports_subagent_model())
            .unwrap_or_default(),
        // EXP-1292: the pick lives on the row, resolved server-side.
        mcp_server_ids: Vec::new(),
        // EXP-792: the SAME config dir (credentials, trust, codex rollouts)
        // the run used — unless this resume switches (gated below).
        account: resume_account.clone(),
        computer_use: Some(row.computer_use),
        computer_place: Default::default(),
    };
    // #EXP-2231: a resume of a sandboxed run runs in the sandbox again (its
    // workspace and HOME are the sandbox's: anything else is refused).
    let mut sandbox = match sandbox_launch(row, deps, agent, options.account.as_deref(), &req.device_label) {
        Ok(sandbox) => sandbox,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    let sandbox_profile = sandbox.as_ref().map(|sandbox| crate::session_sandbox::config_dir(&sandbox.home, agent).0);
    let profile_dir = match &sandbox_profile {
        Some(dir) => Some(dir.clone()),
        None => crate::agent_profiles::run_config_dir(&deps.data_dir, Some(agent), options.account.as_deref()),
    };
    let repos_root = match &sandbox {
        Some(sandbox) => sandbox.dirs.repos_root(),
        None => deps.settings.repos_root_path(),
    };
    // EXP-849 — refuse a switch the machine cannot honor, BEFORE anything is
    // touched: a named target that does not exist here, and codex, whose
    // conversation lives inside the login's own rollout store.
    if switching {
        if agent != CodingAgent::Claude {
            return Ok(Prepared::Disabled(DisabledReason::AccountSwitchRefused {
                message: format!(
                    "{} cannot continue a session on another account. Start a new session on it instead.",
                    agent.label()
                ),
            }));
        }
        let known = profile_dir.is_some() || crate::agent_profiles::account_dir(&deps.data_dir, Some(agent), resume_account.as_deref()).is_some();
        if let (Some(target), false) = (&resume_account, known) {
            return Ok(Prepared::Disabled(DisabledReason::AccountSwitchRefused {
                message: format!("That account ({target}) is not set up on this machine."),
            }));
        }
    }
    // Step 0 — doctor: the RECORDED agent (a resume never switches agents),
    // plus git when the session lives in a clone ([`doctor_gate`]), judged
    // on the login the CONTINUATION spends (EXP-1138).
    let report = run_doctor(&deps.settings, &deps.data_dir);
    if let Some(failed) = doctor_gate(
        &report,
        deps,
        agent,
        options.account.as_deref(),
        record.clone.is_some(),
    ) {
        return Ok(Prepared::Disabled(DisabledReason::DoctorFailed(failed)));
    }
    // EXP-773: same ACP gate as a fresh launch.
    if let Some(reason) = acp_gate(&report, agent, deps) {
        return Ok(Prepared::Disabled(reason));
    }
    // Step 1 — the workspace. A repo-backed session whose worktree the run
    // cleanup or the prune reclaimed (its PR landed) is re-created in step 2
    // on its recorded branch, cut fresh from `origin/<base>` when the branch
    // went with it; the agent hears about it in its first turn. EXP-1292: a
    // repo-less session's scratch dir is re-made where it was (a team agent
    // never ends, so its channel must survive a purged dir); a branch-less
    // repo-backed record with its dir gone is a hard stop.
    let mut cwd = record.cwd.clone();
    let workspace_reclaimed = record.workspace_reclaimed();
    if record.clone.is_none() {
        std::fs::create_dir_all(&cwd)
            .map_err(|e| CodingError::Io(format!("re-create session scratch dir: {e}")))?;
        crate::scratch::touch(&cwd);
    } else if !cwd.is_dir() && !workspace_reclaimed {
        return Err(CodingError::Io(format!(
            "this session's workspace is gone ({})",
            cwd.display()
        )));
    }

    // Step 2 — repo-backed: a fresh JIT token, ambient auth re-installed
    // (the recorded one expired long ago), and an IDEMPOTENT worktree
    // re-create through the injected [`WorktreeProvider`] (the SAME sequence
    // a fresh launch takes; it heals a worktree git pruned under us).
    let mut launch_hold: Option<crate::launch_gate::LaunchHold> = None;
    let mut key_handle = None;
    // EXP-1536 A: the provider's question about a folder it left untouched.
    let mut workspace_note: Option<String> = None;
    // The base the reclaimed note compares against (`origin/<base>..HEAD`).
    let mut default_branch = record.base_branch.clone().unwrap_or_default();
    // #EXP-2863: the repository the worktree follows its board to.
    let mut followed: Option<String> = None;
    if let (Some(clone), Some(repository_id)) = (&record.clone, &record.repository_id) {
        let mint = |repository_id: &str| {
            crate::token_cache::token_cache().get_or_mint_with_margin(
                &deps.trpc,
                repository_id,
                None,
                crate::token_refresh::REFRESH_LEAD,
            )
        };
        // #EXP-2863: the repositories the worktree may follow its board to,
        // instead of the recorded one: the row's, then the one it follows
        // already. A sandbox's git signs in with its checkout's own token, so
        // its sessions stay.
        let row_repository = row.repository_id.as_deref().map(str::trim).filter(|id| !id.is_empty());
        let moved_back = row_repository == Some(repository_id.as_str());
        let follows = record
            .followed_repository()
            .or_else(|| row_repository.filter(|_| crate::follow_repository::followed_address(&cwd).is_some()))
            .filter(|_| !moved_back);
        let mut targets: Vec<(&str, Result<crate::token_cache::MintedToken, ApiError>)> = Vec::new();
        if record.branch.is_some() && sandbox.is_none() && !moved_back {
            for id in [row_repository, follows].into_iter().flatten() {
                if !targets.iter().any(|(known, _)| *known == id) {
                    targets.push((id, mint(id)));
                }
            }
        }
        let recorded_repo = record.repo.as_deref().unwrap_or("repository");
        let recorded = match mint(repository_id) {
            // Not needed while the chat can follow its board.
            Err(err) if !targets.iter().any(|(_, minted)| minted.is_ok()) => return map_token_error(err, recorded_repo),
            minted => minted,
        };
        // §7.2 — the personal key, raced against the git work like a fresh
        // launch's.
        key_handle = Some(spawn_session_key(deps, row, &key_scope));
        // EXP-1542 (review): a session that moved BACK here (its old run's
        // worktree still stands) waits for the other device's hand-off too,
        // outside the launch gate.
        let moved = moved_here(&req.brief, deps.device_id.as_deref())
            .map(|moved| await_hand_off(&*deps.work, &session_id, moved, CONTINUE_WAIT, CONTINUE_POLL));
        launch_hold = Some(crate::launch_gate::hold(clone));
        // What the worktree is cut from, `repo_default` being the default
        // branch of the repository it works against.
        let resume_base = |repo_default: &str| -> Result<String, CodingError> {
            let recorded = record.base_branch.clone().filter(|base| !base.is_empty());
            let mut base = recorded.unwrap_or_else(|| repo_default.to_string());
            // A reclaimed worktree is cut from the CURRENT base: the parent's
            // branch while the brief still names one, else the repo default (a
            // recorded parent branch may be long merged and gone).
            if workspace_reclaimed {
                let current = req
                    .brief
                    .parent_branch
                    .as_deref()
                    .map(str::trim)
                    .filter(|parent| !parent.is_empty())
                    .unwrap_or(repo_default);
                crate::git_worktree::validate_branch_arg(current, "resume base")?;
                if current != base {
                    log::info!(
                        "resume {}: re-cutting the reclaimed worktree from {current} (recorded base {base})",
                        record.session_id,
                    );
                    base = current.to_string();
                }
            }
            Ok(base)
        };
        let mut continued: Option<Followed> = None;
        for (id, minted) in targets {
            let Some(branch) = &record.branch else { break };
            // A chat that follows already never goes back by an error: its
            // work is there.
            let already = follows == Some(id);
            let minted = match minted {
                Ok(minted) if minted.url.bare().starts_with("exp://") => minted,
                Ok(_) => {
                    log::info!("resume {}: its board's repository is elsewhere, not followed", record.session_id);
                    continue;
                }
                Err(err) if already => return map_token_error(err, recorded_repo),
                Err(err) => {
                    log::warn!("resume {}: no credentials for its board's repository, going on as before: {err}", record.session_id);
                    continue;
                }
            };
            crate::git_worktree::validate_branch_arg(branch, "resume run")?;
            let base = resume_base(&minted.default_branch)?;
            let address = minted.url.bare();
            match deps.worktrees.follow(&FollowRequest {
                clone,
                worktree: &cwd,
                recorded_repo: record.repo.as_deref(),
                branch,
                base: &base,
                default_branch: &minted.default_branch,
                address: &address,
                url: &minted.url,
                previous: recorded.as_ref().ok().map(|old| (&old.url, old.expires_at.as_deref())),
                again: record.followed_repository() == Some(id),
                catch_up: moved.is_some(),
            }) {
                Ok(done) => {
                    log::info!("resume {}: its worktree works against {address}, like its board", record.session_id);
                    followed = Some(id.to_string());
                    default_branch = base;
                    continued = Some(done);
                    break;
                }
                Err(err) if already => return Err(err.into()),
                Err(err) => log::warn!(
                    "resume {}: its worktree cannot follow its board to {address}, going on as before: {err}",
                    record.session_id,
                ),
            }
        }
        // Not followed (`Err`: the recorded repository's credentials): as
        // recorded, also once a board moved back.
        let mut asides = Vec::new();
        let workspace = match continued {
            Some(done) => Ok(done),
            None => {
                match recorded {
                    Ok(minted) => {
                        default_branch = resume_base(&minted.default_branch)?;
                        let followed_before =
                            record.followed_repository().is_some() || crate::follow_repository::followed_address(&cwd).is_some();
                        if let (true, true, Some(branch)) = (moved_back, followed_before, &record.branch) {
                            crate::git_worktree::validate_branch_arg(branch, "resume run")?;
                            asides = crate::follow_repository::undo(clone, &cwd, branch, &default_branch)?;
                        }
                        Err(minted)
                    }
                    Err(err) => return map_token_error(err, recorded_repo),
                }
            }
        };
        match &record.branch {
            Some(branch) => {
                crate::git_worktree::validate_branch_arg(branch, "resume run")?;
                // FEED-129: a standing worktree is KEPT as the agent left it
                // (`Parked::Keep`) — a checkout back to the recorded branch
                // refused every resume of a run that had moved to another
                // branch and edited files, and its messages sat unconsumed.
                // EXP-1536 A: an earlier run's folder the device may not
                // touch (a broken gitlink, unverified files) moves the run to
                // a sibling path; its question opens the first turn.
                if workspace.is_err() && asides.is_empty() {
                    asides.extend(crate::auto_push::left_aside(clone, branch));
                }
                let put_back = |worktree: &Path| {
                    for aside in &asides {
                        match crate::auto_push::restore_aside(worktree, aside) {
                            Ok(crate::auto_push::WipRestore::None) => {}
                            Ok(restored) => log::info!("resume {}: work that was set aside: {restored:?}", record.session_id),
                            Err(err) => log::warn!("resume {}: work is still set aside: {err}", record.session_id),
                        }
                    }
                };
                // Newer than anything `origin` saved: first, where it can be.
                if !workspace_reclaimed {
                    put_back(&cwd);
                }
                let created = match &workspace {
                    Ok(done) => done.created.clone(),
                    Err(minted) => deps.worktrees.prepare_noted(
                        &repos_root,
                        minted.url.full_name(),
                        &default_branch,
                        branch,
                        &minted.url,
                        minted.expires_at.as_deref(),
                        Parked::Keep,
                    )?,
                };
                workspace_note = created.note;
                let worktree = created.path;
                put_back(&worktree);
                // EXP-1542: the standing worktree catches up with what the
                // other device handed off (a fast-forward of a clean tree,
                // never a reset); else the first turn says it may be behind.
                if let Some(moved) = &moved {
                    let fetched = match &workspace {
                        Ok(done) => done.fetched,
                        Err(minted) => deps.worktrees.continue_branch(
                            &repos_root,
                            minted.url.full_name(),
                            &minted.url,
                            minted.expires_at.as_deref(),
                            branch,
                            std::time::Duration::ZERO,
                        ),
                    };
                    let caught_up = fetched && crate::git_worktree::fast_forward_worktree(&worktree, branch);
                    let note = match &moved.handed_off {
                        None if hand_off_fresh(moved, chrono::Utc::now().timestamp_millis()) => {
                            Some(crate::prompt::hand_off_missing_note(branch))
                        }
                        None => None,
                        Some(_) if fetched && !caught_up => Some(crate::prompt::hand_off_behind_note(branch)),
                        Some(_) => None,
                    };
                    if let Some(note) = note {
                        workspace_note = Some(match workspace_note.take() {
                            Some(first) => format!("{first}\n\n{note}"),
                            None => note,
                        });
                    }
                }
                // The worktree is the cwd wherever git put it (the layout
                // path, normally — the same one the record names, so the
                // agent's cwd-keyed transcript still resolves).
                let moved = !same_dir(&worktree, &cwd);
                if moved {
                    log::info!(
                        "resume {}: worktree at {} (recorded {})",
                        record.session_id,
                        worktree.display(),
                        cwd.display()
                    );
                    cwd = worktree;
                } else if workspace_reclaimed {
                    cwd = worktree;
                } else if let Some(carried) = carried_branch(&cwd, reported_branch(row, branch)) {
                    // The run stands on another branch than the ROW says: the
                    // row follows, so the chat's PR opens from where the
                    // commits are. FEED-170: compared with the row's branch,
                    // not the record's, so a switch BACK is reported too.
                    log::info!(
                        "resume {}: worktree stays on {carried} (row branch {}); the row follows",
                        record.session_id,
                        reported_branch(row, branch),
                    );
                    report_branch(&*deps.work, &session_id, &carried, record.base_branch.as_deref());
                }
            }
            // A branch-less repo-backed record still needs its ambient auth
            // reinstalled.
            None => {
                if let Err(minted) = &workspace {
                    git_credentials::ensure(clone, &minted.url, minted.expires_at.as_deref())?;
                }
            }
        }
    }

    // Step 3 — can the agent reopen its own conversation? Each agent answers
    // differently, and a `no` is never fatal: the fallback is a fresh
    // conversation seeded with the brief and the message.
    let marker_allows_resume = crate::worktree_agents::worktree_agents(&cwd)
        .is_none_or(|recorded| recorded.contains(&agent));
    // EXP-758: a run also carries the agent's OWN handle — the engine wrote
    // `agent_native_session_id` (claude's session uuid, codex's thread id) —
    // which reopens the conversation when no ACP session id survived. Each
    // agent's handles are tried in order (the recorded pin first, the native
    // id second) and the FIRST one that still names a live conversation wins.
    // EXP-849: the transcript is looked for in the tree the resume will RUN
    // against — the TARGET profile's, which on a switch is not the one that
    // holds it yet. So hand it over first (transcript only, never a
    // credential): a switch whose copy fails degrades like a pruned one.
    let acp_native = record.agent_native_session_id.clone();
    let source_profile_dir = match &sandbox_profile {
        Some(dir) => Some(dir.clone()),
        None => crate::agent_profiles::run_config_dir(&deps.data_dir, Some(agent), recorded_account.as_deref()),
    };
    // EXP-1280: a fresh-context approval reopens nothing — the transcript
    // stays where it is, the new conversation starts from the brief and the
    // plan (the live path's `/clear`).
    let fresh = resume.fresh;
    let claude_resume_id = (marker_allows_resume && agent == CodingAgent::Claude && !fresh)
        .then(|| {
            record
                .claude_session_id
                .clone()
                .into_iter()
                .chain(acp_native.clone())
                .find(|id| {
                    if switching || legacy_ambient {
                        copy_claude_transcript(
                            deps,
                            source_profile_dir.as_deref(),
                            profile_dir.as_deref(),
                            id,
                        );
                    }
                    claude_transcript_exists_in(deps, profile_dir.as_deref(), id)
                })
        })
        .flatten();
    // #EXP-2119: a codex thread that never took a turn (a group chat launched
    // without a first prompt, cut before its first message) has no rollout:
    // `thread/resume` refuses it for good. It starts afresh instead.
    let codex_unrun = agent == CodingAgent::Codex
        && record.context_base().is_none()
        && record.acp_session_id.as_deref().or(acp_native.as_deref()).is_some_and(|thread| {
            let roots: Vec<PathBuf> = match &deps.codex_sessions_root {
                Some(root) => vec![root.clone()],
                None => [source_profile_dir.as_deref(), profile_dir.as_deref()]
                    .into_iter()
                    .filter_map(crate::codex_sessions::codex_sessions_root)
                    .collect(),
            };
            !roots.is_empty() && !roots.iter().any(|root| crate::codex_sessions::has_rollout(root, thread))
        });
    let codex_resume_id = (marker_allows_resume && agent == CodingAgent::Codex && !fresh)
        .then(|| {
            acp_native.clone().filter(|_| !codex_unrun).or_else(|| {
                deps.codex_sessions_root
                    .clone()
                    .or_else(|| crate::codex_sessions::codex_sessions_root(profile_dir.as_deref()))
                    .and_then(|root| {
                        crate::codex_sessions::find_codex_session_id(
                            &root,
                            &cwd,
                            record.codex_originator.as_deref(),
                        )
                    })
            })
        })
        .flatten();
    // EXP-746 (D8): an ACP run's surviving conversation is its recorded ACP
    // session id — `session/load` replays the WHOLE conversation, so it is as
    // native a resume as the handles above.
    let acp_resume_id = record.acp_session_id.clone().filter(|_| record.is_acp() && !fresh && !codex_unrun);
    let native_resume =
        acp_resume_id.is_some() || claude_resume_id.is_some() || codex_resume_id.is_some();

    // Step 4 — the first turn. A native resume sends the message verbatim;
    // a conversation that did not survive starts over from the brief with
    // the message after it. A re-created worktree is news the transcript
    // cannot know, so its note opens the turn; an account switch (EXP-935)
    // tells the agent to carry on, LAST.
    let message = resume.prompt.trim();
    let reclaimed_note = workspace_reclaimed
        .then(|| {
            record.branch.as_deref().map(|branch| {
                // Which story is true depends on what the re-created worktree
                // actually holds: a reclaimer only deletes a MERGED branch
                // (fresh cut, nothing ahead), while a worktree a person
                // removed leaves the branch and its commits standing.
                let ahead = crate::run_cleanup::count_commits(
                    &cwd,
                    &format!("origin/{default_branch}..{branch}"),
                )
                .unwrap_or(0);
                crate::prompt::reclaimed_workspace_note(
                    branch,
                    &default_branch,
                    ahead,
                    // #EXP-1479: only a resume NO message woke waits
                    // unasked; one a message woke says nothing of the kind.
                    native_resume && message.is_empty() && resume.message_id.is_none() && !switching,
                )
            })
        })
        .flatten();
    let body = if native_resume {
        Some(message.to_string()).filter(|text| !text.is_empty())
    } else {
        let brief = req.brief.brief.trim_end();
        match (brief.trim().is_empty(), message.is_empty()) {
            (true, true) => None,
            (true, false) => Some(message.to_string()),
            (false, true) => Some(brief.to_string()),
            (false, false) => Some(format!("{brief}\n\n{message}")),
        }
    };
    let rendered = match (&reclaimed_note, body) {
        (Some(note), Some(body)) => Some(format!("{note}\n\n{body}")),
        (Some(note), None) => Some(note.clone()),
        (None, body) => body,
    };
    // EXP-1536 A: the leftover question leads, like a fresh launch's.
    let rendered = match (&workspace_note, rendered) {
        (Some(note), Some(body)) => Some(with_workspace_notes(body, std::slice::from_ref(note))),
        (Some(note), None) => Some(note.clone()),
        (None, body) => body,
    };
    // An account-only switch of an IDLE session seeds no turn of its own
    // (it resumes idle on the new login); one picked on the usage WALL
    // continues the walled work.
    let walled = row.blocked.as_ref().is_some_and(|wall| !wall.is_null());
    let rendered = match (switching, rendered) {
        (true, Some(body)) => {
            Some(format!("{body}\n\n{}", crate::prompt::ACCOUNT_SWITCH_CONTINUE_PROMPT))
        }
        (true, None) if walled => Some(crate::prompt::ACCOUNT_SWITCH_CONTINUE_PROMPT.to_string()),
        (_, body) => body,
    };
    let personal_key = match join_session_key(
        key_handle.unwrap_or_else(|| spawn_session_key(deps, row, &key_scope)),
        &key_scope,
    )? {
        Ok(key) => key,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    guard_agent_mcp(agent, &cwd, false)?;
    // EXP-1458: through the device's MCP gateway
    // (never for a `/btw` aside, which carries no `exponential` entry).
    let (mcp_base, mcp_key) = if record.is_aside() {
        (deps.trpc.base_url().to_string(), personal_key.to_string())
    } else {
        match mcp_route(deps, row, &personal_key, sandbox.is_some()) {
            Ok(route) => route,
            Err(reason) => return Ok(Prepared::Disabled(reason)),
        }
    };
    let mcp_base = match &mut sandbox {
        Some(sandbox) => sandbox.reach.inside(&mcp_base),
        None => mcp_base,
    };
    let agent_mcp = wire_agent_mcp(
        agent,
        &cwd,
        &mcp_base,
        &mcp_key,
        Some(&session_id),
        false,
    )?;
    let _ = crate::worktree_agents::record_worktree_agent_id(&cwd, agent.id());
    // EXP-792/1140: the row's team MCP server pick, re-resolved now (fresh
    // tokens); unconnected or unpicked ones are skipped, never a blocker.
    // EXP-1330: a `/btw` aside gets NO MCP servers at all — not the team
    // pick (never even resolved), not code mode, not computer use: a side
    // question answers with the read-only built-in tools alone (the engine
    // drops `exponential` from its config too, `engine::aside`).
    let aside = record.is_aside();
    let mut team_mcp = if aside {
        ResolvedMcp::default()
    } else {
        resolve_mcp_servers(deps, &session_id)
    };
    // #EXP-1658: re-resolved on every resume (a pick or an edit since lands
    // now); an aside runs without skills, like without team servers.
    let mut team_skills = if aside {
        crate::team_skills::ResolvedSkills::default()
    } else {
        resolve_team_skills(deps, &session_id)
    };
    let label = session_label(row, &req.issue_identifiers, &req.brief.brief);
    // #NEW-148: behind the device hub again (a resume re-mounts, and the
    // session's persisted third-party tasks are polled again).
    route_team_mcp(deps, &mut team_mcp, &mut team_skills, &session_id, &label);
    // #EXP-1514: the record as written now: the previous run's first space
    // may have landed on it after the resume was planned.
    let had_space = record.had_space() || crate::run_registry::get(&deps.data_dir, &session_id).is_some_and(|now| now.had_space());
    // #EXP-2231: never computer use or screen memory in the sandbox.
    let computer_use = if aside || sandbox.is_some() {
        crate::computer_place::Placed::None(None)
    } else {
        attach_computer_use(deps, &options, &mut team_mcp, &session_id, &label, had_space)
    };
    // #EXP-2524: before code mode (its scripts may call it); an aside gets
    // no MCP servers at all.
    let genui = !aside && attach_genui(deps, &report, &mut team_mcp, &session_id, &label);
    let code_mode =
        !aside && attach_code_mode(&mut team_mcp, &agent_mcp, &mcp_key, &session_id, &label);
    if !aside && sandbox.is_none() {
        attach_screen_memory(screen_memory_allowed(req), &mut team_mcp, &session_id);
        attach_providers(deps, row, agent, &mut team_mcp, &label);
    }
    sandbox_servers(sandbox.as_mut(), &mut team_mcp);

    // Step 5 — the spawn spec, exactly like a fresh launch's.
    if agent == CodingAgent::Codex {
        let trust_root = record
            .clone
            .as_deref()
            .or_else(|| cwd.parent())
            .unwrap_or(&cwd);
        crate::codex_trust::ensure_trusted(trust_root, profile_dir.as_deref());
    }
    if agent == CodingAgent::Claude {
        crate::claude_trust::ensure_onboarded(&cwd, true, profile_dir.as_deref());
    }
    // EXP-746: the reaper's claude anchor (the EXP-1124 flag settings).
    let reaper_anchor = write_acp_reaper_anchor(&deps.data_dir, &session_id, agent);
    let codex_originator =
        (agent == CodingAgent::Codex).then(|| crate::argv::codex_session_originator(&session_id));
    let spawn = match session_spawn(
        deps,
        agent,
        &cwd,
        record.clone.as_deref(),
        &options,
        &mcp_key,
        &session_id,
        &team_mcp,
        codex_originator.as_deref(),
        sandbox.as_ref(),
    ) {
        Ok(spawn) => spawn,
        Err(reason) => return Ok(Prepared::Disabled(reason)),
    };
    // #EXP-2285: the scripts' built-ins, shelling out like the agent itself.
    if code_mode {
        crate::codemode_local::attach(&session_id, &cwd, &spawn, &team_mcp.env);
        set_codemode_client_timeout(&session_id, agent);
    }

    // Only a session that OWNS its worktree may have it reclaimed — never an
    // issue's.
    let run_cleanup = match (&record.clone, &record.branch, &record.base_branch) {
        (Some(clone), Some(branch), Some(base_branch)) if record.owns_run_worktree() => {
            Some(RunCleanup {
                clone: clone.clone(),
                worktree: cwd.clone(),
                branch: branch.clone(),
                base_branch: base_branch.clone(),
            })
        }
        _ => None,
    };

    // The SAME record, re-stamped (EXP-1292: same row, same key). The ACP
    // ids stay until the engine upserts the reopened ones.
    // #EXP-1383/EXP-1280: a FRESH run is a new conversation — the old one's
    // handles go, so no later resume (this run crashing before the engine
    // records its own ids included) can ever reopen it.
    let mut resumed_record = RunRecord {
        cwd: cwd.clone(),
        claude_session_id: if fresh {
            None
        } else {
            claude_resume_id.clone().or_else(|| record.claude_session_id.clone())
        },
        acp_session_id: if fresh { None } else { record.acp_session_id.clone() },
        agent_native_session_id: if fresh { None } else { record.agent_native_session_id.clone() },
        codex_originator: codex_originator.clone(),
        model: options.model.clone(),
        effort: options.effort.clone(),
        transport: Some(ACP_TRANSPORT.to_string()),
        acp_child_pid: None,
        host_pid: None,
        recorded_at: crate::run_registry::now_secs(),
        ..record.clone()
    };
    // EXP-849: the ACCOUNT this run actually landed on, which on a switch is
    // not the recorded one — the next resume must re-enter the login that
    // now holds the transcript.
    resumed_record.set_account(options.account.as_deref());
    resumed_record.set_followed_repository(followed.as_deref());
    // EXP-849: the row's account this resume honors — a later person's
    // switch is a row that moves past it.
    resumed_record.set_honored_row_account(row.account.as_deref());
    // EXP-1292: the row runs again — an END its last exit owed is moot.
    resumed_record.set_unreported_end(false);
    // #EXP-1658: the skill pick this resume resolved (an unreadable one
    // keeps the recorded ids).
    if let Some(pick) = &team_skills.pick {
        resumed_record.set_skill_ids(pick);
    }
    // #EXP-1514: the host keeping the session's space now: this one for a
    // space run, none for any other (its kept space closed first). An aside
    // never touches it.
    if !aside {
        let space_host = (computer_use == crate::computer_place::Placed::Space).then_some(deps.device_id.as_deref()).flatten();
        resumed_record.set_space_host(space_host);
    }
    // #EXP-1514: never written back over.
    if had_space {
        resumed_record.set_had_space();
    }
    crate::run_registry::record(&deps.data_dir, resumed_record);

    // EXP-746 (D8): how the ACP engine reopens the conversation — the
    // recorded ACP session id first, else the agent's OWN handle (EXP-758).
    let acp_resume = acp_resume_id.clone().map(ResumeSeed::Acp).or_else(|| {
        claude_resume_id
            .clone()
            .or_else(|| codex_resume_id.clone())
            .map(ResumeSeed::Native)
    });
    let system_append = crate::skill::system_append_layers(
        req.brief.team_prompt.as_deref(),
        req.brief.agent_instructions.as_deref(),
        &run_extras(
            deps,
            &computer_use,
            code_mode,
            record.kind.is_persistent() || dispatches(row),
            req.brief.call,
            genui,
            unattended(row, &req.brief),
        ),
    );
    // EXP-1051: a NATIVE resume re-enters a transcript whose base context
    // this launch never built, so the recorded measured number is the only
    // honest one to carry. A resume that fell back to a fresh conversation
    // builds its own base and carries nothing.
    let context_layers = context_layers_for(
        agent,
        &cwd,
        profile_dir.as_deref(),
        &system_append,
        rendered.as_deref(),
        acp_resume.is_some().then(|| record.context_base()).flatten(),
    );
    // FEED-73: the team-MCP delegation note rides AFTER the measured layers.
    let system_append = with_delegation_note(system_append, &team_mcp);
    // #EXP-2584: as on a fresh launch.
    let repo_root = record.clone.as_deref().unwrap_or(&cwd);
    let memory = launch_memories(deps, agent, profile_dir.as_deref(), repo_root, &session_id, req.brief.memories.as_deref());
    let system_append = crate::memory_index::with_memory_note(
        system_append,
        claude_memory_index(deps, agent, profile_dir.as_deref(), repo_root).filter(|_| !memory.synced).as_deref(),
    );
    let system_append = with_memory_layer(system_append, memory.layer);
    Ok(Prepared::Ready(PreparedLaunch {
        session_id: session_id.clone(),
        account_pick: None,
        issue_identifier: label.clone(),
        worktree: cwd.clone(),
        clone: record.clone.clone().unwrap_or_else(|| cwd.clone()),
        // The refreshers put this repository's address and token into the
        // SHARED checkout: neither is a followed worktree's.
        repository_id: record.repository_id.clone().filter(|_| followed.is_none()),
        branch: record.branch.clone().unwrap_or_default(),
        base_branch: run_cleanup.as_ref().map(|cleanup| cleanup.base_branch.clone()),
        base_ref: (!default_branch.is_empty()).then(|| format!("origin/{default_branch}")),
        run_cleanup,
        mcp_warnings: team_mcp.warnings.clone(),
        spawn,
        tab_title: format!("{} · {label}", agent.id()),
        tab_title_prefix: label,
        acp: AcpLaunch {
            prompt: rendered,
            options: options.clone(),
            mcp: agent_mcp,
            session_id,
            resume: acp_resume,
            reaper_settings_path: reaper_anchor,
            system_append,
            context_layers,
            servers: team_mcp.servers.clone(),
            mcp_secrets: launch_secrets(
                &team_mcp,
                &key_scope,
                &personal_key,
                // #EXP-2231: never a long-lived token in the sandbox.
                long_lived_env(&deps.data_dir, options.agent, options.account.as_deref()).filter(|_| sandbox.is_none()),
            ),
            skills_dir: team_skills.dir.clone(),
            computer_space: computer_use == crate::computer_place::Placed::Space,
        },
        seed_message_id: resume.message_id.clone(),
        start_note: None,
        bypass_permissions: true,
        plan_mode: options.plan_mode,
        agent,
        claude_session_id: None,
        codex_originator,
        codex_resume_id,
        launch_hold,
        mcp_pick: team_mcp.pick.clone(),
        skill_pick: team_skills.pick.clone(),
        audience: SteerAudience::of(row),
    }))
}

/// `~/.claude/projects` unless the caller injected a fixture root. EXP-746:
/// `pub` because the ACP engine replays a claude transcript from the same
/// tree (Past → Replay) and must resolve it exactly as the resume probe does.
pub fn claude_projects_root(deps: &CodingDeps) -> Option<PathBuf> {
    claude_projects_root_in(deps, None)
}

/// [`claude_projects_root`] for ONE account profile (EXP-849): a profile run
/// carries `CLAUDE_CONFIG_DIR=<profile dir>`, so its transcripts live under
/// `<profile dir>/projects`, not under `~/.claude`. `None` = the ambient
/// login, whose tree an injected fixture root stands in for.
pub fn claude_projects_root_in(deps: &CodingDeps, profile_dir: Option<&Path>) -> Option<PathBuf> {
    // A profile's tree is DETERMINED by its config dir — nothing stands in for
    // it, not even an injected fixture (which is the AMBIENT login's tree).
    if let Some(dir) = profile_dir {
        // EXP-1794: a linked profile's tree IS the device's one store.
        return Some(
            eagent::claude_store::linked_store_entry(dir, "projects").unwrap_or_else(|| dir.join("projects")),
        );
    }
    if let Some(root) = &deps.claude_projects_root {
        return Some(root.clone());
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".claude").join("projects"))
}

/// EXP-849 — hand a claude transcript to ANOTHER account profile, so a resume
/// on that profile's `CLAUDE_CONFIG_DIR` can `--resume` into the conversation
/// the run had. Answers whether the target tree now holds it.
///
/// This copies a TRANSCRIPT and nothing else. A credential file is never
/// copied, snapshotted or restored — two CLIs sharing one credential store is
/// fine, two stores holding the same credential is a revoked login — and the
/// target profile's own `.credentials.json` is never touched.
///
/// Idempotent: a transcript already in the target tree (a switch back and
/// forth) is left exactly as it is, so the NEWER file always wins.
fn copy_claude_transcript(
    deps: &CodingDeps,
    from: Option<&Path>,
    to: Option<&Path>,
    session_id: &str,
) -> bool {
    let Some(target_root) = claude_projects_root_in(deps, to) else {
        return false;
    };
    if locate_claude_transcript(&target_root, session_id).is_some() {
        return true;
    }
    let Some(source) = claude_projects_root_in(deps, from)
        .and_then(|root| locate_claude_transcript(&root, session_id))
    else {
        return false;
    };
    // EXP-1794: both profiles on the one store = one file. Never copy a file
    // onto itself (the lookup above already answers this; this is the guard).
    if same_tree(&source, &target_root) {
        return true;
    }
    // Keep claude's own per-cwd directory name: it munges the cwd (and
    // hash-suffixes long ones), and a name we invented would not be the one
    // the CLI looks under for THIS cwd.
    let Some(project) = source.parent().and_then(|dir| dir.file_name()) else {
        return false;
    };
    let dir = target_root.join(project);
    if let Err(err) = std::fs::create_dir_all(&dir) {
        log::warn!("coding: could not prepare {} for a resume: {err}", dir.display());
        return false;
    }
    match std::fs::copy(&source, dir.join(format!("{session_id}.jsonl"))) {
        Ok(_) => true,
        Err(err) => {
            log::warn!("coding: could not hand transcript {session_id} to the target account: {err}");
            false
        }
    }
}

/// Whether `source` already lives under `target_root`, both canonicalized
/// (through the store links).
fn same_tree(source: &Path, target_root: &Path) -> bool {
    match (std::fs::canonicalize(source), std::fs::canonicalize(target_root)) {
        (Ok(source), Ok(root)) => source.starts_with(root),
        _ => false,
    }
}

// EXP-761: the ONE claude transcript locator is the agent runtime's
// (EXP-1426 part 4c).
pub use eagent::claude_transcript::locate_claude_transcript;

/// Does claude still hold the recorded conversation? (`cwd` is what the
/// record says; the transcript is found by session id, never by cwd —
/// [`locate_claude_transcript`].) EXP-746: `pub` for the engine's replay,
/// like [`claude_projects_root`] above.
pub fn claude_transcript_exists(deps: &CodingDeps, _cwd: &Path, session_id: &str) -> bool {
    claude_transcript_exists_in(deps, None, session_id)
}

/// [`claude_transcript_exists`] against ONE account profile's tree (EXP-849).
pub fn claude_transcript_exists_in(
    deps: &CodingDeps,
    profile_dir: Option<&Path>,
    session_id: &str,
) -> bool {
    claude_projects_root_in(deps, profile_dir)
        .is_some_and(|root| locate_claude_transcript(&root, session_id).is_some())
}

/// FEED-73 — `append` plus, when the run acts through team MCP servers with
/// a member roster, the [`crate::mcp_servers::delegation_note`], blank-line
/// separated. Unchanged otherwise.
/// #EXP-2584: the auto-memory index a claude run on `profile_dir` loads for
/// `repo_root` ([`crate::memory_index`]); `None` for codex.
fn claude_memory_index(deps: &CodingDeps, agent: CodingAgent, profile_dir: Option<&Path>, repo_root: &Path) -> Option<PathBuf> {
    if agent != CodingAgent::Claude {
        return None;
    }
    claude_projects_root_in(deps, profile_dir).map(|root| crate::memory_index::index_path(&root, repo_root))
}

/// Team-shared agent memory (part of #EXP-2584) at a launch.
struct LaunchMemory {
    /// The dir is written and syncs at every turn end from now on.
    synced: bool,
    /// Codex only: the append layer naming its memory dir and index.
    layer: Option<String>,
}

/// A brief that brought memories (a server that has them) writes them into
/// the run's memory dir ([`crate::memory_sync::write_launch`]) and registers
/// the run to sync it. Claude: its own per-project memory dir for
/// `repo_root`; codex: a dir under the device's data dir, handed to it with
/// the same index as one append layer. Best effort: a failure launches
/// without (logged).
fn launch_memories(
    deps: &CodingDeps,
    agent: CodingAgent,
    profile_dir: Option<&Path>,
    repo_root: &Path,
    session_id: &str,
    memories: Option<&[runner_core::work::LaunchMemory]>,
) -> LaunchMemory {
    let none = LaunchMemory { synced: false, layer: None };
    let Some(memories) = memories else { return none };
    let dir = match agent {
        CodingAgent::Claude => match claude_memory_index(deps, agent, profile_dir, repo_root) {
            Some(index) => index.parent().map(Path::to_path_buf),
            None => None,
        },
        _ => Some(
            deps.data_dir
                .join("agent-memory")
                .join(crate::memory_index::project_dir_name(repo_root))
                .join("memory"),
        ),
    };
    let Some(dir) = dir else { return none };
    let files: Vec<crate::memory_sync::MemoryFile> = memories
        .iter()
        .map(|m| crate::memory_sync::MemoryFile {
            name: m.name.clone(),
            description: m.description.clone(),
            kind: m.kind.clone(),
            body: m.body.clone(),
        })
        .collect();
    let index = match crate::memory_sync::write_launch(&dir, &files) {
        Ok(index) => index,
        Err(err) => {
            log::warn!("memory: writing {} for {session_id} failed, launching without team memory: {err}", dir.display());
            return none;
        }
    };
    crate::memory_sync::register(session_id, dir.clone());
    let layer = (agent != CodingAgent::Claude && !index.is_empty()).then(|| {
        format!(
            "# Team memory\n\nYour team's memories are files in `{}`, one line each below; read one when it is relevant. \
To remember something for later runs, write or edit `<name>.md` there (a `---` frontmatter with `name`, a one-line \
`description` and `metadata:` / `  type: user|feedback|project|reference`, then the body); delete a file to forget it. \
Never edit MEMORY.md.\n\n{index}",
            dir.display()
        )
    });
    LaunchMemory { synced: true, layer }
}

fn with_memory_layer(append: String, layer: Option<String>) -> String {
    match layer {
        Some(layer) => format!("{}\n\n{}", append.trim_end(), layer.trim_end()),
        None => append,
    }
}

fn with_delegation_note(append: String, team_mcp: &ResolvedMcp) -> String {
    match crate::mcp_servers::delegation_note(&team_mcp.members, team_mcp.team_servers()) {
        Some(note) => format!("{}\n\n{note}", append.trim_end()),
        None => append,
    }
}

/// EXP-1025 — the system-prompt append of an agent SHELL: the playbook plus
/// the team prompt. A shell has no session row, so no `sessions.brief`
/// either; the team prompt comes from `teams.getAgentPrompt` for the team
/// the caller is showing. BEST-EFFORT: no team, a team without a prompt or
/// a failed fetch degrades to the bare playbook and is logged, never a
/// refused shell.
fn shell_system_append(deps: &CodingDeps, team_id: Option<&str>) -> String {
    let extras = crate::skill::Extras::NONE;
    let Some(team_id) = team_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return crate::skill::system_append_with(None, &extras);
    };
    match api::teams::teams_get_agent_prompt(&deps.trpc, team_id) {
        Ok(prompt) => crate::skill::system_append_with(Some(&prompt.agent_prompt), &extras),
        Err(err) => {
            log::warn!("coding: team prompt for {team_id} unavailable, launching without it: {err}");
            crate::skill::system_append_with(None, &extras)
        }
    }
}

/// #FEED-308: where an agent shell's system prompt append rides
/// (`--append-system-prompt-file`). Its own folder, NOT [`HOOK_SETTINGS_DIR`]:
/// a path under that one in a command line is the reaper's mark of a
/// session's process.
const SHELL_PROMPT_DIR: &str = "shell-prompts";

/// #FEED-308: the shell's append as a file under the data dir, named by its
/// content (one file per distinct text; the ones unused for
/// [`HOOK_SETTINGS_TTL`] go).
fn write_shell_prompt(data_dir: &Path, system_append: &str) -> Result<PathBuf, CodingError> {
    let dir = data_dir.join(SHELL_PROMPT_DIR);
    eagent::command_line::prune_launch_files(&dir, HOOK_SETTINGS_TTL);
    eagent::command_line::write_launch_file(&dir, "prompt", "md", system_append)
        .map_err(|err| CodingError::Io(err.to_string()))
}

/// EXP-1051 — the measured context layers for ONE launch ([`AcpLaunch::
/// context_layers`]). Every number is a BYTE COUNT of something this
/// launcher itself composed:
///
/// - the playbook, verbatim ([`crate::skill::playbook`]);
/// - the brief's team prompt and agent instructions, read back off the
///   composed `system_append` (which is what actually reaches the agent);
/// - the seed prompt, `None` when there is none;
/// - the project memory files the agent loads on its own from `cwd`;
/// - a resume's carried base from the previous run, when one was recorded.
///
/// EXP-1292: no tools segment — the `codingSessions.contextBudget` query it
/// read went with the old session router, and the v2 router has none.
pub fn context_layers_for(
    agent: CodingAgent,
    cwd: &Path,
    profile_dir: Option<&Path>,
    system_append: &str,
    prompt: Option<&str>,
    carried_base: Option<CarriedBase>,
) -> ContextLayers {
    ContextLayers {
        playbook_bytes: context_layout::playbook_bytes(system_append),
        team_bytes: context_layout::team_bytes(system_append),
        express_bytes: context_layout::express_bytes(system_append),
        task_bytes: prompt.map(str::len),
        project: context_layout::project_memory(agent, cwd, profile_dir),
        tools_bytes: None,
        carried_base,
    }
}

/// An EXP-325 promptless agent-shell launch input: the terminal dock's "+"
/// menu picked an installed agent and a repo; the agent spawns as a FRESH
/// interactive session on the repo's trunk clone with the picked agent's
/// settings defaults and the usual MCP wiring — but NO session
/// subject. Deliberately no `sessions` row / exit hook / steer room: a
/// shell is a local terminal, so teammates never see a badge for it.
#[derive(Clone, Debug)]
pub struct AgentShellRequest {
    /// The picked agent's settings defaults
    /// ([`LaunchOptions::defaults_for`]).
    pub options: LaunchOptions,
    /// The trunk repo to run in, resolved by the caller (the desktop syncs
    /// no repositories). Just the two ids the token/clone path needs — the
    /// default branch resolves live from the minted token, never here.
    pub repository_id: String,
    /// `owner/name` — the clone-root key.
    pub full_name: String,
    /// EXP-369: run in THIS directory instead of the trunk clone root (the
    /// settings pane's per-worktree terminal). Must be a path of the same
    /// clone — the ambient git auth and the shared cargo cache are
    /// clone-scoped, and a linked worktree shares both. A cwd outside the
    /// clone can no longer leak the MCP key either way: the EXP-474 guard
    /// ([`crate::git_worktree::ensure_ignored`]) resolves the governing repo
    /// from the cwd itself.
    pub cwd_override: Option<PathBuf>,
    /// EXP-1025: the active team, for its team prompt. A shell creates no
    /// session row (nothing server-side names a team for it), so the caller
    /// passes the team it is showing; `None` = the bare playbook.
    pub team_id: Option<String>,
}

/// [`prepare_agent_shell`] done: everything the foreground needs to open the
/// tab ([`TabKind::AgentShell`], no exit hook).
#[derive(Debug)]
pub struct AgentShellLaunch {
    /// The agent invocation on the trunk clone (also the cwd).
    pub spawn: SpawnSpec,
    /// The trunk clone — the P9 token refresher's ambient-auth target.
    pub clone: PathBuf,
    /// The team `repositories` row id — feeds the token refresher hold.
    pub repository_id: String,
    /// Tab strip default title (`claude · exponential`).
    pub tab_title: String,
    /// The agent id, re-attached to live OSC titles (EXP-145 decoration).
    pub tab_title_prefix: String,
}

/// [`prepare_agent_shell`]'s outcome: ready to spawn, or disabled-with-reason.
#[derive(Debug)]
pub enum PreparedAgentShell {
    Ready(AgentShellLaunch),
    Disabled(DisabledReason),
}

/// #EXP-2372 (cloud-device.json ZERO-SETUP ONBOARDING): the `repo_clone`
/// device command's payload, the starter repository a cloud device clones
/// after its register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoCloneRequest {
    pub repository_id: String,
    pub remote: String,
    pub full_name: String,
    pub default_branch: String,
}

impl RepoCloneRequest {
    /// `{repositoryId, remote, fullName, defaultBranch}` (strings; the
    /// branch defaults to `main`). `None` = no repository named.
    pub fn from_payload(payload: &serde_json::Value) -> Option<Self> {
        let text = |key: &str| payload[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        Some(Self {
            repository_id: text("repositoryId")?,
            remote: text("remote").unwrap_or_default(),
            full_name: text("fullName").unwrap_or_default(),
            default_branch: text("defaultBranch").unwrap_or_else(|| "main".to_string()),
        })
    }
}

/// #EXP-2372: clone `req`'s repository into the trunk path the launcher
/// uses (`<repos_root>/<full_name>`), exactly as a session start would:
/// JIT token → clone (reused when present) → ambient auth → an EMPTY
/// repository gets its first commit. Blocking network/git I/O. Returns the
/// clone's path.
pub fn clone_repository(trpc: &TrpcClient, repos_root: &Path, req: &RepoCloneRequest) -> Result<PathBuf, CodingError> {
    let minted = crate::token_cache::token_cache().get_or_mint_with_margin(
        trpc,
        &req.repository_id,
        None,
        crate::token_refresh::REFRESH_LEAD,
    )?;
    let url = minted.url.clone();
    let clone = ensure_clone(repos_root, url.full_name(), &url)?;
    git_credentials::ensure(&clone, &url, minted.expires_at.as_deref())?;
    seed_empty_remote(&clone, &req.default_branch, &url)?;
    Ok(clone)
}

/// The EXP-325 promptless prepare — the repo-backed half of a session
/// launch minus the prompt and the session row (blocking network/git I/O, gpui-free
/// — run on the background executor): doctor → JIT token → clone/ambient
/// auth → best-effort autopull → per-agent MCP wiring → the promptless
/// [`shell_args`] argv.
pub fn prepare_agent_shell(
    req: &AgentShellRequest,
    deps: &CodingDeps,
) -> Result<PreparedAgentShell, CodingError> {
    let mut options = req.options.clone();
    let agent = options.agent;
    // EXP-1138: a shell on a removed ambient login opens on the device
    // default instead (the same rule a session launch takes).
    let report = run_doctor(&deps.settings, &deps.data_dir);
    resolve_launch_account(&mut options, deps, report.check_for(agent));
    let options = &options;

    // Doctor — the picked agent AND git (a trunk clone is always involved),
    // then the login the shell opens on.
    if let Some(failed) = doctor_gate(&report, deps, agent, options.account.as_deref(), true) {
        return Ok(PreparedAgentShell::Disabled(DisabledReason::DoctorFailed(failed)));
    }

    // §7.2 — the personal key (the MCP credential), raced like a session's.
    let key_handle = {
        let trpc = Arc::clone(&deps.trpc);
        let store = Arc::clone(&deps.token_store);
        let account_id = deps.account_id.clone();
        std::thread::spawn(move || users::ensure_personal_key(&trpc, &store, &account_id))
    };

    // JIT token → clone → ambient auth → best-effort autopull (the shell
    // works on whatever the trunk holds and the trunk-sync engine keeps
    // surfacing its state).
    let minted = match crate::token_cache::token_cache().get_or_mint_with_margin(
        &deps.trpc,
        &req.repository_id,
        // A promptless shell is trunk work, not a board's — repo-level branch.
        None,
        crate::token_refresh::REFRESH_LEAD,
    ) {
        Ok(minted) => minted,
        Err(err) => {
            return token_error_reason(err, &req.full_name).map(PreparedAgentShell::Disabled)
        }
    };
    let url = minted.url.clone();
    let repos_root = deps.settings.repos_root_path();
    let clone = ensure_clone(&repos_root, url.full_name(), &url)?;
    git_credentials::ensure(&clone, &url, minted.expires_at.as_deref())?;
    let _ = crate::clone_manager::auto_sync(&clone, &url);
    // Best-effort [`LOCAL_EXCLUDES`] coverage; `.exp-mcp.json` gets its hard
    // EXP-474 guard in [`wire_agent_mcp`], resolved from the actual cwd
    // (which may be an EXP-369 worktree).
    let _ = crate::git_worktree::ensure_local_excludes(&clone, LOCAL_EXCLUDES);

    // EXP-369: the agent runs in the pinned worktree when the caller gave
    // one — the MCP config file has to land in the SAME dir (claude reads it
    // relative to its cwd).
    let cwd = agent_shell_cwd(req, &clone);

    // The per-agent MCP wiring (the agent authenticates as the real user).
    let personal_key = key_handle
        .join()
        .map_err(|_| CodingError::Io("personal-key thread panicked".to_string()))??;
    let agent_mcp = wire_agent_mcp(
        agent,
        &cwd,
        deps.trpc.base_url(),
        &personal_key,
        None,
        // EXP-773: an agent shell is a TERMINAL tab by definition (EXP-325)
        // — the ONE remaining consumer of claude's cwd `.exp-mcp.json`.
        true,
    )?;

    // The spawn spec: no prompt, no hooks sidecar (hooks are per-session —
    // there is no session row to scope one to). EXP-389: same codex
    // directory pre-trust as a session (an EXP-369 worktree cwd resolves to
    // the clone anyway).
    // EXP-792: a shell on a profile trusts + runs inside that profile's dir.
    let profile_dir =
        crate::agent_profiles::run_config_dir(&deps.data_dir, Some(agent), options.account.as_deref());
    if agent == CodingAgent::Codex {
        crate::codex_trust::ensure_trusted(&clone, profile_dir.as_deref());
    }
    // EXP-414: claude keys trust by the spawn cwd itself.
    if agent == CodingAgent::Claude {
        crate::claude_trust::ensure_onboarded(&cwd, true, profile_dir.as_deref());
    }
    let system_append = shell_system_append(deps, req.team_id.as_deref());
    let prompt_file = write_shell_prompt(&deps.data_dir, &system_append)?;
    let args = shell_args(options, &agent_mcp, &system_append, &prompt_file);
    let tab_title = agent_shell_tab_title(agent, req, &cwd);
    let mut spawn = SpawnSpec::new(&deps.settings.resolved_path_for(agent))
        .args(args)
        .cwd(&cwd);
    // Agent shells are always interactive TUIs (never the ACP engine).
    spawn = apply_mcp_env(spawn, agent, &personal_key, None, true);
    spawn = apply_account_env(spawn, agent, &deps.data_dir, options.account.as_deref());
    spawn = apply_subagent_model_env(spawn, agent, options.subagent_model_or_model());
    spawn = apply_fable_model_env(spawn, agent);
    if agent == CodingAgent::Codex {
        // EXP-443: shells share the trunk cwd — a distinct originator keeps
        // their rollouts out of every session's strict pass.
        spawn = spawn.env(
            crate::argv::CODEX_ORIGINATOR_ENV,
            crate::argv::CODEX_SHELL_ORIGINATOR,
        );
    }
    // Same EXP-76 shared-cache posture as a session (keyed off the clone).
    spawn = spawn
        .env(
            "CARGO_TARGET_DIR",
            shared_cargo_target_dir(&clone).to_string_lossy().into_owned(),
        )
        .env("CARGO_INCREMENTAL", "0");
    // #EXP-1875: an agent shell is no session (no own XDG dirs), but it
    // never passes the IDE's AppImage identity on either.
    spawn = crate::session_env::apply(spawn, None);

    Ok(PreparedAgentShell::Ready(AgentShellLaunch {
        spawn,
        clone,
        repository_id: req.repository_id.clone(),
        tab_title,
        tab_title_prefix: agent.id().to_string(),
    }))
}

/// Where an agent shell runs: the caller's pinned worktree (EXP-369) or the
/// trunk clone root. The clone stays the ambient-auth / cargo-cache anchor
/// either way — only the cwd (and with it the MCP config file's home) moves.
fn agent_shell_cwd(req: &AgentShellRequest, clone: &Path) -> PathBuf {
    req.cwd_override
        .clone()
        .unwrap_or_else(|| clone.to_path_buf())
}

/// The agent-shell tab title: `claude · <repo>` on the trunk clone, and
/// `claude · <worktree dir>` for an EXP-369 pinned worktree (the repo name is
/// the same for every one of them — the worktree dir is what distinguishes
/// the tabs). Pure, so the cwd/title pairing is unit-testable without a
/// network round-trip.
fn agent_shell_tab_title(agent: CodingAgent, req: &AgentShellRequest, cwd: &Path) -> String {
    let label = req
        .cwd_override
        .as_ref()
        .and_then(|_| cwd.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            req.full_name
                .rsplit('/')
                .next()
                .unwrap_or(req.full_name.as_str())
                .to_string()
        });
    format!("{} · {label}", agent.id())
}

/// EXP-640: observer for the outcome of EVERY end this crate (and, via
/// [`end_session`], the host) reports. The desktop's crash-recovery registry
/// hangs off it: an entry is dropped only once the end actually RESOLVED —
/// an end rejected by the server's 426 min-version gate must leave the
/// entry for the reconcile to retry.
pub type SessionEndObserver = Arc<dyn Fn(&str, &Result<(), WorkError>) + Send + Sync>;

static SESSION_END_OBSERVER: OnceLock<SessionEndObserver> = OnceLock::new();

/// Install the process-wide [`SessionEndObserver`]. First caller wins; a
/// later call is a no-op (the host installs it once at bootstrap).
pub fn set_session_end_observer(observer: SessionEndObserver) {
    let _ = SESSION_END_OBSERVER.set(observer);
}

/// EXP-1292 — a CHAT session's agent process is gone:
/// `sessions.report{status: ended}`, with the outcome reported to the
/// [`SessionEndObserver`]. Every end this crate issues goes through here so
/// the host's registry sees each outcome exactly where it happens. A team
/// agent never ends — its host calls [`idle_session`] instead.
pub fn end_session(sink: &dyn RunSink, session_id: &str) -> Result<(), WorkError> {
    end_session_because(sink, session_id, None).map(drop)
}

/// One end report: the write, then the [`SessionEndObserver`]. #EXP-2058:
/// → whether the row reads ended now (the server keeps a root chat, an
/// agent and a lost run alive).
fn report_end(
    sink: &dyn RunSink,
    session_id: &str,
    report: &SessionReport,
) -> Result<ReportReply, WorkError> {
    let (result, reply) = match sink.report_reply(session_id, report) {
        Ok(reply) => (Ok(()), reply),
        Err(err) => (Err(err), ReportReply::default()),
    };
    if let Some(observer) = SESSION_END_OBSERVER.get() {
        observer(session_id, &result);
    }
    result.map(|()| reply)
}

/// #FEED-253: [`end_session`] saying WHY this device ended the run
/// (`endReason`), so the parent's report is the reason, never "Ended
/// without a summary.". Through the same [`SessionEndObserver`].
pub fn end_session_because(
    sink: &dyn RunSink,
    session_id: &str,
    reason: Option<runner_core::work::EndReason>,
) -> Result<ReportReply, WorkError> {
    report_end(sink, session_id, &SessionReport { end_reason: reason, ..end_report() })
}

/// NEW-17: the end of a run whose PROCESS went away without the agent
/// finishing (`lost`): `sessions.report {status: ended, lost}` — the server
/// keeps the session (idle; mid-turn = the `restarted` interruption its
/// device continues) instead of ending it as if a person had. Through the
/// same [`SessionEndObserver`] as [`end_session`].
pub fn end_session_lost(
    sink: &dyn RunSink,
    session_id: &str,
    lost: runner_core::work::LostReason,
    mid_turn: bool,
) -> Result<ReportReply, WorkError> {
    let report = SessionReport {
        status: Some(ReportStatus::Ended),
        lost: Some(lost),
        mid_turn: Some(mid_turn),
        ..SessionReport::default()
    };
    report_end(sink, session_id, &report)
}

/// Best-effort session end for teardown paths that bypass the engine's own
/// end (app quit with a live child, a spawn that failed after prepare).
/// Idempotent server-side; the outcome still reaches the
/// [`SessionEndObserver`].
pub fn end_session_best_effort(sink: &dyn RunSink, session_id: &str) {
    let _ = end_session(sink, session_id);
}

/// EXP-1292 — a team AGENT's process exited: `sessions.report{status:
/// idle}`. Agents never end; the next message or trigger firing wakes the
/// same row on this device.
///
/// #FEED-85: the idle report also clears `busy` — a session idled here (a
/// refused wake, a revive given up) is never left spinning on every client.
pub fn idle_session(sink: &dyn RunSink, session_id: &str) -> Result<(), WorkError> {
    sink.report(session_id, &idle_report())
}

/// [`idle_session`] stamped with the reporting device (EXP-1252): the
/// server drops an idle from a device the row no longer names, so a stale
/// local copy never idles a session that moved to the user's other device.
/// Every caller that knows its device id uses this one.
pub fn idle_session_on(sink: &dyn RunSink, session_id: &str, device_id: Option<&str>) -> Result<(), WorkError> {
    sink.report(session_id, &idle_report_on(device_id))
}

/// #FEED-85: [`idle_session`]'s write — idle and not busy.
pub fn idle_report() -> SessionReport {
    idle_report_on(None)
}

/// [`idle_report`] naming the reporting device ([`idle_session_on`]).
pub fn idle_report_on(device_id: Option<&str>) -> SessionReport {
    SessionReport {
        status: Some(ReportStatus::Idle),
        busy: Some(false),
        device_id: device_id.map(str::to_string),
        ..SessionReport::default()
    }
}

/// FEED-160: [`end_session`]'s write — ended, and deliberately so:
/// `midTurn: false` tells the server not to guess the process was lost
/// (NEW-17's guess runs only when the report carries no `midTurn`).
pub fn end_report() -> SessionReport {
    SessionReport {
        status: Some(ReportStatus::Ended),
        mid_turn: Some(false),
        ..SessionReport::default()
    }
}

#[cfg(test)]
mod tests;
