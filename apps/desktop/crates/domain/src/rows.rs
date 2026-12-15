//! Typed row structs for the synced shapes (masterplan-v3 §5.1/§5.5), one
//! per Electric shape, hydrated from the sync store's snake_case JSON objects.
//!
//! #EXP-2417: the structs are GENERATED (`rows.generated.rs`, `include!`d
//! below) from the rows manifest `packages/domain-contract/fixtures/rows.json`
//! + the Rust overrides `packages/domain-contract/rows-rust.json` (type
//! defaults, presets, per-column overrides); this file keeps the hand-written
//! impls, hydration helpers and the non-row types. Regenerate with
//! `bun run --filter @exp/domain-contract generate`.
//!
//! Hydration rules (§5.5):
//! * Values arrive as heterogeneous JSON scalars (SQLite TEXT re-wrapped, but
//!   also bare numbers/bools straight off the wire) — numeric/bool fields use
//!   the [`crate::hydrate`] tolerant deserializers, never strict types.
//! * Enum fields deserialize tolerantly ([`crate::enums`]): an unknown value
//!   becomes `Unknown`, never a dropped row.
//! * Only the primary key and identity-critical fields are required; every
//!   other column is `Option` so a partial row degrades gracefully. A row
//!   that fails hydration is caught and logged by the collections layer,
//!   never at apply (§5.5).
//! * Timestamps/dates stay ISO strings; parse at the UI edge if needed.
//!
//! Column sets come from the same manifest as `sync::shapes::SHAPES` (the
//! §5.4 known-column allowlists): no `email` on [`IssueSubscriber`] (PII stays
//! server-side).
//!
//! EXP-1294: the session tree is [`SessionRow`] (+
//! [`SessionIssueRow`], [`MessageRow`]) and every pull request is a
//! [`PullRequestRow`] (+ [`PullRequestIssueRow`]); [`Issue`] carries no PR or
//! branch column any more.

use serde::Deserialize;

use crate::enums::{IssuePriority, IssueStatus};
pub use crate::sealed::SealState;
use crate::hydrate::{
    tolerant_bool_or_false, tolerant_i64, tolerant_id_list, tolerant_opt_bool, tolerant_opt_f64,
    tolerant_opt_i64, tolerant_opt_id_list, tolerant_opt_json, tolerant_opt_raw_json,
};
pub use crate::hydrate::RawJson;

// #EXP-2417: the row structs, generated from rows.json + rows-rust.json
// (`bun run --filter @exp/domain-contract generate`).
include!("rows.generated.rs");

impl Team {
    /// The estimate scale, `"none"` for pre-column rows and unknown values
    /// (a newer server's scale reads as off rather than as a stray label).
    pub fn estimation(&self) -> &str {
        match self.estimation_type.as_deref() {
            Some(value) if crate::contract::ISSUE_ESTIMATION_VALUES.contains(&value) => value,
            _ => crate::contract::ISSUE_ESTIMATION_NONE,
        }
    }

    /// Optimistic local row built from a mutation's own response (EXP-470) —
    /// identity fields only; everything else stays `None` (degrading like a
    /// pre-column row) until the Electric echo overwrites it.
    pub fn seeded(id: impl Into<String>, name: impl Into<String>, slug: Option<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            slug,
            previous_slugs: Vec::new(),
            icon_url: None,
            pr_opened_status_id: None,
            pr_opened_automation: None,
            pr_merged_status_id: None,
            pr_merged_automation: None,
            end_sessions_on_merge: None,
            yolo_mode: None,
            merge_mode: None,
            estimation_type: None,
            time_zone: None,
            lead_assistant_id: None,
            created_at: None,
            updated_at: None,
        }
    }
}

impl Team {
    /// EXP-711: whether a merged PR ends this team's live coding sessions.
    /// A row synced before the column existed reads as enabled (the server
    /// default), so only an explicit `false` keeps sessions running.
    pub fn ends_sessions_on_merge(&self) -> bool {
        self.end_sessions_on_merge != Some(false)
    }

    /// EXP-1105: whether the team runs in yolo mode. Only an explicit `true`
    /// turns it on; pre-column rows read as off (the server default).
    pub fn yolo_mode(&self) -> bool {
        self.yolo_mode == Some(true)
    }

    /// #EXP-1710: the team's merge mode (contract `teamMergeMode`); a
    /// pre-column row or an unknown value reads `auto` (the server default).
    pub fn merge_mode(&self) -> &str {
        match self.merge_mode.as_deref() {
            Some(crate::contract::TEAM_MERGE_MODE_APPROVAL) => crate::contract::TEAM_MERGE_MODE_APPROVAL,
            _ => crate::contract::TEAM_MERGE_MODE_AUTO,
        }
    }
}

impl Board {
    /// Optimistic local row from a mutation response (EXP-470) — see
    /// [`Team::seeded`]. Callers set the optional fields they know.
    pub fn seeded(
        id: impl Into<String>,
        team_id: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            team_id: team_id.into(),
            name: name.into(),
            slug: None,
            prefix: None,
            previous_slugs: Vec::new(),
            previous_prefixes: Vec::new(),
            color: None,
            icon: None,
            repository_id: None,
            default_branch: None,
            sort_order: None,
            created_at: None,
            updated_at: None,
        }
    }
}

fn default_priority() -> IssuePriority {
    IssuePriority::None
}

impl RepositoryRow {
    /// `github` | `ecode` (absent = github, the older rows).
    pub fn provider(&self) -> &str {
        self.provider.as_deref().unwrap_or("github")
    }

    /// The branch the repo page and new chats start from.
    pub fn effective_default_branch(&self) -> &str {
        self.default_branch_override.as_deref().or(self.default_branch.as_deref()).unwrap_or("main")
    }
}

/// Display fallback for a user id whose [`User`] row didn't sync: a referenced
/// id can resolve to no local row (the user's row hasn't synced yet, or the
/// account was deleted). Rather than leak the raw id (or a misleading
/// "Someone"), show `Member <LAST4>` — the uppercased last four chars of the
/// id.
pub fn member_fallback_label(user_id: &str) -> String {
    let chars: Vec<char> = user_id.chars().collect();
    let start = chars.len().saturating_sub(4);
    let tail: String = chars[start..].iter().collect();
    format!("Member {}", tail.to_uppercase())
}

fn default_comment_audience() -> String {
    crate::contract::COMMENT_AUDIENCE_TEAM.to_string()
}

/// `audience` hydrates tolerantly: a missing key, an explicit `null` (a
/// store row healed before its refetch landed) or an empty string all read
/// as `team`.
fn comment_audience<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<String> = Option::deserialize(deserializer)?;
    Ok(value
        .filter(|audience| !audience.is_empty())
        .unwrap_or_else(default_comment_audience))
}

impl Comment {
    /// SLOP-4: a widget reporter's own words (source `reporter`, no author).
    pub fn is_from_reporter(&self) -> bool {
        self.source.as_deref() == Some(crate::contract::COMMENT_SOURCE_REPORTER)
    }

    /// SLOP-4: a member's comment that was emailed to the reporter.
    pub fn is_to_reporter(&self) -> bool {
        self.audience == crate::contract::COMMENT_AUDIENCE_REPORTER
    }
}

/// #NEW-49: one entry of `sessions.watching` (eagent wakeups.json WATCH
/// EVENTS; TS `SessionWatching`). `kind` = session | pr_checks | pr_closed |
/// issue_status | at, kept verbatim (an unknown kind still names itself).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWatch {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub subject_id: Option<String>,
    pub label: String,
    #[serde(default)]
    pub at: Option<String>,
    /// #EXP-2443: when the watch was set (ISO; absent on rows synced before).
    #[serde(default)]
    pub created_at: Option<String>,
}

/// #EXP-1943: the fields of `sessions.voice_call` the UI reads (TS
/// `TreeVoiceCall`; the jsonb keeps its own camelCase).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCall {
    pub started_at: String,
    pub segment_started_at: String,
    /// `None` = the call is running.
    #[serde(default)]
    pub ended_at: Option<String>,
    /// The ended segments' total (a resume adds one).
    #[serde(default)]
    pub duration_ms: f64,
}

impl SessionRow {
    /// A tree root (no parent).
    pub fn is_root(&self) -> bool {
        self.parent_id.as_deref().is_none_or(str::is_empty)
    }

    /// NEW-2: the derived kind ([`crate::session_kind::session_kind_of`]).
    pub fn session_kind(&self) -> &'static str {
        crate::session_kind::session_kind_of(self.agent_id.as_deref())
    }

    /// An agent's conversation session (`agent_id` set; never the `kind`
    /// shim).
    pub fn is_agent(&self) -> bool {
        self.session_kind() == crate::contract::SESSION_KIND_AGENT
    }

    /// VAPP-110: a member's app EDITOR session (`app_id` set): no chat,
    /// like an agent's conversation (`partitionChats` skips both).
    pub fn is_app_editor(&self) -> bool {
        self.app_id.as_deref().is_some_and(|id| !id.is_empty())
    }

    /// EXP-1341: a persistent session (an agent's conversation): it idles
    /// instead of ending and its device revives it ([`crate::session_kind`]).
    pub fn is_persistent(&self) -> bool {
        crate::session_kind::is_persistent(self.agent_id.as_deref())
    }

    /// A chat session (root or child): every kind that is not `agent`.
    pub fn is_chat(&self) -> bool {
        !self.is_agent()
    }

    pub fn is_ended(&self) -> bool {
        self.status.as_deref() == Some(crate::contract::SESSION_STATUS_ENDED)
    }

    pub fn is_queued(&self) -> bool {
        self.status_is(crate::contract::SESSION_STATUS_QUEUED)
    }

    /// `status` equals the contract `sessionStatus` value.
    pub fn status_is(&self, status: &str) -> bool {
        self.status.as_deref() == Some(status)
    }

    /// EXP-1374: an INTERRUPTION its device continues by itself — `blocked`
    /// names `device_offline` | `restarted` with `resume: true` (the run
    /// was mid-turn). The kind, else `None`.
    pub fn continue_interruption(&self) -> Option<&str> {
        let blocked = self.blocked.as_ref()?;
        let kind = blocked.get("kind")?.as_str()?;
        let resume = blocked.get("resume").and_then(serde_json::Value::as_bool) == Some(true);
        (resume && matches!(kind, "device_offline" | "restarted")).then_some(kind)
    }

    /// Hosted by this steer device.
    pub fn on_device(&self, device_id: &str) -> bool {
        self.device_id.as_deref() == Some(device_id)
    }

    /// Not ended (queued, running or idle).
    pub fn is_live(&self) -> bool {
        !self.is_ended()
    }

    /// The tree's root id: `root_id`, else the row itself.
    pub fn root_id_or_self(&self) -> &str {
        self.root_id
            .as_deref()
            .filter(|root| !root.is_empty())
            .unwrap_or(&self.id)
    }

    /// The stored title, trimmed; `None` when unset or blank.
    pub fn explicit_title(&self) -> Option<&str> {
        self.title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
    }
}

/// A text column where SQL NULL / absent / not a string reads as `""`.
fn null_as_empty<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = <Option<serde_json::Value> as Deserialize>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) => text,
        _ => String::new(),
    })
}

impl MessageRow {
    /// EXP-1459: why this row's sealed content stays locked here.
    pub fn locked(&self) -> Option<crate::sealed::LockedReason> {
        crate::sealed::locked_reason(self.seal)
    }

    /// The card's `kind` (`question`, `plan`, `session`, …); `None` for a
    /// plain message (or a card without a string kind).
    pub fn card_kind(&self) -> Option<&str> {
        self.card.as_ref()?.get("kind")?.as_str()
    }

    pub fn body_text(&self) -> &str {
        self.body.as_deref().unwrap_or_default()
    }

    pub fn is_from_user(&self) -> bool {
        self.author_kind.as_deref() == Some(crate::contract::MESSAGE_AUTHOR_KIND_USER)
    }

    /// A person's message the device has not consumed yet.
    pub fn is_queued(&self) -> bool {
        self.is_from_user() && self.consumed_at.as_deref().is_none_or(str::is_empty)
    }
}

impl PullRequestRow {
    pub fn is_open(&self) -> bool {
        self.state.as_deref() == Some(crate::contract::PR_STATE_OPEN)
    }

    pub fn is_merged(&self) -> bool {
        self.state.as_deref() == Some(crate::contract::PR_STATE_MERGED)
    }

    pub fn is_closed(&self) -> bool {
        self.state.as_deref() == Some(crate::contract::PR_STATE_CLOSED)
    }
}

/// NEW-2: `agents` shape row: a team agent DEFINITION (never a session).
/// The server-only `instructions` and `trigger_state` never sync (tRPC
/// `agents.get`). Named `AgentDefRow` so it never clashes with the Agents
/// list's [`crate::session_tree::AgentRow`].
///
/// #EXP-1730 (one-tree model): the runner defaults (`device_id`, `cli`,
/// `account`, `model`) are read ONLY from the jsonb `defaults` column
/// (`{deviceId, cli, account, model}`, domain `AgentDefaults`); the legacy
/// columns of the same names are never decoded (`AgentDefWire`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "AgentDefWire")]
pub struct AgentDefRow {
    pub id: String,
    pub team_id: Option<String>,
    pub name: Option<String>,
    /// An icon concept (contract `boardIcon`); `None` = the generic glyph.
    pub icon: Option<String>,
    /// `#rrggbb`.
    pub color: Option<String>,
    /// jsonb `AgentTrigger[]` (`{id, enabled, kind: schedule, cron, tz?}` |
    /// `{id, enabled, kind: event, name}`); the SERVER fires them.
    pub triggers: Option<serde_json::Value>,
    /// `defaults.deviceId` (empty = none).
    pub device_id: Option<String>,
    /// `defaults.cli`.
    pub cli: Option<String>,
    /// `defaults.account`.
    pub account: Option<String>,
    /// `defaults.model`.
    pub model: Option<String>,
    /// #EXP-1656: the team skills every run of this agent starts with
    /// (jsonb `string[]`; `null` = none).
    pub skill_ids: Vec<String>,
    /// #EXP-1793 (agent-settings.json `mcpRow`): the team MCP servers every
    /// run of this agent starts with (jsonb `string[]`, default `[]`).
    pub mcp_server_ids: Vec<String>,
    /// #EXP-1847 (agent-settings.json `voice`): the agent's own voice
    /// (jsonb `{language?, clipId?, clipName?, transcript?, wakePhrase?}`,
    /// `{}` / null / garbage = the member's).
    pub voice: crate::agent_settings::AgentVoice,
    pub owner_id: Option<String>,
    pub sort_order: Option<f64>,
    /// S-3: contract `agentRole` (`assistant` | `agent`); an old row without
    /// it is a team agent.
    pub role: String,
    /// #EXP-1383: when the instructions TEXT last changed (chats.json
    /// `agentHint`).
    pub instructions_updated_at: Option<String>,
    /// #EXP-1990 (agent-settings.json `groupChat`): a team agent's ONE chat
    /// for the whole team (a session root); `None` = none yet, or the
    /// server switch is off. Read through
    /// [`crate::agent_settings::agent_chat_of`].
    pub group_chat_id: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

impl From<AgentDefWire> for AgentDefRow {
    fn from(wire: AgentDefWire) -> Self {
        let pick = |key: &str| -> Option<String> {
            wire.defaults
                .as_ref()
                .and_then(|defaults| defaults.get(key))
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        let (device_id, cli, account, model) = (pick("deviceId"), pick("cli"), pick("account"), pick("model"));
        AgentDefRow {
            id: wire.id,
            team_id: wire.team_id,
            name: wire.name,
            icon: wire.icon,
            color: wire.color,
            triggers: wire.triggers,
            device_id,
            cli,
            account,
            model,
            skill_ids: wire.skill_ids,
            mcp_server_ids: wire.mcp_server_ids,
            voice: crate::agent_settings::AgentVoice::from_value(wire.voice.as_ref()),
            owner_id: wire.owner_id,
            sort_order: wire.sort_order,
            role: wire.role,
            instructions_updated_at: wire.instructions_updated_at,
            group_chat_id: wire.group_chat_id.filter(|id| !id.is_empty()),
            created_at: wire.created_at,
            updated_at: wire.updated_at,
        }
    }
}

fn default_agent_role() -> String {
    crate::contract::AGENT_ROLE_AGENT.to_string()
}

/// `null` / absent / not a string = a team agent.
fn tolerant_agent_role<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = <Option<serde_json::Value> as Deserialize>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(role)) if !role.is_empty() => role,
        _ => default_agent_role(),
    })
}

impl AgentDefRow {
    /// S-3: the member's Assistant (`role = assistant`).
    pub fn is_assistant(&self) -> bool {
        self.role == crate::contract::AGENT_ROLE_ASSISTANT
    }

    /// The agent's triggers (`[]` when absent or not an array).
    pub fn trigger_list(&self) -> Vec<serde_json::Value> {
        match &self.triggers {
            Some(serde_json::Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        }
    }
}

impl DesignSystemRow {
    /// The draft, when there is one (a JSON null, or anything but an
    /// object, reads as none).
    pub fn draft_document(&self) -> Option<&serde_json::Value> {
        self.draft.as_ref().filter(|draft| draft.is_object())
    }

    pub fn has_draft(&self) -> bool {
        self.draft_document().is_some()
    }

    pub fn published(&self) -> i64 {
        self.published_version.unwrap_or(0).max(0)
    }
}

fn tolerant_json<'de, D>(deserializer: D) -> Result<serde_json::Value, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(tolerant_opt_json(deserializer)?.unwrap_or(serde_json::Value::Null))
}

impl DeviceRow {
    /// String-array view of a jsonb column (`agents`/`caps`/…).
    fn string_list(value: &Option<serde_json::Value>) -> Vec<String> {
        value
            .as_ref()
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn agent_ids(&self) -> Vec<String> {
        Self::string_list(&self.agents)
    }

    pub fn unauthed_agent_ids(&self) -> Vec<String> {
        Self::string_list(&self.unauthed_agents)
    }

    /// Whether the machine advertises `cap` (a NULL column advertises none).
    pub fn has_cap(&self, cap: &str) -> bool {
        Self::string_list(&self.caps).iter().any(|item| item == cap)
    }

    /// EXP-749: the machine's ACP-ready agents. A NULL/unparseable column
    /// folds to EMPTY: every build a client can reach advertises the list, so
    /// silence is "nothing here speaks ACP", not a licence to assume.
    pub fn acp_agent_ids(&self) -> Vec<String> {
        let Some(list) = self.acp_agents.as_ref().and_then(|value| value.as_array()) else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    }

    /// EXP-773: whether `agent` CANNOT run a coding session on this machine
    /// — it is runnable there, but absent from the ACP-ready list, and the
    /// engine is the only transport. An agent this device cannot run at all
    /// is not this note's business: the launch gate names that failure
    /// instead.
    pub fn agent_cannot_run_session(&self, agent: &str) -> bool {
        let acp = self.acp_agent_ids();
        self.agent_ids().iter().any(|id| id == agent) && !acp.iter().any(|id| id == agent)
    }

    pub fn cap_ids(&self) -> Vec<String> {
        Self::string_list(&self.caps)
    }

    pub fn is_server(&self) -> bool {
        self.kind.as_deref() == Some("server")
    }

    /// #EXP-2746: a phone running sessions with its on-device model.
    pub fn is_phone(&self) -> bool {
        self.kind.as_deref() == Some("phone")
    }

    /// FEED-33: shared with at least one team.
    pub fn is_shared(&self) -> bool {
        !self.shared_team_ids.is_empty()
    }

    /// FEED-33: shared with `team_id` specifically.
    pub fn is_shared_with(&self, team_id: &str) -> bool {
        self.shared_team_ids.iter().any(|id| id == team_id)
    }

    /// #EXP-2161: members of `team_id` may run their Assistant here.
    pub fn is_assistant_team(&self, team_id: &str) -> bool {
        self.assistant_team_ids.iter().any(|id| id == team_id)
    }

    /// #EXP-2161: a member space's row (never a device of any list).
    pub fn is_space(&self) -> bool {
        !crate::member_space::is_listed(self)
    }

    /// #EXP-1440: one of the caller's OWN machines may run a team's sessions
    /// when it is personal (shared with no team) or shared with that team; a
    /// machine shared only with other teams is theirs (web
    /// `session-device-move.ts` `deviceUsableInTeam`).
    pub fn is_usable_in_team(&self, team_id: &str) -> bool {
        !self.is_shared() || self.is_shared_with(team_id)
    }

    /// EXP-484: this machine's account row for `agent` (`claude`/`codex`/
    /// `codex`), still as the raw wire object — `domain` deliberately does not
    /// depend on `coding`, so the typed shape stays there and callers
    /// deserialize what they need.
    pub fn agent_account(&self, agent: &str) -> Option<&serde_json::Value> {
        Self::agent_entry(&self.agent_accounts, agent)
    }

    /// EXP-484: its usage snapshot for `agent`.
    pub fn agent_usage_for(&self, agent: &str) -> Option<&serde_json::Value> {
        Self::agent_entry(&self.agent_usage, agent)
    }

    fn agent_entry<'a>(
        column: &'a Option<serde_json::Value>,
        agent: &str,
    ) -> Option<&'a serde_json::Value> {
        column
            .as_ref()?
            .as_object()?
            .get(agent)
            .filter(|entry| entry.is_object())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// EXP-824: media rows hydrate their probed duration (a quoted wire int
    /// too) and the poster marker; a partial row still hydrates with both
    /// absent.
    #[test]
    fn attachment_row_hydrates_media_fields_tolerantly() {
        let row: Attachment = serde_json::from_value(json!({
            "id": "att-1",
            "board_id": "b-1",
            "content_type": "video/mp4",
            "duration_ms": "154000",
            "poster_storage_key": "posters/att-1.jpg",
        }))
        .unwrap();
        assert_eq!(row.board_id.as_deref(), Some("b-1"));
        assert_eq!(row.duration_ms, Some(154_000));
        assert_eq!(row.poster_storage_key.as_deref(), Some("posters/att-1.jpg"));
        let narrow: Attachment = serde_json::from_value(json!({ "id": "att-2" })).unwrap();
        assert_eq!(narrow.duration_ms, None);
        assert_eq!(narrow.poster_storage_key, None);
        assert_eq!(narrow.board_id, None);
        assert_eq!(narrow.as_file, None);
    }

    /// EXP-1247: the file-mode marker hydrates from every wire form.
    #[test]
    fn attachment_row_hydrates_as_file_tolerantly() {
        for (wire, want) in [(json!(true), Some(true)), (json!("t"), Some(true)), (json!("false"), Some(false))] {
            let row: Attachment = serde_json::from_value(json!({ "id": "a", "as_file": wire })).unwrap();
            assert_eq!(row.as_file, want);
        }
    }

    #[test]
    fn device_row_hydrates_tolerantly_and_lists_agents() {
        // jsonb columns arrive TEXT-stored (§5.5) — string forms must
        // re-parse; wire ints may be quoted.
        let row: DeviceRow = serde_json::from_value(json!({
            "id": "row-1",
            "user_id": "u-1",
            "device_id": "dev-1",
            "label": "buildbox",
            "kind": "server",
            "agents": "[\"claude\",\"codex\"]",
            "caps": ["actions", "resume"],
            "launch_defaults": "{\"defaultAgent\":\"codex\"}",
            "active_sessions": "2",
            "last_seen_at": "2026-08-11T10:00:00.000Z",
        }))
        .unwrap();
        assert!(row.is_server());
        assert_eq!(row.agent_ids(), vec!["claude", "codex"]);
        assert_eq!(row.cap_ids(), vec!["actions", "resume"]);
        assert_eq!(
            row.launch_defaults.as_ref().unwrap()["defaultAgent"],
            "codex"
        );
        assert_eq!(row.active_sessions, Some(2));
        // A minimal (partial) row still hydrates.
        let narrow: DeviceRow = serde_json::from_value(json!({"id": "row-2"})).unwrap();
        assert!(!narrow.is_server());
        assert!(narrow.agent_ids().is_empty());
        assert!(!narrow.is_shared());
    }

    /// #EXP-1440: personal -> usable, shared with the team -> usable, shared
    /// only with another team -> not usable.
    #[test]
    fn device_row_is_usable_in_team_unless_another_team_owns_it() {
        let row = |shares: &[&str]| DeviceRow {
            shared_team_ids: shares.iter().map(|id| id.to_string()).collect(),
            ..serde_json::from_value(json!({ "id": "d-1" })).unwrap()
        };
        assert!(row(&[]).is_usable_in_team("team-1"));
        assert!(row(&["team-1"]).is_usable_in_team("team-1"));
        assert!(row(&["team-2", "team-1"]).is_usable_in_team("team-1"));
        assert!(!row(&["team-2"]).is_usable_in_team("team-1"));
    }

    /// EXP-878: a draft row hydrates from the wire with every optional
    /// absent, and `label_ids` takes the same `uuid[]` cell forms
    /// `shared_team_ids` does.
    #[test]
    fn issue_draft_row_hydrates_sparsely_and_parses_label_ids() {
        let bare: IssueDraftRow = serde_json::from_value(serde_json::json!({
            "id": "d-1",
        }))
        .expect("bare draft hydrates");
        assert_eq!(bare.title, None);
        assert_eq!(bare.priority, None);
        assert!(bare.label_ids.is_empty());

        let full: IssueDraftRow = serde_json::from_value(serde_json::json!({
            "id": "d-1",
            "user_id": "u-1",
            "team_id": "t-1",
            "board_id": "b-1",
            "title": "Ship it",
            "description": "Body",
            "status_id": "s-1",
            "priority": "high",
            "assignee_id": "u-2",
            // The Postgres array literal, exactly like devices.shared_team_ids.
            "label_ids": "{l-1,l-2}",
            "due_date": "2026-09-14",
            "session_id": "th-1",
        }))
        .expect("full draft hydrates");
        assert_eq!(full.label_ids, vec!["l-1", "l-2"]);
        // EXP-1294: the draft's session root (absent = files into none).
        assert_eq!(full.session_id.as_deref(), Some("th-1"));
        assert_eq!(bare.session_id, None);
        assert_eq!(full.priority, Some(IssuePriority::High));
        assert_eq!(full.due_date.as_deref(), Some("2026-09-14"));

        // A JSON array and a null cell hydrate too — never a dropped row.
        let json_array: IssueDraftRow = serde_json::from_value(serde_json::json!({
            "id": "d-2",
            "label_ids": ["l-9"],
        }))
        .expect("json array hydrates");
        assert_eq!(json_array.label_ids, vec!["l-9"]);
        let null_cell: IssueDraftRow = serde_json::from_value(serde_json::json!({
            "id": "d-3",
            "label_ids": serde_json::Value::Null,
        }))
        .expect("null hydrates");
        assert!(null_cell.label_ids.is_empty());
    }

    /// FEED-33: `shared_team_ids` is a `uuid[]`: the wire cell is the
    /// Postgres array literal as a string; a JSON array, null and garbage
    /// hydrate too (the last two as private).
    #[test]
    fn device_row_hydrates_shared_team_ids_from_every_wire_form() {
        let row: DeviceRow = serde_json::from_value(json!({
            "id": "row-1",
            "shared_team_ids": "{team-1,team-2}",
        }))
        .unwrap();
        assert_eq!(row.shared_team_ids, vec!["team-1", "team-2"]);
        assert!(row.is_shared());
        assert!(row.is_shared_with("team-2"));
        assert!(!row.is_shared_with("team-3"));

        let one: DeviceRow = serde_json::from_value(json!({
            "id": "row-1",
            "shared_team_ids": "{\"team-1\"}",
        }))
        .unwrap();
        assert_eq!(one.shared_team_ids, vec!["team-1"]);

        let json_array: DeviceRow = serde_json::from_value(json!({
            "id": "row-1",
            "shared_team_ids": ["team-1"],
        }))
        .unwrap();
        assert_eq!(json_array.shared_team_ids, vec!["team-1"]);

        for cell in [json!("{}"), json!(null), json!("garbage"), json!(7)] {
            let row: DeviceRow = serde_json::from_value(json!({
                "id": "row-1",
                "shared_team_ids": cell,
            }))
            .unwrap();
            assert!(!row.is_shared(), "{cell} must read as private");
        }
    }

    /// EXP-484: the two agent-status columns hydrate through the same
    /// TEXT-stored tolerance as every other jsonb, and the accessors read
    /// one agent out (an absent/garbage column is simply nothing to show).
    #[test]
    fn device_row_reads_agent_accounts_and_usage() {
        let row: DeviceRow = serde_json::from_value(json!({
            "id": "row-1",
            "agent_accounts": "{\"claude\":{\"signedIn\":true,\"email\":\"dev@acme.test\",\"plan\":\"max\"},\"codex\":{\"signedIn\":false}}",
            "agent_usage": {"claude": {"fetchedAt": "2026-08-28T10:00:00.000Z", "stale": false, "windows": [{"key": "session", "label": "5h", "percent": 42}]}},
            "agent_usage_at": "2026-08-28T10:00:00.000Z",
        }))
        .unwrap();
        assert_eq!(
            row.agent_account("claude").unwrap()["email"],
            "dev@acme.test"
        );
        assert_eq!(row.agent_account("codex").unwrap()["signedIn"], false);
        assert_eq!(row.agent_account("gemini"), None);
        assert_eq!(
            row.agent_usage_for("claude").unwrap()["windows"][0]["percent"],
            42
        );
        assert_eq!(row.agent_usage_for("codex"), None);
        assert_eq!(row.agent_usage_at.as_deref(), Some("2026-08-28T10:00:00.000Z"));

        // A partial row (or a garbage column) reads as nothing
        // to render, never a dropped row.
        let narrow: DeviceRow = serde_json::from_value(json!({
            "id": "row-2",
            "agent_accounts": "not json",
        }))
        .unwrap();
        assert_eq!(narrow.agent_account("claude"), None);
        assert_eq!(narrow.agent_usage_for("claude"), None);
    }

    /// EXP-749: the ACP-ready subset. The list is authoritative (EXP-773: an
    /// agent missing from it cannot start a run there at all), and a NULL
    /// column reads as EMPTY — every build a client can reach advertises it.
    #[test]
    fn device_row_reads_acp_agents_and_null_means_none() {
        // TEXT-stored jsonb, like every other list column.
        let row: DeviceRow = serde_json::from_value(json!({
            "id": "row-1",
            "agents": "[\"claude\",\"codex\"]",
            "acp_agents": "[\"claude\"]",
        }))
        .unwrap();
        assert_eq!(row.acp_agent_ids(), vec!["claude".to_string()]);
        assert!(!row.agent_cannot_run_session("claude"));
        assert!(row.agent_cannot_run_session("codex"));
        // An agent the machine cannot run at all is the launch gate's
        // business, not this note.
        assert!(!row.agent_cannot_run_session("nope"));

        // An EMPTY list is a real answer: nothing there speaks ACP.
        let none_ready: DeviceRow = serde_json::from_value(json!({
            "id": "row-2",
            "agents": ["claude"],
            "acp_agents": [],
        }))
        .unwrap();
        assert!(none_ready.acp_agent_ids().is_empty());
        assert!(none_ready.agent_cannot_run_session("claude"));

        // NULL / absent / garbage: the ROW still parses (tolerant decoding),
        // and reads as "nothing here speaks ACP".
        for column in [json!(null), json!("not json"), json!(7)] {
            let row: DeviceRow = serde_json::from_value(json!({
                "id": "row-3",
                "agents": ["claude"],
                "acp_agents": column,
            }))
            .unwrap();
            assert!(row.acp_agent_ids().is_empty());
            assert!(row.agent_cannot_run_session("claude"));
        }
        let missing: DeviceRow = serde_json::from_value(json!({"id": "row-4"})).unwrap();
        assert!(missing.acp_agent_ids().is_empty());
        // Nothing runnable is declared either, so the note still says nothing.
        assert!(!missing.agent_cannot_run_session("claude"));
    }

    #[test]
    fn device_worktree_row_hydrates_its_flags() {
        let row: DeviceWorktreeRow = serde_json::from_value(json!({
            "id": "wt-1",
            "device_row_id": "row-1",
            "repo_full_name": "acme/web",
            "branch": "exp/EXP-7",
            "issue_identifier": "EXP-7",
            "agents": "[\"codex\"]",
            "dirty": "clean",
            "busy": "t",
        }))
        .unwrap();
        assert_eq!(row.busy, Some(true));
        assert!(row.agents.is_some());
        let unmarked: DeviceWorktreeRow =
            serde_json::from_value(json!({"id": "wt-2"})).unwrap();
        assert!(unmarked.agents.is_none());
    }

    /// #EXP-2363: a cloud device row hydrates its TEXT-stored bool and
    /// (big)ints; a partial row (still `creating`, no device row yet) parses
    /// with everything absent, and the server-only columns are ignored.
    #[test]
    fn cloud_device_row_hydrates_tolerantly() {
        let row: CloudDeviceRow = serde_json::from_value(json!({
            "id": "cd-1",
            "user_id": "u-1",
            "device_row_id": "row-1",
            "tier": "m",
            "state": "running",
            "queued": "f",
            "step": null,
            "image_version": "2026.12.1",
            "period_start": "2026-12-01T00:00:00Z",
            "active_seconds": "3600",
            "egress_bytes": "123456789012",
            "disk_bytes": 3200000000i64,
            "last_active_at": "2026-12-03T11:50:00Z",
            "created_at": "2026-12-01T00:00:00Z",
            "updated_at": "2026-12-03T11:50:00Z",
            "host_id": "never-synced",
        }))
        .unwrap();
        assert_eq!(row.tier, "m");
        assert_eq!(row.state, "running");
        assert!(!row.queued);
        assert_eq!(row.step, None);
        assert_eq!(row.active_seconds, Some(3600));
        assert_eq!(row.egress_bytes, Some(123_456_789_012));
        assert_eq!(row.disk_bytes, Some(3_200_000_000));
        assert_eq!(row.device_row_id.as_deref(), Some("row-1"));

        let creating: CloudDeviceRow = serde_json::from_value(json!({
            "id": "cd-2",
            "user_id": "u-1",
            "tier": "s",
            "state": "creating",
            "queued": "t",
            "step": "reserving",
            "device_row_id": null,
        }))
        .unwrap();
        assert!(creating.queued);
        assert_eq!(creating.device_row_id, None);
        assert_eq!(creating.step.as_deref(), Some("reserving"));
        assert_eq!(creating.active_seconds, None);
    }

    /// NEW-2: the three new rows hydrate tolerantly (TEXT-stored jsonb and
    /// numerics, unknown columns ignored); a session's kind derives from
    /// `agent_id`, never the `kind` shim.
    #[test]
    fn new2_rows_hydrate_and_the_kind_derives_from_agent_id() {
        let agent: AgentDefRow = serde_json::from_value(json!({
            "id": "ag-1",
            "team_id": "t-1",
            "name": "Triage",
            "triggers": "[{\"id\":\"tr-1\",\"enabled\":true,\"kind\":\"schedule\",\"cron\":\"0 9 * * 1-5\"}]",
            "sort_order": "1",
            "some_future_column": 7,
        }))
        .unwrap();
        assert_eq!(agent.triggers.as_ref().unwrap()[0]["cron"], "0 9 * * 1-5");
        assert_eq!(agent.trigger_list().len(), 1);
        assert_eq!(agent.sort_order, Some(1.0));
        let event: EventRow = serde_json::from_value(json!({
            "id": "ev-1",
            "name": "issue.created",
            "payload": "{\"issueId\":\"i-1\"}",
            "emitted_by": "server",
        }))
        .unwrap();
        assert_eq!(event.payload.as_ref().unwrap()["issueId"], "i-1");
        let prompt: PromptRow =
            serde_json::from_value(json!({"id": "p-1", "name": "Groom", "body": "never synced"})).unwrap();
        assert_eq!(prompt.name.as_deref(), Some("Groom"));

        let conversation: SessionRow =
            serde_json::from_value(json!({"id": "s-1", "kind": "thread", "agent_id": "ag-1"})).unwrap();
        assert!(conversation.is_agent() && conversation.is_persistent());
        let legacy: SessionRow =
            serde_json::from_value(json!({"id": "s-2", "kind": "agent"})).unwrap();
        assert!(!legacy.is_agent() && !legacy.is_persistent());
        // NEW-8: every legacy column, present (today) or absent (after the
        // drop), hydrates the same row.
        let with: SessionRow = serde_json::from_value(json!({
            "id": "s-3", "kind": "thread", "dispatch": "t", "move_to_device_id": "d-2",
            "handoff_restored_at": "2026-10-01", "caption": "Editing", "aside": "f",
            "action_id": "a-1", "action_name": "Groom", "action_inputs": "{}",
            "spawned_by_session_id": "s-0", "name": "Triage", "icon": "bot",
            "color": "#ff0000", "triggers": "[]", "sort_order": "2"
        }))
        .unwrap();
        let without: SessionRow = serde_json::from_value(json!({"id": "s-3"})).unwrap();
        assert_eq!(with, without);
    }

    #[test]
    fn issue_status_row_hydrates_tolerantly() {
        // Wire numerics arrive as TEXT (§5.5), unknown categories survive, and
        // a custom row's absent builtin_key/color decode to None.
        let row: IssueStatusRow = serde_json::from_value(json!({
            "id": "s-1",
            "team_id": "t-1",
            "category": "started",
            "name": "Building",
            "sort_order": "2",
            "some_future_column": 7,
        }))
        .unwrap();
        assert_eq!(row.sort_order, Some(2.0));
        assert_eq!(row.builtin_key, None);
        assert_eq!(row.color, None);

        let row: IssueStatusRow = serde_json::from_value(json!({
            "id": "s-2",
            "team_id": "t-1",
            "category": "triaged",
            "name": "Triaged",
            "color": "#22c55e",
            "sort_order": serde_json::Value::Null,
            "builtin_key": serde_json::Value::Null,
        }))
        .unwrap();
        assert_eq!(row.category, "triaged");
        assert_eq!(row.sort_order, None);
        assert_eq!(row.color.as_deref(), Some("#22c55e"));
    }

    #[test]
    fn issue_hydrates_status_id_when_present() {
        let issue: Issue = serde_json::from_value(json!({
            "id": "i-1",
            "board_id": "b-1",
            "number": 1,
            "identifier": "EXP-1",
            "title": "t",
            "status": "backlog",
            "status_id": "s-1",
        }))
        .unwrap();
        assert_eq!(issue.status_id.as_deref(), Some("s-1"));

        // Pre-backfill rows carry no column at all.
        let issue: Issue = serde_json::from_value(json!({
            "id": "i-2",
            "board_id": "b-1",
            "number": 2,
            "identifier": "EXP-2",
            "title": "t",
            "status": "backlog",
        }))
        .unwrap();
        assert_eq!(issue.status_id, None);
    }

    #[test]
    fn member_fallback_uses_uppercased_last_four() {
        assert_eq!(member_fallback_label("user_abc123ef"), "Member 23EF");
        // Shorter ids just use the whole id.
        assert_eq!(member_fallback_label("ab"), "Member AB");
        assert_eq!(member_fallback_label(""), "Member ");
    }

    #[test]
    fn issue_hydrates_from_snake_map_with_heterogeneous_scalars() {
        // Mirrors the conformance-fixture shapes: bare number for `number`,
        // float for `sort_order`, TEXT forms elsewhere.
        let issue: Issue = serde_json::from_value(json!({
            "id": "01J9K0A0X3CB4E5F6G7H8J9K0L",
            "board_id": "p-1",
            "number": 1,
            "identifier": "EXP-1",
            "title": "First issue",
            "description": null,
            "status": "in_progress",
            "priority": "high",
            "sort_order": "1.5",
            "assignee_id": null,
            "created_at": "2026-05-20T00:00:00Z",
            "updated_at": "2026-05-20T00:00:00Z"
        }))
        .expect("issue hydrates");
        assert_eq!(issue.number, 1);
        assert_eq!(issue.status, IssueStatus::InProgress);
        assert_eq!(issue.priority, IssuePriority::High);
        assert_eq!(issue.sort_order, Some(1.5));
        assert_eq!(issue.description, None);
    }

    /// EXP-630: `estimate` arrives as a bare number from tRPC seeds and as
    /// TEXT from Electric; a pre-column row simply has none.
    #[test]
    fn issue_estimate_hydrates_from_number_or_string_and_defaults_to_none() {
        let base = json!({
            "id": "i-1",
            "board_id": "p-1",
            "number": 1,
            "identifier": "EXP-1",
            "title": "Sized",
            "status": "backlog"
        });
        let mut numeric = base.clone();
        numeric["estimate"] = json!(5);
        let issue: Issue = serde_json::from_value(numeric).expect("numeric estimate");
        assert_eq!(issue.estimate, Some(5));

        let mut text = base.clone();
        text["estimate"] = json!("8");
        let issue: Issue = serde_json::from_value(text).expect("text estimate");
        assert_eq!(issue.estimate, Some(8));

        let mut cleared = base.clone();
        cleared["estimate"] = json!(null);
        let issue: Issue = serde_json::from_value(cleared).expect("null estimate");
        assert_eq!(issue.estimate, None);

        let issue: Issue = serde_json::from_value(base).expect("pre-column row");
        assert_eq!(issue.estimate, None);
    }

    #[test]
    fn issue_with_unknown_enum_value_is_kept_not_dropped() {
        let issue: Issue = serde_json::from_value(json!({
            "id": "i-1",
            "board_id": "p-1",
            "number": "7",
            "identifier": "EXP-7",
            "title": "Future status",
            "status": "brand_new_state",
            "priority": "urgent"
        }))
        .expect("unknown enum value must not drop the row (§5.5)");
        assert_eq!(issue.status, IssueStatus::Unknown);
        assert_eq!(issue.number, 7);
    }

    #[test]
    fn board_icon_hydrates_and_stray_public_columns_are_ignored() {
        // The glyph comes from `icon`; the dropped public-board columns
        // (`is_public`/`public_show_*`, like the older `type`) and the dropped
        // `is_protected` (EXP-364) no longer arrive — a stray one from a
        // pre-drop local table is simply ignored (row
        // structs carry no deny_unknown_fields).
        let board: Board = serde_json::from_value(json!({
            "id": "p-1",
            "team_id": "w-1",
            "name": "Exponential",
            "icon": "megaphone",
            "is_public": "t",
            "public_show_comments": "t",
            "public_show_activity": null,
            "is_protected": "t"
        }))
        .unwrap();
        assert_eq!(board.icon.as_deref(), Some("megaphone"));

        // A row missing `icon` degrades to None (attribute-derived fallback).
        let sparse: Board = serde_json::from_value(json!({
            "id": "p-3", "team_id": "w-1", "name": "Sparse"
        }))
        .unwrap();
        assert_eq!(sparse.icon, None);
    }

    #[test]
    fn team_tolerates_a_dropped_helpdesk_column() {
        // SLOP-4: `helpdesk_enabled` left the teams shape (the helpdesk is
        // gone). A pre-SLOP-4 store row still carries the orphaned column —
        // it must decode, the stale key simply ignored.
        let team: Team = serde_json::from_value(json!({
            "id": "w-1",
            "name": "Acme",
            "helpdesk_enabled": "t"
        }))
        .unwrap();
        assert_eq!(team.name, "Acme");
    }

    #[test]
    fn team_yolo_mode_hydrates_tolerantly() {
        // EXP-1105: SQLite TEXT store form ("t"/"f") plus the bare wire bool.
        let team: Team = serde_json::from_value(json!({
            "id": "w-1",
            "name": "Acme",
            "yolo_mode": "t"
        }))
        .unwrap();
        assert_eq!(team.yolo_mode, Some(true));
        assert!(team.yolo_mode());

        let team: Team = serde_json::from_value(json!({
            "id": "w-2",
            "name": "Beta",
            "yolo_mode": false
        }))
        .unwrap();
        assert_eq!(team.yolo_mode, Some(false));
        assert!(!team.yolo_mode());

        // Pre-column rows degrade to None (off), never a dropped row.
        let team: Team = serde_json::from_value(json!({
            "id": "w-3",
            "name": "Legacy"
        }))
        .unwrap();
        assert_eq!(team.yolo_mode, None);
        assert!(!team.yolo_mode());
        assert!(!Team::seeded("w-4", "Seeded", None).yolo_mode());
    }

    #[test]
    fn team_pr_automation_hydrates_tolerantly() {
        // EXP-319: TEXT-store bool forms plus the status-id pins. A strict
        // bool would drop the whole Team row on hydration — far worse than
        // the automation card breaking.
        let team: Team = serde_json::from_value(json!({
            "id": "w-1",
            "name": "Acme",
            "pr_opened_status_id": "s-1",
            "pr_opened_automation": "t",
            "pr_merged_status_id": null,
            "pr_merged_automation": "f",
            "end_sessions_on_merge": "f"
        }))
        .unwrap();
        assert_eq!(team.pr_opened_status_id.as_deref(), Some("s-1"));
        assert_eq!(team.pr_opened_automation, Some(true));
        assert_eq!(team.pr_merged_status_id, None);
        assert_eq!(team.pr_merged_automation, Some(false));
        // EXP-711: an explicit `f` keeps sessions running.
        assert_eq!(team.end_sessions_on_merge, Some(false));
        assert!(!team.ends_sessions_on_merge());

        // Pre-column rows degrade to None everywhere (None flag = ENABLED,
        // matching the server DEFAULT true).
        let team: Team = serde_json::from_value(json!({
            "id": "w-2",
            "name": "Legacy"
        }))
        .unwrap();
        assert_eq!(team.pr_opened_status_id, None);
        assert_eq!(team.pr_opened_automation, None);
        assert_eq!(team.pr_merged_status_id, None);
        assert_eq!(team.pr_merged_automation, None);
        assert_eq!(team.end_sessions_on_merge, None);
        assert!(team.ends_sessions_on_merge());
        // EXP-630: no column, an unknown scale and an explicit none all read
        // as off; a known scale reads as itself.
        assert_eq!(team.estimation(), "none");
        let mut scaled = team.clone();
        scaled.estimation_type = Some("tshirt".to_string());
        assert_eq!(scaled.estimation(), "tshirt");
        scaled.estimation_type = Some("hexagonal".to_string());
        assert_eq!(scaled.estimation(), "none");
    }

    #[test]
    fn notification_team_id_hydrates_and_degrades_to_none() {
        // EXP-801: an issue-less agent_message row carries its team.
        let n: Notification = serde_json::from_value(json!({
            "id": "n-1",
            "user_id": "u-1",
            "issue_id": null,
            "team_id": "w-1",
            "type": "agent_message",
            "title": "Your agent",
            "body": "Done with the batch."
        }))
        .unwrap();
        assert_eq!(n.issue_id, None);
        assert_eq!(n.team_id.as_deref(), Some("w-1"));
        assert_eq!(n.kind.as_deref(), Some("agent_message"));

        // Issue-anchored / pre-column rows degrade to None, never a drop.
        let n: Notification = serde_json::from_value(json!({
            "id": "n-2",
            "user_id": "u-1",
            "issue_id": "i-1",
            "type": "issue_assigned"
        }))
        .unwrap();
        assert_eq!(n.team_id, None);
        assert_eq!(n.session_id, None);
    }

    #[test]
    fn notification_session_id_hydrates_and_degrades_to_none() {
        // EXP-980: an issue-less session_blocked row names the run it is
        // about; the team rides along so the inbox can switch to it.
        let n: Notification = serde_json::from_value(json!({
            "id": "n-1",
            "user_id": "u-1",
            "issue_id": null,
            "team_id": "w-1",
            "session_id": "s-1",
            "type": "session_blocked",
            "title": "EXP-12 hit a rate limit",
            "body": "Rate limited · resets in 2h"
        }))
        .unwrap();
        assert_eq!(n.session_id.as_deref(), Some("s-1"));
        assert_eq!(n.kind.as_deref(), Some("session_blocked"));

        // A pruned run (or a pre-column row) degrades to None, never a drop.
        let n: Notification = serde_json::from_value(json!({
            "id": "n-2",
            "user_id": "u-1",
            "issue_id": null,
            "team_id": "w-1",
            "session_id": null,
            "type": "session_blocked"
        }))
        .unwrap();
        assert_eq!(n.session_id, None);
    }

    #[test]
    fn notification_device_id_hydrates_and_degrades_to_none() {
        // #EXP-1534: a team-less agent_signed_out row names its device.
        let n: Notification = serde_json::from_value(json!({
            "id": "n-1",
            "user_id": "u-1",
            "issue_id": null,
            "team_id": null,
            "device_id": "d-1",
            "type": "agent_signed_out",
            "title": "Claude Code account a@b.dev is signed out on mint",
            "body": null
        }))
        .unwrap();
        assert_eq!(n.device_id.as_deref(), Some("d-1"));
        assert_eq!(n.team_id, None);

        // A removed device (or a pre-column row) degrades to None.
        let n: Notification = serde_json::from_value(json!({
            "id": "n-2",
            "user_id": "u-1",
            "type": "agent_signed_out"
        }))
        .unwrap();
        assert_eq!(n.device_id, None);
    }

    #[test]
    fn issue_subscriber_has_no_email_field() {
        // The PII belt (§5.4): even a wire row carrying `email` hydrates
        // without ever modeling it.
        let sub: IssueSubscriber = serde_json::from_value(json!({
            "id": "s-1",
            "issue_id": "i-1",
            "source": "widget_reporter",
            "unsubscribed": "f",
            "email": "reporter@example.com"
        }))
        .unwrap();
        assert_eq!(sub.unsubscribed, Some(false));
        // Compile-time guarantee: no `email` field exists to read.
    }

    /// EXP-1294: a session row hydrates from TEXT cells (the store's form):
    /// bools in every tolerant form, absent/null bools read false, jsonb
    /// re-parses, numbers coerce.
    #[test]
    fn session_row_hydrates_tolerantly() {
        let row: SessionRow = serde_json::from_value(json!({
            "id": "s-1",
            "team_id": "t-1",
            "parent_id": null,
            "root_id": "s-1",
            "depth": "0",
            "kind": "thread",
            "status": "running",
            "busy": "t",
            "needs_input": "f",
            "shared": "true",
            "plan_mode": null,
            "blocked": "{\"window\":\"weekly\"}",
            "guide": "[{\"topic\":\"Summary\",\"text\":\"Done.\"}]",
            // #EXP-2306: the synced column outlives the mode (#EXP-2307).
            "ultracode": "t",
            "some_future_column": "x"
        }))
        .unwrap();
        assert!(row.is_root());
        assert!(!row.is_agent());
        assert!(row.busy && row.shared && !row.needs_input && !row.plan_mode);
        assert!(!row.computer_use, "absent reads false");
        assert_eq!(row.depth, Some(0));
        assert_eq!(row.blocked.as_ref().unwrap()["window"], "weekly");
        assert!(row.guide.as_ref().unwrap().is_array());
        assert_eq!(row.root_id_or_self(), "s-1");

        let child: SessionRow = serde_json::from_value(json!({
            "id": "c-1",
            "parent_id": "s-1",
            "root_id": "s-1",
            "kind": "thread",
            "status": "ended",
            "busy": "garbage"
        }))
        .unwrap();
        assert!(!child.is_root());
        assert!(child.is_ended());
        assert!(!child.busy, "unparsable reads false");
        assert_eq!(child.root_id_or_self(), "s-1");

        let agent: SessionRow = serde_json::from_value(json!({
            "id": "a-1",
            "kind": "agent",
            "agent_id": "ag-1",
            "name": "Triage",
            "triggers": "[{\"kind\":\"schedule\"}]"
        }))
        .unwrap();
        assert!(agent.is_agent());
        assert_eq!(agent.root_id_or_self(), "a-1", "a partial row is its own root");
    }

    /// EXP-1294: messages read their card kind and queued state; PR rows
    /// their state.
    #[test]
    fn message_and_pull_request_rows_hydrate() {
        let queued: MessageRow = serde_json::from_value(json!({
            "id": "m-1",
            "conversation_id": "c-1",
            "session_id": "s-1",
            "author_kind": "user",
            "body": "Fix it",
            "consumed_at": null
        }))
        .unwrap();
        assert!(queued.is_queued());
        assert_eq!(queued.card_kind(), None);
        // #EXP-1730: the row's own session decides.
        assert_eq!(queued.conversation_id, "c-1");
        assert_eq!(queued.session_id, "s-1");
        let card: MessageRow = serde_json::from_value(json!({
            "id": "m-2",
            "conversation_id": "c-1",
            "author_kind": "agent",
            "card": "{\"kind\":\"question\",\"question\":\"Ship?\"}"
        }))
        .unwrap();
        assert_eq!(card.card_kind(), Some("question"));
        assert!(!card.is_queued());
        assert_eq!(card.body_text(), "");
        assert_eq!(card.session_id, "", "no session = no session's chat");
        // #EXP-1730: a row without its legacy conversation still hydrates.
        let bare: MessageRow = serde_json::from_value(json!({"id": "m-3", "session_id": "s-1", "conversation_id": null})).unwrap();
        assert_eq!((bare.session_id.as_str(), bare.conversation_id.as_str()), ("s-1", ""));
        // #EXP-1730: an agent's runner defaults come from `defaults` only.
        let agent: AgentDefRow = serde_json::from_value(json!({
            "id": "a-1",
            "device_id": "legacy",
            "cli": "codex",
            "defaults": "{\"deviceId\":\"d-1\",\"cli\":\"claude\",\"account\":null,\"model\":\"opus\"}"
        }))
        .unwrap();
        assert_eq!(
            (agent.device_id.as_deref(), agent.cli.as_deref(), agent.account.as_deref(), agent.model.as_deref()),
            (Some("d-1"), Some("claude"), None, Some("opus"))
        );
        let bare: AgentDefRow = serde_json::from_value(json!({"id": "a-2", "cli": "codex", "defaults": null})).unwrap();
        assert_eq!(bare.cli, None);
        let app: AppRow = serde_json::from_value(json!({"id": "app-1", "agent_id": "a-1"})).unwrap();
        assert_eq!(app.agent_id.as_deref(), Some("a-1"));
        let session: SessionRow =
            serde_json::from_value(json!({"id": "s-1", "digest": "{\"agentAt\":\"2026-11-08T10:00:00Z\"}"})).unwrap();
        assert_eq!(session.digest.as_ref().and_then(|d| d.get("agentAt")).and_then(|v| v.as_str()), Some("2026-11-08T10:00:00Z"));
        let conversation: ConversationRow = serde_json::from_value(json!({
            "id": "c-1",
            "kind": "session",
            "session_id": "s-1"
        }))
        .unwrap();
        assert_eq!(conversation.session_id.as_deref(), Some("s-1"));

        let pr: PullRequestRow = serde_json::from_value(json!({
            "id": "pr-1",
            "number": "45",
            "state": "merged",
            "head": "exp/EXP-1",
            "base": "master"
        }))
        .unwrap();
        assert_eq!(pr.number, Some(45));
        assert!(pr.is_merged() && !pr.is_open());

        let link: SessionIssueRow = serde_json::from_value(json!({
            "id": "si-1",
            "session_id": "s-1",
            "issue_id": "i-1",
            "sort_order": 1
        }))
        .unwrap();
        assert_eq!(link.sort_order, Some(1.0));
        let pr_link: PullRequestIssueRow = serde_json::from_value(json!({
            "id": "pi-1",
            "pull_request_id": "pr-1",
            "issue_id": "i-1"
        }))
        .unwrap();
        assert_eq!(pr_link.issue_id, "i-1");
    }
}
