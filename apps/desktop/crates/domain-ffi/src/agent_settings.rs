//! Team settings → Agents and the Assistant (`domain::agent_settings`,
//! agent-settings.json): the page's copy, the trigger sentences, Check in,
//! validation, the Account and Runs on rows, the agents' orders, the chat
//! teams, every agent's voice and the wake phrases. Port replaced: Android
//! `AgentSettings` (+ `AgentVoiceSection`, `AgentWake`; P5a, #EXP-2493); iOS
//! `AgentSettings` in P5b.
//!
//! Lists of rows come in as small typed records (an agent's id, role, owner,
//! name…), never the synced row, and orders come back as INDICES into the
//! caller's list, so the platform keeps its own row objects.

use domain::agent_settings as d;
use domain::rows::AgentDefRow;
use serde_json::{Map, Value};

use crate::{guard, int, DcResult};

// ── the spec ─────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentField {
    pub key: String,
    pub label: String,
    pub control: String,
    pub required: bool,
    pub owner_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentSettingsCopy {
    pub title: String,
    pub new_agent: String,
    pub name_placeholder: String,
    pub instructions_placeholder: String,
    pub add_trigger: String,
    pub no_schedule: String,
    pub paused: String,
    pub delete_confirm: String,
    /// `events` (builtin event name → sentence), fixture order.
    pub event_names: Vec<String>,
    pub event_texts: Vec<String>,
    pub event: String,
    pub error_name_required: String,
    pub error_name_too_long: String,
    pub error_device_required: String,
    pub error_instructions_too_long: String,
    pub account_last_used: String,
    pub triggers: String,
    pub runs_on: String,
    pub check_in: String,
    pub record: String,
    /// `recordOps` (op → word), fixture order.
    pub record_op_keys: Vec<String>,
    pub record_op_texts: Vec<String>,
    pub webhook: String,
    pub runs: String,
    pub hands_off: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAssistantSchedule {
    pub id: String,
    pub label: String,
    pub cron: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAssistantSpec {
    pub title: String,
    pub name: String,
    pub runs_on: String,
    pub check_in: String,
    pub voice: String,
    pub no_device: String,
    pub delete_refused: String,
    pub schedule_refused: String,
    pub prompt_fixed: String,
    pub legacy_instructions: String,
    pub sections: Vec<String>,
    pub schedules: Vec<DcAssistantSchedule>,
    pub default_schedule: String,
}

/// `mcpRow`, `coordinator` and `lead` (label, the "none" word, refusals,
/// the row's test id).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentPickRows {
    pub mcp_id: String,
    pub mcp_label: String,
    pub mcp_after: String,
    pub mcp_none: String,
    pub mcp_max: i64,
    pub coordinator_label: String,
    pub coordinator_none: String,
    pub coordinator_refused_owner: String,
    pub coordinator_refused_agent: String,
    pub coordinator_test_id: String,
    pub lead_label: String,
    pub lead_none: String,
    pub lead_refused_owner: String,
    pub lead_refused_member: String,
    pub lead_no_assistant: String,
    pub lead_test_id: String,
}

/// `voice` minus its cases (#EXP-1847, #EXP-1859).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentVoiceSpec {
    pub rows: Vec<String>,
    pub label: String,
    pub language: String,
    pub clip: String,
    pub clip_built_in: String,
    pub clip_upload: String,
    pub clip_remove: String,
    pub transcript: String,
    pub transcript_placeholder: String,
    pub wake_phrase: String,
    pub wake_phrase_placeholder: String,
    pub error_clip_type: String,
    pub error_clip_size: String,
    pub clip_route: String,
    pub clip_accept: Vec<String>,
    pub clip_max_bytes: i64,
    pub limit_transcript: i64,
    pub limit_wake_phrase: i64,
    pub limit_wake_phrase_min_letters: i64,
    pub wake_max_listeners: i64,
    pub wake_max_ids: i64,
    pub wake_word: String,
    pub error_wake_too_short: String,
    pub error_wake_clash: String,
    pub error_wake_cap: String,
}

/// agent-settings.json minus its cases, read once by the platform.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentSettingsSpec {
    pub fields: Vec<DcAgentField>,
    pub copy: DcAgentSettingsCopy,
    pub test_id_list: String,
    pub test_id_page: String,
    pub picks: DcAgentPickRows,
    pub assistant: DcAssistantSpec,
    pub voice: DcAgentVoiceSpec,
}

#[uniffi::export]
pub fn agent_settings_spec() -> DcResult<DcAgentSettingsSpec> {
    guard(|| {
        let spec = &*d::AGENT_SETTINGS;
        let copy = &spec.copy;
        let assistant = &*d::ASSISTANT;
        let voice = &*d::AGENT_VOICE;
        let (coordinator, lead, mcp) = (&*d::COORDINATOR, &*d::LEAD, &*d::MCP_ROW);
        Ok(DcAgentSettingsSpec {
            fields: spec
                .fields
                .iter()
                .map(|f| DcAgentField {
                    key: f.key.clone(),
                    label: f.label.clone(),
                    control: f.control.clone(),
                    required: f.required,
                    owner_only: f.owner_only,
                })
                .collect(),
            copy: DcAgentSettingsCopy {
                title: copy.title.clone(),
                new_agent: copy.new_agent.clone(),
                name_placeholder: copy.name_placeholder.clone(),
                instructions_placeholder: copy.instructions_placeholder.clone(),
                add_trigger: copy.add_trigger.clone(),
                no_schedule: copy.no_schedule.clone(),
                paused: copy.paused.clone(),
                delete_confirm: copy.delete_confirm.clone(),
                event_names: copy.events.keys().cloned().collect(),
                event_texts: copy.events.values().cloned().collect(),
                event: copy.event.clone(),
                error_name_required: copy.errors.name_required.clone(),
                error_name_too_long: copy.errors.name_too_long.clone(),
                error_device_required: copy.errors.device_required.clone(),
                error_instructions_too_long: copy.errors.instructions_too_long.clone(),
                account_last_used: copy.account_last_used.clone(),
                triggers: copy.triggers.clone(),
                runs_on: copy.runs_on.clone(),
                check_in: copy.check_in.clone(),
                record: copy.record.clone(),
                record_op_keys: copy.record_ops.keys().cloned().collect(),
                record_op_texts: copy.record_ops.values().cloned().collect(),
                webhook: copy.webhook.clone(),
                runs: copy.runs.clone(),
                hands_off: copy.hands_off.clone(),
            },
            test_id_list: spec.test_ids.list.clone(),
            test_id_page: spec.test_ids.page.clone(),
            picks: DcAgentPickRows {
                mcp_id: mcp.id.clone(),
                mcp_label: mcp.label.clone(),
                mcp_after: mcp.after.clone(),
                mcp_none: mcp.none.clone(),
                mcp_max: int(mcp.max),
                coordinator_label: coordinator.copy.label.clone(),
                coordinator_none: coordinator.copy.none.clone(),
                coordinator_refused_owner: coordinator.copy.refused_owner.clone(),
                coordinator_refused_agent: coordinator.copy.refused_agent.clone(),
                coordinator_test_id: coordinator.test_ids.row.clone(),
                lead_label: lead.copy.label.clone(),
                lead_none: lead.copy.none.clone(),
                lead_refused_owner: lead.copy.refused_owner.clone(),
                lead_refused_member: lead.copy.refused_member.clone(),
                lead_no_assistant: lead.copy.no_assistant.clone(),
                lead_test_id: lead.test_ids.row.clone(),
            },
            assistant: DcAssistantSpec {
                title: assistant.copy.title.clone(),
                name: assistant.copy.name.clone(),
                runs_on: assistant.copy.runs_on.clone(),
                check_in: assistant.copy.check_in.clone(),
                voice: assistant.copy.voice.clone(),
                no_device: assistant.copy.no_device.clone(),
                delete_refused: assistant.copy.delete_refused.clone(),
                schedule_refused: assistant.copy.schedule_refused.clone(),
                prompt_fixed: assistant.copy.prompt_fixed.clone(),
                legacy_instructions: assistant.copy.legacy_instructions.clone(),
                sections: assistant.sections.clone(),
                schedules: assistant
                    .schedules
                    .iter()
                    .map(|s| DcAssistantSchedule { id: s.id.clone(), label: s.label.clone(), cron: s.cron.clone() })
                    .collect(),
                default_schedule: assistant.default_schedule.clone(),
            },
            voice: DcAgentVoiceSpec {
                rows: voice.rows.clone(),
                label: voice.copy.label.clone(),
                language: voice.copy.language.clone(),
                clip: voice.copy.clip.clone(),
                clip_built_in: voice.copy.clip_built_in.clone(),
                clip_upload: voice.copy.clip_upload.clone(),
                clip_remove: voice.copy.clip_remove.clone(),
                transcript: voice.copy.transcript.clone(),
                transcript_placeholder: voice.copy.transcript_placeholder.clone(),
                wake_phrase: voice.copy.wake_phrase.clone(),
                wake_phrase_placeholder: voice.copy.wake_phrase_placeholder.clone(),
                error_clip_type: voice.copy.errors.clip_type.clone(),
                error_clip_size: voice.copy.errors.clip_size.clone(),
                clip_route: voice.clip_upload.route.clone(),
                clip_accept: voice.clip_upload.accept.clone(),
                clip_max_bytes: i64::try_from(voice.clip_upload.max_bytes).unwrap_or(i64::MAX),
                limit_transcript: int(voice.limits.transcript),
                limit_wake_phrase: int(voice.limits.wake_phrase),
                limit_wake_phrase_min_letters: int(voice.limits.wake_phrase_min_letters),
                wake_max_listeners: int(voice.wake.max_listeners),
                wake_max_ids: int(voice.wake.max_ids),
                wake_word: voice.wake.copy.wake_word.clone(),
                error_wake_too_short: voice.wake.copy.errors.wake_too_short.clone(),
                error_wake_clash: voice.wake.copy.errors.wake_clash.clone(),
                error_wake_cap: voice.wake.copy.errors.wake_cap.clone(),
            },
        })
    })
}

// ── triggers ─────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcTriggerKind {
    Schedule,
    Event,
    Record,
    Webhook,
}

/// A `run` binding's facts the Triggers row reads (`records.op/kind`, the
/// action, `upstream/tool`, a hand-off's agent).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcTriggerRun {
    pub agent: Option<String>,
    /// `records` is an object: its `op` and `kind`.
    pub records: bool,
    pub records_op: Option<String>,
    pub records_kind: Option<String>,
    pub action: Option<String>,
    pub upstream: Option<String>,
    pub tool: Option<String>,
}

/// One stored agent trigger (`agents.triggers[]`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentTrigger {
    pub id: Option<String>,
    pub enabled: bool,
    pub kind: DcTriggerKind,
    /// schedule: the cron and its zone.
    pub cron: Option<String>,
    pub tz: Option<String>,
    /// event / webhook: the name.
    pub name: Option<String>,
    /// record: the kind and op.
    pub record: Option<String>,
    pub op: Option<String>,
    /// The Check in preset (`assistant.schedules` id), else none.
    pub preset: Option<String>,
    pub run: Option<DcTriggerRun>,
}

fn put(map: &mut Map<String, Value>, key: &str, value: &Option<String>) {
    if let Some(value) = value {
        map.insert(key.to_string(), Value::String(value.clone()));
    }
}

fn trigger_value(trigger: &DcAgentTrigger) -> Value {
    let mut map = Map::new();
    put(&mut map, "id", &trigger.id);
    map.insert("enabled".into(), Value::Bool(trigger.enabled));
    let kind = match trigger.kind {
        DcTriggerKind::Schedule => "schedule",
        DcTriggerKind::Event => "event",
        DcTriggerKind::Record => "record",
        DcTriggerKind::Webhook => "webhook",
    };
    map.insert("kind".into(), Value::String(kind.into()));
    put(&mut map, "cron", &trigger.cron);
    put(&mut map, "tz", &trigger.tz);
    put(&mut map, "name", &trigger.name);
    put(&mut map, "record", &trigger.record);
    put(&mut map, "op", &trigger.op);
    put(&mut map, "preset", &trigger.preset);
    if let Some(run) = &trigger.run {
        let mut out = Map::new();
        put(&mut out, "agent", &run.agent);
        if run.records {
            let mut records = Map::new();
            put(&mut records, "op", &run.records_op);
            put(&mut records, "kind", &run.records_kind);
            out.insert("records".into(), Value::Object(records));
        }
        put(&mut out, "action", &run.action);
        put(&mut out, "upstream", &run.upstream);
        put(&mut out, "tool", &run.tool);
        map.insert("run".into(), Value::Object(out));
    }
    Value::Object(map)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn trigger_out(value: &Value) -> DcAgentTrigger {
    DcAgentTrigger {
        id: text(value, "id"),
        enabled: value.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        kind: match value.get("kind").and_then(Value::as_str) {
            Some("event") => DcTriggerKind::Event,
            Some("record") => DcTriggerKind::Record,
            Some("webhook") => DcTriggerKind::Webhook,
            _ => DcTriggerKind::Schedule,
        },
        cron: text(value, "cron"),
        tz: text(value, "tz"),
        name: text(value, "name"),
        record: text(value, "record"),
        op: text(value, "op"),
        preset: text(value, "preset"),
        run: None,
    }
}

/// One Triggers row: its sentence and second line.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcTriggerText {
    pub summary: String,
    pub detail: Option<String>,
}

/// The Triggers rows' texts, one per trigger (`summaryCases`, `detailCases`).
#[uniffi::export]
pub fn agent_trigger_texts(triggers: Vec<DcAgentTrigger>) -> DcResult<Vec<DcTriggerText>> {
    guard(|| {
        Ok(triggers
            .iter()
            .map(|trigger| {
                let value = trigger_value(trigger);
                DcTriggerText { summary: d::trigger_summary(&value), detail: d::trigger_detail(&value) }
            })
            .collect())
    })
}

/// The Check in row (`checkIn`): its value, the listed triggers' indices.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCheckIn {
    pub value: String,
    pub listed: Vec<u32>,
}

#[uniffi::export]
pub fn agent_check_in(triggers: Vec<DcAgentTrigger>) -> DcResult<DcCheckIn> {
    guard(|| {
        let values: Vec<Value> = triggers.iter().map(trigger_value).collect();
        Ok(DcCheckIn {
            value: d::check_in_of(&values),
            listed: d::listed_triggers(&values).into_iter().map(|(index, _)| index as u32).collect(),
        })
    })
}

/// A Check in pick (`withCheckInCases`): the new preset trigger to put in
/// FRONT (none for `off`), then the caller's triggers at `kept`, in order.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCheckInEdit {
    pub front: Option<DcAgentTrigger>,
    pub kept: Vec<u32>,
}

#[uniffi::export]
pub fn agent_with_check_in(triggers: Vec<DcAgentTrigger>, id: String, tz: Option<String>) -> DcResult<DcCheckInEdit> {
    guard(|| {
        let mut values: Vec<Value> = triggers.iter().map(trigger_value).collect();
        // Tag each stored trigger with its index so the kept ones map back.
        for (index, value) in values.iter_mut().enumerate() {
            value["__index"] = Value::from(index as u64);
        }
        let next = d::with_check_in(&values, &id, tz.as_deref());
        let mut front = None;
        let mut kept = Vec::new();
        for value in &next {
            match value.get("__index").and_then(Value::as_u64) {
                Some(index) => kept.push(index as u32),
                None => front = Some(trigger_out(value)),
            }
        }
        Ok(DcCheckInEdit { front, kept })
    })
}

// ── the agent form, Account and Runs on ──────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentFormError {
    pub field: String,
    pub message: String,
}

/// Field errors in field order (`validationCases`).
#[uniffi::export]
pub fn agent_validate_form(name: String, device_id: Option<String>, instructions: String) -> DcResult<Vec<DcAgentFormError>> {
    guard(|| {
        let form = d::AgentForm { name, device_id, instructions };
        Ok(d::validate_agent_form(&form)
            .into_iter()
            .map(|e| DcAgentFormError { field: e.field, message: e.message })
            .collect())
    })
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcAccountOption {
    pub id: String,
    pub agent: String,
    pub email: String,
    pub is_last_used: bool,
}

/// The Account row's login (`accountValueCases`): its index, none = no login.
#[uniffi::export]
pub fn agent_account_value(options: Vec<DcAccountOption>, account: Option<String>, cli: Option<String>) -> DcResult<Option<u32>> {
    guard(|| {
        let rows: Vec<d::AgentAccountOption> = options
            .iter()
            .map(|o| d::AgentAccountOption { id: o.id.clone(), agent: o.agent.clone(), email: o.email.clone(), is_last_used: o.is_last_used })
            .collect();
        let account = account.filter(|a| !a.is_empty());
        let cli = cli.filter(|c| !c.is_empty());
        Ok(d::agent_account_index(&rows, account.as_deref(), cli.as_deref()).map(|index| index as u32))
    })
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcRunsOnDevice {
    pub device_id: String,
    pub kind: Option<String>,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcRunsOnRow {
    pub id: String,
    pub description: Option<String>,
    pub disabled: bool,
}

/// THE Runs on rows (`runsOnRowCases`).
#[uniffi::export]
pub fn agent_runs_on_rows(devices: Vec<DcRunsOnDevice>, bound_id: Option<String>, assistant: bool) -> DcResult<Vec<DcRunsOnRow>> {
    guard(|| {
        let rows: Vec<(&str, Option<&str>, bool)> =
            devices.iter().map(|device| (device.device_id.as_str(), device.kind.as_deref(), device.online)).collect();
        Ok(d::runs_on_rows(&rows, bound_id.as_deref(), assistant)
            .into_iter()
            .map(|row| DcRunsOnRow { id: row.id, description: row.description, disabled: row.disabled })
            .collect())
    })
}

/// The Assistant's Model row (`modelValueCases`).
#[uniffi::export]
pub fn agent_model_value(model: Option<String>, cli: Option<String>) -> DcResult<String> {
    guard(|| Ok(d::assistant_model_value(model.as_deref(), cli.as_deref())))
}

/// The MCP servers row's value (`mcpValueCases`).
#[uniffi::export]
pub fn agent_mcp_servers_value(names: Vec<String>) -> DcResult<String> {
    guard(|| {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        Ok(d::agent_mcp_servers_value(&names))
    })
}

// ── the agents' orders ───────────────────────────────────────────────────

/// One agent as the orders and team lists read it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DcAgentRef {
    pub id: String,
    pub team_id: Option<String>,
    pub name: String,
    pub role: Option<String>,
    pub owner_id: Option<String>,
    pub sort_order: f64,
}

fn def_row(agent: &DcAgentRef) -> AgentDefRow {
    AgentDefRow {
        id: agent.id.clone(),
        team_id: agent.team_id.clone(),
        name: Some(agent.name.clone()),
        icon: None,
        color: None,
        triggers: None,
        device_id: None,
        cli: None,
        account: None,
        model: None,
        skill_ids: Vec::new(),
        mcp_server_ids: Vec::new(),
        voice: d::AgentVoice::default(),
        owner_id: agent.owner_id.clone(),
        sort_order: Some(agent.sort_order),
        role: agent.role.clone().unwrap_or_else(|| "agent".to_string()),
        instructions_updated_at: None,
        group_chat_id: None,
        created_at: None,
        updated_at: None,
    }
}

/// Indices of `picked` (references into `rows`) in `rows`.
fn indices(rows: &[AgentDefRow], picked: &[&AgentDefRow]) -> Vec<u32> {
    picked
        .iter()
        .map(|row| rows.iter().position(|candidate| std::ptr::eq(candidate, *row)).unwrap_or(0) as u32)
        .collect()
}

/// The agents a member sees, in order (`orderCases`, `visibleCases`): their
/// Assistant first, then the team agents by sortOrder, then name.
#[uniffi::export]
pub fn agent_ordered(agents: Vec<DcAgentRef>, me: Option<String>) -> DcResult<Vec<u32>> {
    guard(|| {
        let rows: Vec<AgentDefRow> = agents.iter().map(def_row).collect();
        Ok(indices(&rows, &d::ordered_agents(&rows, me.as_deref())))
    })
}

/// The agents a team lists (`teamAgentsCases`).
#[uniffi::export]
pub fn agent_in_team(agents: Vec<DcAgentRef>, team_id: String, team_ids: Vec<String>, me: Option<String>) -> DcResult<Vec<u32>> {
    guard(|| {
        let rows: Vec<AgentDefRow> = agents.iter().map(def_row).collect();
        let team_ids: Vec<&str> = team_ids.iter().map(String::as_str).collect();
        Ok(indices(&rows, &d::agents_in_team(&rows, &team_id, &team_ids, me.as_deref())))
    })
}

/// The agent a team section of the Assistant's page edits
/// (`pickAgentCases`), else `page_agent_id`.
#[uniffi::export]
pub fn agent_pick(
    agents: Vec<DcAgentRef>,
    team_id: String,
    team_ids: Vec<String>,
    me: Option<String>,
    page_agent_id: Option<String>,
) -> DcResult<Option<String>> {
    guard(|| {
        let rows: Vec<AgentDefRow> = agents.iter().map(def_row).collect();
        let team_ids: Vec<&str> = team_ids.iter().map(String::as_str).collect();
        Ok(d::assistant_pick_agent(&rows, &team_id, &team_ids, me.as_deref(), page_agent_id.as_deref()).map(str::to_string))
    })
}

/// The assignee picker's agents, in order (`assignee.optionCases`): sortOrder,
/// then name, then id.
#[uniffi::export]
pub fn agent_assignee_order(agents: Vec<DcAgentRef>) -> DcResult<Vec<u32>> {
    guard(|| {
        let rows: Vec<(String, String, f64)> =
            agents.iter().map(|agent| (agent.id.clone(), agent.name.clone(), agent.sort_order)).collect();
        Ok(d::assignee_agent_order(&rows).into_iter().map(|index| index as u32).collect())
    })
}

/// A member as the Lead Assistant and `@` lists read them.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcMemberRef {
    pub id: String,
    pub name: Option<String>,
    pub email: Option<String>,
}

/// The Lead Assistant row's members after "None" (`lead.optionCases`): by
/// display name (`name`), then id.
#[uniffi::export]
pub fn agent_lead_order(members: Vec<DcMemberRef>) -> DcResult<Vec<u32>> {
    guard(|| {
        let keyed: Vec<(u32, &str, &str)> = members
            .iter()
            .enumerate()
            .map(|(index, member)| (index as u32, member.id.as_str(), member.name.as_deref().unwrap_or("")))
            .collect();
        Ok(d::lead_options(keyed, |(_, id, name)| (*id, *name)).into_iter().map(|(index, _, _)| index).collect())
    })
}

/// The `@` list's ONE order (`chatTeams.memberCases`).
#[uniffi::export]
pub fn agent_chat_member_order(members: Vec<DcMemberRef>) -> DcResult<Vec<u32>> {
    guard(|| {
        let mut order: Vec<(_, usize)> = members
            .iter()
            .enumerate()
            .map(|(index, m)| (d::chat_member_sort_key(m.name.as_deref(), m.email.as_deref(), &m.id), index))
            .collect();
        order.sort();
        Ok(order.into_iter().map(|(_, index)| index as u32).collect())
    })
}

/// The teams a chat's lists read (`chatTeams.cases`).
#[uniffi::export]
pub fn agent_chat_teams(own_team_id: Option<String>, synced_team_ids: Vec<String>, picked_team_ids: Option<Vec<String>>) -> DcResult<Vec<String>> {
    guard(|| {
        let own = own_team_id.filter(|own| !own.is_empty());
        Ok(d::assistant_chat_teams(own.as_deref(), &synced_team_ids, picked_team_ids.as_deref()))
    })
}

// ── voice and wake phrases ───────────────────────────────────────────────

/// An agent's stored voice (`agents.voice`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcAgentVoice {
    pub language: Option<String>,
    pub clip_id: Option<String>,
    pub clip_name: Option<String>,
    pub transcript: Option<String>,
    pub wake_phrase: Option<String>,
}

/// The member's voice settings (`voice.get`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcMemberVoice {
    pub language: String,
    pub voice_file: String,
    pub voice_transcript: String,
    pub wake_phrase: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcVoiceClip {
    Attachment { attachment_id: String },
    Path { path: String },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcResolvedVoice {
    pub language: String,
    pub clip: Option<DcVoiceClip>,
    pub clip_label: String,
    pub transcript: String,
    pub wake_phrase: String,
}

fn voice_in(voice: &DcAgentVoice) -> d::AgentVoice {
    let some = |value: &Option<String>| value.clone().filter(|text| !text.is_empty());
    d::AgentVoice {
        language: some(&voice.language),
        clip_id: some(&voice.clip_id),
        clip_name: some(&voice.clip_name),
        transcript: some(&voice.transcript),
        wake_phrase: some(&voice.wake_phrase),
    }
}

fn member_in(member: &DcMemberVoice) -> d::MemberVoice<'_> {
    d::MemberVoice {
        language: &member.language,
        voice_file: &member.voice_file,
        voice_transcript: &member.voice_transcript,
        wake_phrase: &member.wake_phrase,
    }
}

/// The voice an agent speaks with (`voiceOfCases`).
#[uniffi::export]
pub fn agent_voice_of(role: Option<String>, name: String, voice: DcAgentVoice, member: DcMemberVoice) -> DcResult<DcResolvedVoice> {
    guard(|| {
        let resolved = d::agent_voice_of(role.as_deref(), &name, &voice_in(&voice), &member_in(&member));
        Ok(DcResolvedVoice {
            language: resolved.language,
            clip: resolved.clip.map(|clip| match clip {
                d::AgentVoiceClip::Attachment(attachment_id) => DcVoiceClip::Attachment { attachment_id },
                d::AgentVoiceClip::Path(path) => DcVoiceClip::Path { path },
            }),
            clip_label: resolved.clip_label,
            transcript: resolved.transcript,
            wake_phrase: resolved.wake_phrase,
        })
    })
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcWakeAgent {
    pub id: String,
    pub role: Option<String>,
    pub name: String,
    pub voice: DcAgentVoice,
}

/// The member's voice settings and their agents, as the wake rules read them.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcWakeInput {
    pub voice_device_id: Option<String>,
    pub agent_id: Option<String>,
    pub wake_word: bool,
    pub wake_agent_ids: Vec<String>,
    pub member: DcMemberVoice,
    pub agents: Vec<DcWakeAgent>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcWakeListener {
    pub agent_id: String,
    pub phrase: String,
    pub language: String,
}

/// One agent's `wake-word` row and whether it listens now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcWakeRow {
    pub on: bool,
    pub error: Option<String>,
    pub listening: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcWakeToggle {
    pub wake_word: bool,
    pub wake_agent_ids: Vec<String>,
    /// The refusal's copy; none when it goes, or when the agent is no team
    /// agent of the member's (the server's NOT_FOUND: unchanged).
    pub error: Option<String>,
}

fn with_wake<T>(input: &DcWakeInput, f: impl FnOnce(&d::WakeSettings<'_>, &[d::WakeAgent<'_>]) -> T) -> T {
    let voices: Vec<d::AgentVoice> = input.agents.iter().map(|agent| voice_in(&agent.voice)).collect();
    let agents: Vec<d::WakeAgent<'_>> = input
        .agents
        .iter()
        .zip(&voices)
        .map(|(agent, voice)| d::WakeAgent { id: &agent.id, role: agent.role.as_deref(), name: &agent.name, voice })
        .collect();
    let settings = d::WakeSettings {
        voice_device_id: input.voice_device_id.as_deref().filter(|id| !id.is_empty()),
        agent_id: input.agent_id.as_deref().filter(|id| !id.is_empty()),
        wake_word: input.wake_word,
        wake_agent_ids: &input.wake_agent_ids,
        member: member_in(&input.member),
    };
    f(&settings, &agents)
}

/// Who the voice device listens for, in order (`listenersCases`).
#[uniffi::export]
pub fn agent_wake_listeners(input: DcWakeInput) -> DcResult<Vec<DcWakeListener>> {
    guard(|| {
        Ok(with_wake(&input, |settings, agents| {
            d::wake_listeners(settings, agents)
                .into_iter()
                .map(|l| DcWakeListener { agent_id: l.agent_id, phrase: l.phrase, language: l.language })
                .collect()
        }))
    })
}

/// A team agent's Wake word row (`rowCases`) and whether it listens.
#[uniffi::export]
pub fn agent_wake_row(input: DcWakeInput, agent_id: String) -> DcResult<DcWakeRow> {
    guard(|| {
        Ok(with_wake(&input, |settings, agents| {
            let row = d::wake_row(settings, agents, &agent_id);
            let listening = d::wake_listeners(settings, agents).iter().any(|l| l.agent_id == agent_id);
            DcWakeRow { on: row.on, error: row.error, listening }
        }))
    })
}

/// A flip of the row (`toggleCases`).
#[uniffi::export]
pub fn agent_wake_toggle(input: DcWakeInput, agent_id: String, on: bool) -> DcResult<DcWakeToggle> {
    guard(|| {
        Ok(with_wake(&input, |settings, agents| {
            let toggle = d::wake_toggle(settings, agents, &agent_id, on);
            DcWakeToggle {
                wake_word: toggle.wake_word,
                wake_agent_ids: toggle.wake_agent_ids,
                error: match toggle.error {
                    Some(d::WakeRefusal::Invalid(error)) => Some(error),
                    Some(d::WakeRefusal::NotFound) | None => None,
                },
            }
        }))
    })
}
