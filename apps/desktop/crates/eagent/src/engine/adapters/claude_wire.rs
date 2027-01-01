//! EXP-746 — claude's private wire: the argv, the stream-json decoder and the
//! control-protocol envelopes. Owned by lane E2 (the argv is also spike
//! checkpoint #1; lane S1 landed the decoder + envelopes the spike needs).
//!
//! The argv is a flag-for-flag port of what the claude SDK spawns, in the
//! SAME order, so a diff against the vendored `sdk.mjs` stays readable.
//!
//! Decoder posture, from the upstream adapter and non-negotiable: every
//! struct is `#[serde(default)]`, every field optional, every enum has an
//! `Unknown` arm, nothing is `deny_unknown_fields`, and unmatched keys land
//! in a flattened `extra` map. The CLI ships new frame types and new fields
//! on every release; a strict decoder breaks the session on the next one.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::engine::transport::{spawn_lines, ChildLines, StderrPolicy};

/// Whether `-p` leads the argv.
///
/// SPIKE CHECKPOINT #1 (S1), MEASURED against claude 2.1.263 on 2026-09-06:
/// the vendored SDK never passes it, the CLI's own `--help` says
/// `--input-format`/`--output-format`/`--include-partial-messages`/
/// `--permission-prompt-tool`/`--replay-user-messages` "only work with
/// --print", and in fact BOTH spellings behave identically over pipes — each
/// ran two prompts on one stdin, 26 frames apiece, and both raised
/// `can_use_tool`. It stays `true` because that is the spelling the binary
/// documents, so a future release that starts enforcing the help text fails
/// loudly at spawn rather than silently withholding permission requests.
/// Flipping it is this one const plus the two argv vectors below.
pub const CLAUDE_PRINT_MODE: bool = true;

/// Where the MCP config comes from. #FEED-308: a launch's document is a
/// `File` (`command_line::write_launch_file`; it grows with the team's
/// servers, and argv has a limit), `Inline` only the constant of an aside.
/// Either way the `expu_` key stays off disk — spike checkpoint #2, and
/// MEASURED green, for a file as for the inline document: the CLI
/// expands `${EXP_MCP_TOKEN}` inside a header VALUE of a
/// `--mcp-config` document from the child's own environment (a throwaway
/// listener received the expanded bearer, and the custom
/// `X-Exp-Session-Id` header rode along on both variants).
#[derive(Clone, Copy, Debug)]
pub enum McpConfig<'a> {
    File(&'a Path),
    Inline(&'a str),
}

/// Everything that varies in a claude ACP spawn.
pub struct ClaudeArgs<'a> {
    pub print_mode: bool,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// The ARGV spelling, which is NOT the control-protocol spelling: the
    /// binary's choices are `acceptEdits|auto|bypassPermissions|manual|
    /// dontAsk|plan`, and `manual` is what the protocol calls `default`.
    /// Always pin one. With the flag absent the CLI takes the USER's settings
    /// default, which on a machine set to `auto` never raises a permission
    /// request at all (measured — that is what made the first spike run look
    /// like the stdio permission lane was dead).
    pub permission_mode: Option<&'a str>,
    pub allow_dangerous: bool,
    pub session_id: Option<&'a str>,
    pub resume: Option<&'a str>,
    pub fork_session: bool,
    pub mcp_config: Option<McpConfig<'a>>,
    pub strict_mcp_config: bool,
    /// The `--settings` file: the reaper selects escaped claude processes by
    /// that path appearing in the process command line (EXP-300), and its
    /// content is the pinned flag-settings layer
    /// (`coding::launcher::CLAUDE_FLAG_SETTINGS`, EXP-1124: auto mode off, so
    /// a user `defaultMode: auto` never walls a plan run behind the
    /// classifier).
    pub settings: Option<&'a Path>,
    /// `--setting-sources`: which settings files the CLI reads; `None` = its
    /// own choice (user, project and local).
    pub setting_sources: Option<&'a str>,
    pub add_dirs: &'a [std::path::PathBuf],
    /// #EXP-1658: the session's team skills folder, emitted as one more
    /// `--add-dir` right after [`Self::add_dirs`] (before
    /// `--disallowedTools`). SPIKE (claude 2.1.317): `--add-dir <dir>` loads
    /// `<dir>/.claude/skills/*` UNPREFIXED, where `--plugin-dir` would list
    /// them as `<plugin>:<name>`, so the plain directory won.
    pub skills_dir: Option<&'a Path>,
    pub disallowed_tools: &'a [&'a str],
    /// EXP-763: `--append-system-prompt-file <path>` — the run playbook
    /// (`coding::skill::RUN_SKILL`). Not an SDK flag: it is the one addition
    /// to the SDK's base array, and passing it turns the CLI's system-prompt
    /// snapshot off so a `--resume` gets the current text. #FEED-308: a
    /// FILE (measured on claude 2.1.308, print and interactive), never the
    /// text on argv: with the team prompt and the express layer it is past
    /// Windows' 32,767 characters of command line.
    pub append_system_prompt_file: Option<&'a Path>,
}

impl Default for ClaudeArgs<'_> {
    fn default() -> Self {
        ClaudeArgs {
            print_mode: CLAUDE_PRINT_MODE,
            model: None,
            effort: None,
            permission_mode: None,
            allow_dangerous: false,
            session_id: None,
            resume: None,
            fork_session: false,
            mcp_config: None,
            strict_mcp_config: false,
            settings: None,
            setting_sources: None,
            add_dirs: &[],
            skills_dir: None,
            disallowed_tools: &[],
            append_system_prompt_file: None,
        }
    }
}

/// The full argv after the program name.
///
/// Emission order mirrors `ProcessTransport.initialize` (`sdk.mjs:121`)
/// flag-for-flag so a diff against the vendored SDK stays readable. Two
/// spellings are deliberate and easy to get wrong:
/// - `--session-id`/`--resume` take the `=` form (the SDK's `VC` helper only
///   uses `--k=v` when the VALUE starts with `-`, but these three are pushed
///   pre-joined);
/// - `--disallowedTools` is camelCase, unlike every other flag.
///
/// `--replay-user-messages` is emitted as a BARE flag. The adapter routes it
/// through `extraArgs: {"replay-user-messages": ""}`, which emits a stray
/// empty positional argument after it; that empty string is an artefact of
/// the SDK's generic value pusher, not part of the contract.
///
/// `--forward-subagent-text` (EXP-784): without it a subagent's PROSE never
/// reaches stdout — only its tool calls do — so the subagent view showed a
/// Task card that ran tools and said nothing. With it the text arrives as
/// ordinary `assistant`/`stream_event` frames carrying `parent_tool_use_id`,
/// which is exactly the `subagentId` lane the adapter already scopes tool
/// calls by. Present on `MIN_CLAUDE_ACP_VERSION` (2.1.263); no extra gate.
pub fn claude_argv(args: &ClaudeArgs<'_>) -> Vec<String> {
    let mut argv: Vec<String> = Vec::new();
    let mut push = |value: &str| argv.push(value.to_string());

    if args.print_mode {
        push("-p");
    }
    push("--output-format");
    push("stream-json");
    push("--verbose");
    push("--input-format");
    push("stream-json");
    push("--include-partial-messages");
    // MANDATORY: without it the CLI never sends `can_use_tool` and the whole
    // permission/steering surface dies silently.
    push("--permission-prompt-tool");
    push("stdio");
    push("--replay-user-messages");
    push("--forward-subagent-text");

    if let Some(effort) = args.effort {
        push("--effort");
        push(effort);
    }
    if let Some(model) = args.model {
        push("--model");
        push(&crate::agent::claude_cli_model(model));
    }
    match args.mcp_config {
        Some(McpConfig::File(path)) => {
            push("--mcp-config");
            push(&path.display().to_string());
        }
        Some(McpConfig::Inline(json)) => {
            push("--mcp-config");
            push(json);
        }
        None => {}
    }
    if args.strict_mcp_config {
        push("--strict-mcp-config");
    }
    if let Some(mode) = args.permission_mode {
        push("--permission-mode");
        push(mode);
    }
    if args.allow_dangerous {
        push("--allow-dangerously-skip-permissions");
    }
    // claude refuses --session-id together with --resume; the caller picks one.
    if let Some(resume) = args.resume {
        push(&format!("--resume={resume}"));
    } else if let Some(session_id) = args.session_id {
        push(&format!("--session-id={session_id}"));
    }
    if args.fork_session {
        push("--fork-session");
    }
    if let Some(settings) = args.settings {
        push("--settings");
        push(&settings.display().to_string());
    }
    if let Some(sources) = args.setting_sources {
        push("--setting-sources");
        push(sources);
    }
    for dir in args.add_dirs {
        push("--add-dir");
        push(&dir.display().to_string());
    }
    if let Some(dir) = args.skills_dir {
        push("--add-dir");
        push(&dir.display().to_string());
    }
    if !args.disallowed_tools.is_empty() {
        push("--disallowedTools");
        push(&args.disallowed_tools.join(","));
    }
    if let Some(path) = args.append_system_prompt_file {
        push("--append-system-prompt-file");
        push(&path.display().to_string());
    }
    argv
}

// ---------------------------------------------------------------------------
// stdout frames
// ---------------------------------------------------------------------------

/// One line off claude's stdout.
///
/// `KeepAlive` is dropped silently and NEVER answered; `ControlCancelRequest`
/// aborts in-flight work for that `request_id` and is likewise not answered.
/// Everything unrecognized decodes as [`ClaudeOut::Unknown`] rather than
/// erroring — a new frame type in the next CLI release must not kill a live
/// session.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClaudeOut {
    System(SystemMsg),
    Assistant(AssistantMsg),
    User(UserMsg),
    StreamEvent(StreamEventMsg),
    Result(ResultMsg),
    ControlRequest(ControlRequestFrame),
    ControlResponse(ControlResponseFrame),
    ControlCancelRequest(ControlCancelFrame),
    /// EXP-784: the CLI's plan-window report, sent on every turn (status
    /// `allowed` at 7% utilization is the ordinary case) and when a window
    /// closes. The adapter publishes it as the wire's `rate_limit` slot.
    RateLimitEvent(RateLimitEventMsg),
    KeepAlive,
    #[serde(other)]
    Unknown,
}

impl ClaudeOut {
    /// Decode one stdout line. A malformed or unrecognized line is
    /// [`ClaudeOut::Unknown`]; the raw text stays with the caller for logging.
    pub fn parse(line: &str) -> ClaudeOut {
        serde_json::from_str(line).unwrap_or(ClaudeOut::Unknown)
    }

    /// A short, stable label for the frame — the left column of the spike's
    /// per-frame mapping table.
    pub fn label(&self) -> String {
        match self {
            ClaudeOut::System(msg) => format!("system/{}", msg.subtype),
            ClaudeOut::Assistant(_) => "assistant".to_string(),
            ClaudeOut::User(msg) => {
                if msg.is_replay {
                    "user (replay)".to_string()
                } else {
                    "user".to_string()
                }
            }
            ClaudeOut::StreamEvent(msg) => format!("stream_event/{}", msg.event_type()),
            ClaudeOut::Result(msg) => format!("result/{}", msg.subtype),
            ClaudeOut::ControlRequest(frame) => {
                format!("control_request/{}", frame.request.subtype())
            }
            ClaudeOut::ControlResponse(_) => "control_response".to_string(),
            ClaudeOut::ControlCancelRequest(_) => "control_cancel_request".to_string(),
            ClaudeOut::RateLimitEvent(msg) => {
                format!("rate_limit_event/{}", msg.rate_limit_info.status)
            }
            ClaudeOut::KeepAlive => "keep_alive".to_string(),
            ClaudeOut::Unknown => "unknown".to_string(),
        }
    }
}

/// `system` frames. The `subtype` stays a plain `String` on purpose: serde's
/// `#[serde(other)]` is unavailable for a string-valued fieldless enum, and
/// the subtype list grows every release. [`SystemSubtype::classify`] gives
/// the typed view where one is wanted.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SystemMsg {
    pub subtype: String,
    pub session_id: String,
    pub uuid: String,
    pub model: String,
    pub cwd: String,
    /// `msg_lifecycle_v1`, `interrupt_receipt_v1`, … — capability SNIFFING is
    /// how the upstream adapter version-gates. Never a version comparison.
    pub capabilities: Vec<String>,
    pub slash_commands: Vec<String>,
    pub tools: Vec<String>,
    /// camelCase on the wire (measured): `permissionMode`, not the
    /// snake_case its siblings use.
    #[serde(rename = "permissionMode", alias = "permission_mode")]
    pub permission_mode: Option<String>,
    pub effort: Option<String>,
    /// `system/task_started`: the subagent id that a later `can_use_tool`
    /// carries as `agent_id` — MEASURED end to end against the CLI, not
    /// inferred (EXP-753, `tests/fixtures/claude/subagent/`). The frame also
    /// carries the `tool_use_id` of the Task call that spawned it, which is
    /// what the adapter attributes nested rows to.
    pub task_id: Option<String>,
    pub parent_tool_use_id: Option<String>,
    pub compact_metadata: Option<CompactMetadata>,
    /// `system/status`: `compacting` | `requesting` | null.
    pub status: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The `system` subtypes the engine acts on. Everything else is `Other` and
/// is logged, never fatal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSubtype {
    Init,
    Status,
    CompactBoundary,
    SessionStateChanged,
    TaskStarted,
    TaskNotification,
    TaskUpdated,
    /// EXP-850 §3: one `Workflow` run's progress array (`workflow_progress`:
    /// `workflow_phase` + `workflow_agent` entries, latest per `type:index`).
    TaskProgress,
    /// EXP-850 §2: the FULL current background-task list (an empty `tasks`
    /// array = nothing running).
    BackgroundTasksChanged,
    /// EXP-850 §5: the running estimate of the turn's thinking tokens
    /// (`estimated_tokens` + `estimated_tokens_delta`) — half of the working
    /// caption's token count.
    ThinkingTokens,
    CommandsChanged,
    PermissionDenied,
    ModelRefusalFallback,
    Other,
}

impl SystemSubtype {
    pub fn classify(subtype: &str) -> SystemSubtype {
        match subtype {
            "init" => SystemSubtype::Init,
            "status" => SystemSubtype::Status,
            "compact_boundary" => SystemSubtype::CompactBoundary,
            "session_state_changed" => SystemSubtype::SessionStateChanged,
            "task_started" => SystemSubtype::TaskStarted,
            "task_notification" => SystemSubtype::TaskNotification,
            "task_updated" => SystemSubtype::TaskUpdated,
            "task_progress" => SystemSubtype::TaskProgress,
            "background_tasks_changed" => SystemSubtype::BackgroundTasksChanged,
            "thinking_tokens" => SystemSubtype::ThinkingTokens,
            "commands_changed" => SystemSubtype::CommandsChanged,
            "permission_denied" => SystemSubtype::PermissionDenied,
            "model_refusal_fallback" => SystemSubtype::ModelRefusalFallback,
            _ => SystemSubtype::Other,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CompactMetadata {
    /// `manual` | `auto`.
    pub trigger: String,
    pub pre_tokens: Option<u64>,
    pub post_tokens: Option<u64>,
    pub duration_ms: Option<u64>,
}

/// A `rate_limit_event` frame (EXP-784). Measured shape (2.1.263):
/// `{"type":"rate_limit_event","rate_limit_info":{"status":"allowed",
/// "resetsAt":1788703200,"rateLimitType":"five_hour","overageStatus":
/// "rejected","unifiedWindows":{...}},"uuid":..,"session_id":..}`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RateLimitEventMsg {
    pub rate_limit_info: RateLimitInfo,
    pub session_id: String,
    pub uuid: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The `rate_limit_info` object. Every field defaults and both spellings
/// decode (the CLI writes camelCase, hand-written fixtures and older builds
/// snake_case); unknown keys are kept in `extra`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RateLimitInfo {
    /// `allowed` | `allowed_warning` | `rejected` — the CLI's own word.
    pub status: String,
    /// Unix SECONDS on the wire (measured: `1788703200`); see
    /// [`resets_at_millis`] before it reaches the wire's unix-ms slot.
    #[serde(rename = "resetsAt", alias = "resets_at")]
    pub resets_at: Option<i64>,
    /// `five_hour` | `seven_day` | …
    #[serde(rename = "rateLimitType", alias = "rate_limit_type")]
    pub rate_limit_type: Option<String>,
    /// 0.0–1.0 of the window used, when the CLI reports one at this level.
    pub utilization: Option<f64>,
    #[serde(rename = "overageStatus", alias = "overage_status")]
    pub overage_status: Option<String>,
    #[serde(rename = "isUsingOverage", alias = "is_using_overage")]
    pub is_using_overage: Option<bool>,
    /// EXP-819: the per-window map (`five_hour`/`seven_day`/
    /// `seven_day_overage_included` → `{utilization, resetsAt}`), kept raw —
    /// `crate::usage::parse_claude_rate_limit_windows` owns the
    /// vocabulary; see [`RateLimitInfo::usage_windows`].
    #[serde(rename = "unifiedWindows", alias = "unified_windows")]
    pub unified_windows: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl RateLimitInfo {
    /// EXP-819: this frame's windows in the usage sheet's shape — what the
    /// adapter publishes into `crate::usage::live` so the machine's
    /// usage numbers move per turn. Empty when the frame carries none.
    pub fn usage_windows(&self) -> Vec<crate::usage::UsageWindow> {
        let limiting = self.rate_limit_type.as_deref().zip(self.utilization).map(
            |(kind, utilization)| crate::usage::ClaudeLimitingWindow {
                kind,
                utilization,
                resets_at_secs: self.resets_at,
            },
        );
        crate::usage::parse_claude_rate_limit_windows(
            self.unified_windows.as_ref(),
            limiting,
        )
    }

    /// Whether this report is a LIMIT rather than the all-clear: everything
    /// but the CLI's `allowed` (and an empty status) counts, so the slot
    /// clears on the ordinary per-turn `allowed` report and shows for
    /// `allowed_warning`, `rejected` and whatever a later CLI adds.
    pub fn is_limited(&self) -> bool {
        !matches!(self.status.trim(), "" | "allowed" | "ok")
    }

    /// FEED-34: the contract window (`codingSessionBlocked.windows`) this
    /// frame's top-level `resetsAt` belongs to — `rateLimitType` names it
    /// (measured: `five_hour`, `seven_day`; a model-scoped weekly reads
    /// `seven_day_<model>`). The row's `blocked.window` used to be a
    /// hardcoded `session` beside a weekly reset. `None` when the frame
    /// names no type.
    pub fn window(&self) -> Option<&'static str> {
        claude_window(self.rate_limit_type.as_deref()?)
    }
}

/// [`RateLimitInfo::window`] for one `rateLimitType` (and the synthetic
/// notice's wording, see [`window_from_notice`]).
pub fn claude_window(kind: &str) -> Option<&'static str> {
    let kind = kind.trim();
    if kind.is_empty() {
        return None;
    }
    Some(match kind {
        "five_hour" => crate::wire::activity::BLOCKED_WINDOW_SESSION,
        "seven_day" => crate::wire::activity::BLOCKED_WINDOW_WEEKLY,
        // `seven_day_opus`, `seven_day_sonnet`, … — a per-model bucket.
        _ => crate::wire::activity::BLOCKED_WINDOW_MODEL,
    })
}

/// The window a synthetic notice names in prose (`You've hit your session
/// limit · resets 12:10pm`, `…your weekly limit…`), for a CLI that sent the
/// notice without a typed `rate_limit_event` first. `None` when the text
/// names nothing this side knows.
pub fn window_from_notice(text: &str) -> Option<&'static str> {
    let text = text.to_ascii_lowercase();
    if text.contains("session limit") {
        Some(crate::wire::activity::BLOCKED_WINDOW_SESSION)
    } else if text.contains("weekly limit") {
        Some(crate::wire::activity::BLOCKED_WINDOW_WEEKLY)
    } else {
        None
    }
}

/// The model id claude stamps on an assistant frame IT wrote rather than
/// the API: the rate-limit wall (EXP-784), the logged-out / expired-OAuth
/// notice, a transient API failure (`API Error: …`), and client-side filler
/// (`No response requested.`). Measured: `model:"<synthetic>"`,
/// `stop_reason:"stop_sequence"`, zero usage. The model alone says nothing
/// about WHICH — [`classify_assistant_notice`] reads the frame's `error`.
pub const SYNTHETIC_MODEL: &str = "<synthetic>";

/// EXP-784: the text of claude's usage wall (`You've hit your session limit
/// · resets 12:10pm (Europe/Berlin)`, measured) — trusted on ANY frame, for
/// a CLI that stops stamping `<synthetic>` or `error`.
pub const RATE_LIMIT_PREFIX: &str = "You've hit your";

/// Older CLIs without `error`: trusted on a synthetic frame only.
pub const RATE_LIMIT_LEGACY_PREFIXES: [&str; 2] =
    ["You've reached your", "You're out of usage credits"];

/// The text a transient API failure opens with (`API Error: No response
/// from API …`, `API Error: 400 …`), for a frame without `error`.
pub const API_ERROR_PREFIX: &str = "API Error";

/// The client-side filler claude writes for a turn with nothing to answer
/// (measured). The ONLY synthetic text that is dropped: an unknown notice
/// stays a narration, so a future CLI message is never silently swallowed.
pub const FILLER_TEXT: &str = "No response requested.";

/// The frame-level `error` claude stamps on EVERY real usage wall (session,
/// model and credit limits, measured on CLI 2.1.282).
pub const ERROR_RATE_LIMIT: &str = "rate_limit";

/// The frame-level `error` of an expired / revoked login.
pub const ERROR_AUTHENTICATION_FAILED: &str = "authentication_failed";

/// EXP-784: the status published for a synthetic limit notice when no
/// `rate_limit_event` named one.
pub const RATE_LIMIT_FALLBACK_STATUS: &str = "limited";

/// What an assistant frame IS, beyond prose: claude writes its own walls,
/// login notices, API failures and filler as `<synthetic>` assistant frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantNotice<'a> {
    /// A real assistant message.
    None,
    /// The usage wall: the rate-limit SLOT (walls the run).
    RateLimit,
    /// The logged-out / expired-login notice: stays a narration so the
    /// turn's auth error has its text in the transcript.
    Auth,
    /// A transient failure (outage, timeout, 400): an inline ROW, never a
    /// wall. `error_type` = the frame's `error`.
    ApiError { error_type: Option<&'a str> },
    /// Client-side filler (`No response requested.`): dropped.
    Filler,
}

/// Classifies an assistant frame by its top-level `error` FIRST (the CLI's
/// own word), its `<synthetic>` model and API-error flag second, its text
/// last. Every synthetic frame used to be a rate-limit wall, so each API
/// outage walled the run and rotated its account.
pub fn classify_assistant_notice<'a>(
    model: Option<&str>,
    error: Option<&'a str>,
    is_api_error: bool,
    text: &str,
) -> AssistantNotice<'a> {
    let text = text.trim_start();
    let error = error.map(str::trim).filter(|error| !error.is_empty());
    if error == Some(ERROR_RATE_LIMIT) || text.starts_with(RATE_LIMIT_PREFIX) {
        return AssistantNotice::RateLimit;
    }
    if model != Some(SYNTHETIC_MODEL) && error.is_none() && !is_api_error {
        return AssistantNotice::None;
    }
    if error == Some(ERROR_AUTHENTICATION_FAILED) || is_login_required_result(text) {
        return AssistantNotice::Auth;
    }
    if error.is_none()
        && model == Some(SYNTHETIC_MODEL)
        && RATE_LIMIT_LEGACY_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
    {
        return AssistantNotice::RateLimit;
    }
    if error.is_some() || is_api_error || text.starts_with(API_ERROR_PREFIX) {
        return AssistantNotice::ApiError { error_type: error };
    }
    // Only the KNOWN filler (or a frame with no text at all) is dropped; any
    // other synthetic text is a notice this side has not met: ordinary prose.
    if text.is_empty() || text.trim_end() == FILLER_TEXT {
        return AssistantNotice::Filler;
    }
    AssistantNotice::None
}

/// Whether a turn's `result` repeats a usage wall: the primary prefix
/// always; the legacy ones only on an error result (a success result is
/// the model's own prose).
pub fn is_rate_limit_result(result: &ResultMsg) -> bool {
    let text = result.result.trim_start();
    text.starts_with(RATE_LIMIT_PREFIX)
        || (result.is_error
            && RATE_LIMIT_LEGACY_PREFIXES.iter().any(|prefix| text.starts_with(prefix)))
}

/// EXP-831: whether an assistant frame's content blocks are the API
/// answering — a non-empty text block OR a tool call. The rate-limit
/// notice clears on either; it used to clear on text alone, so a run that
/// came back from the wall with tool calls only wore the banner until it
/// next narrated. Thinking-only frames do not count: the CLI never emits
/// one without a text/tool block behind it, and the answer is what clears.
pub fn is_real_assistant_activity(blocks: &[Value]) -> bool {
    blocks.iter().any(|block| match block.get("type").and_then(Value::as_str) {
        Some("text") => block
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty()),
        Some("tool_use") => true,
        _ => false,
    })
}

/// `resetsAt` as unix MILLISECONDS for the wire: the CLI reports seconds
/// (a value this side of 100 000 000 000 is 5138 AD in seconds and 1973 in
/// ms, so the split is unambiguous); a millisecond value passes through.
pub fn resets_at_millis(resets_at: Option<i64>) -> Option<i64> {
    let at = resets_at.filter(|at| *at > 0)?;
    Some(if at < 100_000_000_000 { at.saturating_mul(1000) } else { at })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AssistantMsg {
    /// The raw Anthropic `BetaMessage`; E2 walks its content blocks.
    pub message: Value,
    pub parent_tool_use_id: Option<String>,
    pub subagent_type: Option<String>,
    pub session_id: String,
    pub uuid: String,
    /// The CLI's word for a synthetic failure frame: `rate_limit` (every
    /// usage wall), `server_error`, `invalid_request`, `model_not_found`,
    /// `authentication_failed`, `billing_error`, `unknown`.
    pub error: Option<String>,
    /// snake_case on the wire, camelCase in the on-disk transcript
    /// `replay_history` feeds through the same path.
    #[serde(rename = "is_api_error_message", alias = "isApiErrorMessage")]
    pub is_api_error_message: bool,
    /// The fine-grained failure (`no_response`, …); same two spellings.
    #[serde(rename = "api_error", alias = "apiError")]
    pub api_error: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UserMsg {
    pub message: Value,
    pub parent_tool_use_id: Option<String>,
    /// Message-level and carrying NO `tool_use_id`: honour it only when the
    /// message holds exactly one `tool_result` block.
    pub tool_use_result: Value,
    /// camelCase on the wire (measured), unlike its snake_case siblings; the
    /// alias keeps a hand-written fixture in either spelling decoding.
    #[serde(rename = "isReplay", alias = "is_replay")]
    pub is_replay: bool,
    #[serde(rename = "isSynthetic", alias = "is_synthetic")]
    pub is_synthetic: bool,
    /// The CLI's own marker for a transcript entry that is MACHINERY, not a
    /// turn: a system reminder, a hook injection, a tool-notification echo.
    #[serde(rename = "isMeta", alias = "is_meta")]
    pub is_meta: bool,
    /// The summary entry a compaction writes back into the fresh context.
    #[serde(rename = "isCompactSummary", alias = "is_compact_summary")]
    pub is_compact_summary: bool,
    pub session_id: String,
    pub uuid: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StreamEventMsg {
    /// A raw `BetaRawMessageStreamEvent` (`message_start`, `content_block_*`,
    /// `message_delta`, `message_stop`).
    pub event: Value,
    pub parent_tool_use_id: Option<String>,
    pub session_id: String,
    pub uuid: String,
    pub ttft_ms: Option<u64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl StreamEventMsg {
    pub fn event_type(&self) -> &str {
        self.event.get("type").and_then(Value::as_str).unwrap_or("?")
    }

    /// The delta kind of a `content_block_delta` (`text_delta`,
    /// `thinking_delta`, `input_json_delta`), if this is one.
    pub fn delta_type(&self) -> Option<&str> {
        self.event.get("delta")?.get("type")?.as_str()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ResultMsg {
    /// `success` | `error_during_execution` | `error_max_turns` |
    /// `error_max_budget_usd` | `error_max_structured_output_retries`.
    pub subtype: String,
    pub is_error: bool,
    pub duration_ms: u64,
    pub duration_api_ms: u64,
    pub num_turns: u32,
    pub result: String,
    /// Checked BEFORE the subtype switch: `refusal` is its own stop reason.
    pub stop_reason: Option<String>,
    pub total_cost_usd: Option<f64>,
    pub usage: Value,
    /// camelCase on the wire, unlike its siblings — the authoritative
    /// `contextWindow` per model lives in here.
    #[serde(rename = "modelUsage")]
    pub model_usage: Value,
    pub permission_denials: Vec<Value>,
    pub errors: Vec<String>,
    pub session_id: String,
    pub uuid: String,
    /// How many turns the CLI still holds behind this one. The ONLY signal
    /// that tells a folded-in steer (a mid-turn user message the CLI answered
    /// inside the running turn: one `result`, `queued_turn_count` 0) apart
    /// from a queued one (its own `result` later, counted here). `None` on a
    /// CLI that does not report it — then nothing is folded and every turn
    /// waits for a `result` of its own. The doctor's ACP floor
    /// (`MIN_CLAUDE_ACP_VERSION`, 2.1.263) does report it, so that arm is
    /// defensive.
    pub queued_turn_count: Option<u64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ControlRequestFrame {
    pub request_id: String,
    pub request: ControlReq,
}

/// A control request FROM the CLI. `Unknown` is load-bearing: an unrecognized
/// `request_user_dialog` kind must be answered with SILENCE, never with a
/// synthesized cancel, so the engine has to be able to see it without
/// crashing on it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ControlReq {
    pub subtype: String,
    pub tool_name: String,
    pub input: Value,
    pub tool_use_id: Option<String>,
    /// Subagent attribution: equals the `task_id` of an earlier
    /// `system/task_started` frame (EXP-753, measured). The adapter resolves
    /// it back to that task's spawning tool call, so a permission raised
    /// INSIDE a subagent carries the same `subagentId` its nested chunks and
    /// tool calls do.
    pub agent_id: Option<String>,
    pub permission_suggestions: Value,
    /// `rule` | `mode` | `safetyCheck` | `classifier` | … — `safetyCheck` is
    /// the one that reaches the client even under `bypassPermissions`.
    pub decision_reason_type: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub blocked_path: Option<String>,
    /// `hook_callback` only.
    pub callback_id: Option<String>,
    /// `request_user_dialog` only.
    pub dialog_kind: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ControlReq {
    pub fn subtype(&self) -> &str {
        &self.subtype
    }

    /// `can_use_tool` for `AskUserQuestion` becomes an ACP elicitation form,
    /// not a permission request.
    pub fn is_ask_user_question(&self) -> bool {
        self.subtype == "can_use_tool" && self.tool_name == "AskUserQuestion"
    }

    pub fn is_exit_plan_mode(&self) -> bool {
        self.subtype == "can_use_tool" && self.tool_name == "ExitPlanMode"
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ControlResponseFrame {
    pub response: ControlResp,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ControlResp {
    /// `success` | `error`.
    pub subtype: String,
    pub request_id: String,
    pub response: Value,
    pub error: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ControlResp {
    pub fn is_success(&self) -> bool {
        self.subtype == "success"
    }

    /// EXP-758: a response the ADAPTER synthesizes for a request the CLI will
    /// never answer (its stdout ended with the request still in flight).
    /// Shaped like the real error frame so the one caller path applies.
    pub fn failed(request_id: &str, reason: &str) -> ControlResp {
        ControlResp {
            subtype: "error".to_string(),
            request_id: request_id.to_string(),
            response: Value::Null,
            error: Some(reason.to_string()),
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ControlCancelFrame {
    pub request_id: String,
}

// ---------------------------------------------------------------------------
// stdin envelopes
// ---------------------------------------------------------------------------

/// A fresh `request_id`. The SDK mints `Math.random().toString(36).slice(2,15)`
/// — an opaque 12-ish character token; only uniqueness within the process
/// matters, so a uuid's hex head is the same thing without a rand dep.
pub fn new_request_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

/// `{"type":"control_request","request_id":…,"request":{…}}`.
pub fn control_request(request_id: &str, request: Value) -> Value {
    json!({ "type": "control_request", "request_id": request_id, "request": request })
}

/// `{"type":"control_cancel_request","request_id":…}` — abandons an
/// outstanding request; the CLI sends no reply.
pub fn control_cancel_request(request_id: &str) -> Value {
    json!({ "type": "control_cancel_request", "request_id": request_id })
}

/// The answer to a CLI-initiated `control_request`.
pub fn control_response_success(request_id: &str, response: Value) -> Value {
    json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": response },
    })
}

pub fn control_response_error(request_id: &str, error: &str) -> Value {
    json!({
        "type": "control_response",
        "response": { "subtype": "error", "request_id": request_id, "error": error },
    })
}

/// The `initialize` request payload. `hooks` is the `{event: [matcher…]}` map
/// the engine registers (PostToolUse for real Edit/Write diffs, PostModelSwitch
/// for the effort re-clamp, TaskCreated/TaskCompleted for plan entries); an
/// empty map is legal and is what the spike sends.
pub fn initialize(hooks: Value) -> Value {
    json!({ "subtype": "initialize", "hooks": hooks })
}

/// `default | acceptEdits | plan | auto | bypassPermissions` — the CONTROL
/// spelling, which is not the argv spelling (`default` is `manual` there).
pub fn set_permission_mode(mode: &str) -> Value {
    json!({ "subtype": "set_permission_mode", "mode": mode })
}

/// #FEED-337: reconnect one MCP server the CLI reports `failed` (a
/// startup `CONNECT_TIMEOUT` leaves it disconnected for the whole run).
pub fn mcp_reconnect(server: &str) -> Value {
    json!({ "subtype": "mcp_reconnect", "serverName": server })
}

/// #FEED-337: the MCP servers an `init` frame's `mcp_servers` lists as
/// `failed` (`[{name, status}]`), in its order.
pub fn failed_mcp_servers(mcp_servers: Option<&Value>) -> Vec<String> {
    mcp_servers
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|server| server.get("status").and_then(Value::as_str) == Some("failed"))
        .filter_map(|server| server.get("name").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// `None` resets the model to the account default.
pub fn set_model(model: Option<&str>) -> Value {
    json!({ "subtype": "set_model", "model": model })
}

/// The mid-session settings layer: `{"effortLevel":…}` for the effort chip,
/// `{"agent":…}` for the agent chip. `--effort` is a spawn-time flag only.
pub fn apply_flag_settings(settings: Value) -> Value {
    json!({ "subtype": "apply_flag_settings", "settings": settings })
}

/// Never sent once the query stream has closed.
pub fn interrupt(cancel_queued: bool) -> Value {
    // Always explicit: `false` (the stall watchdog's interrupt, EXP-784) is
    // a decision, not the absence of one.
    json!({ "subtype": "interrupt", "cancel_queued": cancel_queued })
}

/// Only for the `/usage` command. Its sibling `get_context_usage` is NEVER
/// sent: it stalls ~15 s before the first turn and serializes ahead of an
/// awaited `set_model`.
pub fn get_usage() -> Value {
    json!({ "subtype": "get_usage" })
}

/// A user turn. `origin:{kind:"human"}` is load-bearing — the CLI's `isHuman`
/// trust gates fail CLOSED without it.
pub fn user_message(text: &str, session_id: Option<&str>) -> Value {
    json!({
        "type": "user",
        "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
        "session_id": session_id,
        "parent_tool_use_id": Value::Null,
        "origin": { "kind": "human" },
    })
}

/// Answer a `can_use_tool`: run the tool as proposed.
pub fn permission_allow(tool_use_id: &str, updated_input: Value) -> Value {
    json!({
        "behavior": "allow",
        "updatedInput": updated_input,
        "toolUseID": tool_use_id,
        "decisionClassification": "user_temporary",
    })
}

/// Answer a `can_use_tool`: refuse. `interrupt` stops the turn as well — the
/// plan-mode "clear context" option and "keep planning" both need it.
pub fn permission_deny(tool_use_id: &str, message: &str, interrupt: bool) -> Value {
    json!({
        "behavior": "deny",
        "message": message,
        "interrupt": interrupt,
        "toolUseID": tool_use_id,
        "decisionClassification": "user_reject",
    })
}

// ---------------------------------------------------------------------------
// A minimal synchronous driver (the spike's harness)
// ---------------------------------------------------------------------------

/// One claude child driven synchronously: write a line, read frames until the
/// turn's `result`. The real adapter (E2) drives the same transport from the
/// ACP connection actor instead; this exists so the spike can exercise the
/// wire without the engine core.
pub struct ClaudeProcess {
    child: ChildLines,
}

/// What ended a [`ClaudeProcess::pump_turn`] loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    /// A `result` frame arrived — the turn completed.
    Result,
    /// The child closed stdout (or exited) first.
    Eof,
    /// The deadline passed with the turn still open.
    Timeout,
}

impl ClaudeProcess {
    pub fn spawn(spec: &crate::spawn::SpawnSpec) -> std::io::Result<ClaudeProcess> {
        Ok(ClaudeProcess { child: spawn_lines(spec, StderrPolicy::Log)? })
    }

    pub fn pid(&self) -> u32 {
        self.child.pid
    }

    pub fn send(&self, value: &Value) -> std::io::Result<()> {
        self.child.writer.write_line(&value.to_string())
    }

    pub fn send_user(&self, text: &str, session_id: Option<&str>) -> std::io::Result<()> {
        self.send(&user_message(text, session_id))
    }

    /// Read frames until the turn's `result`, the child's EOF or `deadline`.
    ///
    /// `on_frame` sees every frame (raw line included, so the spike can dump
    /// captures) and returns the lines to write back — that is how a
    /// `can_use_tool` gets answered without a second thread. Returning frames
    /// from the callback keeps the single-writer discipline the real adapter
    /// also relies on.
    pub fn pump_turn<F>(&self, deadline: Instant, mut on_frame: F) -> TurnEnd
    where
        F: FnMut(&ClaudeOut, &str) -> Vec<Value>,
    {
        loop {
            let now = Instant::now();
            if now >= deadline {
                return TurnEnd::Timeout;
            }
            let line = match self.child.lines.recv_timeout(deadline - now) {
                Ok(line) => line,
                Err(flume::RecvTimeoutError::Timeout) => return TurnEnd::Timeout,
                Err(flume::RecvTimeoutError::Disconnected) => return TurnEnd::Eof,
            };
            let frame = ClaudeOut::parse(&line);
            let is_result = matches!(frame, ClaudeOut::Result(_));
            for reply in on_frame(&frame, &line) {
                if let Err(err) = self.send(&reply) {
                    log::warn!("engine: claude stdin write failed: {err}");
                    return TurnEnd::Eof;
                }
            }
            if is_result {
                return TurnEnd::Result;
            }
        }
    }

    /// Await one control response for `request_id`, forwarding every other
    /// frame to `on_frame`.
    pub fn await_control_response<F>(
        &self,
        request_id: &str,
        deadline: Instant,
        mut on_frame: F,
    ) -> Option<ControlResp>
    where
        F: FnMut(&ClaudeOut, &str),
    {
        loop {
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let line = self.child.lines.recv_timeout(deadline - now).ok()?;
            let frame = ClaudeOut::parse(&line);
            if let ClaudeOut::ControlResponse(response) = &frame {
                if response.response.request_id == request_id {
                    return Some(response.response.clone());
                }
            }
            on_frame(&frame, &line);
        }
    }

    /// Exit status, once the child is gone.
    pub fn wait_exit(&self, timeout: Duration) -> Option<crate::spawn::ChildExit> {
        self.child.exit.recv_timeout(timeout).ok()
    }
}

/// Env every claude ACP child carries beyond `PreparedLaunch.spawn.env`.
///
/// `CLAUDE_CODE_ENTRYPOINT` is deliberately absent: the SDK sets it to
/// `sdk-ts`, but inside the CLI it only feeds telemetry plus a two-value
/// feature gate we do not want, and claiming to be the SDK would be a lie.
pub fn extra_env() -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    // The `system/session_state_changed` idle frame is the turn-settlement
    // backstop when a background subagent outlives the first `result`.
    env.insert("CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS".to_string(), "1".to_string());
    // #FEED-227: Claude Code answers a turn that ends with no text by injecting
    // "[Your previous response had no visible output. Please continue and
    // produce a user-visible response.]", which forces a filler reply ("No
    // change.") on every quiet schedule tick. A successful call to a tool
    // listed here earlier in the turn makes the silent end valid:
    // `exponential_session_self {op: "quiet"}` (nothing to say) and
    // `exponential_show` (the card is the answer).
    env.insert(TERMINAL_MCP_TOOLS_ENV.to_string(), TERMINAL_MCP_TOOLS.join(","));
    // #EXP-1828: Claude Code's own `silent_turn_reminder` ("The user hasn't
    // heard from you in a while …") rides every tool result once the turn
    // has been silent for a while, with no cap in its timed variant. A team
    // agent answering a routine event with `quiet` read it as a fresh ask,
    // called `quiet` again, got the reminder again: 17 quiet calls in one
    // turn. Silence is a legitimate outcome here; the chat shows the work.
    env.insert(SILENT_TURN_REMINDER_ENV.to_string(), "0".to_string());
    // #FEED-230: Fable is always 5.2, on every claude child the adapter
    // spawns (launcher sessions AND server-free local runs): a typed
    // `/model fable` resolves the CLI's alias through this var.
    env.insert(crate::agent::CLAUDE_FABLE_MODEL_ENV.to_string(), crate::agent::CLAUDE_FABLE_MODEL.to_string());
    // Opus is always 5.6 the same way (a typed `/model opus`).
    env.insert(crate::agent::CLAUDE_OPUS_MODEL_ENV.to_string(), crate::agent::CLAUDE_OPUS_MODEL.to_string());
    // #FEED-337: an MCP server's startup connect gets 90 s, not the CLI's
    // 30: a run started in a slice over its `memory.high` or against a slow
    // upstream timed out once and stayed disconnected (the init-time
    // reconnect covers the rest).
    env.insert(MCP_TIMEOUT_ENV.to_string(), MCP_TIMEOUT_MS.to_string());
    env
}

/// #FEED-337: Claude Code's MCP startup connect timeout (ms).
pub const MCP_TIMEOUT_ENV: &str = "MCP_TIMEOUT";
pub const MCP_TIMEOUT_MS: u32 = 90_000;

/// Claude Code's list of MCP tools after which a turn may end without text.
pub const TERMINAL_MCP_TOOLS_ENV: &str = "CLAUDE_CODE_TERMINAL_MCP_TOOLS";

/// The full `mcp__<server>__<tool>` names; the server is always
/// `exponential` (`inline_mcp_config`).
pub const TERMINAL_MCP_TOOLS: [&str; 2] =
    ["mcp__exponential__exponential_session_self", "mcp__exponential__exponential_show"];

/// #EXP-1828: Claude Code's switch for its silent-turn reminder (a tri-state
/// boolean: `0` turns it off whatever the model's default).
pub const SILENT_TURN_REMINDER_ENV: &str = "CLAUDE_CODE_SILENT_TURN_REMINDER";

/// #EXP-1828: whether a main-thread assistant frame calls
/// `exponential_session_self {op: "quiet"}`: the agent's "nothing to say,
/// this turn is over".
pub fn calls_quiet(blocks: &[Value]) -> bool {
    blocks.iter().any(|block| {
        block.get("type").and_then(Value::as_str) == Some("tool_use")
            && is_quiet_call(
                block.get("name").and_then(Value::as_str).unwrap_or_default(),
                block.get("input").unwrap_or(&Value::Null),
            )
    })
}

/// #EXP-1828: is this tool call `exponential_session_self {op: "quiet"}`?
pub fn is_quiet_call(name: &str, input: &Value) -> bool {
    name == TERMINAL_MCP_TOOLS[0]
        && input.get("op").and_then(Value::as_str) == Some("quiet")
}

/// Quiet ends the turn in code, not by the model's memory: the
/// `PostToolUse` hook answers a main-lane `quiet` with `continue: false`, so
/// the CLI stops right after that tool result. No further model call, so no
/// second `quiet`, no "[Your previous response had no visible output…]"
/// nudge, no filler reply, and no device interrupt (which the CLI words to
/// the model as the user rejecting its tool call).
pub fn quiet_hook_response() -> Value {
    json!({ "continue": false, "stopReason": QUIET_STOP_REASON, "suppressOutput": true })
}

/// The `stopReason` of [`quiet_hook_response`].
pub const QUIET_STOP_REASON: &str = "Turn ended quietly.";

/// The opening of Claude Code's nudge after a turn that ended with no text
/// (`[Your previous response had no visible output. Please continue and
/// produce a user-visible response.]`, a synthetic user entry).
pub const NO_VISIBLE_OUTPUT_NUDGE: &str = "[Your previous response had no visible output.";

/// A team agent's schedule or event tick, as the server words it
/// (`chat_store::text::system_firing`), in any paragraph (a host note may
/// lead it): silence is a legitimate answer.
pub fn is_tick_prompt(text: &str) -> bool {
    text.split("\n\n").any(is_firing)
}

fn is_firing(text: &str) -> bool {
    let text = text.trim_start();
    let named = |prefix: &str| {
        let rest = text.strip_prefix(prefix)?;
        let end = rest.find(['`', '\n'])?;
        (end > 0 && rest[end..].starts_with('`')).then(|| &rest[end + 1..])
    };
    if named("Schedule `").is_some_and(|rest| rest.split('\n').next().is_some_and(|line| line.contains(" fired"))) {
        return true;
    }
    named("Event `").is_some_and(|rest| rest.starts_with(" (from "))
}

// ---------------------------------------------------------------------------
// argv spellings and the inline MCP document
// ---------------------------------------------------------------------------

/// The CONTROL-protocol permission modes (`set_permission_mode`), in the order
/// the mode picker offers them. `dontAsk` is accepted by the CLI but never
/// offered, exactly as the upstream adapter does it.
pub const PERMISSION_MODES: [&str; 5] =
    ["default", "acceptEdits", "plan", "auto", "bypassPermissions"];

/// The argv spelling of a control-protocol permission mode.
///
/// `claude --help` (2.1.263) takes `acceptEdits|auto|bypassPermissions|manual|
/// dontAsk|plan`: the protocol's `default` is **`manual`** on the command line,
/// and passing `default` there is rejected by commander.
pub fn argv_permission_mode(mode: &str) -> &str {
    if mode == "default" {
        "manual"
    } else {
        mode
    }
}

/// The `--mcp-config` document for the ACP arm, with the personal key left as
/// an env REFERENCE.
///
/// Measured in the phase-1 spike: claude expands `${EXP_MCP_TOKEN}` inside a
/// header VALUE from the child's own environment, so the `expu_` key rides
/// `PreparedLaunch::spawn.env` and never lands on disk (which is what
/// `AgentMcp::ClaudeInline` exists for). The document shape mirrors
/// `coding::mcp_json::render_mcp_json` field for field so the two paths stay
/// comparable.
///
/// EXP-792: `servers` are the launch's team MCP servers, rendered AFTER
/// `exponential` under their config keys — `{type:"http", url, headers}` /
/// `{type:"stdio", command, args, env}` — with the launcher's `${VAR}`
/// references verbatim: claude expands header AND env values from the child
/// environment, where the launcher put the resolved secrets. Sorted
/// headers/env so the document is byte-stable across launches.
pub fn inline_mcp_config(
    url: &str,
    session_id: Option<&str>,
    servers: &[crate::mcp::McpServerWire],
) -> String {
    let mut headers = Map::new();
    headers.insert(
        "Authorization".to_string(),
        Value::String(format!("Bearer ${{{}}}", crate::mcp::MCP_TOKEN_ENV)),
    );
    if let Some(session_id) = session_id {
        headers.insert(
            "X-Exp-Session-Id".to_string(),
            Value::String(session_id.to_string()),
        );
    }
    let mut mcp_servers = Map::new();
    mcp_servers.insert(
        "exponential".to_string(),
        json!({ "type": "http", "url": url, "headers": Value::Object(headers) }),
    );
    insert_servers(&mut mcp_servers, servers);
    json!({ "mcpServers": Value::Object(mcp_servers) }).to_string()
}

/// EXP-1426 part 5 (`AgentMcp::ServersOnly`): the inline `--mcp-config`
/// with the launch's own servers and no `exponential` entry.
pub fn servers_mcp_config(servers: &[crate::mcp::McpServerWire]) -> String {
    let mut mcp_servers = Map::new();
    insert_servers(&mut mcp_servers, servers);
    json!({ "mcpServers": Value::Object(mcp_servers) }).to_string()
}

fn insert_servers(mcp_servers: &mut Map<String, Value>, servers: &[crate::mcp::McpServerWire]) {
    for server in servers {
        // A server that folded to our own key would shadow the tracker's
        // tools; the resolver refuses it, this is the belt.
        if server.name == "exponential" {
            continue;
        }
        let entry = match &server.transport {
            crate::mcp::McpWireTransport::Http { url } => json!({
                "type": "http",
                "url": url,
                "headers": sorted_strings(&server.headers),
            }),
            crate::mcp::McpWireTransport::Stdio { command, args } => json!({
                "type": "stdio",
                "command": command,
                "args": args,
                "env": sorted_strings(&server.env),
            }),
        };
        mcp_servers.insert(server.name.clone(), entry);
    }
}

fn sorted_strings(pairs: &[(String, String)]) -> Value {
    let sorted: std::collections::BTreeMap<&str, &str> = pairs
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    Value::Object(
        sorted
            .into_iter()
            .map(|(name, value)| (name.to_string(), Value::String(value.to_string())))
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// initialize: hooks in, capabilities out
// ---------------------------------------------------------------------------

/// The hook callback ids the `initialize` request registers. The CLI echoes
/// the id back on every `hook_callback` control request, so these are the
/// adapter's routing keys — plain constants rather than minted ids because
/// exactly one callback is registered per event.
pub const HOOK_POST_TOOL_USE: &str = "exp_post_tool_use";
pub const HOOK_POST_MODEL_SWITCH: &str = "exp_post_model_switch";
pub const HOOK_TASK_CREATED: &str = "exp_task_created";
pub const HOOK_TASK_COMPLETED: &str = "exp_task_completed";

/// The `hooks` block of the `initialize` request.
///
/// Four events, no more: `PostToolUse` carries the REAL `structuredPatch` for
/// Edit/Write (which is why their `tool_result` renders nothing) and the
/// EnterPlanMode edge; `PostModelSwitch` mirrors a `/model` typed as a prompt
/// back into the picker; `TaskCreated`/`TaskCompleted` keep the task plan in
/// step. Deliberately NOT `PreCompact`/`PostCompact` — compaction is read off
/// `system/status` + `system/compact_boundary`, which also covers the
/// automatic compactions no hook fires for.
pub fn initialize_hooks() -> Value {
    let matcher = |id: &str| json!([{ "hookCallbackIds": [id] }]);
    json!({
        "PostToolUse": matcher(HOOK_POST_TOOL_USE),
        "PostModelSwitch": matcher(HOOK_POST_MODEL_SWITCH),
        "TaskCreated": matcher(HOOK_TASK_CREATED),
        "TaskCompleted": matcher(HOOK_TASK_COMPLETED),
    })
}

/// `get_usage` without the transcript scan: the behaviours section walks every
/// transcript touched in the last seven days, and the session screen renders
/// only the plan windows and the session's own cost.
pub fn get_usage_without_behaviors() -> Value {
    json!({ "subtype": "get_usage", "skip_behaviors": true })
}

/// EXP-1134: ask the CLI to name the conversation from `description` (the
/// first prompt; the CLI caps it). `persist` writes the `ai-title` line into
/// the transcript and hands naming to the host, so the CLI's own auto-namer
/// (which SDK-mode CLIs from 2.1.282 on never run) stays out of the way.
pub fn generate_session_title(description: &str) -> Value {
    json!({ "subtype": "generate_session_title", "description": description, "persist": true })
}

/// The `generate_session_title` response's `{"title":…}`, normalised; `None`
/// when the CLI had nothing to name the conversation after.
pub fn generated_session_title(response: &Value) -> Option<String> {
    response
        .get("title")
        .and_then(Value::as_str)
        .and_then(crate::wire::normalize_agent_title)
}

/// The `initialize` control response — the ONLY place the CLI reports its
/// command catalog, model list and custom agents. Everything is optional: a
/// CLI that predates a field simply leaves the option empty.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct InitializeInfo {
    pub commands: Vec<SlashCommandInfo>,
    /// Custom agents (`--agents`): the strings the `agent` config option offers.
    pub agents: Vec<Value>,
    pub models: Vec<ModelInfo>,
    pub output_style: String,
    /// `on` | `off` | absent — drives whether a Fast toggle is offered.
    pub fast_mode_state: Option<String>,
    /// The effort level the session will send next. Absent on 2.1.263, which
    /// is why the adapter seeds the effort chip from the launch flag instead.
    pub effort: Option<String>,
    pub hooks_applied: Option<bool>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SlashCommandInfo {
    pub name: String,
    pub description: String,
    /// camelCase on the wire; a string or (older CLIs) a list of strings.
    #[serde(rename = "argumentHint")]
    pub argument_hint: Value,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModelInfo {
    pub value: String,
    pub display_name: String,
    pub description: String,
    pub supports_effort: bool,
    pub supported_effort_levels: Vec<String>,
    pub supports_fast_mode: bool,
    pub supports_auto_mode: bool,
}

/// One `/` command as the ACP client sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRow {
    pub name: String,
    pub description: String,
    pub hint: Option<String>,
}

/// Commands the CLI's TUI owns and an ACP client can neither run nor render.
const UNSUPPORTED_COMMANDS: [&str; 8] = [
    "clear",
    "cost",
    "keybindings-help",
    "login",
    "logout",
    "output-style:new",
    "release-notes",
    "todos",
];

/// The port of `getAvailableSlashCommands`: drop the CLI's terminal-only
/// commands (matched on the RAW name, before the rename), rewrite
/// `"foo (MCP)"` to `mcp:foo`, then drop the hard-coded unsupported set.
pub fn available_commands(commands: &[SlashCommandInfo], terminal: &[String]) -> Vec<CommandRow> {
    commands
        .iter()
        .filter(|command| !terminal.iter().any(|name| name == &command.name))
        .map(|command| {
            let name = match command.name.strip_suffix(" (MCP)") {
                Some(base) => format!("mcp:{base}"),
                None => command.name.clone(),
            };
            let hint = match &command.argument_hint {
                Value::String(hint) if !hint.is_empty() => Some(hint.clone()),
                Value::Array(parts) => {
                    let joined = parts
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" ");
                    (!joined.is_empty()).then_some(joined)
                }
                _ => None,
            };
            CommandRow { name, description: command.description.clone(), hint }
        })
        .filter(|command| !UNSUPPORTED_COMMANDS.contains(&command.name.as_str()))
        .collect()
}

/// The payload of a `hook_callback` control request. One shape for all four
/// registered events; every field is optional because each event fills a
/// different subset.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HookInput {
    pub hook_event_name: String,
    pub tool_name: String,
    pub tool_input: Value,
    pub tool_response: Value,
    /// `PostModelSwitch`: where the switch came from. `sdk` is our own
    /// `set_model` and `resume` is a transcript restore — neither needs a
    /// re-sync.
    pub source: Option<String>,
    pub to_model: Option<String>,
    pub task_id: Option<String>,
    pub task_subject: Option<String>,
    pub task_description: Option<String>,
    pub task_active_form: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// ---------------------------------------------------------------------------
// text hazards (ported from `tools.js` / `acp-agent.js`)
// ---------------------------------------------------------------------------

/// `toDisplayPath`: relative to the session cwd, absolute when outside it.
pub fn display_path(path: &str, cwd: &Path) -> String {
    let file = Path::new(path);
    match file.strip_prefix(cwd) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative.display().to_string(),
        _ => path.to_string(),
    }
}

const USAGE_OPEN: &str = "<usage>";
const USAGE_CLOSE: &str = "</usage>";

/// Drop a trailing `<usage>…</usage>` block (plus the newline before it).
/// Matched from the LAST opener so a report that merely mentions the marker
/// earlier is not truncated at the mention.
fn strip_usage_block(text: &str) -> &str {
    let body = text.trim_end();
    if !body.ends_with(USAGE_CLOSE) {
        return text;
    }
    let search_end = body.len() - USAGE_CLOSE.len();
    let Some(open) = body[..search_end].rfind(USAGE_OPEN) else {
        return text;
    };
    let cut = if open > 0 && body.as_bytes()[open - 1] == b'\n' { open - 1 } else { open };
    &body[..cut]
}

/// Drop a final `agentId: <id> (…)` continuation line. Anchored to a whole
/// line so a format change stops matching instead of mangling the report.
fn strip_agent_id_line(text: &str) -> &str {
    let body = text.trim_end();
    let line_start = body.rfind('\n').map(|at| at + 1).unwrap_or(0);
    let line = &body[line_start..];
    let Some(rest) = line.strip_prefix("agentId: ") else {
        return text;
    };
    let Some((id, tail)) = rest.split_once(' ') else {
        return text;
    };
    let id_ok = !id.is_empty()
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let tail_ok = tail.starts_with('(') && tail.ends_with(')') && !tail[1..].contains('(');
    if !id_ok || !tail_ok {
        return text;
    }
    &body[..line_start.saturating_sub(1)]
}

/// The model-directed trailer of an `Agent`/`Task` result: a `<usage>` totals
/// block and/or the `agentId: … (use SendMessage …)` continuation line. Both
/// are tail-anchored and independent (older CLIs emit only one).
pub fn strip_agent_trailer(text: &str) -> String {
    strip_agent_id_line(strip_usage_block(text)).to_string()
}

const PARTIAL_OUTPUT_LABEL: &str = "[Agent stopped at its turn limit — the output below is partial]";

/// Swap the CLI's model-directed "stopped at its N-turn limit" note for a
/// client-facing label. Anchored on the stable prefix only (CLI 2.1.246+).
pub fn replace_partial_output_note(text: &str) -> String {
    let Some(rest) = text.strip_prefix("NOTE: this agent stopped at its ") else {
        return text.to_string();
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || !rest[digits.len()..].starts_with("-turn limit before finishing.") {
        return text.to_string();
    }
    match text.find("\n\n") {
        Some(end) => {
            let report = text[end + 2..].trim_start();
            if report.is_empty() {
                PARTIAL_OUTPUT_LABEL.to_string()
            } else {
                format!("{PARTIAL_OUTPUT_LABEL}\n\n{report}")
            }
        }
        None => PARTIAL_OUTPUT_LABEL.to_string(),
    }
}

/// The five wrapper tags the CLI persists around a local command's echo.
const LOCAL_COMMAND_MARKERS: [&str; 5] = [
    "command-name",
    "command-message",
    "command-args",
    "local-command-stdout",
    "local-command-stderr",
];

/// Single-pass removal of every `<tag>…</tag>` marker, matching the nearest
/// closing tag of the same name (what a lazy regex would do).
pub fn strip_marker_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'outer: while let Some(at) = rest.find('<') {
        for marker in LOCAL_COMMAND_MARKERS {
            let open = format!("<{marker}>");
            let close = format!("</{marker}>");
            if rest[at..].starts_with(&open) {
                if let Some(end) = rest[at + open.len()..].find(&close) {
                    out.push_str(&rest[..at]);
                    rest = &rest[at + open.len() + end + close.len()..];
                    continue 'outer;
                }
            }
        }
        out.push_str(&rest[..at + 1]);
        rest = &rest[at + 1..];
    }
    out.push_str(rest);
    out
}

/// User-message text with the local-command markers removed, or `None` when
/// nothing meaningful is left (the caller then skips the message). Real prose
/// mixed in beside the markers survives.
pub fn strip_local_command_metadata(text: &str) -> Option<String> {
    let stripped = strip_marker_tags(text);
    (!stripped.trim().is_empty()).then_some(stripped)
}

/// EXP-772: the openers of a user text block the CLI (or a hook) INJECTED.
/// The whole block is machinery, so it is dropped rather than stripped: a
/// system reminder that reached a feed read as the human's own words.
const INJECTED_BLOCK_OPENERS: [&str; 5] = [
    "<system-reminder>",
    "<task-notification>",
    "<local-command",
    "<command-name>",
    "<command-message>",
];

/// Is this `user` text block machinery rather than a human turn?
pub fn is_injected_user_block(text: &str) -> bool {
    let head = text.trim_start();
    INJECTED_BLOCK_OPENERS.iter().any(|opener| head.starts_with(opener))
}

/// Wrap `text` in a fence long enough to survive fences inside it.
pub fn markdown_escape(text: &str) -> String {
    let mut fence = String::from("```");
    for line in text.lines() {
        let ticks = line.chars().take_while(|c| *c == '`').count();
        if line.starts_with("```") {
            while ticks >= fence.len() {
                fence.push('`');
            }
        }
    }
    let tail = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}\n{text}{tail}{fence}")
}

/// The line-numbered `Read` view, rebuilt from the STRUCTURED output.
///
/// The raw `tool_result` text is the model-facing view: it embeds
/// `<system-reminder>` blocks (malicious-code checks, memory staleness notes)
/// that must never reach a client — and, on this path, never reach the relay.
pub fn numbered_read_view(content: &str, start_line: u64, truncated: Option<(u64, u64)>) -> String {
    let body = content.strip_suffix('\n').unwrap_or(content);
    let mut view = body
        .split('\n')
        .enumerate()
        .map(|(index, line)| format!("{}\t{line}", start_line + index as u64))
        .collect::<Vec<_>>()
        .join("\n");
    if let Some((shown, total)) = truncated {
        view.push_str(&format!("\n[File truncated: showing {shown} of {total} lines]"));
    }
    view
}

/// The refusal a LOGGED-OUT claude reports as a perfectly ordinary
/// `result/success` (measured in the spike — there is no error frame). Without
/// this special case a logged-out agent looks like a well-behaved run that
/// happens to say nothing useful.
pub fn is_login_required_result(text: &str) -> bool {
    text.contains("Please run /login")
}

// ---------------------------------------------------------------------------
// usage
// ---------------------------------------------------------------------------

/// Anthropic's cumulative per-message token counts.
///
/// `message_delta.usage` is CUMULATIVE and only `output_tokens` is guaranteed
/// non-null, so every other field falls back to the previous snapshot instead
/// of resetting to zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenSnapshot {
    pub input: u64,
    pub cache_read: u64,
    pub cache_creation: u64,
    pub output: u64,
}

impl TokenSnapshot {
    /// Fold one `usage` object in, keeping the previous value of every field
    /// the frame omitted.
    pub fn merge(&mut self, usage: &Value) {
        let field = |name: &str| usage.get(name).and_then(Value::as_u64);
        self.input = field("input_tokens").unwrap_or(self.input);
        self.cache_read = field("cache_read_input_tokens").unwrap_or(self.cache_read);
        self.cache_creation = field("cache_creation_input_tokens").unwrap_or(self.cache_creation);
        self.output = field("output_tokens").unwrap_or(self.output);
    }

    /// Context OCCUPANCY: everything the next request re-sends plus what this
    /// one produced.
    pub fn used(&self) -> u64 {
        self.input + self.cache_read + self.cache_creation + self.output
    }
}

/// A context window read off `result.modelUsage`: `exact` when it is the
/// session model's own entry, false when it is the map's largest window
/// (the id spelled differently, or a turn the session model never ran in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextWindowReport {
    pub window: u64,
    pub exact: bool,
}

/// The authoritative context window for `model`, from `result.modelUsage`.
/// Falls back to the largest window reported for any model in the map, which
/// is what the turn actually ran against when the id is spelled differently
/// (EXP-761: the adapter keeps the first exact report for the whole session,
/// so a fallback read on a later, helper-only turn never replaces it).
pub fn context_window_from_model_usage(
    model_usage: &Value,
    model: &str,
) -> Option<ContextWindowReport> {
    let entries = model_usage.as_object()?;
    if let Some(window) = entries
        .get(model)
        .and_then(|entry| entry.get("contextWindow"))
        .and_then(Value::as_u64)
    {
        return Some(ContextWindowReport { window, exact: true });
    }
    entries
        .values()
        .filter_map(|entry| entry.get("contextWindow").and_then(Value::as_u64))
        .max()
        .map(|window| ContextWindowReport { window, exact: false })
}

/// The million-token window every current Claude model runs with.
pub const CONTEXT_WINDOW_1M: u64 = 1_000_000;
/// The window of the 4.x-and-older models without the `[1m]` opt-in.
pub const CONTEXT_WINDOW_200K: u64 = 200_000;

/// The window guessed before any authoritative number arrives (the first
/// `result.modelUsage`). A `1m` in the model id means the million-token
/// window; so does every Claude 5 model (Opus, Sonnet, Haiku, Fable 5.x all
/// report `contextWindow: 1000000` without the suffix), and so does a bare
/// alias (`opus`, `default`), which names the current family. Only an id that
/// spells an OLDER generation (`claude-opus-4-6`, `claude-3-5-sonnet`) keeps
/// the 200k guess. #EXP-1791: guessing 200k for `claude-opus-5-5` showed
/// `320k / 200k (100%)` for the whole of a long first turn.
pub fn infer_context_window(model: &str) -> u64 {
    let lower = model.to_ascii_lowercase();
    let parts: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.contains(&"1m") {
        return CONTEXT_WINDOW_1M;
    }
    // The generation is the first all-digit part (`claude-opus-4-6` → 4,
    // `claude-3-5-sonnet` → 3); a dated suffix (`20250929`) never comes first.
    let generation = parts
        .iter()
        .find(|part| part.chars().all(|c| c.is_ascii_digit()))
        .and_then(|part| part.parse::<u64>().ok());
    match generation {
        Some(generation) if generation < 5 => CONTEXT_WINDOW_200K,
        _ => CONTEXT_WINDOW_1M,
    }
}

/// `/usage` rendered from the `get_usage` control response.
///
/// Deliberately small: the session screen has its own usage sheet, so this is
/// the plan windows plus this session's cost, not the CLI's full dialog.
pub fn render_usage_markdown(usage: &Value) -> String {
    let mut lines = vec!["**Usage**".to_string()];
    if let Some(cost) = usage
        .get("session")
        .and_then(|session| session.get("total_cost_usd"))
        .and_then(Value::as_f64)
    {
        lines.push(format!("- Session cost: ${cost:.2}"));
    }
    let windows: [(&str, &str); 3] = [
        ("five_hour", "5-hour limit"),
        ("seven_day", "Weekly limit"),
        ("seven_day_opus", "Weekly Opus limit"),
    ];
    if let Some(limits) = usage.get("rate_limits") {
        for (key, label) in windows {
            let Some(window) = limits.get(key).filter(|value| !value.is_null()) else {
                continue;
            };
            let Some(utilization) = window.get("utilization").and_then(Value::as_f64) else {
                continue;
            };
            let resets = window
                .get("resets_at")
                .and_then(Value::as_str)
                .map(|at| format!(" (resets {at})"))
                .unwrap_or_default();
            lines.push(format!("- {label}: {}% used{resets}", utilization.round() as i64));
        }
    }
    if lines.len() == 1 {
        lines.push("- No plan limits reported for this account.".to_string());
    }
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// turn outcome
// ---------------------------------------------------------------------------

/// How a turn ended, in the vocabulary the adapter answers `session/prompt`
/// with. `AuthRequired` is not an ACP stop reason: it is the logged-out
/// special case, which fails the prompt instead of ending it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    AuthRequired,
}

/// The stop-reason table (`acp-agent.js:3311-3740`), in the CLI's own order of
/// precedence: a refusal is decided BEFORE the subtype switch, a cancelled
/// session beats every success, and only then does the subtype matter.
pub fn turn_outcome(result: &ResultMsg, cancelled: bool) -> TurnOutcome {
    if result.stop_reason.as_deref() == Some("refusal") {
        return TurnOutcome::Refusal;
    }
    if cancelled {
        return TurnOutcome::Cancelled;
    }
    match result.subtype.as_str() {
        "success" if is_login_required_result(&result.result) => TurnOutcome::AuthRequired,
        "success" if result.stop_reason.as_deref() == Some("max_tokens") => TurnOutcome::MaxTokens,
        "error_during_execution" if result.stop_reason.as_deref() == Some("max_tokens") => {
            TurnOutcome::MaxTokens
        }
        "error_max_turns" | "error_max_budget_usd" | "error_max_structured_output_retries" => {
            TurnOutcome::MaxTurnRequests
        }
        _ => TurnOutcome::EndTurn,
    }
}

/// Whether the `result` text is the turn's only output and must be forwarded
/// as an assistant message.
///
/// Two cases: a local-only command (`/context`, …) whose output IS the result,
/// and a cache-replayed turn that answers on the `result` alone with no
/// `stream_event` and no consolidated `assistant` message (adapter issue #453).
pub fn should_forward_result(
    local_only_command: bool,
    delivered_assistant_text: bool,
    result: &ResultMsg,
) -> bool {
    if result.result.trim().is_empty() {
        return false;
    }
    if local_only_command {
        return true;
    }
    let output_tokens = result
        .usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    !delivered_assistant_text && output_tokens == 0
}

/// Commands whose output the CLI puts in the turn's `result` instead of
/// streaming it as an assistant message.
pub const LOCAL_ONLY_COMMANDS: [&str; 3] = ["/context", "/heapdump", "/extra-usage"];

/// `/usage` is answered from the `get_usage` control request instead of a
/// turn — `get_context_usage` is NEVER sent (it stalls ~15 s before the first
/// turn and serializes ahead of an awaited `set_model`).
pub fn is_usage_command(text: &str) -> bool {
    text.trim() == "/usage"
}

/// A `/mcp:server:command args` prompt in the CLI's own spelling
/// (`/server:command (MCP) args`).
pub fn prompt_to_claude(text: &str) -> String {
    let Some(rest) = text.strip_prefix("/mcp:") else {
        return text.to_string();
    };
    let (head, args) = match rest.split_once(' ') {
        Some((head, args)) => (head, Some(args)),
        None => (rest, None),
    };
    let Some((server, command)) = head.split_once(':') else {
        return text.to_string();
    };
    if server.is_empty() || command.is_empty() {
        return text.to_string();
    }
    match args {
        Some(args) => format!("/{server}:{command} (MCP) {args}"),
        None => format!("/{server}:{command} (MCP)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// #FEED-227: Claude Code skips its "no visible output" nudge only after
    /// a listed tool; the names must match the inline config's server key.
    #[test]
    fn extra_env_lets_a_quiet_turn_end_without_text() {
        let env = extra_env();
        let tools = env.get(TERMINAL_MCP_TOOLS_ENV).expect("terminal tools set");
        assert_eq!(
            tools,
            "mcp__exponential__exponential_session_self,mcp__exponential__exponential_show"
        );
        let config: Value = serde_json::from_str(&inline_mcp_config("https://x/api/mcp", None, &[])).unwrap();
        let server = config["mcpServers"].as_object().unwrap().keys().next().unwrap().clone();
        for tool in tools.split(',') {
            assert!(tool.starts_with(&format!("mcp__{server}__exponential_")), "{tool}");
        }
    }

    /// #EXP-1828: Claude Code's silent-turn reminder is off on every claude
    /// child, so a quiet turn is never nudged into speaking (or looping).
    #[test]
    fn extra_env_turns_the_silent_turn_reminder_off() {
        assert_eq!(extra_env().get(SILENT_TURN_REMINDER_ENV).map(String::as_str), Some("0"));
    }

    /// #EXP-1828: only the `quiet` op of `exponential_session_self` counts.
    #[test]
    fn calls_quiet_reads_only_the_quiet_op() {
        let quiet = json!({ "type": "tool_use", "id": "t1", "name": "mcp__exponential__exponential_session_self", "input": { "op": "quiet" } });
        let suggest = json!({ "type": "tool_use", "id": "t2", "name": "mcp__exponential__exponential_session_self", "input": { "op": "suggest" } });
        let show = json!({ "type": "tool_use", "id": "t3", "name": "mcp__exponential__exponential_show", "input": { "op": "quiet" } });
        let text = json!({ "type": "text", "text": "quiet" });
        assert!(calls_quiet(&[text.clone(), quiet]));
        assert!(!calls_quiet(&[suggest, show, text]));
        assert!(!calls_quiet(&[]));
    }

    /// Quiet ends the turn: the hook's answer stops the CLI after the result.
    #[test]
    fn the_quiet_hook_answer_stops_the_turn() {
        let answer = quiet_hook_response();
        assert_eq!(answer["continue"], json!(false));
        assert_eq!(answer["stopReason"], json!(QUIET_STOP_REASON));
    }

    /// A schedule or event firing is a tick; a person's words are not.
    #[test]
    fn a_tick_prompt_is_a_schedule_or_event_firing() {
        assert!(is_tick_prompt("Schedule `*/30 * * * *` fired."));
        assert!(is_tick_prompt("Schedule `daily` (Mon 9:00) fired.\nCheck the board."));
        assert!(is_tick_prompt("Event `issue.created` (from #EXP-12): a new issue"));
        assert!(!is_tick_prompt("Schedule `x` later"));
        assert!(!is_tick_prompt("Event `x` happened"));
        assert!(!is_tick_prompt("What fired the schedule?"));
        assert!(is_tick_prompt("Note from Exponential: hi.\n\nSchedule `0 * * * *` fired."));
    }

    /// #FEED-230: every claude child pins the CLI's `fable` alias to 5.2,
    /// whichever path started it (the launcher or a server-free local run).
    #[test]
    fn extra_env_pins_the_fable_alias_to_5_2() {
        let env = extra_env();
        assert_eq!(env.get("ANTHROPIC_DEFAULT_FABLE_MODEL").map(String::as_str), Some("claude-fable-5-2"));
        assert_eq!(env.get("ANTHROPIC_DEFAULT_OPUS_MODEL").map(String::as_str), Some("claude-opus-5-6"));
    }

    fn base() -> Vec<String> {
        vec![
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--input-format".into(),
            "stream-json".into(),
            "--include-partial-messages".into(),
            "--permission-prompt-tool".into(),
            "stdio".into(),
            "--replay-user-messages".into(),
            "--forward-subagent-text".into(),
        ]
    }

    #[test]
    fn argv_without_print_mode_is_the_sdk_base_array() {
        let args = ClaudeArgs { print_mode: false, ..ClaudeArgs::default() };
        assert_eq!(claude_argv(&args), base());
    }

    /// EXP-784: subagent prose only reaches stdout with the flag.
    #[test]
    fn argv_always_forwards_subagent_text() {
        let argv = claude_argv(&ClaudeArgs::default());
        assert!(argv.contains(&"--forward-subagent-text".to_string()));
    }

    /// EXP-784: the measured `rate_limit_event` decodes, both spellings.
    #[test]
    fn a_rate_limit_event_decodes_in_either_spelling() {
        let camel = ClaudeOut::parse(
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","resetsAt":1788703200,"rateLimitType":"five_hour","overageStatus":"rejected","isUsingOverage":false,"unifiedWindows":{"five_hour":{"utilization":0.91}}},"uuid":"u","session_id":"s"}"#,
        );
        let ClaudeOut::RateLimitEvent(msg) = camel else { panic!("a rate_limit_event frame") };
        assert_eq!(msg.rate_limit_info.status, "allowed_warning");
        assert_eq!(msg.rate_limit_info.resets_at, Some(1788703200));
        assert_eq!(msg.rate_limit_info.rate_limit_type.as_deref(), Some("five_hour"));
        assert!(msg.rate_limit_info.is_limited());
        assert_eq!(msg.rate_limit_info.window(), Some("session"));
        assert_eq!(
            msg.rate_limit_info.usage_windows(),
            vec![crate::usage::UsageWindow {
                key: "session".to_string(),
                label: "5h".to_string(),
                percent: 91,
                resets_at: None,
            }],
            "EXP-819: the map is the live usage publish"
        );
        assert_eq!(camel_label(&msg), "rate_limit_event/allowed_warning");

        let snake = ClaudeOut::parse(
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resets_at":1,"rate_limit_type":"seven_day"}}"#,
        );
        let ClaudeOut::RateLimitEvent(msg) = snake else { panic!("a rate_limit_event frame") };
        assert_eq!(msg.rate_limit_info.resets_at, Some(1));
        assert!(!msg.rate_limit_info.is_limited(), "`allowed` is the all-clear");
        assert_eq!(msg.rate_limit_info.window(), Some("weekly"));
        assert!(!RateLimitInfo::default().is_limited());
        assert_eq!(RateLimitInfo::default().window(), None);

        // An empty object is still the frame, not Unknown.
        assert!(matches!(
            ClaudeOut::parse(r#"{"type":"rate_limit_event"}"#),
            ClaudeOut::RateLimitEvent(_)
        ));
    }

    /// FEED-34: `window` follows `rateLimitType`, so it always describes the
    /// same window as the frame's top-level `resetsAt`.
    #[test]
    fn a_frames_window_is_its_rate_limit_type() {
        assert_eq!(claude_window("five_hour"), Some("session"));
        assert_eq!(claude_window("seven_day"), Some("weekly"));
        assert_eq!(claude_window("seven_day_opus"), Some("model"));
        assert_eq!(claude_window("seven_day_sonnet"), Some("model"));
        assert_eq!(claude_window(""), None);
        assert_eq!(claude_window("  "), None);
        assert_eq!(
            window_from_notice("You've hit your session limit · resets 12:10pm (Europe/Berlin)"),
            Some("session")
        );
        assert_eq!(window_from_notice("You've hit your weekly limit · resets Tue 9am"), Some("weekly"));
        assert_eq!(window_from_notice("You've hit your limit"), None);
    }

    fn camel_label(msg: &RateLimitEventMsg) -> String {
        ClaudeOut::RateLimitEvent(msg.clone()).label()
    }

    /// EXP-831: what clears a notice — text with something in it or a tool
    /// call; blank text and thinking alone do not.
    #[test]
    fn real_assistant_activity_is_text_or_a_tool_call() {
        let text = json!({"type": "text", "text": "Back to work."});
        let blank = json!({"type": "text", "text": "  \n"});
        let thinking = json!({"type": "thinking", "thinking": "hmm"});
        let tool = json!({"type": "tool_use", "id": "toolu_1", "name": "Read", "input": {}});
        assert!(is_real_assistant_activity(&[text]));
        assert!(is_real_assistant_activity(&[thinking.clone(), tool]));
        assert!(!is_real_assistant_activity(&[blank]));
        assert!(!is_real_assistant_activity(&[thinking]));
        assert!(!is_real_assistant_activity(&[]));
    }

    /// The `error` field decides first; the model, flag and text only for a
    /// CLI that sends none. Only a usage wall is a wall.
    #[test]
    fn synthetic_frames_classify_by_error_first() {
        use AssistantNotice as N;
        let s = Some(SYNTHETIC_MODEL);
        let real = Some("claude-opus-4-6");
        let hit = "You've hit your session limit · resets 12:10pm (Europe/Berlin)";
        let timeout = "API Error: No response from API (waited 3m, then 10m on the retry).";
        let cases: Vec<(Option<&str>, Option<&str>, bool, &str, N)> = vec![
            (s, Some("rate_limit"), true, "You've reached your Fable limit. Switch to an…", N::RateLimit),
            (s, None, false, hit, N::RateLimit),
            (None, None, false, hit, N::RateLimit),
            (real, None, false, hit, N::RateLimit),
            (s, None, false, "You're out of usage credits. Switch to another…", N::RateLimit),
            (real, None, false, "You've reached your destination", N::None),
            (real, None, false, "I'll hit your endpoint next.", N::None),
            (s, Some("server_error"), true, timeout, N::ApiError { error_type: Some("server_error") }),
            (s, Some("invalid_request"), true, "API Error: 400 bad image", N::ApiError { error_type: Some("invalid_request") }),
            (s, None, true, "Something failed", N::ApiError { error_type: None }),
            (s, None, false, timeout, N::ApiError { error_type: None }),
            (s, Some("authentication_failed"), true, "Failed to authenticate: OAuth session expired", N::Auth),
            (s, None, false, "Not logged in · Please run /login", N::Auth),
            (s, None, false, "No response requested.", N::Filler),
            (s, None, false, "", N::Filler),
            // A synthetic notice nobody taught this side: shown, not dropped.
            (s, None, false, "Claude Code was updated. Restart to apply.", N::None),
        ];
        for (model, error, flag, text, expected) in cases {
            assert_eq!(
                classify_assistant_notice(model, error, flag, text),
                expected,
                "{model:?} {error:?} {flag} {text:?}"
            );
        }
        assert_eq!(resets_at_millis(Some(1788703200)), Some(1_788_703_200_000));
        assert_eq!(resets_at_millis(Some(1_788_703_200_000)), Some(1_788_703_200_000));
        assert_eq!(resets_at_millis(Some(0)), None);
        assert_eq!(resets_at_millis(None), None);
    }

    /// The wire spells the failure fields snake_case, the on-disk transcript
    /// `replay_history` feeds through the same path camelCase.
    #[test]
    fn assistant_msg_reads_error_fields_in_both_spellings() {
        let wire = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[]},"error":"server_error","is_api_error_message":true,"api_error":"no_response"}"#;
        let disk = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[]},"error":"server_error","isApiErrorMessage":true,"apiError":"no_response"}"#;
        for line in [wire, disk] {
            let ClaudeOut::Assistant(message) = ClaudeOut::parse(line) else {
                panic!("not an assistant frame: {line}");
            };
            assert_eq!(message.error.as_deref(), Some("server_error"), "{line}");
            assert!(message.is_api_error_message, "{line}");
            assert_eq!(message.api_error.as_deref(), Some("no_response"), "{line}");
        }
        let ClaudeOut::Assistant(plain) =
            ClaudeOut::parse(r#"{"type":"assistant","message":{"content":[]}}"#)
        else {
            panic!("not an assistant frame");
        };
        assert_eq!(plain.error, None);
        assert!(!plain.is_api_error_message);
    }

    #[test]
    fn argv_with_print_mode_leads_with_dash_p() {
        let args = ClaudeArgs { print_mode: true, ..ClaudeArgs::default() };
        let mut expected = vec!["-p".to_string()];
        expected.extend(base());
        assert_eq!(claude_argv(&args), expected);
    }

    #[test]
    fn argv_for_a_fresh_session_pins_the_session_id_with_the_equals_form() {
        let settings = PathBuf::from("/data/claude-hooks/1/sid.json");
        let mcp = PathBuf::from("/work/tree/.exp-mcp.json");
        let args = ClaudeArgs {
            print_mode: true,
            model: Some("claude-opus-4-6"),
            session_id: Some("11111111-2222-3333-4444-555555555555"),
            mcp_config: Some(McpConfig::File(&mcp)),
            strict_mcp_config: true,
            allow_dangerous: true,
            settings: Some(&settings),
            ..ClaudeArgs::default()
        };
        let argv = claude_argv(&args);
        let mut expected = vec!["-p".to_string()];
        expected.extend(base());
        expected.extend([
            "--model".to_string(),
            // An older Opus id reaches the CLI as Opus 5.6.
            "claude-opus-5-6".to_string(),
            "--mcp-config".to_string(),
            "/work/tree/.exp-mcp.json".to_string(),
            "--strict-mcp-config".to_string(),
            "--allow-dangerously-skip-permissions".to_string(),
            "--session-id=11111111-2222-3333-4444-555555555555".to_string(),
            "--settings".to_string(),
            "/data/claude-hooks/1/sid.json".to_string(),
        ]);
        assert_eq!(argv, expected);
    }

    #[test]
    fn argv_for_a_resume_drops_the_session_id() {
        let args = ClaudeArgs {
            session_id: Some("ignored-when-resuming"),
            resume: Some("abc-123"),
            fork_session: true,
            ..ClaudeArgs::default()
        };
        let argv = claude_argv(&args);
        assert!(argv.contains(&"--resume=abc-123".to_string()));
        assert!(!argv.iter().any(|arg| arg.starts_with("--session-id")));
        assert!(argv.contains(&"--fork-session".to_string()));
    }

    /// EXP-1330: a `/btw` aside resumes its parent's conversation as a FORK
    /// with the writing tools off; an ordinary run never forks.
    #[test]
    fn argv_for_an_aside_forks_read_only() {
        assert!(!claude_argv(&ClaudeArgs::default()).contains(&"--fork-session".to_string()));
        let args = ClaudeArgs {
            resume: Some("parent-native"),
            fork_session: true,
            disallowed_tools: crate::engine::launch::ASIDE_DISALLOWED_TOOLS,
            ..ClaudeArgs::default()
        };
        let argv = claude_argv(&args);
        let resume = argv.iter().position(|arg| arg == "--resume=parent-native").expect("--resume");
        let fork = argv.iter().position(|arg| arg == "--fork-session").expect("--fork-session");
        assert!(resume < fork, "the fork follows the resume it forks");
        let tools =
            argv.iter().position(|arg| arg == "--disallowedTools").expect("--disallowedTools");
        assert_eq!(argv[tools + 1], "Edit,MultiEdit,Write,NotebookEdit,Bash,Task,Agent");
    }

    #[test]
    fn argv_for_plan_mode_and_effort() {
        let args = ClaudeArgs {
            effort: Some("high"),
            permission_mode: Some("plan"),
            ..ClaudeArgs::default()
        };
        let argv = claude_argv(&args);
        let effort = argv.iter().position(|arg| arg == "--effort").expect("--effort emitted");
        assert_eq!(argv[effort + 1], "high");
        let mode = argv
            .iter()
            .position(|arg| arg == "--permission-mode")
            .expect("--permission-mode emitted");
        assert_eq!(argv[mode + 1], "plan");
        // The effort flag precedes the mode flag, mirroring the SDK order.
        assert!(effort < mode);
    }

    #[test]
    fn argv_names_the_skills_dir_as_an_add_dir_before_the_disallowed_tools() {
        let skills = std::path::Path::new("/data/skills/s1");
        let extra = [std::path::PathBuf::from("/extra")];
        let argv = claude_argv(&ClaudeArgs {
            add_dirs: &extra,
            skills_dir: Some(skills),
            disallowed_tools: &["AskUserQuestion"],
            ..ClaudeArgs::default()
        });
        let at = |flag: &str| argv.iter().position(|arg| arg == flag).expect(flag);
        let dirs: Vec<usize> = argv.iter().enumerate().filter(|(_, a)| *a == "--add-dir").map(|(i, _)| i).collect();
        assert_eq!(dirs.len(), 2);
        assert_eq!(argv[dirs[0] + 1], "/extra");
        assert_eq!(argv[dirs[1] + 1], "/data/skills/s1", "right after the other add-dirs");
        assert!(dirs[1] < at("--disallowedTools"));
        assert!(!argv.iter().any(|arg| arg == "--plugin-dir"));
        let bare = claude_argv(&ClaudeArgs::default());
        assert!(!bare.iter().any(|arg| arg == "--add-dir"), "no skills, no flag");
    }

    #[test]
    fn argv_with_inline_mcp_json_passes_the_document_as_one_argument() {
        let inline = r#"{"mcpServers":{"exponential":{"type":"http","url":"https://x/api/mcp"}}}"#;
        let dirs = vec![PathBuf::from("/extra/dir")];
        let args = ClaudeArgs {
            mcp_config: Some(McpConfig::Inline(inline)),
            add_dirs: &dirs,
            disallowed_tools: &["AskUserQuestion", "WebSearch"],
            ..ClaudeArgs::default()
        };
        let argv = claude_argv(&args);
        let at = argv.iter().position(|arg| arg == "--mcp-config").expect("--mcp-config emitted");
        assert_eq!(argv[at + 1], inline);
        let dir = argv.iter().position(|arg| arg == "--add-dir").expect("--add-dir emitted");
        assert_eq!(argv[dir + 1], "/extra/dir");
        // camelCase, unlike every other flag.
        let tools =
            argv.iter().position(|arg| arg == "--disallowedTools").expect("--disallowedTools");
        assert_eq!(argv[tools + 1], "AskUserQuestion,WebSearch");
    }

    #[test]
    fn keep_alive_decodes_and_is_not_an_error() {
        assert!(matches!(ClaudeOut::parse(r#"{"type":"keep_alive"}"#), ClaudeOut::KeepAlive));
    }

    #[test]
    fn control_cancel_request_decodes_with_its_request_id() {
        let frame = ClaudeOut::parse(r#"{"type":"control_cancel_request","request_id":"abc"}"#);
        match frame {
            ClaudeOut::ControlCancelRequest(cancel) => assert_eq!(cancel.request_id, "abc"),
            other => panic!("expected a cancel frame, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_top_level_type_decodes_as_unknown() {
        let frame = ClaudeOut::parse(r#"{"type":"prompt_suggestion","suggestions":[1,2]}"#);
        assert!(matches!(frame, ClaudeOut::Unknown));
    }

    #[test]
    fn an_unknown_system_subtype_still_decodes() {
        // EXP-850 claimed `background_tasks_changed`, so the "a subtype this
        // build does not model still decodes" case needs one that is still
        // unknown — the list grows every CLI release.
        let frame = ClaudeOut::parse(
            r#"{"type":"system","subtype":"prompt_suggestion_ready","tasks":[{"id":"t1"}]}"#,
        );
        match frame {
            ClaudeOut::System(system) => {
                assert_eq!(system.subtype, "prompt_suggestion_ready");
                assert_eq!(SystemSubtype::classify(&system.subtype), SystemSubtype::Other);
                assert!(system.extra.contains_key("tasks"));
            }
            other => panic!("expected a system frame, got {other:?}"),
        }
    }

    /// EXP-850: the three subtypes the workflow / background-task / token work
    /// added, each classified (an `Other` here means the card, the strip or
    /// the token count silently stops).
    #[test]
    fn the_exp850_system_subtypes_classify() {
        for (subtype, expected) in [
            ("task_progress", SystemSubtype::TaskProgress),
            ("background_tasks_changed", SystemSubtype::BackgroundTasksChanged),
            ("thinking_tokens", SystemSubtype::ThinkingTokens),
        ] {
            assert_eq!(SystemSubtype::classify(subtype), expected, "{subtype}");
        }
    }

    #[test]
    fn a_result_with_unmodelled_fields_decodes() {
        let frame = ClaudeOut::parse(
            r#"{"type":"result","subtype":"success","is_error":false,"duration_ms":12,
                "num_turns":1,"result":"ok","stop_reason":"end_turn","total_cost_usd":0.01,
                "usage":{"output_tokens":7},"modelUsage":{"m":{"contextWindow":200000}},
                "queued_turn_count":0,"terminal_reason":"done","brand_new_field":true}"#,
        );
        match frame {
            ClaudeOut::Result(result) => {
                assert_eq!(result.subtype, "success");
                assert_eq!(result.stop_reason.as_deref(), Some("end_turn"));
                assert_eq!(
                    result.model_usage["m"]["contextWindow"],
                    serde_json::json!(200000)
                );
                assert!(result.extra.contains_key("brand_new_field"));
            }
            other => panic!("expected a result frame, got {other:?}"),
        }
    }

    #[test]
    fn a_can_use_tool_request_exposes_its_tool_and_subagent() {
        let frame = ClaudeOut::parse(
            r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool",
                "tool_name":"Bash","input":{"command":"ls"},"tool_use_id":"toolu_1",
                "agent_id":"task_9","decision_reason_type":"safetyCheck"}}"#,
        );
        match frame {
            ClaudeOut::ControlRequest(request) => {
                assert_eq!(request.request_id, "r1");
                assert_eq!(request.request.tool_name, "Bash");
                assert_eq!(request.request.agent_id.as_deref(), Some("task_9"));
                assert_eq!(
                    request.request.decision_reason_type.as_deref(),
                    Some("safetyCheck")
                );
                assert!(!request.request.is_ask_user_question());
            }
            other => panic!("expected a control request, got {other:?}"),
        }
    }

    #[test]
    fn the_control_envelopes_match_the_sdk_shape() {
        // Parsed Values, never serialized strings: serde_json's preserve_order
        // is feature-unified ON in this workspace and key order flips between
        // single-crate and multi-crate test runs.
        assert_eq!(
            control_request("r7", set_permission_mode("plan")),
            json!({
                "type": "control_request",
                "request_id": "r7",
                "request": { "subtype": "set_permission_mode", "mode": "plan" },
            })
        );
        assert_eq!(
            control_response_success("r7", json!({ "behavior": "allow" })),
            json!({
                "type": "control_response",
                "response": {
                    "subtype": "success",
                    "request_id": "r7",
                    "response": { "behavior": "allow" },
                },
            })
        );
        assert_eq!(
            control_response_error("r7", "nope"),
            json!({
                "type": "control_response",
                "response": { "subtype": "error", "request_id": "r7", "error": "nope" },
            })
        );
        assert_eq!(
            apply_flag_settings(json!({ "effortLevel": "high" })),
            json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": "high" } })
        );
        assert_eq!(interrupt(false), json!({ "subtype": "interrupt", "cancel_queued": false }));
        assert_eq!(interrupt(true), json!({ "subtype": "interrupt", "cancel_queued": true }));
        assert_eq!(get_usage(), json!({ "subtype": "get_usage" }));
        assert_eq!(set_model(None), json!({ "subtype": "set_model", "model": null }));
    }

    #[test]
    fn a_user_message_declares_a_human_origin() {
        assert_eq!(
            user_message("hi", Some("s1")),
            json!({
                "type": "user",
                "message": { "role": "user", "content": [{ "type": "text", "text": "hi" }] },
                "session_id": "s1",
                "parent_tool_use_id": null,
                "origin": { "kind": "human" },
            })
        );
    }

    #[test]
    fn the_argv_spelling_of_the_default_mode_is_manual() {
        assert_eq!(argv_permission_mode("default"), "manual");
        assert_eq!(argv_permission_mode("plan"), "plan");
        assert_eq!(argv_permission_mode("bypassPermissions"), "bypassPermissions");
        // Every control-protocol mode has an argv spelling the CLI accepts.
        for mode in PERMISSION_MODES {
            assert!(matches!(
                argv_permission_mode(mode),
                "manual" | "acceptEdits" | "plan" | "auto" | "bypassPermissions"
            ));
        }
    }

    /// EXP-792: the two-server pick — an OAuth http server and a stdio one.
    fn two_servers() -> Vec<crate::mcp::McpServerWire> {
        vec![
            crate::mcp::McpServerWire {
                id: "srv-1".to_string(),
                name: "linear".to_string(),
                transport: crate::mcp::McpWireTransport::Http {
                    url: "https://mcp.linear.app/mcp".to_string(),
                },
                headers: vec![
                    ("X-Client".to_string(), "exponential".to_string()),
                    ("Authorization".to_string(), "Bearer ${EXP_MCP_TOKEN_1}".to_string()),
                ],
                token_env: Some("EXP_MCP_TOKEN_1".to_string()),
                env: Vec::new(),
                // FEED-73: transcript-only metadata, never rendered.
                actor: Some(crate::mcp::McpActor {
                    user_id: "u1".to_string(),
                    name: "Danny".to_string(),
                    shared: false,
                }),
            },
            crate::mcp::McpServerWire {
                id: "srv-2".to_string(),
                name: "github".to_string(),
                transport: crate::mcp::McpWireTransport::Stdio {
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

    /// EXP-792: the team servers follow `exponential` under their config
    /// keys with every `${VAR}` reference verbatim (claude expands them from
    /// the child env); zero servers is the exact pre-792 document.
    #[test]
    fn the_inline_mcp_document_carries_the_team_servers_after_exponential() {
        let bare = inline_mcp_config("https://app.example/api/mcp", Some("sess-1"), &[]);
        assert_eq!(
            bare,
            r#"{"mcpServers":{"exponential":{"type":"http","url":"https://app.example/api/mcp","headers":{"Authorization":"Bearer ${EXP_MCP_TOKEN}","X-Exp-Session-Id":"sess-1"}}}}"#
        );
        let rendered = inline_mcp_config("https://app.example/api/mcp", Some("sess-1"), &two_servers());
        assert_eq!(
            rendered,
            concat!(
                r#"{"mcpServers":{"#,
                r#""exponential":{"type":"http","url":"https://app.example/api/mcp","headers":{"Authorization":"Bearer ${EXP_MCP_TOKEN}","X-Exp-Session-Id":"sess-1"}},"#,
                r#""linear":{"type":"http","url":"https://mcp.linear.app/mcp","headers":{"Authorization":"Bearer ${EXP_MCP_TOKEN_1}","X-Client":"exponential"}},"#,
                r#""github":{"type":"stdio","command":"npx","args":["-y","@acme/github-mcp"],"env":{"GITHUB_TOKEN":"${GITHUB_TOKEN}"}}"#,
                r#"}}"#,
            )
        );
        // Stable across renders, and no value ever lands in it.
        assert_eq!(rendered, inline_mcp_config("https://app.example/api/mcp", Some("sess-1"), &two_servers()));
        assert!(!rendered.contains("expu_"));
        assert!(!rendered.contains("srv-1"), "row ids are the launcher's, not the agent's");
    }

    #[test]
    fn the_inline_mcp_document_leaves_the_key_as_an_env_reference() {
        let rendered = inline_mcp_config("https://app.example/api/mcp", Some("sess-1"), &[]);
        let parsed: Value = serde_json::from_str(&rendered).expect("inline config is JSON");
        assert_eq!(
            parsed,
            json!({
                "mcpServers": {
                    "exponential": {
                        "type": "http",
                        "url": "https://app.example/api/mcp",
                        "headers": {
                            "Authorization": "Bearer ${EXP_MCP_TOKEN}",
                            "X-Exp-Session-Id": "sess-1",
                        },
                    }
                }
            })
        );
        // No session id outside a launched session — the header is dropped,
        // never rendered as an empty string.
        let bare = inline_mcp_config("https://app.example/api/mcp", None, &[]);
        let parsed: Value = serde_json::from_str(&bare).expect("inline config is JSON");
        assert!(parsed["mcpServers"]["exponential"]["headers"]
            .get("X-Exp-Session-Id")
            .is_none());
        // The raw key never appears in the document.
        assert!(!rendered.contains("expu_"));
    }

    #[test]
    fn the_initialize_hooks_register_one_callback_per_event() {
        assert_eq!(
            initialize_hooks(),
            json!({
                "PostToolUse": [{ "hookCallbackIds": [HOOK_POST_TOOL_USE] }],
                "PostModelSwitch": [{ "hookCallbackIds": [HOOK_POST_MODEL_SWITCH] }],
                "TaskCreated": [{ "hookCallbackIds": [HOOK_TASK_CREATED] }],
                "TaskCompleted": [{ "hookCallbackIds": [HOOK_TASK_COMPLETED] }],
            })
        );
        // Compaction is read off the frames, never from a hook.
        let hooks = initialize_hooks();
        assert!(hooks.get("PreCompact").is_none());
        assert!(hooks.get("PostCompact").is_none());
    }

    #[test]
    fn an_initialize_response_with_unmodelled_fields_decodes() {
        let info: InitializeInfo = serde_json::from_value(json!({
            "commands": [{ "name": "compact", "description": "Compact", "argumentHint": "" }],
            "agents": [{ "name": "reviewer" }],
            "models": [{
                "value": "claude-opus-5[1m]",
                "displayName": "Opus",
                "description": "The big one",
                "supportsEffort": true,
                "supportedEffortLevels": ["low", "high"],
                "supportsFastMode": true,
                "supportsAutoMode": true,
            }],
            "output_style": "default",
            "account": { "email": "someone@example.com" },
            "brand_new_field": 7,
        }))
        .expect("a tolerant decode");
        assert_eq!(info.commands.len(), 1);
        assert_eq!(info.models[0].display_name, "Opus");
        assert!(info.models[0].supports_effort);
        assert_eq!(info.models[0].supported_effort_levels, vec!["low", "high"]);
        assert!(info.extra.contains_key("brand_new_field"));
    }

    #[test]
    fn available_commands_drop_terminal_and_unsupported_names_and_rename_mcp() {
        let commands = vec![
            SlashCommandInfo {
                name: "compact".into(),
                description: "Compact the conversation".into(),
                argument_hint: Value::String("<instructions>".into()),
                aliases: vec![],
            },
            SlashCommandInfo {
                name: "doctor".into(),
                description: "Terminal only".into(),
                ..SlashCommandInfo::default()
            },
            SlashCommandInfo {
                name: "clear".into(),
                description: "Unsupported".into(),
                ..SlashCommandInfo::default()
            },
            SlashCommandInfo {
                name: "issues (MCP)".into(),
                description: "From a server".into(),
                argument_hint: Value::Array(vec![json!("<id>"), json!("<title>")]),
                aliases: vec![],
            },
        ];
        let rows = available_commands(&commands, &["doctor".to_string()]);
        assert_eq!(
            rows,
            vec![
                CommandRow {
                    name: "compact".into(),
                    description: "Compact the conversation".into(),
                    hint: Some("<instructions>".into()),
                },
                CommandRow {
                    name: "mcp:issues".into(),
                    description: "From a server".into(),
                    hint: Some("<id> <title>".into()),
                },
            ]
        );
    }

    #[test]
    fn a_hook_callback_payload_decodes_with_its_structured_patch() {
        let input: HookInput = serde_json::from_value(json!({
            "hook_event_name": "PostToolUse",
            "tool_name": "Edit",
            "tool_input": { "file_path": "/w/a.rs" },
            "tool_response": {
                "filePath": "/w/a.rs",
                "structuredPatch": [{ "newStart": 3, "lines": [" keep", "-old", "+new"] }],
            },
            "session_id": "s1",
        }))
        .expect("a tolerant decode");
        assert_eq!(input.hook_event_name, "PostToolUse");
        assert_eq!(input.tool_response["structuredPatch"][0]["newStart"], json!(3));
        assert!(input.extra.contains_key("session_id"));
    }

    #[test]
    fn display_path_relativizes_inside_the_worktree_only() {
        let cwd = PathBuf::from("/work/tree");
        assert_eq!(display_path("/work/tree/src/main.rs", &cwd), "src/main.rs");
        assert_eq!(display_path("/etc/hosts", &cwd), "/etc/hosts");
        // The cwd itself has no relative form worth showing.
        assert_eq!(display_path("/work/tree", &cwd), "/work/tree");
    }

    #[test]
    fn the_agent_trailer_is_stripped_tail_anchored() {
        let text = "Report body\n\nagentId: abc-123 (use SendMessage to continue)";
        assert_eq!(strip_agent_trailer(text), "Report body\n");
        let with_usage = "Report body\n<usage>total: 12</usage>";
        assert_eq!(strip_agent_trailer(with_usage), "Report body");
        // A mention of the marker earlier in the report is not a trailer.
        let mention = "I saw <usage> in the file and left it alone";
        assert_eq!(strip_agent_trailer(mention), mention);
        // A malformed continuation line stops matching instead of eating text.
        let malformed = "Report body\nagentId: not a real line";
        assert_eq!(strip_agent_trailer(malformed), malformed);
    }

    #[test]
    fn the_partial_output_note_becomes_a_client_facing_label() {
        let text = "NOTE: this agent stopped at its 30-turn limit before finishing. \
                    Send the agent a message.\n\nThe actual report.";
        assert_eq!(
            replace_partial_output_note(text),
            "[Agent stopped at its turn limit — the output below is partial]\n\nThe actual report."
        );
        assert_eq!(replace_partial_output_note("A normal report"), "A normal report");
    }

    /// EXP-772: the machinery the CLI writes into the transcript as `user`
    /// entries never reads as the human's own words.
    #[test]
    fn an_injected_user_block_is_recognised_by_its_opener() {
        for text in [
            "<system-reminder>Do not do that</system-reminder>",
            "  <task-notification>agent finished</task-notification>",
            "<local-command-stdout>ok</local-command-stdout>",
            "<local-command-stderr>bad</local-command-stderr>",
            "<command-name>compact</command-name>",
            "<command-message>compacting</command-message>",
        ] {
            assert!(is_injected_user_block(text), "{text}");
        }
        // Real prose that merely MENTIONS one is a human turn.
        assert!(!is_injected_user_block("look at <system-reminder> in the log"));
        assert!(!is_injected_user_block("fix the login bug"));
    }

    /// The CLI decodes its own machinery markers, so the adapter can read them.
    #[test]
    fn a_user_message_decodes_the_machinery_flags() {
        let message: UserMsg = serde_json::from_str(
            r#"{"message":{"content":[]},"isMeta":true,"isCompactSummary":true}"#,
        )
        .expect("a user message decodes");
        assert!(message.is_meta);
        assert!(message.is_compact_summary);
        assert!(!message.is_synthetic);
    }

    #[test]
    fn local_command_markers_are_stripped_and_marker_only_messages_vanish() {
        assert_eq!(
            strip_local_command_metadata("<command-name>compact</command-name>hi").as_deref(),
            Some("hi")
        );
        assert_eq!(
            strip_local_command_metadata(
                "<command-name>usage</command-name><local-command-stdout>x</local-command-stdout>"
            ),
            None
        );
        // An unclosed marker is left alone rather than eating the rest.
        let unclosed = "<command-name>oops";
        assert_eq!(strip_marker_tags(unclosed), unclosed);
    }

    #[test]
    fn markdown_escape_outgrows_the_fences_inside_it() {
        assert_eq!(markdown_escape("plain"), "```\nplain\n```");
        assert_eq!(markdown_escape("```\ninner\n```"), "````\n```\ninner\n```\n````");
    }

    #[test]
    fn the_read_view_is_rebuilt_from_the_structured_output() {
        assert_eq!(numbered_read_view("a\nb\n", 1, None), "1\ta\n2\tb");
        assert_eq!(numbered_read_view("a\nb", 12, None), "12\ta\n13\tb");
        assert_eq!(
            numbered_read_view("a", 1, Some((1, 40))),
            "1\ta\n[File truncated: showing 1 of 40 lines]"
        );
    }

    #[test]
    fn a_logged_out_run_is_recognised_from_its_success_result() {
        let result = ResultMsg {
            subtype: "success".into(),
            result: "Not logged in · Please run /login".into(),
            ..ResultMsg::default()
        };
        assert!(is_login_required_result(&result.result));
        assert_eq!(turn_outcome(&result, false), TurnOutcome::AuthRequired);
    }

    #[test]
    fn cumulative_usage_falls_back_to_the_previous_snapshot() {
        let mut snapshot = TokenSnapshot::default();
        snapshot.merge(&json!({
            "input_tokens": 2,
            "cache_read_input_tokens": 11_474,
            "cache_creation_input_tokens": 6_721,
            "output_tokens": 4,
        }));
        assert_eq!(snapshot.used(), 2 + 11_474 + 6_721 + 4);
        // A `message_delta` carries only output_tokens: everything else keeps
        // its previous value instead of collapsing to zero.
        snapshot.merge(&json!({ "output_tokens": 9 }));
        assert_eq!(
            snapshot,
            TokenSnapshot { input: 2, cache_read: 11_474, cache_creation: 6_721, output: 9 }
        );
    }

    #[test]
    fn the_context_window_prefers_the_authoritative_model_usage() {
        let model_usage = json!({
            "claude-haiku-4-5": { "contextWindow": 200_000 },
            "claude-opus-5[1m]": { "contextWindow": 1_000_000 },
        });
        assert_eq!(
            context_window_from_model_usage(&model_usage, "claude-opus-5[1m]"),
            Some(ContextWindowReport { window: 1_000_000, exact: true })
        );
        // An id spelled differently still resolves to the turn's real window
        // — flagged as the fallback it is.
        assert_eq!(
            context_window_from_model_usage(&model_usage, "opus"),
            Some(ContextWindowReport { window: 1_000_000, exact: false })
        );
        assert_eq!(context_window_from_model_usage(&json!({}), "opus"), None);
        assert_eq!(infer_context_window("claude-opus-5[1m]"), 1_000_000);
    }

    /// #EXP-1791: every Claude 5 id (what `system.init` reports for the
    /// `opus`/`fable`/`haiku` aliases, and the retired Sonnet) and every bare alias is the
    /// 1M window; only an older generation without `[1m]` is 200k.
    #[test]
    fn the_guessed_context_window_knows_the_claude_5_family() {
        for model in [
            "claude-opus-5-6",
            "claude-opus-5-5",
            "claude-fable-5-2",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-sonnet-5",
            "opus",
            "default",
            "claude-opus-4-6[1m]",
            "claude-sonnet-4-5-20250929[1m]",
        ] {
            assert_eq!(infer_context_window(model), CONTEXT_WINDOW_1M, "{model}");
        }
        for model in [
            "claude-opus-4-6",
            "claude-sonnet-4-5-20250929",
            "claude-3-5-sonnet-20241022",
            "claude-haiku-4-5",
        ] {
            assert_eq!(infer_context_window(model), CONTEXT_WINDOW_200K, "{model}");
        }
    }

    /// EXP-1134: the host asks for the name and persists it; a blank or
    /// missing title names nothing.
    #[test]
    fn the_session_title_request_persists_and_its_answer_normalises() {
        assert_eq!(
            generate_session_title("fix the login bug"),
            json!({ "subtype": "generate_session_title", "description": "fix the login bug", "persist": true })
        );
        assert_eq!(
            generated_session_title(&json!({ "title": "  Fix login\nbug " })).as_deref(),
            Some("Fix login bug")
        );
        assert_eq!(generated_session_title(&json!({ "title": "  " })), None);
        assert_eq!(generated_session_title(&json!({ "title": null })), None);
        assert_eq!(generated_session_title(&json!({})), None);
    }

    #[test]
    fn the_usage_markdown_renders_the_plan_windows() {
        let rendered = render_usage_markdown(&json!({
            "session": { "total_cost_usd": 1.239 },
            "rate_limits": {
                "five_hour": { "utilization": 4.4, "resets_at": "2026-09-06T18:00:00Z" },
                "seven_day": { "utilization": null },
                "seven_day_opus": null,
            },
        }));
        assert_eq!(
            rendered,
            "**Usage**\n- Session cost: $1.24\n- 5-hour limit: 4% used (resets 2026-09-06T18:00:00Z)"
        );
        assert_eq!(
            render_usage_markdown(&json!({})),
            "**Usage**\n- No plan limits reported for this account."
        );
    }

    #[test]
    fn the_stop_reason_table_puts_a_refusal_before_the_subtype() {
        let refusal = ResultMsg {
            subtype: "error_during_execution".into(),
            stop_reason: Some("refusal".into()),
            ..ResultMsg::default()
        };
        assert_eq!(turn_outcome(&refusal, true), TurnOutcome::Refusal);
        let plain = ResultMsg { subtype: "success".into(), ..ResultMsg::default() };
        assert_eq!(turn_outcome(&plain, true), TurnOutcome::Cancelled);
        assert_eq!(turn_outcome(&plain, false), TurnOutcome::EndTurn);
        let max_tokens = ResultMsg {
            subtype: "success".into(),
            stop_reason: Some("max_tokens".into()),
            ..ResultMsg::default()
        };
        assert_eq!(turn_outcome(&max_tokens, false), TurnOutcome::MaxTokens);
        let max_turns = ResultMsg { subtype: "error_max_turns".into(), ..ResultMsg::default() };
        assert_eq!(turn_outcome(&max_turns, false), TurnOutcome::MaxTurnRequests);
    }

    #[test]
    fn a_cache_replayed_turn_forwards_its_result_text() {
        let replayed = ResultMsg {
            subtype: "success".into(),
            result: "Already answered from cache".into(),
            usage: json!({ "output_tokens": 0 }),
            ..ResultMsg::default()
        };
        assert!(should_forward_result(false, false, &replayed));
        // Text already streamed as assistant chunks is never repeated.
        assert!(!should_forward_result(false, true, &replayed));
        // …unless the turn was a local-only command, whose output IS the result.
        assert!(should_forward_result(true, true, &replayed));
        let normal = ResultMsg {
            subtype: "success".into(),
            result: "hi".into(),
            usage: json!({ "output_tokens": 4 }),
            ..ResultMsg::default()
        };
        assert!(!should_forward_result(false, false, &normal));
    }

    #[test]
    fn an_mcp_command_prompt_is_rewritten_to_the_cli_spelling() {
        assert_eq!(
            prompt_to_claude("/mcp:exponential:issues_get EXP-1"),
            "/exponential:issues_get (MCP) EXP-1"
        );
        assert_eq!(prompt_to_claude("/mcp:exponential:list"), "/exponential:list (MCP)");
        assert_eq!(prompt_to_claude("/compact"), "/compact");
        assert!(is_usage_command("  /usage "));
        assert!(!is_usage_command("/usage limits"));
        assert!(LOCAL_ONLY_COMMANDS.contains(&"/context"));
    }

    /// #FEED-337: only the `failed` servers of an `init` are reconnected.
    #[test]
    fn only_failed_mcp_servers_are_named() {
        let servers = serde_json::json!([
            { "name": "exponential", "status": "failed" },
            { "name": "codemode", "status": "connected" },
            { "name": "x", "status": "pending" },
            { "status": "failed" },
        ]);
        assert_eq!(failed_mcp_servers(Some(&servers)), vec!["exponential".to_string()]);
        assert!(failed_mcp_servers(None).is_empty());
        assert_eq!(mcp_reconnect("exponential"), serde_json::json!({ "subtype": "mcp_reconnect", "serverName": "exponential" }));
    }
}
