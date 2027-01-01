//! Spawn argv assembly for coding sessions — the ONE place the agent CLI
//! flags are composed (EXP-201/EXP-849: `claude` or `codex`). The model flag
//! is explicit for Claude (never the user's CLI default — §7.7, locked
//! 2026-07-03; codex allows blank = its own default), the seed prompt
//! rides argv positional-last (bytes typed into the PTY before the TUI
//! enters raw mode get swallowed, so the prompt must never ride stdin), and
//! the permission posture is per-agent:
//!
//! - **claude** — EXP-690: the classic `--dangerously-skip-permissions` on
//!   every run (EXP-1280: plan mode is Exponential's, never the CLI's
//!   `--permission-mode plan`). The doctor's
//!   [`crate::doctor::MIN_CLAUDE_VERSION`] gate guarantees every claude flag
//!   here.
//! - **codex** — EXP-690: always `--dangerously-bypass-approvals-and-sandbox`
//!   (the workspace-write Auto preset is gone). `--full-auto` is deprecated
//!   and never used. Every codex argv also disables the startup update prompt
//!   (EXP-389 — it parks an unattended session; the directory-trust screen is
//!   handled separately by [`crate::codex_trust`], because
//!   `-c projects.….trust_level` cannot express paths containing dots).

use crate::agent::CodingAgent;
use crate::mcp_json::MCP_JSON_FILE;
use crate::settings::Settings;

// EXP-1426 part 4c: the MCP wiring vocabulary (the per-agent posture, the
// launch's team servers, the codex renderings) is the agent runtime's.
pub use eagent::mcp::{
    bearer_env_reference, codex_mcp_entries, codex_mcp_servers_toml, env_reference,
    toml_basic_string, AgentMcp, CodexMcpEntry, McpServerWire, McpWireTransport, MCP_TOKEN_ENV,
};

/// EXP-637: the `sessions` row id (EXP-1292) the spawned agent's MCP calls must
/// identify themselves with (`X-Exp-Session-Id`). Claude gets it from
/// `.exp-mcp.json` and codex from a `-c mcp_servers.exponential.http_headers`
/// override. NOT a secret —
/// it only names the row the launcher just created for this run.
pub const MCP_SESSION_ID_ENV: &str = "EXP_MCP_SESSION_ID";

/// FEED-25: claude's per-call MCP wall-clock timeout, in milliseconds. The
/// CLI (2.1.263) defaults it to 1e8 ms — 27 hours, i.e. none — so a
/// `tools/call` whose response is lost inside its HTTP client never settles
/// and the whole turn wedges: every later steer message is enqueued and never
/// dequeued, and the run sits "running" for hours. With the variable set, a
/// lost response surfaces as an ordinary tool error the model recovers from.
/// Generous against everything `/api/mcp` does (a PR merge waits on GitHub,
/// GitHub-backed diffs take seconds); a user's own value in the host env
/// wins ([`crate::launcher`] only fills the gap).
pub const CLAUDE_MCP_TOOL_TIMEOUT_ENV: &str = "MCP_TOOL_TIMEOUT";
pub const CLAUDE_MCP_TOOL_TIMEOUT_MS: u64 = 120_000;
/// #EXP-2596: the same variable for a run with CODE MODE wired: its `exec`
/// legitimately runs for up to [`codemode::EXEC_MAX_TIMEOUT`] (30 min), and
/// the variable is the CLI's ONE timeout for every MCP call, so the 2-min
/// bound above cut every longer script at ~120 s, silently, mid-script. Its
/// longest exec plus a minute for the answer (= codex's
/// [`eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS`]); a lost response still
/// surfaces, later.
pub const CLAUDE_CODEMODE_MCP_TOOL_TIMEOUT_MS: u64 = eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS * 1000;

/// EXP-443: codex's per-spawn originator override — the value lands verbatim
/// in every rollout meta this spawn writes, giving the activity emitter a
/// discriminator against foreign codex processes sharing the cwd. NOT one of
/// the steer↔coding mirrored env pairs: steer never reads the env, it reads
/// the value back OUT of the rollout meta. The name is codex's own internal
/// override; if a codex build ignores it, discovery degrades to the pre-fix
/// cwd-only match (see `steer::codex_activity::find_live_rollout`).
pub const CODEX_ORIGINATOR_ENV: &str = "CODEX_INTERNAL_ORIGINATOR_OVERRIDE";

/// The originator stamped onto codex AGENT SHELLS (EXP-443): shells share the
/// trunk-clone cwd with action runs, so they must carry an originator that no
/// session emitter's strict pass can ever match.
pub const CODEX_SHELL_ORIGINATOR: &str = "exponential-shell";

/// The per-session codex originator: `exponential-<sid8>`, keyed by OUR
/// `sessions` row id (codex's own rollout ids don't exist until it
/// boots). 8 chars is plenty — the value only has to differ between
/// concurrent same-cwd spawns on one machine.
pub fn codex_session_originator(session_id: &str) -> String {
    let sid8: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    format!("exponential-{sid8}")
}

/// The MCP wiring of every CLAUDE coding argv: the launcher-written worktree
/// [`MCP_JSON_FILE`] (`.exp-mcp.json`) rides `--mcp-config` (resolved against
/// the spawn cwd = the worktree) and connects trusted, prompt-free.
///
/// The flags alone are NOT what suppresses claude's "New MCP server found in
/// this project" dialog — EXP-83 assumed they were, and the dialog kept
/// firing (EXP-98). Claude's interactive startup runs an unconditional
/// approval scan of the project-scope config (the literal `.mcp.json` in the
/// cwd) that ignores both `--mcp-config`/`--strict-mcp-config`; those
/// flags only gate which servers CONNECT. The actual fix is the file NAME:
/// `.exp-mcp.json` is invisible to that scan (see [`crate::mcp_json`]).
/// `--strict-mcp-config` still matters — it keeps any repo-carried MCP
/// config from connecting in an unattended session.
pub fn mcp_config_args() -> Vec<String> {
    vec![
        "--mcp-config".into(),
        MCP_JSON_FILE.into(),
        "--strict-mcp-config".into(),
    ]
}

/// The permission tail of every CLAUDE coding argv (EXP-690 posture): the
/// classic `--dangerously-skip-permissions` (≡ `--permission-mode
/// bypassPermissions`). EXP-1280: plan mode is Exponential's (the runbook's
/// `## Plan` + the server's `pr_open` gate), never `--permission-mode plan`.
pub fn permission_args() -> Vec<String> {
    vec!["--dangerously-skip-permissions".into()]
}

/// The Start-coding dialog's choices — ONE shape for both run modes (a
/// single-issue session and a multi-issue batch session differ only in their
/// settings DEFAULTS, not in the flags they can carry).
#[derive(Clone, Debug)]
pub struct LaunchOptions {
    /// Which agent CLI to spawn (EXP-201).
    pub agent: CodingAgent,
    /// Model choice within the agent's closed set. Every launch passes it
    /// explicitly; a blank is a caller bug the argv degrades to the agent's
    /// [`CodingAgent::default_model`].
    pub model: String,
    /// Effort/reasoning/thinking level; blank = omit the flag.
    pub effort: String,
    /// EXP-1280: start in Exponential's plan mode (the engine's flag + the
    /// row's `plan_mode`; the CLI never sees it). Any agent.
    pub plan_mode: bool,
    /// EXP-981: the model claude's SUBAGENTS run on
    /// (`CLAUDE_CODE_SUBAGENT_MODEL`, exported at every claude spawn —
    /// [`crate::launcher::apply_subagent_model_env`]). #EXP-1734: only the
    /// session row's explicit `subagent_model` sets it; blank = the run's own
    /// [`Self::model`] ([`Self::subagent_model_or_model`]), there is no
    /// device-level subagent default. Claude-only (blank on codex).
    pub subagent_model: String,
    /// EXP-792: the team MCP servers (`mcp_servers` row ids) this run
    /// connects to beside `exponential`. Empty = none. EXP-1292: a session's
    /// pick lives on its `sessions` row (set by `sessions.send`) and is
    /// resolved server-side FOR that row (`mcpServers.resolveForLaunch`, the
    /// member's own credentials), so the launcher never reads this; an agent
    /// shell carries none.
    pub mcp_server_ids: Vec<String>,
    /// EXP-792 (EXP-747 B7): the agent ACCOUNT PROFILE to run on — a
    /// device-local profile id under `{data_dir}/agents/<agent>/<id>/`
    /// (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`). EXP-1158: `None` (or the retired
    /// `system`) on a fresh launch = UNNAMED = the login last used on this
    /// device; `crate::agent_profiles::resolve_launch_account` resolves it to
    /// a profile — a launch never runs without one.
    pub account: Option<String>,
    /// EXP-1249: computer use for THIS run (the composer "+" menu's toggle,
    /// the session row's `computer_use`). #EXP-1899: the device's own switch
    /// (`Settings.computer_use`, published as `launch_defaults.computerUse`)
    /// is the gate; `Some(false)` = this run opted out, anything else
    /// follows the switch ([`Self::computer_use_on`]).
    pub computer_use: Option<bool>,
    /// #EXP-1514: where this session's computer use may happen, as the
    /// session says ([`crate::computer_place::resolve`]). Sessions carry no
    /// place of their own (the design's option B, not chosen), so it is
    /// `Auto` and the device's Work screen decides.
    pub computer_place: crate::computer_place::SessionPlace,
}

impl LaunchOptions {
    /// The settings-default options (the local Start-coding dialog's seed
    /// values). EXP-206: ONE set of defaults — a single-issue run and a
    /// multi-issue batch run seed identically; the per-run-mode settings
    /// pairs are gone.
    pub fn defaults(settings: &Settings) -> Self {
        Self::defaults_for(settings, settings.default_agent)
    }

    /// The settings-default options for an EXPLICIT agent pick (EXP-325 —
    /// the terminal dock's "+" menu launches whichever installed agent was
    /// clicked, with that agent's persisted model/effort/toggles and the
    /// usual capability masking).
    pub fn defaults_for(settings: &Settings, agent: CodingAgent) -> Self {
        Self {
            agent,
            model: settings.model_for(agent).to_string(),
            effort: settings.effort_for(agent).to_string(),
            // S-3: no plan-mode default (the toggle is gone).
            plan_mode: false,
            // #EXP-1734: blank = the run's own model.
            subagent_model: String::new(),
            mcp_server_ids: Vec::new(),
            // EXP-1158: unnamed — the launcher runs it on the agent's last
            // used login.
            account: None,
            computer_use: None,
            computer_place: Default::default(),
        }
    }

    /// The shared RELAY-start normalization (EXP-149/EXP-201) — one form for
    /// issue and batch starts alike (EXP-206): the remote client's
    /// Start-coding choices normalized against the AGENT's closed sets, over
    /// settings defaults for anything it didn't send.
    ///
    /// - Absent/unknown `agent` → **Claude** (an option-less legacy frame
    ///   must behave exactly as before EXP-201 — never the local default
    ///   agent, or an old phone's claude vocabulary could land on a codex
    ///   launch).
    /// - `effort: Some("")` is an explicit "CLI default" and beats a
    ///   non-blank settings effort; same for a blank codex model.
    /// - Plan mode defaults OFF when absent (F7 — an option-less start must never park
    ///   an unattended desktop at the plan-approval TUI); a remote client
    ///   sending `plan_mode: true` opted in knowingly.
    /// - EXP-1280: plan mode is every agent's.
    /// - EXP-849: `account` is the composer's account pick (a device-local
    ///   profile id), normalized by [`Self::with_account`]; absent/blank =
    ///   the last used one.
    pub fn remote(
        settings: &Settings,
        agent: Option<&str>,
        model: Option<&str>,
        effort: Option<&str>,
        plan_mode: Option<bool>,
        account: Option<&str>,
    ) -> Self {
        use crate::settings::normalize_choice;
        let agent = agent
            .and_then(CodingAgent::parse)
            .unwrap_or(CodingAgent::Claude);
        // Every model is explicit: absent, blank or unknown = this
        // machine's default for the agent.
        let model_fallback = settings.model_for(agent);
        let model = match model {
            // A retired claude alias (`sonnet`) reads as its successor.
            Some(model) if agent == CodingAgent::Claude => {
                crate::settings::normalize_claude_model(model, model_fallback)
            }
            Some(model) => normalize_choice(model, agent.model_values(), model_fallback),
            None => model_fallback.to_string(),
        };
        let effort = match effort {
            Some(effort) => normalize_choice(effort, agent.effort_values(), ""),
            None if agent == settings.default_agent => settings.effort_for(agent).to_string(),
            None => String::new(),
        };
        Self {
            agent,
            model,
            effort,
            plan_mode: plan_mode.unwrap_or(false),
            // #EXP-1734: blank = the run's own model.
            subagent_model: String::new(),
            mcp_server_ids: Vec::new(),
            account: None,
            computer_use: None,
            computer_place: Default::default(),
        }
        .with_account(account)
    }

    /// EXP-1249: layer the start frame's per-run `computerUse` on. `None` =
    /// the frame carried none (the device's own switch decides).
    pub fn with_computer_use(mut self, computer_use: Option<bool>) -> Self {
        self.computer_use = computer_use;
        self
    }

    /// #EXP-1899: whether THIS run gets the device's computer-use server:
    /// only while the device's switch is on AND the run did not opt out. A
    /// run's own `true` never turns it on against the switch.
    pub fn computer_use_on(&self, device_switch: bool) -> bool {
        device_switch && self.computer_use != Some(false)
    }

    /// EXP-792: the remote frame's MCP server picks. Deduplicated, blanks
    /// dropped, capped at 16 (the web server's own bound).
    pub fn with_mcp_servers(mut self, ids: Option<Vec<String>>) -> Self {
        let mut out: Vec<String> = Vec::new();
        for id in ids.unwrap_or_default() {
            let id = id.trim().to_string();
            if !id.is_empty() && !out.contains(&id) && out.len() < 16 {
                out.push(id);
            }
        }
        self.mcp_server_ids = out;
        self
    }

    /// #EXP-1734: the model claude's subagents run on: the explicit
    /// [`Self::subagent_model`] when set, else the run's own model.
    pub fn subagent_model_or_model(&self) -> &str {
        if self.subagent_model.trim().is_empty() {
            &self.model
        } else {
            &self.subagent_model
        }
    }

    /// EXP-792 (EXP-747 B7): the remote frame's account profile pick,
    /// trimmed; blank is unnamed (`None` = the last used login).
    pub fn with_account(mut self, account: Option<&str>) -> Self {
        self.account = account
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(str::to_string);
        self
    }
}

/// EXP-773: the argv of an EXP-325 agent SHELL — the terminal dock's "+"
/// menu launch. The one interactive TUI spawn left in this crate: coding
/// runs are the ACP engine, whose adapters compose their own argv.
///
/// - claude: `--model <m> [--effort <e>] <mcp_config_args>
///   <permission_args> --append-system-prompt-file <playbook file>`
/// - codex: `-c check_for_update_on_startup=false [-m <m>]
///   [-c model_reasoning_effort=<e>] <mcp -c overrides>
///   -c developer_instructions=<playbook> --dangerously-bypass-…`
///
/// No prompt, no session pin, no resume: a shell spawns fresh and waits for
/// the user to type.
/// The value claude's `--model` takes for a picked alias: claude passes its
/// model ALIASES through verbatim, so this is only the blank check.
/// `None` = nothing picked (the caller omits the flag, or — for claude's
/// explicit-always `--model` — falls back to
/// [`crate::settings::DEFAULT_CLAUDE_MODEL`]). EXP-981: the subagent-model
/// env goes through the SAME mapping, so the two can never drift.
pub fn claude_model_arg(model: &str) -> Option<String> {
    let trimmed = model.trim();
    (!trimmed.is_empty()).then(|| crate::agent::claude_cli_model(trimmed))
}

/// `system_append` = [`crate::skill::system_append`]'s text (EXP-1025: the
/// playbook plus the team prompt) — the caller composes it, since the team is
/// the launcher's to know. #FEED-308: claude reads it from `prompt_file`
/// (the caller wrote the same text there), never from argv: Windows' command
/// line ends at 32,767 characters.
pub fn shell_args(
    opts: &LaunchOptions,
    mcp: &AgentMcp,
    system_append: &str,
    prompt_file: &std::path::Path,
) -> Vec<String> {
    let trimmed_model = opts.model.trim();
    let trimmed_effort = opts.effort.trim();
    let mut args: Vec<String> = Vec::new();
    match opts.agent {
        CodingAgent::Claude => {
            args.push("--model".into());
            // Claude is explicit-always; a blank here is a caller bug —
            // degrade to the spec default rather than the user's CLI one.
            args.push(
                claude_model_arg(trimmed_model)
                    .unwrap_or_else(|| crate::settings::DEFAULT_CLAUDE_MODEL.to_string()),
            );
            if !trimmed_effort.is_empty() {
                args.push("--effort".into());
                args.push(trimmed_effort.to_string());
            }
            args.extend(mcp_config_args());
            args.extend(permission_args());
            // EXP-763: the run playbook (EXP-1025: + the team prompt),
            // appended to the system prompt.
            args.push("--append-system-prompt-file".into());
            args.push(prompt_file.display().to_string());
        }
        CodingAgent::Codex => {
            // EXP-389: codex's startup update prompt ("Update now / Skip …
            // Press enter to continue") blocks the shell exactly like the
            // trust screen. Session-scoped override, the user's own
            // config/interactive runs keep their update checks.
            args.push("-c".into());
            args.push("check_for_update_on_startup=false".into());
            // Explicit-always like claude: a blank is a caller bug.
            args.push("-m".into());
            args.push(if trimmed_model.is_empty() {
                crate::settings::DEFAULT_CODEX_MODEL.to_string()
            } else {
                trimmed_model.to_string()
            });
            if !trimmed_effort.is_empty() {
                args.push("-c".into());
                args.push(format!("model_reasoning_effort=\"{trimmed_effort}\""));
            }
            if let AgentMcp::CodexOverrides { url, session_id } = mcp {
                // Streamable-HTTP MCP via a -c override (codex has no
                // --mcp-config flag); the token rides MCP_TOKEN_ENV in the
                // spawn env — never argv, never disk. EXP-792: the WHOLE
                // `mcp_servers` table as ONE inline TOML value (url +
                // bearer_token_env_var + the EXP-637 session header, not a
                // secret). A shell connects to `exponential` alone: team
                // servers are a coding run's, never an interactive TUI's.
                // The rmcp toggle is defensive for older builds where HTTP
                // MCP was feature-gated (harmless on current ones).
                args.push("-c".into());
                args.push(format!(
                    "mcp_servers={}",
                    codex_mcp_servers_toml(url, session_id.as_deref(), &[])
                ));
                args.push("-c".into());
                args.push("experimental_use_rmcp_client=true".into());
            }
            // EXP-763: the run playbook as codex's own developer message
            // (additive to AGENTS.md; `developer_instructions` is a plain
            // config string, so it rides `-c` like the MCP block). A TOML
            // basic string on ONE line — the `-c key=value` parser must
            // never see a raw newline.
            // #FEED-308: codex takes it on argv only (no file form), so the
            // express layer stays out: a terminal draws no views, and with
            // it the line is past Windows' 32,767 characters.
            let (system_append, _) = crate::skill::split_express_layer(system_append);
            args.push("-c".into());
            args.push(format!(
                "developer_instructions={}",
                toml_basic_string(&system_append)
            ));
            // EXP-690: every codex run bypasses approvals and the sandbox.
            args.push("--dangerously-bypass-approvals-and-sandbox".into());
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skill::RUN_SKILL;

    /// EXP-763: the codex playbook override is one TOML basic string — what
    /// `-c developer_instructions=<value>` hands the TOML parser must decode
    /// back to the exact playbook, newlines and quotes included.
    #[test]
    fn toml_basic_string_round_trips_the_playbook() {
        let encoded = toml_basic_string(RUN_SKILL);
        assert!(encoded.starts_with('"') && encoded.ends_with('"'));
        assert!(!encoded[1..encoded.len() - 1].contains('\n'));
        let doc: toml::Value = format!("v = {encoded}").parse().unwrap();
        assert_eq!(doc["v"].as_str(), Some(RUN_SKILL));
    }

    #[test]
    fn toml_basic_string_escapes_quotes_backslashes_and_controls() {
        let encoded = toml_basic_string("say \"hi\"\\ tab\there\r\n\u{1}end");
        assert_eq!(encoded, r#""say \"hi\"\\ tab\there\r\n\u0001end""#);
        let doc: toml::Value = format!("v = {encoded}").parse().unwrap();
        assert_eq!(doc["v"].as_str(), Some("say \"hi\"\\ tab\there\r\n\u{1}end"));
    }

    fn claude_opts() -> LaunchOptions {
        LaunchOptions {
            agent: CodingAgent::Claude,
            model: "fable".to_string(),
            effort: "".to_string(),
            plan_mode: false,
            subagent_model: String::new(),
            mcp_server_ids: Vec::new(),
            account: None,
            computer_use: None,
            computer_place: Default::default(),
        }
    }

    /// #EXP-1899: the device's switch is the gate: a run follows it unless it
    /// opted out, and its own `true` never wins over a switch that is off.
    #[test]
    fn the_device_switch_gates_computer_use_and_a_run_only_opts_out() {
        let unset = claude_opts();
        assert!(unset.computer_use_on(true));
        assert!(!unset.computer_use_on(false));
        let on = claude_opts().with_computer_use(Some(true));
        assert!(on.computer_use_on(true));
        assert!(!on.computer_use_on(false), "switch off + session on = no computer use");
        let off = claude_opts().with_computer_use(Some(false));
        assert!(!off.computer_use_on(true));
        assert_eq!(claude_opts().with_computer_use(None).computer_use, None);
        assert_eq!(
            LaunchOptions::defaults(&crate::Settings::default()).computer_use,
            None,
            "a settings-default launch leaves it to the device"
        );
    }

    /// EXP-792: the two-server pick every renderer test uses — one OAuth
    /// http server (bearer via `${EXP_MCP_TOKEN_1}`) and one stdio server
    /// with a typed env value (`GITHUB_TOKEN` → `${GITHUB_TOKEN}`).
    fn two_servers() -> Vec<McpServerWire> {
        vec![
            McpServerWire {
                id: "srv-1".to_string(),
                name: "linear".to_string(),
                transport: McpWireTransport::Http {
                    url: "https://mcp.linear.app/mcp".to_string(),
                },
                headers: vec![
                    ("Authorization".to_string(), "Bearer ${EXP_MCP_TOKEN_1}".to_string()),
                    ("X-Api-Key".to_string(), "${EXP_MCP_ENV_1_X_API_KEY}".to_string()),
                    ("X-Client".to_string(), "exponential".to_string()),
                ],
                token_env: Some("EXP_MCP_TOKEN_1".to_string()),
                env: Vec::new(),
                // FEED-73: an actor is transcript-only metadata — the
                // rendered configs below must never carry it.
                actor: Some(api::mcp_servers::McpActor {
                    user_id: "u1".to_string(),
                    name: "Danny".to_string(),
                    shared: false,
                }),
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

    #[test]
    fn env_references_are_exact_or_bearer_prefixed() {
        assert_eq!(env_reference("${EXP_MCP_ENV_1_X_API_KEY}"), Some("EXP_MCP_ENV_1_X_API_KEY"));
        assert_eq!(env_reference("Bearer ${EXP_MCP_TOKEN_1}"), None);
        assert_eq!(env_reference("${}"), None);
        assert_eq!(env_reference("${a-b}"), None);
        assert_eq!(env_reference("literal"), None);
        assert_eq!(bearer_env_reference("Bearer ${EXP_MCP_TOKEN_1}"), Some("EXP_MCP_TOKEN_1"));
        assert_eq!(bearer_env_reference("Bearer expu_literal"), None);
        assert_eq!(bearer_env_reference("${EXP_MCP_TOKEN_1}"), None);
    }

    /// EXP-792: the codex table is one TOML inline table — parseable, with
    /// `exponential` first and each server's references turned into codex's
    /// env-NAMED fields (it expands no `${…}` of its own).
    #[test]
    fn codex_mcp_table_carries_every_server_as_env_named_fields() {
        let bare = codex_mcp_servers_toml("http://x/api/mcp", None, &[]);
        assert_eq!(
            bare,
            "{exponential={url=\"http://x/api/mcp\",bearer_token_env_var=\"EXP_MCP_TOKEN\"}}"
        );
        let with_session = codex_mcp_servers_toml("http://x/api/mcp", Some("sess-1"), &[]);
        assert_eq!(
            with_session,
            "{exponential={url=\"http://x/api/mcp\",bearer_token_env_var=\"EXP_MCP_TOKEN\",http_headers={X-Exp-Session-Id=\"sess-1\"}}}"
        );

        let full = codex_mcp_servers_toml("http://x/api/mcp", Some("sess-1"), &two_servers());
        // FEED-73: the actor never changes the rendered config.
        let actorless: Vec<McpServerWire> = two_servers()
            .into_iter()
            .map(|mut server| {
                server.actor = None;
                server
            })
            .collect();
        assert_eq!(full, codex_mcp_servers_toml("http://x/api/mcp", Some("sess-1"), &actorless));
        assert!(!full.contains("Danny") && !full.contains("actor"), "{full}");
        let doc: toml::Value = format!("mcp_servers={full}").parse().expect("valid TOML");
        let table = doc["mcp_servers"].as_table().unwrap();
        assert_eq!(table.len(), 3);
        // `exponential` first, then pick order — on the RENDERED text (the
        // parsed table sorts its keys).
        let position = |key: &str| full.find(&format!("{key}={{")).expect(key);
        assert!(position("exponential") < position("linear"));
        assert!(position("linear") < position("github"));
        let linear = &table["linear"];
        assert_eq!(linear["url"].as_str(), Some("https://mcp.linear.app/mcp"));
        assert_eq!(linear["bearer_token_env_var"].as_str(), Some("EXP_MCP_TOKEN_1"));
        assert_eq!(linear["env_http_headers"]["X-Api-Key"].as_str(), Some("EXP_MCP_ENV_1_X_API_KEY"));
        assert_eq!(linear["http_headers"]["X-Client"].as_str(), Some("exponential"));
        // The bearer header is the bearer FIELD, never a literal `${…}` copy.
        assert!(linear["http_headers"].get("Authorization").is_none());
        let github = &table["github"];
        assert_eq!(github["command"].as_str(), Some("npx"));
        assert_eq!(
            github["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect::<Vec<_>>(),
            vec!["-y", "@acme/github-mcp"]
        );
        assert_eq!(
            github["env_vars"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect::<Vec<_>>(),
            vec!["GITHUB_TOKEN"]
        );
        // No value ever lands in the table: only names and references.
        assert!(!full.contains("expu_"));
        assert!(!full.contains("${"), "codex gets env NAMES, never a `${{…}}` it cannot expand");
        assert!(!full.contains("tool_timeout_sec"), "only code mode's entry outlives codex's 60 s default");
    }

    /// #EXP-2596: codex's default `tool_timeout_sec` (60 s) would cut a
    /// code-mode exec long before its timeout_ms: the code-mode entry
    /// carries one past the longest exec, on both codex renderers.
    #[test]
    fn the_codex_code_mode_entry_outlives_its_longest_exec() {
        assert!(
            std::time::Duration::from_secs(eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS)
                >= codemode::EXEC_MAX_TIMEOUT + std::time::Duration::from_secs(30)
        );
        assert_eq!(eagent::engine::host_tools::CODEMODE_SERVER_NAME, codemode::SERVER_NAME);
        let mut resolved = crate::mcp_servers::ResolvedMcp::default();
        let grant = codemode::Grant { url: "http://127.0.0.1:1/mcp".into(), token: "t".into() };
        crate::mcp_servers::attach_codemode(&mut resolved, &grant);
        let full = codex_mcp_servers_toml("http://x/api/mcp", None, &resolved.servers);
        let doc: toml::Value = format!("mcp_servers={full}").parse().expect("valid TOML");
        let table = doc["mcp_servers"].as_table().unwrap();
        assert_eq!(
            table["codemode"]["tool_timeout_sec"].as_integer(),
            Some(eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS as i64)
        );
        assert!(table["exponential"].get("tool_timeout_sec").is_none());
        let json = eagent::engine::adapters::codex_wire::mcp_servers_table(&eagent::mcp::codex_mcp_entries(
            "http://x/api/mcp",
            None,
            &resolved.servers,
        ));
        assert_eq!(json["codemode"]["tool_timeout_sec"], serde_json::json!(eagent::mcp::CODEMODE_TOOL_TIMEOUT_SECS));
    }

    /// EXP-773: the agent SHELL argv — the one interactive TUI spawn left.
    /// No prompt positional, no session pin, no resume tail; the MCP wiring
    /// and the run playbook still ride it on every agent.
    #[test]
    fn shell_args_per_agent() {
        let prompt_file = std::path::Path::new("/data/shell-prompts/prompt-0123456789abcdef.md");
        let claude = shell_args(&claude_opts(), &AgentMcp::ClaudeFile, RUN_SKILL, prompt_file);
        assert_eq!(
            claude,
            vec![
                "--model".to_string(),
                // Fable is always 5.2 at the CLI.
                "claude-fable-5-2".to_string(),
                "--mcp-config".to_string(),
                ".exp-mcp.json".to_string(),
                "--strict-mcp-config".to_string(),
                "--dangerously-skip-permissions".to_string(),
                "--append-system-prompt-file".to_string(),
                "/data/shell-prompts/prompt-0123456789abcdef.md".to_string(),
            ]
        );

        let mut codex = claude_opts();
        codex.agent = CodingAgent::Codex;
        codex.model = "gpt-6-luna".to_string();
        codex.effort = "high".to_string();
        let args = shell_args(
            &codex,
            &AgentMcp::CodexOverrides {
                url: "http://x/api/mcp".to_string(),
                session_id: None,
            },
            RUN_SKILL,
            prompt_file,
        );
        assert_eq!(args[..2], ["-c", "check_for_update_on_startup=false"]);
        // EXP-792: ONE inline-table flag carries the whole `mcp_servers`
        // table — url + bearer_token_env_var, no dotted overrides left.
        let table = args
            .iter()
            .find(|arg| arg.starts_with("mcp_servers="))
            .expect("the codex shell carries the mcp_servers table");
        assert_eq!(
            table,
            "mcp_servers={exponential={url=\"http://x/api/mcp\",bearer_token_env_var=\"EXP_MCP_TOKEN\"}}"
        );
        assert!(!args.iter().any(|arg| arg.starts_with("mcp_servers.exponential")));
        assert!(args.contains(&"experimental_use_rmcp_client=true".to_string()));
        assert!(args.contains(&"model_reasoning_effort=\"high\"".to_string()));
        assert!(args.contains(&"--dangerously-bypass-approvals-and-sandbox".to_string()));
        assert!(!args.iter().any(|arg| arg.contains("expu_")));

        // #FEED-308: codex has no file form, so its argv carries the append
        // WITHOUT the express layer (a terminal draws no views).
        let layered = crate::skill::system_append(Some("Team rule."));
        let (head, express) = crate::skill::split_express_layer(&layered);
        assert!(express.is_some(), "the append ends in the express layer");
        let with_layer = shell_args(&codex, &AgentMcp::ClaudeFile, &layered, prompt_file);
        let instructions = with_layer
            .iter()
            .find_map(|arg| arg.strip_prefix("developer_instructions="))
            .expect("developer_instructions");
        let doc: toml::Value = format!("v = {instructions}").parse().unwrap();
        assert_eq!(doc["v"].as_str(), Some(head.as_ref()));
        // Claude's never rides argv at all.
        let claude_layered = shell_args(&claude_opts(), &AgentMcp::ClaudeFile, &layered, prompt_file);
        assert!(claude_layered.iter().all(|arg| arg.len() < 256), "{claude_layered:?}");

        // A shell never resumes and never pins a session file.
        for args in [&claude, &args] {
            assert!(!args.iter().any(|arg| arg == "--session"
                || arg == "--session-id"
                || arg == "--resume"
                || arg == "resume"));
        }
    }

    #[test]
    fn permission_args_always_bypass() {
        // EXP-690 + EXP-1280: every run bypasses permissions outright; plan
        // mode never reaches the CLI.
        assert_eq!(permission_args(), vec!["--dangerously-skip-permissions".to_string()]);
    }

    #[test]
    fn mcp_config_args_pass_the_worktree_file_explicitly_and_strictly() {
        // Explicit --mcp-config on the non-discoverable name (EXP-98 — the
        // dialog scan only sees `.mcp.json`) + strict mode (repo-carried MCP
        // config never connects).
        assert_eq!(
            mcp_config_args(),
            vec![
                "--mcp-config".to_string(),
                ".exp-mcp.json".to_string(),
                "--strict-mcp-config".to_string(),
            ]
        );
    }

    /// EXP-325: an explicit agent pick seeds THAT agent's persisted pair and
    /// masks capabilities — regardless of the default agent.
    #[test]
    fn defaults_for_follow_the_picked_agent() {
        let mut settings = Settings::default();
        settings.default_agent = CodingAgent::Claude;
        settings.codex_model = "gpt-5.6-terra".to_string();
        settings.codex_effort = "xhigh".to_string();

        let opts = LaunchOptions::defaults_for(&settings, CodingAgent::Codex);
        assert_eq!(opts.agent, CodingAgent::Codex);
        assert_eq!(opts.model, "gpt-5.6-terra");
        assert_eq!(opts.effort, "xhigh");
        assert!(!opts.plan_mode);

        // `defaults` stays the default-agent shorthand.
        let via_default = LaunchOptions::defaults(&settings);
        let via_for = LaunchOptions::defaults_for(&settings, settings.default_agent);
        assert_eq!(via_default.agent, via_for.agent);
        assert_eq!(via_default.model, via_for.model);
        assert_eq!(via_default.effort, via_for.effort);

        // S-3: no plan-mode default on any agent.
        assert!(!LaunchOptions::defaults_for(&settings, CodingAgent::Claude).plan_mode);

        // EXP-1158: a local launch names no account — the launcher runs it
        // on the agent's last used login.
        assert_eq!(LaunchOptions::defaults_for(&settings, CodingAgent::Claude).account, None);
        assert_eq!(LaunchOptions::defaults_for(&settings, CodingAgent::Codex).account, None);
    }

    #[test]
    fn defaults_map_model_effort_and_toggles() {
        let mut settings = Settings::default();
        settings.claude_model = "haiku".to_string();
        settings.claude_effort = "high".to_string();
        let opts = LaunchOptions::defaults(&settings);
        assert_eq!(opts.agent, CodingAgent::Claude);
        assert_eq!(opts.model, "haiku");
        assert_eq!(opts.effort, "high");
        assert!(!opts.plan_mode);

        // The stock defaults (EXP-206 — ONE set, no issue/batch split):
        // S-3 plan mode OFF (no default).
        let opts = LaunchOptions::defaults(&Settings::default());
        assert_eq!(opts.model, "opus");
        assert_eq!(opts.effort, "");
        assert!(!opts.plan_mode);
    }

    /// EXP-201: a non-claude default agent seeds ITS model/effort pair and
    /// masks the claude-only toggles even when their settings are on.
    #[test]
    fn defaults_follow_the_default_agent_and_mask_capabilities() {
        let mut settings = Settings::default();
        settings.default_agent = CodingAgent::Codex;
        settings.codex_model = "gpt-5.6-terra".to_string();
        settings.codex_effort = "xhigh".to_string();
        let opts = LaunchOptions::defaults(&settings);
        assert_eq!(opts.agent, CodingAgent::Codex);
        assert_eq!(opts.model, "gpt-5.6-terra");
        assert_eq!(opts.effort, "xhigh");
        assert!(!opts.plan_mode);

    }

    #[test]
    fn remote_all_absent_matches_pre_options_relay_behavior() {
        // The F7 baseline: settings model/effort, plan mode OFF —
        // exactly what an option-less relay start ran before EXP-149.
        let mut settings = Settings::default();
        settings.claude_model = "opus".to_string();
        settings.claude_effort = "high".to_string();
        let opts = LaunchOptions::remote(&settings, None, None, None, None, None);
        assert_eq!(opts.agent, CodingAgent::Claude);
        assert_eq!(opts.model, "opus");
        assert_eq!(opts.effort, "high");
        assert!(!opts.plan_mode);
        assert_eq!(opts.account, None);
        assert!(opts.mcp_server_ids.is_empty());
    }

    #[test]
    fn remote_applies_and_normalizes_sent_options() {
        let mut settings = Settings::default();
        settings.claude_effort = "high".to_string();

        let opts = LaunchOptions::remote(
            &settings,
            Some("Claude"),
            Some("Haiku"),
            Some("max"),
            Some(true),
            Some(" 0a1b2c3d "),
        );
        assert_eq!(opts.agent, CodingAgent::Claude);
        assert_eq!(opts.model, "haiku", "case-normalized");
        assert_eq!(opts.effort, "max");
        assert!(opts.plan_mode, "explicit remote opt-in");
        // EXP-849: the frame's account pick rides through, trimmed.
        assert_eq!(opts.account.as_deref(), Some("0a1b2c3d"));

        // Bogus model falls back to the settings model, never to a crash or
        // a raw pass-through to the CLI argv.
        let opts = LaunchOptions::remote(&settings, None, Some("gpt-6"), None, None, None);
        assert_eq!(opts.model, "opus");

        // Explicit blank effort = "CLI default" and beats the settings value.
        let opts = LaunchOptions::remote(&settings, None, None, Some(""), None, None);
        assert_eq!(opts.effort, "");
        // Bogus effort also degrades to blank (omit --effort).
        let opts = LaunchOptions::remote(&settings, None, None, Some("extreme"), None, None);
        assert_eq!(opts.effort, "");
    }

    /// EXP-201: a remote CODEX start normalizes against codex sets and can
    /// never carry the claude-only toggles; an unknown agent degrades to
    /// claude (legacy behavior, never the local default agent).
    #[test]
    fn remote_normalizes_per_agent_and_masks_capabilities() {
        let settings = Settings::default();

        let opts = LaunchOptions::remote(
            &settings,
            Some("codex"),
            Some("gpt-5.6-luna"),
            Some("max"),
            Some(true), // plan — EXP-1280: every agent's
            Some("system"),
        );
        assert_eq!(opts.agent, CodingAgent::Codex);
        assert_eq!(opts.model, "gpt-5.6-luna");
        assert_eq!(opts.effort, "max");
        assert!(opts.plan_mode);
        // A legacy `system` rides through (the launcher reads it as
        // unpinned); blank is unnamed.
        assert_eq!(opts.account.as_deref(), Some("system"));
        assert_eq!(LaunchOptions::remote(&settings, None, None, None, None, Some(" ")).account, None);

        // A claude model on a codex start is bogus → this machine's codex
        // model (every model is explicit).
        let opts = LaunchOptions::remote(
            &settings,
            Some("codex"),
            Some("fable"),
            None,
            None,
            None,
        );
        assert_eq!(opts.model, "gpt-6.3-astra");

        // F7: an option-less claude start must never park an unattended
        // desktop at the plan gate.
        let opts = LaunchOptions::remote(&settings, Some("claude"), None, None, None, None);
        assert!(!opts.plan_mode, "absent plan defaults OFF");

        // Unknown agent string → claude with claude normalization.
        let opts = LaunchOptions::remote(
            &settings,
            Some("cursor"),
            Some("haiku"),
            None,
            None,
            None,
        );
        assert_eq!(opts.agent, CodingAgent::Claude);
        assert_eq!(opts.model, "haiku");

        // A retired Sonnet (an older client's pick) and an older Opus id
        // start as Opus (= 5.6 at the CLI), never the settings model.
        let settings = Settings { claude_model: "haiku".to_string(), ..Settings::default() };
        for sent in ["sonnet", "claude-sonnet-4-5", "claude-opus-5-5"] {
            let opts = LaunchOptions::remote(&settings, Some("claude"), Some(sent), None, None, None);
            assert_eq!(opts.model, "opus", "{sent}");
        }
    }

    /// A non-default remote agent with NO model/effort sent uses ITS OWN
    /// model and a blank effort, never the default agent's persisted pair.
    #[test]
    fn remote_non_default_agent_falls_to_its_own_model_not_foreign_settings() {
        let mut settings = Settings::default();
        settings.claude_model = "opus".to_string();
        settings.claude_effort = "high".to_string();
        let opts = LaunchOptions::remote(&settings, Some("codex"), None, None, None, None);
        assert_eq!(opts.agent, CodingAgent::Codex);
        assert_eq!(opts.model, "gpt-6.3-astra", "claude's opus must not leak onto codex");
        assert_eq!(opts.effort, "");

        // And when codex IS the default agent, its persisted pair applies.
        settings.default_agent = CodingAgent::Codex;
        settings.codex_model = "gpt-6-luna".to_string();
        settings.codex_effort = "high".to_string();
        let opts = LaunchOptions::remote(&settings, Some("codex"), None, None, None, None);
        assert_eq!(opts.model, "gpt-6-luna");
        assert_eq!(opts.effort, "high");
    }

    /// EXP-443: the per-session codex originator is stable, filesystem-safe
    /// and distinct from the agent-shell one.
    #[test]
    fn codex_session_originator_takes_eight_alphanumerics() {
        assert_eq!(
            codex_session_originator("0d9f7f6e-8e1c-4b62-9a6e-2f1c9b3d4e5f"),
            "exponential-0d9f7f6e"
        );
        assert_eq!(codex_session_originator("ab"), "exponential-ab");
        assert_ne!(codex_session_originator("deadbeef"), CODEX_SHELL_ORIGINATOR);
    }
}
